//! Only actual input desktops install a Rex receiver or drive VSCodeVim.
use super::{Action, Args, Block, Plan, Target, env_path, vscode};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::HashSet,
    env,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

const PLUGIN: &str = "plugins.rex_im_select";
macro_rules! rex_files {
    ($($file:literal),+ $(,)?) => {
        &[$(($file, include_str!(concat!("../../integrations/rex/", $file)))),+]
    };
}

const FILES: &[(&str, &str)] = rex_files!(
    "pane.lua",
    "hosted.lua",
    "stream.lua",
    "keyboard.lua",
    "client.lua",
    "receiver.lua",
    "manager.lua",
    "init.lua",
);

fn find(name: &str, accept: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let filename = format!("{name}{}", env::consts::EXE_SUFFIX);
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&filename))
        .find(|path| {
            let Ok(meta) = path.metadata() else {
                return false;
            };
            #[cfg(unix)]
            if std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 == 0 {
                return false;
            }
            meta.is_file() && accept(path)
        })
}

// Keep the stable user-facing path, e.g. Homebrew's bin symlink, only if it
// actually resolves to this binary. Never bake a different PATH hit into config.
fn tool() -> Result<String> {
    let running = env::current_exe()?;
    let real = running.canonicalize()?;
    let matches = |p: &Path| p.canonicalize().is_ok_and(|dest| dest == real);
    let invoked = env::args_os()
        .next()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && matches(p));
    // During a move, an older alias on PATH may still point at this binary.
    let path = invoked
        .or_else(|| find(env!("CARGO_BIN_NAME"), matches))
        .unwrap_or(running);
    path.into_os_string()
        .into_string()
        .map_err(|_| anyhow::anyhow!("executable path is not UTF-8"))
}

fn rex_config() -> Result<PathBuf> {
    if let Some(file) = env_path("REX_CONFIG")? {
        return Ok(file);
    }
    #[cfg(windows)]
    let base = super::required("APPDATA")?;
    #[cfg(unix)]
    let base = super::config()?;
    Ok(base.join("rex/init.lua"))
}

fn lua(value: &str) -> Result<String> {
    ensure!(
        !value.contains(char::is_control),
        "invalid control character in Rex settings"
    );
    // With controls excluded, JSON and Lua use the same string escapes.
    Ok(serde_json::to_string(value)?)
}

fn hosts_in(body: &str) -> Result<Vec<String>> {
    let mut lines = body
        .lines()
        .filter_map(|line| line.trim().strip_prefix("hosts = {")?.strip_suffix("},"));
    let list = lines.next().context("missing managed Rex host list")?;
    ensure!(lines.next().is_none(), "duplicate Rex host list");
    serde_json::from_str(&format!("[{list}]")).context("invalid managed Rex host list")
}

fn rex_bin(rex: &Path, previous: Option<&str>) -> Result<String> {
    // A restricted PATH must not erase a working GUI entry. Preserve it as
    // data only. The installer never executes a command read from init.lua.
    if !rex.is_absolute()
        && let Some(value) = previous.and_then(|body| {
            body.lines()
                .find_map(|s| s.trim().strip_prefix("rex = ")?.strip_suffix(','))
        })
        && let Ok(saved) = serde_json::from_str::<String>(value)
        && Path::new(&saved).is_absolute()
    {
        return lua(&saved);
    }
    lua(rex.to_str().context("Rex path is not UTF-8")?)
}

// Verify the peer even on a local-looking socket. It may be a forward.
const PROBE: &str = r#"
local peer = assert(rex.call("server.whoami", {})).principal
return {caller = peer.pid, transport = peer.transport, plugin = rex.invoke("input_source_status", {})}
"#;

#[derive(Deserialize)]
struct Probe {
    caller: u32,
    transport: String,
    plugin: Option<LiveConfig>,
}

#[derive(Deserialize)]
struct LiveConfig {
    config_id: Option<String>,
    tool_available: Option<bool>,
    running: bool,
}

fn local_server(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    #[cfg(windows)]
    return value.starts_with("npipe:////./pipe/");
    #[cfg(unix)]
    return value.starts_with("unix:/")
        && (!value.starts_with("unix://") || value.starts_with("unix:///"));
}

