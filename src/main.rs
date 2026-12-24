#[cfg(any(target_os = "macos", windows, test))]
mod engine;
#[cfg(any(target_os = "macos", windows))]
mod host;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as desktop;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as desktop;
mod integration;
mod model;
mod rex;
#[cfg(any(target_os = "macos", windows))]
mod token;

use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use model::{Operation, Output};
use std::{env, process::ExitCode};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Target this desktop directly, even inside Rex
    #[arg(long)]
    local: bool,
    /// Shell-safe identifiers for VSCodeVim (--local get/set only)
    #[cfg(any(target_os = "macos", windows))]
    #[arg(long, requires = "local", conflicts_with = "json")]
    token: bool,
    /// Independent restore slot within this pane
    #[arg(long, env = "REX_IM_SELECT_SCOPE", default_value = "default")]
    scope: String,
    /// Print machine-readable results
    #[arg(long)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(flatten)]
    Input(Operation),
    /// Inspect, install or refresh optional Rex, editor and shell integrations
    Integration(integration::Args),
    /// Input requests on a private Rex plugin pipe
    #[cfg(any(target_os = "macos", windows))]
    #[command(hide = true)]
    Apply {
        #[arg(long)]
        stream: bool,
    },
    #[cfg(any(target_os = "macos", windows))]
    #[command(hide = true)]
    IsRex { pid: i32 },
}

fn dispatch(local: bool, scope: &str, op: Operation) -> Result<(String, Output)> {
    model::validate_scope(scope)?;
    if !local {
        if let Some(block) = env::var_os("REX_BLOCK") {
            return rex::dispatch(
                block
                    .to_str()
                    .ok_or_else(|| anyhow::anyhow!("invalid Rex block ID"))?,
                scope,
                op,
            );
        }
        // A plain SSH shell has no evidence of which desktop owns the keyboard.
        ensure!(
            !["SSH_CLIENT", "SSH_CONNECTION", "SSH_TTY"]
                .iter()
                .any(|k| env::var_os(k).is_some()),
            "no Rex pane in this SSH shell. Use Rex or --local to target this machine explicitly"
        );
    }
    #[cfg(any(target_os = "macos", windows))]
    return Ok(("local".to_owned(), host::run(None, scope, op)?));
    #[cfg(not(any(target_os = "macos", windows)))]
    anyhow::bail!(
        "local input control requires macOS or Windows. Use a Rex pane attached to a supported desktop"
    )
}

fn execute(cli: Cli) -> Result<()> {
    #[cfg(any(target_os = "macos", windows))]
    if cli.token {
        match cli.command {
            Command::Input(Operation::Get {}) => println!("{}", host::current_token()?),
            Command::Input(Operation::Set { id }) => {
                host::run(None, &cli.scope, token::decode(&id)?)?;
            }
            _ => anyhow::bail!("--token supports only --local get and --local set"),
        }
        return Ok(());
    }
    let (route, output) = match cli.command {
        Command::Integration(args) => return args.run(cli.json),
        Command::Input(op) => dispatch(cli.local, &cli.scope, op)?,
        #[cfg(any(target_os = "macos", windows))]
        Command::Apply { stream } => return rex::apply(stream),
        #[cfg(any(target_os = "macos", windows))]
        Command::IsRex { pid } => {
            println!("{}", desktop::is_rex(pid));
            return Ok(());
        }
    };
    if cli.json {
        println!(
            "{}",
            serde_json::json!({"route":route,"scope":cli.scope,"result":output})
        );
        return Ok(());
    }
    match output {
        Output::Id(id) => println!("{id}"),
        Output::Sources(sources) => {
            for s in sources {
                println!(
                    "{}\t{}\t{}\t{}",
                    s.id,
                    s.name,
                    s.kind,
                    s.languages.join(",")
                );
            }
        }
        Output::Status { current, snapshot } => println!(
            "route={route}\nscope={}\ncurrent={current}\nsnapshot={}",
            cli.scope,
            serde_json::to_string(&snapshot)?
        ),
        Output::Done => (),
    }
    Ok(())
}

fn main() -> ExitCode {
    match execute(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{}: {err:#}", env!("CARGO_BIN_NAME"));
            ExitCode::FAILURE
        }
    }
}
