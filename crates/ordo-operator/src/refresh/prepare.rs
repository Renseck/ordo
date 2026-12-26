//! What a refresh runs (spec 16.2 to 16.4): the chosen probes, the values of each, and a prepared
//! run per value. What cannot be prepared is left out with a code; the other probes go on.

use std::collections::{BTreeMap, BTreeSet};

use ordo_config::inputs::{checked_choices, glob_choices};
use ordo_exec::redact::Rules;
use ordo_model::pipeline::{ChoicesCommand, InputSpec, Pipeline, PipelineKind};
use ordo_model::project::ReleaseMode;
use ordo_model::record::{ProbeRef, RunKind, RunState};
use ordo_model::refresh::{NotPrepared, WhyNot};
use ordo_store::ProjectStore;
use serde_json::json;

use crate::choices::{self, Halt, PreRun};
use crate::ctx::{self, Project};
use crate::driver::{internal, redact_rules};
use crate::echeck::Checks;
use crate::exit::{Exit, Fail};
use crate::human::Human;
use crate::pipeline::{self, FromCommand, Origin, PPrepared, definition_sha256};
use crate::refresh::{Missing, Refresh};
use crate::runs;

/// What came of the preparation.
pub enum Prepared {
    /// A document to show.
    Refresh(Box<Refresh>),
    /// The human left out every probe: there is no document.
    AllLeftOut,
    /// The human stopped at the question about a command: the whole refresh is declined.
    Stopped,
}

/// The probes that `names` choose, by id; all of them without a name.
pub fn choose(project: &Project, names: &[String]) -> Result<Vec<String>, Fail> {
    let all = &project.defs.pipelines;
    let is = |p: &Pipeline| p.kind == PipelineKind::Probe;
    for name in names {
        let Some(loaded) = all.get(name) else {
            let why = format!("probe {name} is not defined");
            return Err(Fail::new(Exit::NotFound, why));
        };
        if !is(&loaded.pipeline) {
            let why = format!("{name} is a pipeline, not a probe: ordo start {name}");
            return Err(Fail::new(Exit::Invalid, why));
        }
    }
    let wanted = |id: &&String| names.is_empty() || names.contains(id);
    let probes = all
        .iter()
        .filter(|(_, l)| is(&l.pipeline))
        .map(|(id, _)| id);
    Ok(probes.filter(wanted).cloned().collect())
}

/// Prepares the runs of the probes `chosen`.
pub fn prepare(
    project: &Project,
    store: &ProjectStore,
    checks: &Checks,
    chosen: &[String],
    human: &mut dyn Human,
) -> Result<Prepared, Fail> {
    let mut work = Work {
        project,
        store,
        checks,
        rules: redact_rules(&project.config)?,
        runs: Vec::new(),
        missing: Vec::new(),
        left_out: Vec::new(),
    };
    for id in chosen {
        if !work.probe(id, human)? {
            work.drop_runs("declined")?;
            return Ok(Prepared::Stopped);
        }
    }
    if work.runs.is_empty() && work.missing.is_empty() {
        return Ok(Prepared::AllLeftOut);
    }
    let id = store.new_refresh_id().map_err(internal("refresh id"))?;
    let refresh = Refresh::new(id, work.runs, work.missing, work.left_out);
    let refresh = refresh.map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    Ok(Prepared::Refresh(Box::new(refresh)))
}

/// Ends the runs that were made to record a command, because the refresh is declined (D149).
pub fn drop_runs(
    project: &Project,
    store: &ProjectStore,
    runs: &[PPrepared],
    reason: &str,
) -> Result<(), Fail> {
    for pre in runs.iter().filter_map(|p| p.pre.as_ref()) {
        let state = RunState::Rejected;
        pre.end(store, &project.config.id, None, state, reason, None)?;
    }
    Ok(())
}

