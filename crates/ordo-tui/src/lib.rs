//! ordo-tui: the console (spec 17), screens and keys over the operator library's supervisor.
//!
//! Every pane draws text that is redacted before it gets here (D114). Text that ordo did not
//! write itself goes through [`ordo_exec::visible`] in the widgets of this crate, never past
//! them (D110).

pub mod area;
mod board;
mod choice;
pub mod commands;
pub mod console;
pub mod frame;
mod health;
pub mod input;
mod items;
pub mod keys;
pub mod list;
mod needs;
mod obligations;
pub mod palette;
pub mod pane;
mod pipelines;
mod project;
pub mod prompt;
mod queue;
pub mod quiet;
pub mod read;
pub mod record;
mod refreshing;
mod runs;
pub mod screen;
mod settings;
mod sound;
mod status;
pub mod text;
pub mod theme;
pub mod token;
mod tools;

mod fit;
mod flow;
mod foreground;

#[cfg(test)]
mod testing;
