//! ordo-operator: every operator flow (D100; spec sections 3, 11 and 17): taking a queue entry,
//! approval documents, the input form, choices commands, blackout waits, waivers, approve
//! steps, finally offers, crash recovery, executor checks, release, dismiss and prune. A client
//! (line mode, the console) supplies text and keys through [`human::Human`]; what an answer
//! means is decided here, once.

pub mod admission;
pub mod approve;
mod artifacts;
mod blackout;
mod choices;
pub mod ctx;
mod driver;
mod echeck;
pub mod facts;
pub mod human;
pub mod interrupts;
mod out;
mod passthrough;
pub mod pipeline;
mod prun;
pub mod prune;
pub mod recovery;
pub mod requests;
pub mod rrun;
pub mod runs;
pub mod session;
mod trees;

pub(crate) use ordo_store::exit;
