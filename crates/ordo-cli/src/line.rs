//! The operator commands in line mode (spec 13.1): refused in an agent context, then the flow
//! of `ordo-operator` with this terminal as its [`ordo_operator::human::Human`].

use std::path::Path;
use std::sync::Arc;

use clap::CommandFactory;
use ordo_operator::approve as flows;
use ordo_operator::failure::OnFailure;
use ordo_operator::human::Sink;
use ordo_operator::session::Session;
use ordo_operator::supervisor::Supervisor;
use ordo_operator::view::ViewFile;
use ordo_tui::console::Setup;
use ordo_tui::theme::Theme;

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

/// `ordo refresh [<probe>...]` (spec 16.2, D153).
pub fn refresh(project: Option<&Path>, probes: &[String]) -> CmdResult {
    executes("refresh")?;
    ordo_operator::refresh::refresh(project, probes, &mut Stdio, Term::start)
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

/// `ordo console` (spec 17). What refuses it is printed before its screen opens.
pub fn console(project: Option<&Path>) -> CmdResult {
    executes("console")?;
    let view = ViewFile::load()?;
    let mut said = Said::default();
    let session = Session::open(project, OnFailure::Repair, &mut said)?;
    let supervisor = Arc::new(Supervisor::new(Arc::new(session)));
    for line in said.0.lines() {
        supervisor.note(line);
    }
    let no_color = std::env::var_os("NO_COLOR");
    let state_dir = std::env::var_os("ORDO_STATE_DIR").filter(|v| !v.is_empty());
    let setup = Setup {
        root: crate::Cli::command(),
        view,
        no_color: Theme::no_color(no_color.as_deref()),
        dumb: std::env::var_os("TERM").is_some_and(|t| t == "dumb"),
        found: match project {
            Some(_) => "--project".to_owned(),
            None => "found from the current directory".to_owned(),
        },
        context: crate::claude::lines()?,
        state_override: state_dir.map(|v| v.to_string_lossy().into_owned()),
    };
    ordo_tui::screen::run(supervisor, setup)
}

/// Prints what the start says, and keeps it for the console, whose screen hides it.
#[derive(Default)]
struct Said(String);

impl Sink for Said {
    fn script(&mut self, script: &ordo_operator::human::ScriptText<'_>) {
        self.out(&script.shown());
    }

    fn out(&mut self, text: &str) {
        self.0.push_str(text);
        Stdio.out(text);
    }

    fn err(&mut self, text: &str) {
        self.0.push_str(text);
        Stdio.err(text);
    }
}

/// `ordo cancel <id>` (spec 11.5, D107).
pub fn cancel(project: Option<&Path>, id: &str, timeout: Option<&str>) -> CmdResult {
    decides("cancel")?;
    crate::cancel::cancel(project, id, timeout)
}
