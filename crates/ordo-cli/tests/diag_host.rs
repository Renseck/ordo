//! Temporary, never for main: which console host the console tests of this job run on.
#![cfg(windows)]

mod common;

use common::Fixture;
use common::console::{console, quit};
use common::stall::threads;

#[test]
fn the_console_host_of_this_job() {
    let f = Fixture::new("diag-host");
    let mut pty = console(&f);
    let (end, text) = threads(pty.pid(), &[]);
    println!("{end}\n{text}");
    let want = std::env::var("ORDO_DIAG_HOST").unwrap_or_default();
    let host = text.lines().find(|l| l.starts_with("its console host: "));
    let host = host.unwrap_or_else(|| panic!("no host: {text}"));
    // Only the workflow names one; without it, as in a local stress, nothing is asked.
    assert!(
        want.is_empty() || host.contains(&format!("\\{want}, ")),
        "{host}"
    );
    quit(&mut pty);
}
