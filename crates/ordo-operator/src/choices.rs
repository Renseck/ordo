//! `choices.command` (spec 7.5; D33, D36, D85, D89, D93): run only from the operator client's
//! input form, after its own `y`, from definitions that passed the policy. The run exists from
//! the take, so the command's rc, output and values are recorded even when the run is declined.

use crate::human::{Human, Phase, Subject, operator, yes};
use crate::out::say;
use crate::requests::Cancelled;
use std::path::PathBuf;
use std::time::Instant;

use ordo_exec::env::child_env;
use ordo_exec::process::{End, STREAM_LEFT_OPEN, StepRun, StepSpec, run_step, sha256_hex};
use ordo_exec::stream::StepStreams;
use ordo_exec::template::Template;
use ordo_model::pipeline::ChoicesCommand;
use ordo_model::record::{Approval, CheckState, ChoicesRecord, RunState};
use ordo_store::locks::LockError;
use ordo_store::{Event, ProjectStore};
use serde_json::{Value, json};

use crate::ctx::{Project, var};
use crate::driver::StepControl;
use crate::echeck::Checks;
use crate::exit::{Exit, Fail};
use crate::locks::Locks;
use crate::runs::{self, event, now};

/// The journal event of a choices command's approval; its `sha256` names the `approval.json`
/// written for it, which crash recovery reads like a run's (D85).
pub const APPROVED: &str = "choices-approved";
/// The refusal reason of a pipeline with a choices command whose definitions did not pass the
/// policy (D33).
pub const POLICY_DEFINITIONS: &str = "policy-definitions";
/// The journal event of a choices command's result.
pub const RAN: &str = "choices-ran";
/// The reason of a run whose choices command's tree changed between the prompt and the spawn
/// (D98).
pub const TREE_CHANGED: &str = "tree-changed";

/// A run created at take for its choices commands (D36), and what they recorded so far.
#[derive(Debug, Clone)]
pub struct PreRun {
    /// The run id.
    pub run_id: String,
    /// Its `created` event.
    pub created: Event,
    /// The `choices:<input>` approvals.
    pub approvals: Vec<Approval>,
    /// The commands' results.
    pub records: Vec<ChoicesRecord>,
    /// When the run was created, for journal offsets.
    pub start: Instant,
}

/// How the input form ended early.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormEnd {
    /// The human declined (an empty answer, `n`, Ctrl-C, end of input).
    Declined,
    /// An error ended the form: the run is `rejected`, reason `invalid`, exit 10.
    Invalid(String),
    /// A gate on the command's executor ended the form (D98): the run ends in `state` with
    /// `reason`, and the client exits `exit`.
    Refused {
        /// The run's end state.
        state: RunState,
        /// The run's reason.
        reason: String,
        /// The exit code.
        exit: Exit,
        /// What to tell the human.
        message: String,
    },
}

impl From<crate::pipeline::Refused> for FormEnd {
    fn from(r: crate::pipeline::Refused) -> FormEnd {
        FormEnd::Refused {
            state: RunState::Rejected,
            reason: r.reason,
            exit: r.exit,
            message: r.message,
        }
    }
}

impl PreRun {
    /// Creates the run and journals its `created` event.
    pub fn create(store: &ProjectStore, created: Value) -> Result<PreRun, Fail> {
        let run_id = store
            .new_run_id()
            .map_err(crate::driver::internal("run id"))?;
        store
            .create_run(&run_id)
            .map_err(crate::driver::internal("run"))?;
        let start = Instant::now();
        let created = event("created", start, created);
        store
            .append_event(&run_id, &created)
            .map_err(crate::driver::internal("journal"))?;
        Ok(PreRun {
            run_id,
            created,
            approvals: Vec::new(),
            records: Vec::new(),
            start,
        })
    }

    /// Ends the run before it ran a step: `ended`, then its record with what the choices
    /// commands recorded.
    pub fn end(
        &self,
        store: &ProjectStore,
        project: &str,
        sub: Option<&str>,
        state: RunState,
        reason: &str,
        cancel: Option<Cancelled>,
    ) -> Result<(), Fail> {
        if let Some(sub) = sub {
            let _ = store.finish_take(sub);
        }
        let ended = json!({ "state": runs::state_name(state), "reason": reason });
        store
            .append_event(&self.run_id, &event("ended", self.start, ended))
            .map_err(crate::driver::internal("journal"))?;
        let mut record = runs::bare_record(project, &self.run_id, &self.created, state, reason);
        record.approvals = self.approvals.clone();
        record.choices = self.records.clone();
        record.cancel = cancel.map(|c| c.record);
        store
            .write_record(&record)
            .map_err(crate::driver::internal("record"))
    }
}

