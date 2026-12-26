//! A Rex terminal supplies a block ID. One Lua invocation resolves its current
//! owner and, for a remote pane, performs a request on that same connection.
use crate::model::{Operation, Output};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    io::{ErrorKind, Read},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[cfg(unix)]
use std::os::fd::AsRawFd as Pipe;
#[cfg(windows)]
use std::os::windows::{io::AsRawHandle as Pipe, process::CommandExt};

pub const TRANSPORT: &str = if cfg!(windows) { "named_pipe" } else { "unix" };

const DISPATCH: &str = concat!(
    "local panes = (function()\n",
    include_str!("../integrations/rex/pane.lua"),
    "end)()\n",
    include_str!("rex/dispatch.lua")
);

fn full_id(value: &str, prefix: &str) -> bool {
    let Some(id) = value.strip_prefix(prefix) else {
        return false;
    };
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

// Rex's RPC timeout does not cover a stalled executable or an inherited pipe.
// Drain both streams as they arrive and bound memory before parsing the reply.
#[cfg(unix)]
fn nonblocking(pipe: &impl Pipe) -> Result<()> {
    // SAFETY: the caller owns the pipe for the whole request.
    let r = unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    if r < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(windows)]
fn available(pipe: &impl Pipe) -> Result<Option<u32>> {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let mut available = 0;
    // Anonymous child pipes are synchronous on Windows. We own the only
    // reader, so a successful peek with data guarantees the read can proceed.
    let ok = unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut available,
            null_mut(),
        )
    };
    if ok == 0 {
        let e = std::io::Error::last_os_error();
        if e.kind() == ErrorKind::BrokenPipe {
            return Ok(None);
        }
        return Err(e.into());
    }
    Ok(Some(available))
}

fn drain(reader: &mut (impl Read + Pipe), data: &mut Vec<u8>, limit: usize) -> Result<()> {
    let mut chunk = [0u8; 8192];
    loop {
        #[cfg(windows)]
        if available(reader)?.unwrap_or(0) == 0 {
            return Ok(());
        }
        match reader.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                ensure!(data.len() + n <= limit, "Rex response too large");
                data.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "route", rename_all = "snake_case", deny_unknown_fields)]
enum Reply {
    #[cfg(any(target_os = "macos", windows))]
    Local {
        caller: u32,
        label: String,
        host: String,
    },
    Remote {
        label: String,
        output: String,
    },
    Hosted {
        label: String,
        output: String,
    },
}

fn request(block: &str, args: &str) -> Result<Reply> {
    let (_pid, reply) = invoke(
        Path::new("rex"),
        &["-s", block, "-b", block, "-e", DISPATCH, "--args", args],
        1700,
    )?;
    // A forwarded connection can have a local-looking transport and
    // a coincidentally matching app PID. Check both ends of the RPC.
    #[cfg(any(target_os = "macos", windows))]
    if let Reply::Local { caller, .. } = &reply {
        ensure!(*caller == _pid, "local Rex caller mismatch");
    }
    Ok(reply)
}

