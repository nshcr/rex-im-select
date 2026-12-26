#![cfg(unix)]
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::{Command, Output},
};

const BLOCK: &str = "block:00000000-0000-7000-8000-000000000001";

fn cli() -> Command {
    let mut c = Command::new(env!(concat!("CARGO_BIN_EXE_", env!("CARGO_PKG_NAME"))));
    c.env_clear()
        .env("HOME", "/dev/null")
        .env("PATH", "/dev/null");
    c
}

fn rejected(r: Output, expected: &str) {
    assert!(!r.status.success() && r.stdout.is_empty(), "{r:?}");
    assert!(
        String::from_utf8_lossy(&r.stderr).contains(expected),
        "{r:?}"
    );
}

#[test]
fn package_identity_and_scope_environment() {
    let version = cli().arg("--version").output().unwrap();
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"))
    );
    rejected(
        cli()
            .env("REX_IM_SELECT_SCOPE", "../invalid")
            .arg("get")
            .output()
            .unwrap(),
        "scope requires",
    );
}

#[test]
fn require_explicit_operations_and_validate_before_dispatch() {
    for args in [
        &[][..],
        &["com.apple.keylayout.ABC"],
        &["set"],
        &["toggle", "a"],
    ] {
        let r = cli().args(args).env("REX_BLOCK", "wrong").output().unwrap();
        assert_eq!(r.status.code(), Some(2), "{r:?}");
    }
    rejected(
        cli()
            .args(["--scope", "../x", "normal"])
            .env("REX_BLOCK", "wrong")
            .output()
            .unwrap(),
        "scope requires",
    );
}

#[test]
fn unresolved_routes_never_fall_back_to_a_local_desktop() {
    for (block, message) in [
        ("", "block ID"),
        ("--help", "block ID"),
        (BLOCK, "could not start Rex"),
    ] {
        rejected(
            cli()
                .arg("get")
                .env("REX_BLOCK", block)
                .env("SSH_CONNECTION", "present")
                .output()
                .unwrap(),
            message,
        );
    }
    rejected(
        cli()
            .arg("get")
            .env("SSH_TTY", "/dev/pts/7")
            .output()
            .unwrap(),
        "no Rex pane",
    );
}

// Give the real CLI a private PATH containing only our logging Rex executable.
// Each invocation appends its complete argv, including the Lua program.
fn via_rex(args: &[&str], script: &str) -> (Output, Vec<String>) {
    let tmp = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let dir = tmp.path();
    let rex = dir.join("rex");
    fs::write(
        &rex,
        format!("#!/bin/sh\nprintf '%s\\0' rex \"$@\" >> argv\n{script}\n"),
    )
    .unwrap();
    fs::set_permissions(&rex, fs::Permissions::from_mode(0o700)).unwrap();
    let result = cli()
        .current_dir(dir)
        .env("PATH", dir)
        .env("REX_BLOCK", BLOCK)
        .env("SSH_TTY", "/dev/pts/7")
        .args(args)
        .output()
        .unwrap();
    let log = fs::read_to_string(dir.join("argv")).unwrap();
    (
        result,
        log.split_terminator('\0').map(str::to_owned).collect(),
    )
}

#[test]
fn each_operation_uses_one_rex_do_for_lookup_and_dispatch() {
    for (args, op) in [
        (&["normal"][..], json!({"name":"normal"})),
        (&["finish"], json!({"name":"finish"})),
        (
            &["finish", "custom"],
            json!({"name":"finish","id":"custom"}),
        ),
        (&["set", "a b"], json!({"name":"set","id":"a b"})),
        (
            &["toggle", "a", "b"],
            json!({"name":"toggle","a":"a","b":"b"}),
        ),
    ] {
        let (r, argv) = via_rex(
            &[&["--json", "--scope", "editor"], args].concat(),
            r#"printf '%s' '{"route":"remote","label":"typing Mac","output":"\"done\""}'"#,
        );
        assert!(r.status.success(), "{r:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&r.stdout).unwrap(),
            json!({"route":"rex/remote (typing Mac)","scope":"editor","result":"done"})
        );
        assert_eq!(argv.iter().filter(|s| *s == "rex").count(), 1);
        assert!(
            argv.windows(5)
                .any(|w| w == ["do", "-s", BLOCK, "-b", BLOCK])
        );
        let i = argv.iter().position(|a| a == "--args").unwrap();
        let payload: Value = serde_json::from_str(&argv[i + 1]).unwrap();
        assert_eq!(payload["block"], BLOCK);
        assert_eq!(payload["scope"], "editor");
        assert_eq!(payload["op"], op);
    }
}

