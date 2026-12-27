//! `ordo claude ...` (spec 15.2): the lines for a session's start and the plugin's generated
//! files. Everything that names a command comes from the clap tree.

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

/// The lines that a session starts with.
pub(crate) fn lines() -> Result<Vec<String>, Fail> {
    let rules = rules::load().map_err(|e| Fail::new(Exit::Internal, e))?;
    Ok(rules.session(env!("CARGO_PKG_VERSION"), &commands()))
}

/// `ordo claude context`.
pub(crate) fn context() -> CmdResult {
    for line in lines()? {
        say!("{line}");
    }
    Ok(Exit::Ok)
}