// Both callers pass their entire target explicitly. The installer must
// inspect the desktop configuration even when run inside a remote pane.
pub fn invoke<T: DeserializeOwned>(exe: &Path, args: &[&str], timeout_ms: u64) -> Result<(u32, T)> {
    let until = Instant::now() + Duration::from_millis(timeout_ms + 300);
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    let mut child = cmd
        .args([
            "--autostart=false",
            "--timeout",
            &format!("{timeout_ms}ms"),
            "do",
        ])
        .args(args)
        .arg("--json")
        .env_remove("REX_CLIENT")
        .env_remove("REX_BLOCK")
        .env_remove("REX_SESSION")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not start Rex")?;
    let result = (|| {
        let mut out = child.stdout.take().context("missing Rex stdout")?;
        let mut err = child.stderr.take().context("missing Rex stderr")?;
        #[cfg(unix)]
        {
            nonblocking(&out)?;
            nonblocking(&err)?;
        }
        let (mut data, mut errors) = (Vec::new(), Vec::new());
        loop {
            ensure!(Instant::now() < until, "Rex request timed out");
            let exit = child.try_wait()?;
            drain(&mut out, &mut data, 1024 * 1024)?;
            drain(&mut err, &mut errors, 16 * 1024)?;
            if let Some(exit) = exit {
                ensure!(
                    exit.success(),
                    "Rex: {}",
                    String::from_utf8_lossy(&errors).trim().escape_debug()
                );
                let reply = serde_json::from_slice(&data).context("invalid Rex reply")?;
                return Ok((child.id(), reply));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

pub fn dispatch(block: &str, scope: &str, op: Operation) -> Result<(String, Output)> {
    ensure!(full_id(block, "block:"), "expected a full Rex block ID");
    #[cfg(any(target_os = "macos", windows))]
    let pid = crate::desktop::foreground_rex();
    #[cfg(not(any(target_os = "macos", windows)))]
    let pid: Option<i32> = None;
    let args = serde_json::json!({
        "block": block,
        "pid": pid,
        "transport": TRANSPORT,
        "scope": scope,
        "op": op
    });
    match request(block, &args.to_string())? {
        #[cfg(any(target_os = "macos", windows))]
        Reply::Local { label, host, .. } => {
            let pane = crate::model::Pane {
                pid: pid.context("Rex is not in front")?,
                host,
                block: block.into(),
            };
            validate(&pane)?;
            Ok((
                format!("rex/local ({label})"),
                crate::host::run(Some(&pane), scope, op)?,
            ))
        }
        Reply::Remote { label, output } => Ok((
            format!("rex/remote ({label})"),
            serde_json::from_str(&output)?,
        )),
        Reply::Hosted { label, output } => Ok((
            format!("rex/hosted ({label})"),
            serde_json::from_str(&output)?,
        )),
    }
}

#[cfg(any(target_os = "macos", windows))]
fn validate(pane: &crate::model::Pane) -> Result<()> {
    ensure!(pane.pid > 0, "invalid Rex PID");
    ensure!(full_id(&pane.host, ""), "invalid Rex host ID");
    ensure!(full_id(&pane.block, "block:"), "invalid Rex block ID");
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
fn execute(
    bytes: &[u8],
    confirm: Option<&mut dyn FnMut() -> Result<()>>,
    check: impl Fn(u64) -> Result<()>,
) -> Result<String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request {
        pane: crate::model::Pane,
        scope: String,
        op: Operation,
        // A missing deadline is expired on a stream. Palette calls use rex.exec's timeout.
        #[serde(default)]
        deadline_ms: u64,
        #[serde(default)]
        confirm: bool,
    }
    let r: Request = serde_json::from_slice(bytes)?;
    validate(&r.pane)?;
    crate::model::validate_scope(&r.scope)?;
    // Reject stale frames before they can queue for the keyboard lock.
    let check = || check(r.deadline_ms);
    check()?;
    let confirm = if r.confirm {
        Some(confirm.context("pane confirmation requires a stream")?)
    } else {
        None
    };
    let result = crate::host::run_checked(Some(&r.pane), &r.scope, r.op, confirm, check)?;
    Ok(serde_json::to_string(&result)?)
}

// The receiver holds stdin open until it gets the reply. Its Lua timer
// cannot cancel a detached process if Rex exits or the event loop stalls.
#[cfg(any(target_os = "macos", windows))]
fn check_stream(input: &impl Pipe, started: Instant, deadline_ms: u64) -> Result<()> {
    ensure!(
        started.elapsed() < Duration::from_secs(1)
            && std::time::UNIX_EPOCH.elapsed()?.as_millis() < u128::from(deadline_ms),
        "expired input request"
    );
    #[cfg(target_os = "macos")]
    let connected = {
        let mut fd = libc::pollfd {
            fd: input.as_raw_fd(),
            events: libc::POLLHUP | libc::POLLERR,
            revents: 0,
        };
        // SAFETY: one borrowed pipe, no wait. Only hangup/error events matter.
        unsafe { libc::poll(&mut fd, 1, 0) == 0 }
    };
    #[cfg(windows)]
    let connected = available(input)?.is_some();
    ensure!(connected, "Rex receiver disconnected");
    Ok(())
}

/// The palette sends one request and closes stdin. During editing, Rex can
/// reuse the process until idle. Each request gets a new backend and lock.
#[cfg(any(target_os = "macos", windows))]
pub fn apply(stream: bool) -> Result<()> {
    use std::io::{BufRead, Write};

    const LIMIT: u64 = 16 * 1024;
    let stdin = std::io::stdin();
    let mut input = stdin.lock().take(LIMIT + 1);
    let mut bytes = Vec::new();
    if !stream {
        input.read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= LIMIT, "oversized Rex input");
        println!("{}", execute(&bytes, None, |_| Ok(()))?);
        return Ok(());
    }

    // Requests and confirmations share the same bounded line framing.
    let mut read_frame = |buf: &mut Vec<u8>| -> Result<bool> {
        buf.clear();
        if input.read_until(b'\n', buf)? == 0 {
            return Ok(false);
        }
        ensure!(
            buf.pop() == Some(b'\n'),
            "oversized or incomplete Rex input"
        );
        input.set_limit(LIMIT + 1);
        Ok(true)
    };
    let mut out = std::io::stdout().lock();
    let mut ack = Vec::new();
    while read_frame(&mut bytes)? {
        // Keep Output opaque to Lua. Never include OS errors in a remote reply.
        let started = Instant::now();
        let mut confirm = || {
            out.write_all(b"{\"confirm\":true}\n")?;
            out.flush()?;
            ensure!(
                read_frame(&mut ack)? && ack == b"true",
                "invalid pane confirmation"
            );
            Ok(())
        };
        let reply = match execute(&bytes, Some(&mut confirm), |deadline| {
            check_stream(&stdin, started, deadline)
        }) {
            Ok(output) => serde_json::json!({"output":output}),
            Err(_) => serde_json::json!({"error":true}),
        };
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}

#[cfg(all(test, any(target_os = "macos", windows)))]
#[test]
fn a_stream_request_needs_both_a_live_sender_and_time_left() -> Result<()> {
    let (read, write) = std::io::pipe()?;
    let now = Instant::now();
    let ms = std::time::UNIX_EPOCH.elapsed()?.as_millis() as u64;
    let deadline = ms + 1200;
    check_stream(&read, now, deadline)?;
    // The frame may have waited on the desktop before the worker read it.
    assert!(check_stream(&read, now, ms).is_err());
    assert!(check_stream(&read, now, 0).is_err());
    assert!(check_stream(&read, now - Duration::from_secs(2), deadline).is_err());
    drop(write);
    assert!(check_stream(&read, now, deadline).is_err());
    Ok(())
}