/// The approvals and results a journal holds, for a record built from it (crash recovery).
pub fn from_events(events: &[Event]) -> (Vec<Approval>, Vec<ChoicesRecord>) {
    let approvals = events
        .iter()
        .filter_map(|e| match e.ev.as_str() {
            APPROVED => e.fields.get("approval"),
            crate::blackout::CLEARED => e.fields.get("override"),
            _ => None,
        })
        .filter_map(|v| serde_json::from_value(v.clone()).ok())
        .collect();
    let records = events
        .iter()
        .filter(|e| e.ev == RAN)
        .filter_map(|e| serde_json::from_value(e.fields.get("record")?.clone()).ok())
        .collect();
    (approvals, records)
}

/// Runs the choices command of input `name` as [`run_in`] does, and tells the client.
pub fn run(
    project: &Project,
    store: &ProjectStore,
    pre: &mut PreRun,
    name: &str,
    cmd: &ChoicesCommand,
    human: &mut dyn Human,
    checks: &Checks,
) -> Result<Vec<String>, FormEnd> {
    human.phase(Phase::Choices);
    let values = run_in(project, store, pre, name, cmd, human, checks);
    human.phase(Phase::Form);
    values
}

/// Runs the choices command of input `name` (D36, D98): gates its executor like a run (the
/// check result, the tree's HEAD and dirty policy), shows it, asks `y`, tries the executor's
/// locks, re-checks the tree, runs it, and returns its values. Every outcome is journaled in
/// the run.
fn run_in(
    project: &Project,
    store: &ProjectStore,
    pre: &mut PreRun,
    name: &str,
    cmd: &ChoicesCommand,
    human: &mut dyn Human,
    checks: &Checks,
) -> Result<Vec<String>, FormEnd> {
    let invalid = |m: String| FormEnd::Invalid(format!("inputs.{name}: choices command: {m}"));
    let executor = project
        .config
        .executors
        .get(&cmd.executor)
        .ok_or_else(|| invalid(format!("executor {} is not defined", cmd.executor)))?;
    let script = ordo_config::pipeline::choices_script_text(cmd, &project.defs.scripts);
    let values = ordo_exec::preamble::Values {
        run_id: pre.run_id.clone(),
        step_id: format!("choices-{name}"),
        nonce: String::new(),
        artifacts: None,
        artifact_paths: Vec::new(),
        inputs: Vec::new(),
        vars: Vec::new(),
    };
    let text = Template::parser(
        executor.dialect,
        &values,
        &[],
        executor.init.as_deref(),
        script,
    )
    .map_err(|e| invalid(e.to_string()))?
    .static_text();
    let table = serde_json::to_value(executor).map_err(|e| invalid(e.to_string()))?;
    // D98: the executor's check result and its tree, before the prompt.
    let check = checks.result(
        project,
        store,
        executor,
        &sha256_hex(table.to_string().as_bytes()),
    );
    say!(human, "{}", check.line(&cmd.executor));
    if check.state == CheckState::Failed {
        return Err(FormEnd::Refused {
            state: RunState::Rejected,
            reason: crate::echeck::REFUSED.to_owned(),
            exit: Exit::Policy,
            message: check.line(&cmd.executor),
        });
    }
    let commit = crate::pipeline::definitions_commit(project);
    let config = &project.config;
    let trees = crate::pipeline::checked_trees(
        std::slice::from_ref(&cmd.executor),
        config,
        store,
        commit.as_deref(),
    )?;
    let doc = json!({ "kind": "choices", "run": pre.run_id, "input": name,
                      "executor": { "name": cmd.executor, "table": table },
                      "timeout": cmd.timeout, "text": text })
    .to_string();
    let rule = "-".repeat(72);
    human.view(true);
    say!(
        human,
        "{rule}\nchoices command for input {name}, on executor {} (timeout {}):\n{rule}\n{text}{rule}",
        cmd.executor,
        cmd.timeout
    );
    human.view(false);
    if !yes(
        human,
        &Subject::run(&pre.run_id),
        &format!("run choices command for {name}? [y/N] "),
    ) {
        return Err(FormEnd::Declined);
    }
    approve(store, pre, name, &doc).map_err(|f| invalid(f.message))?;
    // D88: the command is checked against its executor's locks like a run step.
    let by = operator();
    match crate::blackout::for_choices(
        &project.config,
        &pre.run_id,
        name,
        &executor.locks,
        &by,
        human,
    ) {
        None => {}
        Some(Err(())) => return Err(FormEnd::Declined),
        Some(Ok(approval)) => {
            let fields = json!({ "override": approval });
            store
                .append_event(
                    &pre.run_id,
                    &event(crate::blackout::CLEARED, pre.start, fields),
                )
                .map_err(|e| invalid(e.kind().to_string()))?;
            pre.approvals.push(approval);
        }
    }
    let held = match Locks::acquire(store.dir(), &executor.locks) {
        Ok(h) => h,
        Err(LockError::Busy(lock)) => return Err(invalid(format!("lock {lock} is busy"))),
        Err(e) => return Err(invalid(e.to_string())),
    };
    // D98: the tree again, with the locks held, right before the spawn (D30).
    let (changed, _) = trees.recheck(config, &config.policy.definitions, commit.as_deref());
    let fields = json!({ "input": name, "changed": changed });
    let _ = store.append_event(&pre.run_id, &event("tree-checked", pre.start, fields));
    if changed {
        held.release();
        return Err(FormEnd::Refused {
            state: RunState::Failed,
            reason: TREE_CHANGED.to_owned(),
            exit: Exit::Failed,
            message: format!(
                "executor {}: its tree changed since it was checked",
                cmd.executor
            ),
        });
    }
    let result = execute(project, store, pre, name, cmd, text, human);
    held.release();
    result.map_err(|e| match e {
        // D124: a cancelled command declines the form.
        Stopped::Cancelled => FormEnd::Declined,
        Stopped::Failed(m) => invalid(m),
    })
}

