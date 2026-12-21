//! The operator commands in line mode (spec 13.1): refused in an agent context, then the flow
//! of `ordo-operator` with this terminal as its [`ordo_operator::human::Human`].

use std::path::Path;

use ordo_operator::approve as flows;

use crate::exit::{CmdResult, Exit, Fail};
use crate::term::{Stdio, Term, agent_context};

fn refuse_agent(message: impl Into<String>) -> Result<(), Fail> {
    if agent_context() {
        return Err(Fail::new(Exit::AgentContext, message));
    }
    Ok(())
}

fn executes(what: &str) -> Result<(), Fail> {
    refuse_agent(format!(
        "{what} is an operator command: run it in your own terminal (not through an agent)"
    ))
}

fn decides(what: &str) -> Result<(), Fail> {
    refuse_agent(format!(
        "{what} is an operator command: run it in your own terminal"
    ))
}

/// `ordo approve [<sub-id>]`.
pub fn approve(project: Option<&Path>, sub: Option<&str>) -> CmdResult {
    executes("approve")?;
    flows::approve(project, sub, &mut Stdio, Term::start)
}

/// `ordo start <pipeline> [--input k=v...]` (D35).
pub fn start(project: Option<&Path>, id: &str, pairs: &[String]) -> CmdResult {
    executes("start")?;
    flows::start(project, id, pairs, &mut Stdio, Term::start)
}

/// `ordo release <run>` (spec 12.4).
pub fn release(project: Option<&Path>, run: &str) -> CmdResult {
    decides("release")?;
    flows::release(project, run, &mut Stdio, Term::start)
}

/// `ordo dismiss <name>` (D50, D90).
pub fn dismiss(project: Option<&Path>, name: &str) -> CmdResult {
    decides("dismiss")?;
    flows::dismiss(project, name, &mut Stdio, Term::start)
}

/// `ordo prune` (spec 12.5).
pub fn prune(project: Option<&Path>) -> CmdResult {
    decides("prune")?;
    ordo_operator::prune::prune(project, &mut Stdio, Term::start)
}

/// `ordo cancel <id>` (spec 11.5, D107).
pub fn cancel(project: Option<&Path>, id: &str, timeout: Option<&str>) -> CmdResult {
    decides("cancel")?;
    crate::cancel::cancel(project, id, timeout)
}