fn runtime(rex: &Path, expected: &str, needs_manager: bool) -> &'static str {
    // Never follow a host alias or a network address to inspect this desktop.
    if !rex.is_absolute()
        || env::var_os("REX_SERVER").is_some_and(|v| !local_server(&v.to_string_lossy()))
    {
        return "unverified";
    }
    let Ok((pid, reply)) = crate::rex::invoke::<Probe>(rex, &["-e", PROBE], 500) else {
        return "unverified";
    };
    if reply.caller != pid || reply.transport != crate::rex::TRANSPORT {
        return "unverified";
    }
    let Some(live) = reply.plugin else {
        return "inactive";
    };
    match (live.config_id.as_deref(), live.tool_available) {
        (Some(id), Some(true)) if id == expected => {
            // The matching ID covers the host list. Rex may re-encode an
            // empty array as an object when forwarding the status action.
            if live.running || !needs_manager {
                "current"
            } else {
                "stopped"
            }
        }
        // A plugin predating live checks has neither field.
        (None, None) | (Some(_), Some(_)) => "stale",
        _ => "unverified",
    }
}

impl Args {
    fn hosts(&self, previous: Option<&str>) -> Result<String> {
        let hosts = if self.clear_hosts || !self.hosts.is_empty() {
            self.hosts.clone()
        } else {
            previous.map(hosts_in).transpose()?.unwrap_or_default()
        };
        // Rex host labels are unique ignoring case. Keep the first spelling
        // so one logical host starts only one receiver.
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        for host in hosts {
            ensure!(
                !host.is_empty()
                    && host.trim() == host
                    && !host.starts_with('-')
                    && host.chars().count() <= 64,
                "invalid Rex host: expected 1 to 64 characters without outer whitespace or a leading dash"
            );
            if seen.insert(host.to_lowercase()) {
                names.push(lua(&host)?);
            }
        }
        Ok(names.join(", "))
    }

    pub(super) fn rex(&self, plan: &mut Plan) -> Result<()> {
        let target = Target::Rex;
        let init = rex_config()?;
        let root = init.parent().context("invalid Rex config path")?;
        let plugins = root.join("plugins");
        let dir = plugins.join("rex_im_select");
        for path in [&init, &plugins, &dir] {
            if path.is_symlink() {
                return plan.unmanaged(self.action, target, path);
            }
        }
        let previous = super::files::read(&init)?;
        let text = previous.as_deref().unwrap_or_default();
        let block = Block::parse(text, "--", target)?;
        if block
            .user_lines()
            .any(|line| !line.trim_start().starts_with("--") && line.contains(PLUGIN))
        {
            return plan.unmanaged(self.action, target, &init);
        }
        if block.body.is_none() && self.action != Action::Install {
            return plan.report(target, &init, "missing");
        }
        // A managed loader owns the complete set. Repair missing components,
        // but refuse to mix personal files and managed versions.
        let action = match self.action {
            Action::Status => Action::Status,
            _ => Action::Install,
        };
        for &(name, data) in FILES {
            plan.asset(action, target, &dir.join(name), "--", data)?;
        }
        let hosts = self.hosts(block.body)?;
        let rex = find("rex", |_| true)
            .unwrap_or_else(|| PathBuf::from(format!("rex{}", env::consts::EXE_SUFFIX)));
        let bin = rex_bin(&rex, block.body)?;
        let tool = lua(&tool()?)?;
        // Only a change marker, never an authorization token. Hash the stable
        // entry paths, not their targets, so a Homebrew relink is transparent.
        let mut hash = DefaultHasher::new();
        (FILES, &tool, &bin, &hosts).hash(&mut hash);
        let id = format!("{:016x}", hash.finish());
        let next = block.replace(&format!(
            "require(\"{PLUGIN}\") {{\n  tool = {tool},\n  rex = {bin},\n  hosts = {{ {hosts} }},\n  config_id = \"{id}\",\n}}"
        ));
        plan.change(target, &init, previous, next)?;
        // A preview describes a hypothetical host list. Do not compare it to
        // the active permissions, or advise reloading a partially managed set.
        let skip = plan.reports.iter().any(|r| {
            r.target == target
                && (r.status == "unmanaged"
                    || (self.dry_run && self.action != Action::Status && r.status != "current"))
        });
        if !skip {
            plan.rex_runtime = Some(runtime(&rex, &id, !hosts.is_empty()));
        }
        Ok(())
    }

    pub(super) fn vscode(&self, plan: &mut Plan) -> Result<()> {
        #[cfg(windows)]
        let base = super::required("APPDATA")?;
        #[cfg(unix)]
        let base = super::home()?.join("Library/Application Support");
        let path = base.join("Code/User/settings.json");
        plan.settings(self.action, Target::Vscode, &path, |text| {
            vscode::configure(text, self.action, tool)
        })
    }
}
