//! ordo-operator: every operator flow (D100; spec sections 3, 11 and 17): taking a queue entry,
//! approval documents, the input form, choices commands, blackout waits, waivers, approve
//! steps, finally offers, crash recovery, executor checks, release, dismiss and prune. A client
//! (line mode, the console) supplies text and keys through [`human::Human`]; what an answer
//! means is decided here, once.

mod admission;
pub mod approve;
mod artifacts;
mod blackout;
mod choices;
pub mod claude;
pub mod ctx;
mod desk;
mod driver;
mod echeck;
pub mod facts;
pub mod failure;
pub mod human;
pub mod interrupts;
mod locks;
mod out;
mod passthrough;
pub mod pipeline;
pub mod prompt;
mod prun;
pub mod prune;
pub mod queued;
pub mod recovery;
pub mod refresh;
pub mod requests;
pub mod rrun;
pub mod runs;
pub mod session;
pub mod supervisor;
#[cfg(test)]
mod supervisor_tests;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod trees;
pub mod view;
pub mod watched;

pub use ordo_store::exit::{CmdResult, Exit, Fail};
pub use ordo_store::{Event, QueueState};

pub(crate) use ordo_store::exit;
