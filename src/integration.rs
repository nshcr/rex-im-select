//! Install only the components selected by the user. All assets ship in the
//! executable, including on a remote host with no source tree or network.
#[cfg(any(target_os = "macos", windows))]
mod desktop;
mod files;
#[cfg(any(target_os = "macos", windows))]
mod vscode;

use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use files::{Block, Plan};
use serde::Serialize;
use std::{
    env,
    path::{Component, PathBuf},
};

const VIM: &str = include_str!("../integrations/vim/plugin/rex_im_select.vim");

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Action {
    /// Show managed files, available updates and the loaded Rex configuration
    Status,
    /// Install or refresh the selected components
    Install,
    /// Refresh only components already installed by this tool
    Update,
}

#[derive(Clone, Copy, PartialEq, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Target {
    Rex,
    Vim,
    Nvim,
    Zsh,
    Fish,
    ZshVi,
    Vscode,
}

impl Target {
    fn name(self) -> String {
        self.to_possible_value().unwrap().get_name().to_owned()
    }

    fn supported(self) -> bool {
        match self {
            Self::Rex | Self::Vscode => cfg!(any(target_os = "macos", windows)),
            Self::Fish | Self::Zsh | Self::ZshVi => cfg!(unix),
            Self::Vim | Self::Nvim => true,
        }
    }
}

#[derive(clap::Args)]
pub struct Args {
    #[arg(value_enum, default_value = "status")]
    action: Action,
    /// Components to manage. Install requires an explicit selection.
    #[arg(value_enum)]
    targets: Vec<Target>,
    /// Replace the Rex host allowlist. Repeat for each trusted host.
    #[arg(long = "host", value_name = "HOST", conflicts_with = "clear_hosts")]
    hosts: Vec<String>,
    /// Disable automatic remote control while keeping the Rex palette actions
    #[arg(long)]
    clear_hosts: bool,
    /// Preview changes without writing anything
    #[arg(long)]
    dry_run: bool,
}

fn env_path(name: &str) -> Result<Option<PathBuf>> {
    let value = env::var_os(name)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    ensure!(
        value.as_ref().is_none_or(|p| p.is_absolute()),
        "{name} must be absolute"
    );
    Ok(value)
}

fn required(name: &str) -> Result<PathBuf> {
    env_path(name)?.with_context(|| format!("{name} is unset"))
}