#[test]
fn rex_errors_and_unbounded_replies_fail_closed() {
    for (script, expected) in [
        ("echo 'no owner' >&2; exit 1", "no owner"),
        ("echo '{}'", "invalid Rex reply"),
        ("printf '%17000s' x >&2", "Rex response too large"),
        ("exec /bin/sleep 4", "Rex request timed out"),
    ] {
        let (r, _) = via_rex(&["get"], script);
        rejected(r, expected);
    }
}

#[cfg(target_os = "macos")]
fn apply(args: &[&str], input: &str) -> Output {
    use std::{io::Write, process::Stdio};
    let mut child = cli()
        .arg("apply")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[cfg(target_os = "macos")]
#[test]
fn private_plugin_input_rejects_bad_or_oversized_frames() {
    let payload = |path: &str, input: Value| {
        let mut value = json!({
            "pane":{"pid":1, "host":"00000000-0000-7000-8000-000000000002", "block":BLOCK},
            "scope":"s", "op":{"name":"get"}
        });
        *value.pointer_mut(path).unwrap() = input;
        value.to_string()
    };
    for (payload, expected) in [
        (
            payload("/op", json!({"name":"normal","command":"pwd"})),
            "unknown field",
        ),
        (payload("/op/name", json!("apply")), "unknown variant"),
        (payload("/scope", json!("../s")), "scope requires"),
        (payload("/pane/host", json!("../x")), "invalid Rex host ID"),
        (payload("/pane/block", json!("..")), "invalid Rex block ID"),
        (payload("/pane/pid", json!(0)), "invalid Rex PID"),
        (" ".repeat(16385), "oversized Rex input"),
    ] {
        rejected(apply(&[], &payload), expected);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn stream_rejects_expired_frames_before_locking_and_keeps_confirmations_separate() {
    use std::{
        io::{BufRead, BufReader, Write},
        process::Stdio,
    };
    let home = tempfile::tempdir().unwrap();
    let mut frame = json!({
        "pane":{"pid":1, "host":"00000000-0000-7000-8000-000000000002", "block":BLOCK},
        "scope":"s", "op":{"name":"get"}, "deadline_ms":0
    });
    let mut child = cli()
        .env("HOME", home.path())
        .args(["apply", "--stream"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writer = child.stdin.take().unwrap();
    let mut replies = BufReader::new(child.stdout.take().unwrap()).lines();
    writeln!(writer, "{frame}").unwrap();
    assert_eq!(replies.next().unwrap().unwrap(), r#"{"error":true}"#);
    let path = home.path().join(".rex-im-select/lock");
    assert!(!path.exists());

    frame["deadline_ms"] = json!(u64::MAX);
    frame["confirm"] = json!(true);
    rejected(apply(&[], &frame.to_string()), "requires a stream");
    writeln!(writer, "{frame}").unwrap();
    assert_eq!(replies.next().unwrap().unwrap(), r#"{"confirm":true}"#);
    // A short invalid reply must not consume the next request.
    writeln!(writer, "0\n{frame}").unwrap();
    assert_eq!(replies.next().unwrap().unwrap(), r#"{"error":true}"#);
    assert_eq!(replies.next().unwrap().unwrap(), r#"{"confirm":true}"#);
    let lock = fs::File::open(path).unwrap();
    lock.try_lock().unwrap();
    writeln!(writer, "true").unwrap();
    assert_eq!(replies.next().unwrap().unwrap(), r#"{"error":true}"#);
    drop(writer);
    assert!(child.wait().unwrap().success());
}

#[cfg(target_os = "macos")]
#[test]
fn desktop_stream_bounds_each_request_and_stops_at_eof() {
    for (frames, responses, ok) in [
        ("{}\n{invalid}\n".to_owned(), 2, true),
        ("{}\n{}\n{}".to_owned(), 2, false),
        (format!("{}\n", " ".repeat(16385)), 0, false),
        (String::new(), 0, true),
    ] {
        let result = apply(&["--stream"], &frames);
        assert_eq!(result.status.success(), ok, "{result:?}");
        let body = String::from_utf8(result.stdout).unwrap();
        assert_eq!(body.lines().count(), responses);
        for line in body.lines() {
            assert_eq!(
                serde_json::from_str::<Value>(line).unwrap(),
                json!({"error":true})
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn local_replies_require_the_invoking_cli_process() {
    let (result, _) = via_rex(
        &["get"],
        r#"printf '%s' '{"route":"local","label":"test","host":"00000000-0000-7000-8000-000000000001","caller":0}'"#,
    );
    rejected(result, "local Rex caller mismatch");
}
