//! `gamecraft-cli`: the command line of GameCraft. One binary that builds a
//! [`gamecraft_automation::Host`], gives it a renderer and a project index and exposes it as
//! subcommands: `run`, `play`, `replay`, `render`, `info`, `new`, `project`, `asset`, `model`,
//! `commands`,
//! and the two servers `serve` and `mcp`.
//!
//! Shaped after 3DCraft's `craft3d-cli` and VisionCraft's `visioncraft-cli` (MIT): results as
//! JSON on stdout, diagnostics on stderr; exit code 0 on success, 1 when a command or file
//! failed, 2 for a mistake in the command line. What it says on stderr goes through `say!`:
//! nobody reading it never stops a command (`diag`).

// This app is outside the deterministic core (layers L0 to L3): it reads the clock, files and
// the GPU, and its float rounding never reaches a simulation result.
#![allow(clippy::disallowed_methods)]

/// Says a line on standard error, and lets a failed write go: a diagnostic nobody reads is not
/// a reason to stop (`diag`).
#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => {
        $crate::diag::say(format_args!($($arg)*))
    };
}

mod args;
mod asset;
mod commands;
mod diag;
mod gpu;
mod help;
mod index;
mod model;
mod net;
mod project;
mod script;

use std::io::Write;
use std::process::ExitCode;

/// Why a subcommand stopped.
#[derive(Debug)]
pub enum CliError {
    /// A mistake in the command line: exit code 2.
    Usage(String),
    /// A command, a file or the GPU failed: exit code 1.
    Failed(String),
}

/// What a subcommand returns.
pub type Res = Result<(), CliError>;

fn dispatch(raw: &[String]) -> Res {
    let Some((first, rest)) = raw.split_first() else {
        return commands::print(help::HELP);
    };
    let name = first.as_str();
    let ran = match name {
        "--help" | "-h" => return commands::print(help::HELP),
        "help" => return help_for(rest),
        "--version" | "-V" => {
            // The protocol the build speaks: a window's test reads it beside its own binary
            // and refuses a stale command line before it looks like a hang (2026-12-30).
            return commands::print(&format!(
                "gamecraft-cli {} (protocol {})",
                env!("CARGO_PKG_VERSION"),
                gamecraft_net::PROTOCOL_VERSION
            ));
        }
        "commands" => commands::list(rest),
        "run" => commands::run(rest),
        "info" => commands::info(rest),
        "render" => commands::render(rest),
        "play" => commands::play(rest),
        "replay" => commands::replay(rest),
        "new" => commands::new(rest),
        "project" => project::project(rest),
        "asset" => asset::asset(rest),
        "model" => model::model(rest),
        "serve" => commands::serve(rest, false),
        "join" => net::join(rest),
        "mcp" => commands::serve(rest, true),
        other if other.starts_with('-') => {
            return Err(CliError::Usage(format!(
                "unknown flag `{other}`; a subcommand comes first (gamecraft-cli --help lists them)"
            )));
        }
        other => {
            return Err(CliError::Usage(format!(
                "unknown subcommand `{other}`; the subcommands are: commands, run, info, render, \
                 play, replay, new, project, asset, model, serve, join, mcp, help"
            )));
        }
    };
    ran.map_err(|e| match e {
        CliError::Usage(m) => CliError::Usage(format!(
            "{name}: {m}\n{}\nTry `gamecraft-cli {name} --help`.",
            sub_help(name).and_then(|h| h.lines().next()).unwrap_or("")
        )),
        other => other,
    })
}

/// The help of one subcommand.
fn sub_help(name: &str) -> Option<&'static str> {
    Some(match name {
        "commands" => help::COMMANDS,
        "run" => help::RUN,
        "info" => help::INFO,
        "render" => help::RENDER,
        "play" => help::PLAY,
        "replay" => help::REPLAY,
        "new" => help::NEW,
        "project" => help::PROJECT,
        "asset" => help::ASSET,
        "model" => help::MODEL,
        "serve" => help::SERVE,
        "join" => help::JOIN,
        "mcp" => help::MCP,
        _ => return None,
    })
}

fn help_for(rest: &[String]) -> Res {
    match rest.first() {
        None => commands::print(help::HELP),
        Some(name) => match sub_help(name) {
            Some(text) => commands::print(text),
            None => Err(CliError::Usage(format!(
                "`{name}` is not a subcommand; gamecraft-cli --help lists them"
            ))),
        },
    }
}

/// Takes the global `--max-world-mb N` out of `raw` (it may stand anywhere) and records it.
fn take_global(raw: &mut Vec<String>) -> Res {
    const FLAG: &str = "--max-world-mb";
    if let Ok(env) = std::env::var(commands::MAX_WORLD_ENV) {
        commands::parse_world_mb(&env, commands::MAX_WORLD_ENV)?;
    }
    let Some(at) = raw.iter().position(|a| a == FLAG) else {
        return Ok(());
    };
    let value = raw.get(at + 1).cloned().ok_or_else(|| {
        CliError::Usage(format!(
            "`{FLAG}` needs a value: the cap in MiB, e.g. `{FLAG} 2048`"
        ))
    })?;
    let cap = commands::parse_world_mb(&value, FLAG)?;
    raw.drain(at..at + 2);
    if raw.iter().any(|a| a == FLAG) {
        return Err(CliError::Usage(format!("`{FLAG}` is given more than once")));
    }
    let _ = commands::MAX_WORLD_BYTES.set(cap);
    Ok(())
}

fn main() -> ExitCode {
    let mut raw: Vec<String> = std::env::args().skip(1).collect();
    match take_global(&mut raw).and_then(|()| dispatch(&raw)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(CliError::Usage(message)) => {
            let _ = writeln!(std::io::stderr(), "gamecraft-cli: {message}");
            ExitCode::from(2)
        }
        Err(CliError::Failed(message)) => {
            let _ = writeln!(std::io::stderr(), "gamecraft-cli: {message}");
            ExitCode::FAILURE
        }
    }
}