fn home() -> Result<PathBuf> {
    required(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

#[cfg(unix)]
fn config() -> Result<PathBuf> {
    env_path("XDG_CONFIG_HOME")?.map_or_else(|| Ok(home()?.join(".config")), Ok)
}

fn nvim() -> Result<PathBuf> {
    let app = PathBuf::from(env::var_os("NVIM_APPNAME").unwrap_or_else(|| "nvim".into()));
    ensure!(
        !app.as_os_str().is_empty() && app.components().all(|c| matches!(c, Component::Normal(_))),
        "invalid NVIM_APPNAME"
    );
    #[cfg(unix)]
    let root = config()?;
    #[cfg(windows)]
    let root = env_path("XDG_CONFIG_HOME")?.map_or_else(|| required("LOCALAPPDATA"), Ok)?;
    Ok(root.join(app))
}

impl Args {
    pub fn run(mut self, json: bool) -> Result<()> {
        if self.targets.is_empty() {
            ensure!(
                self.action != Action::Install,
                "select at least one integration to install"
            );
            let all = Target::value_variants().iter().copied();
            self.targets.extend(all.filter(|t| t.supported()));
        }
        let changing_hosts = self.clear_hosts || !self.hosts.is_empty();
        ensure!(
            !changing_hosts
                || (self.action != Action::Status && self.targets.contains(&Target::Rex)),
            "--host and --clear-hosts require the Rex component"
        );
        let mut plan = Plan::default();
        for (i, &target) in self.targets.iter().enumerate() {
            if self.targets[..i].contains(&target) {
                continue;
            }
            if !target.supported() {
                let os = env::consts::OS;
                anyhow::bail!("{} integration is unavailable on {os}", target.name());
            }
            self.prepare(&mut plan, target)
                .with_context(|| format!("{} integration", target.name()))?;
        }
        // Skipping an unmanaged component is fine for a routine update. Never
        // imply that an explicit permission change took effect when it didn't.
        if changing_hosts {
            for report in plan.reports.iter().filter(|r| r.target == Target::Rex) {
                ensure!(
                    !matches!(report.status, "unmanaged" | "missing"),
                    "cannot change Rex hosts: {} is {} (requires a managed Rex installation)",
                    report.path.display(),
                    report.status
                );
            }
        }
        let writing = self.action != Action::Status && !self.dry_run;
        let runtime = plan.rex_runtime;
        let reports = if writing { plan.apply()? } else { plan.reports };
        let mut steps = Vec::new();
        if runtime.is_some()
            && self.action == Action::Status
            && reports
                .iter()
                .any(|r| r.target == Target::Rex && matches!(r.status, "update" | "missing"))
        {
            steps.push("rex-im-select integration update rex");
        }
        let reload = matches!(runtime, Some("stale" | "stopped" | "inactive"))
            || reports
                .iter()
                .any(|r| r.target == Target::Rex && matches!(r.status, "installed" | "updated"));
        if runtime != Some("unverified") && (reload || !steps.is_empty()) {
            steps.extend(["rex config check", "rex config reload"]);
        }
        if json {
            println!(
                "{}",
                serde_json::json!({"files":reports, "rex_runtime":runtime,
                    "rex_reload_required":reload, "rex_next_steps":steps})
            );
        } else {
            for r in reports {
                println!("{}\t{}\t{}", r.target.name(), r.status, r.path.display());
            }
            if let Some(state) = runtime {
                println!("Rex runtime\t{state}");
            }
            if runtime == Some("unverified") {
                println!(
                    "Check the local Rex server on the input desktop, then repeat integration status rex."
                );
            }
            if !steps.is_empty() {
                println!("Run these commands on this desktop in order. Stop if a command fails.");
                for step in steps {
                    println!("  {step}");
                }
            }
        }
        Ok(())
    }

    fn prepare(&self, plan: &mut Plan, target: Target) -> Result<()> {
        use Target::*;
        match target {
            Vim | Nvim => {
                let root = if target == Vim {
                    home()?.join(if cfg!(windows) { "vimfiles" } else { ".vim" })
                } else {
                    nvim()?
                };
                let path = root.join("plugin/rex_im_select.vim");
                plan.asset(self.action, target, &path, "\"", VIM)
            }
            #[cfg(unix)]
            Fish => {
                let path = config()?.join("fish/conf.d/rex-im-select.fish");
                let data = include_str!("../integrations/fish/startup.fish");
                plan.asset(self.action, target, &path, "#", data)
            }
            #[cfg(unix)]
            Zsh | ZshVi => {
                let path = env_path("ZDOTDIR")?.map_or_else(home, Ok)?.join(".zshrc");
                plan.settings(self.action, target, &path, |old| {
                    let block = Block::parse(old, "#", target)?;
                    if block.body.is_none() && self.action != Action::Install {
                        return Ok(None);
                    }
                    let body = match target {
                        Zsh => include_str!("../integrations/zsh/startup.zsh"),
                        _ => include_str!("../integrations/zsh/rex-im-select.zsh"),
                    };
                    Ok(Some(block.replace(body)))
                })
            }
            #[cfg(any(target_os = "macos", windows))]
            Rex => self.rex(plan),
            #[cfg(any(target_os = "macos", windows))]
            Vscode => self.vscode(plan),
            #[cfg(not(target_os = "macos"))]
            _ => unreachable!("unsupported components checked before planning"),
        }
    }
}