/// Stores the command's document as `approval.json` before it runs and journals its approval
/// (D85: crash recovery takes the hand-off directory from it).
fn approve(store: &ProjectStore, pre: &mut PreRun, name: &str, doc: &str) -> Result<(), Fail> {
    let sha256 = sha256_hex(doc.as_bytes());
    store
        .write_approval(&pre.run_id, doc.as_bytes())
        .map_err(crate::driver::internal("approval.json"))?;
    let approval = Approval {
        what: format!("choices:{name}"),
        by: operator(),
        at: now(),
        sha256: sha256.clone(),
        lints: Vec::new(),
        note: None,
    };
    let fields = json!({ "input": name, "sha256": sha256, "approval": approval });
    store
        .append_event(&pre.run_id, &event(APPROVED, pre.start, fields))
        .map_err(crate::driver::internal("journal"))?;
    pre.approvals.push(approval);
    Ok(())
}

/// Why a choices command gave no values.
enum Stopped {
    /// The human cancelled it (D124).
    Cancelled,
    /// It failed, or its output is refused.
    Failed(String),
}

impl From<String> for Stopped {
    fn from(message: String) -> Stopped {
        Stopped::Failed(message)
    }
}

fn execute(
    project: &Project,
    store: &ProjectStore,
    pre: &mut PreRun,
    name: &str,
    cmd: &ChoicesCommand,
    text: String,
    human: &mut dyn Human,
) -> Result<Vec<String>, Stopped> {
    let e = &project.config.executors[&cmd.executor];
    let timeout = ordo_config::check::parse_duration(&cmd.timeout)?;
    let rules = crate::driver::redact_rules(&project.config).map_err(|f| f.message)?;
    let dir = store.run_dir(&pre.run_id).join("choices").join(name);
    let mut streams =
        StepStreams::stderr_only(&dir, "err.raw", rules).map_err(|e| e.kind().to_string())?;
    let lookup = |k: &str| var(k);
    let program = ordo_exec::env::resolve_program(
        &e.program,
        var("PATH").as_deref(),
        var("PATHEXT").as_deref(),
    )
    .unwrap_or_else(|| PathBuf::from(&e.program));
    let spec = StepSpec {
        program,
        args: e.args.clone(),
        handoff: e.handoff,
        file: e.file.clone(),
        run_id: pre.run_id.clone(),
        step_n: 0,
        parser: None,
        env: child_env(e.env.as_ref(), &lookup),
        cwd: e
            .workdir
            .clone()
            .filter(|_| e.argv_prefix.is_none())
            .map(PathBuf::from),
        text: text.clone(),
        timeout: Some(timeout),
    };
    // Its output is not echoed; Ctrl-C asks to cancel, as in a run step (D124).
    let ran = run_step(
        &spec,
        &mut streams,
        &mut StepControl::new(human, &pre.run_id, false),
    );
    let lines = ordo_exec::normalise::normalise(streams.stdout()).lines;
    let stderr = streams.outputs().err;
    let mut rules = streams.into_rules();
    let output: Vec<String> = lines.iter().map(|l| rules.value(l)).collect();
    let values = values_of(&ran, &lines, &output);
    let record = ChoicesRecord {
        input: name.to_owned(),
        executor: cmd.executor.clone(),
        text,
        rc: ran.rc,
        reason: values.as_ref().err().map(|(code, _)| (*code).to_owned()),
        output: Some(output.join("\n")),
        stderr: Some(stderr),
        values: values.clone().unwrap_or_default(),
    };
    let fields = json!({ "input": name, "record": record });
    store
        .append_event(&pre.run_id, &event(RAN, pre.start, fields))
        .map_err(|e| e.kind().to_string())?;
    pre.records.push(record);
    values.map_err(|(_, m)| match ran.end {
        End::Cancelled => Stopped::Cancelled,
        _ => Stopped::Failed(m),
    })
}

