//! The commands by agent mode, read from the command line itself, so that a new one cannot be
//! left out of a rule or of a line for the agent (spec 14.4, 15).

use clap::Command;
use ordo_model::claude::Commands;

/// The top-level commands of `root`, in its order. One without a mode that is known counts as
/// interactive: a rule too many is seen, a rule too few is not.
pub fn commands(root: &Command) -> Commands {
    let mut out = Commands::default();
    for c in root.get_subcommands() {
        let mode = c.get_after_help().map(ToString::to_string);
        let of = match mode.as_deref() {
            Some("Agent: safe") => &mut out.safe,
            _ => &mut out.interactive,
        };
        of.push(c.get_name().to_owned());
    }
    out
}