/// The values of a probe, and the command they came from.
struct Values {
    /// `None` for a probe without `for_each`.
    of: Vec<Option<String>>,
    from: Option<(PreRun, FromCommand)>,
}

/// Why a probe has no values.
enum NoValues {
    /// The human left it out.
    LeftOut,
    /// The human stopped the refresh.
    Stopped,
    /// This.
    Missing(WhyNot, String),
}

struct Work<'a> {
    project: &'a Project,
    store: &'a ProjectStore,
    checks: &'a Checks,
    rules: Rules,
    runs: Vec<PPrepared>,
    missing: Vec<Missing>,
    left_out: Vec<String>,
}

impl Work<'_> {
    /// Prepares one probe; `false` when the human stopped the refresh.
    fn probe(&mut self, id: &str, human: &mut dyn Human) -> Result<bool, Fail> {
        let pipeline = &self.project.defs.pipelines[id].pipeline;
        match self.values(pipeline, human)? {
            Ok(values) => self.runs_of(pipeline, values)?,
            Err(NoValues::Stopped) => return Ok(false),
            Err(NoValues::LeftOut) => self.left_out.push(id.to_owned()),
            Err(NoValues::Missing(why, detail)) => self.miss(id, None, why, &detail),
        }
        Ok(true)
    }

    fn miss(&mut self, probe: &str, value: Option<&str>, reason: WhyNot, detail: &str) {
        self.missing.push(Missing {
            what: NotPrepared {
                probe: probe.to_owned(),
                value: value.map(str::to_owned),
                reason,
            },
            detail: self.rules.value(detail),
        });
    }

    fn drop_runs(&self, reason: &str) -> Result<(), Fail> {
        drop_runs(self.project, self.store, &self.runs, reason)
    }

    fn values(
        &mut self,
        pipeline: &Pipeline,
        human: &mut dyn Human,
    ) -> Result<Result<Values, NoValues>, Fail> {
        let of = |of, from| Ok(Ok(Values { of, from }));
        let missing = |why, detail: String| Ok(Err(NoValues::Missing(why, detail)));
        let Some(input) = &pipeline.for_each else {
            return of(vec![None], None);
        };
        let spec = &pipeline.inputs[input];
        let choices = spec.choices.as_ref();
        if let Some(cmd) = choices.and_then(|c| c.command.as_ref()) {
            return self.command(pipeline, input, spec, cmd, human);
        }
        let glob = choices.and_then(|c| c.glob.as_deref()).unwrap_or_default();
        let found = ctx::definitions_tree(self.project).map_err(|f| f.message);
        let found = match found.and_then(|tree| glob_choices(glob, tree.as_ref())) {
            Ok(found) => found,
            Err(e) => return missing(WhyNot::PrepareFailed, e),
        };
        let values = match checked_choices(input, spec, found) {
            Ok(values) => values,
            Err(e) => return missing(WhyNot::ChoicesInvalid, e),
        };
        // The values are in the refresh document and in the history, which is never pruned.
        if values.iter().any(|v| self.rules.value(v) != *v) {
            let why = "a value matches a redaction rule";
            return missing(WhyNot::ChoicesInvalid, why.into());
        }
        if values.is_empty() {
            return missing(
                WhyNot::NoValues,
                format!("the glob {glob:?} matches nothing"),
            );
        }
        of(values.into_iter().map(Some).collect(), None)
    }

    /// The values from a command (D149), which has a run of its own from its question on.
    fn command(
        &mut self,
        pipeline: &Pipeline,
        input: &str,
        spec: &InputSpec,
        cmd: &ChoicesCommand,
        human: &mut dyn Human,
    ) -> Result<Result<Values, NoValues>, Fail> {
        let missing = |why, detail| Ok(Err(NoValues::Missing(why, detail)));
        if let Some(fail) = choices::needs_ref(self.project, pipeline) {
            return missing(WhyNot::PolicyDefinitions, fail.message);
        }
        let config = &self.project.config;
        let release = pipeline.release.unwrap_or(config.policy.release.default);
        let loaded = &self.project.defs.pipelines[&pipeline.id];
        // The run gets its value with its approval.
        let probe = ProbeRef {
            id: pipeline.id.clone(),
            value: None,
            definition_sha256: definition_sha256(self.project, loaded),
        };
        let created = json!({
            "submission": null, "kind": RunKind::Probe, "pipeline": pipeline.id,
            "title": pipeline.title, "probe": probe,
            "release_required": release == ReleaseMode::Required,
        });
        let mut pre = PreRun::create(self.store, created)?;
        let (project, store) = (self.project, self.store);
        let found = choices::for_refresh(project, store, &mut pre, input, cmd, human, self.checks);
        let end = |pre: &PreRun, reason: &str| {
            let cancel = human.cancel_of(&pre.run_id);
            pre.end(store, &config.id, None, RunState::Rejected, reason, cancel)
        };
        let (why, detail) = match found.map(|v| checked_choices(input, spec, v)) {
            Ok(Ok(values)) if !values.is_empty() => {
                let from = FromCommand {
                    run: pre.run_id.clone(),
                    input: input.to_owned(),
                    values: values.clone(),
                };
                let mut of: Vec<Option<String>> = values.into_iter().map(Some).collect();
                of.sort();
                return Ok(Ok(Values {
                    of,
                    from: Some((pre, from)),
                }));
            }
            Ok(Ok(_)) => (WhyNot::NoValues, "the command gave no value".to_owned()),
            Ok(Err(e)) => (WhyNot::ChoicesInvalid, e),
            Err(Halt::Declined) => {
                end(&pre, "declined")?;
                return Ok(Err(NoValues::LeftOut));
            }
            Err(Halt::Left) => {
                end(&pre, "declined")?;
                return Ok(Err(NoValues::Stopped));
            }
            Err(halt) => halt.why_not(),
        };
        end(&pre, why.as_str())?;
        missing(why, detail)
    }

    /// Prepares a run per value. The run of the command becomes that of the first value that can be
    /// prepared.
    fn runs_of(&mut self, pipeline: &Pipeline, values: Values) -> Result<(), Fail> {
        let (mut pre, from) = values.from.unzip();
        let mut first = true;
        for value in &values.of {
            let one = self.run_of(pipeline, value.as_deref(), pre.as_ref(), from.as_ref());
            match one {
                Ok(p) => {
                    self.runs.push(p);
                    pre = None;
                }
                Err(refused) => {
                    let why = WhyNot::of(&refused.reason);
                    // A tree, a check or HEAD holds for every value of the probe.
                    let whole = first && refused.exit == Exit::Policy;
                    let value = value.as_deref().filter(|_| !whole);
                    self.miss(&pipeline.id, value, why, &refused.message);
                    if whole {
                        break;
                    }
                }
            }
            first = false;
        }
        let Some(pre) = pre else {
            return Ok(());
        };
        let why = self.missing.last().map(|m| m.what.reason.as_str());
        let project = &self.project.config.id;
        let (state, why) = (RunState::Rejected, why.unwrap_or(runs::INVALID));
        pre.end(self.store, project, None, state, why, None)
    }

    fn run_of(
        &self,
        pipeline: &Pipeline,
        value: Option<&str>,
        pre: Option<&PreRun>,
        from: Option<&FromCommand>,
    ) -> Result<PPrepared, pipeline::Refused> {
        let input = pipeline.for_each.clone().zip(value.map(str::to_owned));
        let mut p = pipeline::prepare(
            self.project,
            self.store,
            &pipeline.id,
            BTreeMap::from_iter(input),
            BTreeSet::new(),
            Origin::Start,
            self.checks,
            pre.cloned(),
        )?;
        if let Some(from) = from {
            p.values_from(from.clone(), self.project);
        }
        Ok(p)
    }
}