/// The values of a finished command (D36, D89): rc 0, all of its output there (D147), empty lines
/// skipped, no duplicate, no `-`, and no value the redaction rules change (it would reach the
/// approval document).
fn values_of(
    ran: &StepRun,
    lines: &[String],
    redacted: &[String],
) -> Result<Vec<String>, (&'static str, String)> {
    match &ran.end {
        End::Exited if ran.rc == Some(0) => {}
        End::Exited => return Err(("rc", format!("exited with {:?}", ran.rc))),
        End::Timeout => return Err(("timeout", "timed out".into())),
        End::Cancelled => return Err(("cancelled", "cancelled".into())),
        End::Handoff(m) => return Err(("handoff", m.clone())),
        End::Spawn(m) => return Err(("spawn", m.clone())),
    }
    if let Some(what) = &ran.left_open {
        return Err((STREAM_LEFT_OPEN, format!("{STREAM_LEFT_OPEN}: {what}")));
    }
    let mut values: Vec<String> = Vec::new();
    for (line, red) in lines.iter().zip(redacted) {
        if line.is_empty() {
            continue;
        }
        if line != red {
            return Err(("value-redacted", "a value matches a redaction rule".into()));
        }
        if line == crate::choices::EMPTY {
            return Err(("value-dash", "\"-\" is not allowed as a value (D89)".into()));
        }
        if values.contains(line) {
            return Err(("duplicate", format!("{line:?} is given twice")));
        }
        values.push(line.clone());
    }
    Ok(values)
}

const EMPTY: &str = ordo_config::inputs::EMPTY_SET;

/// The definitions must have passed the policy for a pipeline with a choices command (D33).
pub fn needs_ref(project: &Project, pipeline: &ordo_model::pipeline::Pipeline) -> Option<Fail> {
    let has = pipeline
        .inputs
        .values()
        .any(|s| s.choices.as_ref().is_some_and(|c| c.command.is_some()));
    let worktree = matches!(project.source, crate::ctx::Source::Worktree);
    (has && worktree).then(|| {
        Fail::new(
            Exit::Policy,
            "a pipeline with a choices.command input needs definitions from a ref (D33)",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_that_may_not_be_all_are_no_values_d147() {
        let mut ran = StepRun {
            rc: Some(0),
            killed: false,
            end: End::Exited,
            handoff_sha256: None,
            left_open: None,
        };
        let lines = ["one".to_owned()];
        assert_eq!(values_of(&ran, &lines, &lines), Ok(vec!["one".to_owned()]));
        ran.left_open = Some("stdout still open".into());
        let (code, why) = values_of(&ran, &lines, &lines).err().unwrap_or_default();
        assert_eq!(
            (code, why.as_str()),
            ("stream-left-open", "stream-left-open: stdout still open")
        );
        // A failure of its own keeps its reason.
        ran.rc = Some(3);
        assert!(values_of(&ran, &lines, &lines).is_err_and(|(code, _)| code == "rc"));
    }
}
