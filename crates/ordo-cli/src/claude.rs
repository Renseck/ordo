//! `ordo claude ...` (spec 15.2): the hooks, the lines for a session's start and the plugin's
//! generated files. Everything that names a command comes from the clap tree.

pub(crate) mod hook;
mod log;
mod plugin;
mod rules;

use clap::CommandFactory;
use ordo_model::claude::Commands;

use crate::out::say;
use crate::{CmdResult, Exit, Fail};

pub(crate) use plugin::plugin;

/// The commands by agent mode.
fn commands() -> Commands {
    ordo_tui::commands::commands(&crate::Cli::command())
}

/// The version that the hooks report; another one only for the kit's conformance cases.
fn version() -> String {
    #[cfg(feature = "conformance")]
    if let Ok(version) = std::env::var("ORDO_HOOK_VERSION") {
        return version;
    }
    env!("CARGO_PKG_VERSION").to_owned()
}

/// The lines that a session starts with.
pub(crate) fn lines() -> Result<Vec<String>, Fail> {
    let rules = rules::Rules::load().map_err(|e| Fail::new(Exit::Internal, e))?;
    Ok(rules.session(&version(), &commands()))
}

/// `ordo claude context`.
pub(crate) fn context() -> CmdResult {
    for line in lines()? {
        say!("{line}");
    }
    Ok(Exit::Ok)
}
