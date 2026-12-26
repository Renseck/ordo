//! Semantic checks of pipelines (spec 6.8 "Pipeline checks", 7.1, 7.5, 10.4; D29, D38, D39).
//! Any error refuses the whole config (D51): exit 10; a forbid match in a pipeline's script is a
//! policy refusal, exit 11.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use ordo_model::names::{ident, input_name, mangle, value_name, var_name};
use ordo_model::pipeline::{FinallyWhen, InputType, Pipeline, PipelineKind, RunStep, Step};
use ordo_model::project::{Handoff, ProjectConfig};
use regex::Regex;

use crate::check::{forbid_hits, parse_duration};
use crate::defs::{Definitions, check_path};

/// Why the definitions were refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PipelineError {
    /// Semantic errors (exit 10).
    #[error("{}", .0.join("; "))]
    Invalid(Vec<String>),
    /// Forbid patterns matched a pipeline's script (exit 11).
    #[error("forbid: {}", .0.join("; "))]
    Forbidden(Vec<String>),
}

/// The text of a run step's script: inline, or the file as read with the definitions.
pub fn script_text<'a>(step: &'a RunStep, scripts: &'a BTreeMap<String, String>) -> &'a str {
    match (&step.script, &step.file) {
        (Some(s), _) => s,
        (None, Some(f)) => scripts.get(f).map_or("", String::as_str),
        (None, None) => "",
    }
}

/// A parser script's text: inline, or the file's from the definitions (empty when neither).
pub fn parser_script_text<'a>(
    parser: &'a ordo_model::pipeline::ParserSpec,
    scripts: &'a BTreeMap<String, String>,
) -> &'a str {
    match (&parser.script, &parser.file) {
        (Some(s), _) => s,
        (None, Some(f)) => scripts.get(f).map_or("", String::as_str),
        (None, None) => "",
    }
}

/// A choices command's script text: inline, or the file's from the definitions (empty when
/// neither).
pub fn choices_script_text<'a>(
    cmd: &'a ordo_model::pipeline::ChoicesCommand,
    scripts: &'a BTreeMap<String, String>,
) -> &'a str {
    match (&cmd.script, &cmd.file) {
        (Some(s), _) => s,
        (None, Some(f)) => scripts.get(f).map_or("", String::as_str),
        (None, None) => "",
    }
}

/// Every main step in order with its stage id.
pub fn main_steps(p: &Pipeline) -> impl Iterator<Item = (&str, &Step)> {
    p.stages
        .iter()
        .flat_map(|s| s.steps.iter().map(move |step| (s.id.as_str(), step)))
}

/// Collects every `${...}` path of a gate's operands; unterminated ones are reported as `None`.
struct Recorder(RefCell<Vec<String>>);

impl ordo_gate::compare::Resolve for Recorder {
    fn resolve(&self, path: &str) -> Option<String> {
        self.0.borrow_mut().push(path.to_owned());
        Some(String::new())
    }
}

/// What a reference may name from where it stands.
struct Scope<'a> {
    inputs: &'a BTreeSet<&'a str>,
    /// Run steps visible as `steps.<id>`: earlier main steps (finally: every main step).
    visible: &'a BTreeMap<&'a str, &'a RunStep>,
    own: &'a RunStep,
}

fn reference_error(path: &str, scope: &Scope) -> Option<String> {
    if matches!(path, "run.started_at" | "step.started_at") {
        return None;
    }
    if let Some(n) = path.strip_prefix("inputs.") {
        return (!scope.inputs.contains(n)).then(|| format!("${{{path}}}: no input {n:?}"));
    }
    if let Some(rest) = path.strip_prefix("self.") {
        return member_error(path, rest, scope.own);
    }
    let Some(rest) = path.strip_prefix("steps.") else {
        return Some(format!("${{{path}}}: not a reference ordo knows (D39)"));
    };
    let Some((id, member)) = rest.split_once('.') else {
        return Some(format!("${{{path}}}: incomplete"));
    };
    let Some(step) = scope.visible.get(id) else {
        return Some(format!(
            "${{{path}}}: {id:?} is not an earlier run step of this pipeline"
        ));
    };
    if member == "rc" {
        return None;
    }
    member_error(path, member, step)
}

fn member_error(path: &str, member: &str, step: &RunStep) -> Option<String> {
    if let Some(n) = member.strip_prefix("gates.") {
        let declared = step.gates.iter().any(|g| g.name == n);
        return (!declared).then(|| format!("${{{path}}}: step {} declares no gate {n}", step.id));
    }
    if let Some(n) = member.strip_prefix("vars.") {
        let declared = step.sets.iter().any(|s| s == n);
        return (!declared).then(|| format!("${{{path}}}: {n} is not in step {}'s sets", step.id));
    }
    if let Some(n) = member.strip_prefix("parsed.") {
        let known = step
            .parsers
            .iter()
            .any(|p| ordo_gate::parsers::valid_value_name(p.parser, n));
        return (!known).then(|| {
            format!(
                "${{{path}}}: no parser of step {} exposes {n} (D39)",
                step.id
            )
        });
    }
    Some(format!("${{{path}}}: not a reference ordo knows (D39)"))
}

/// Obligation names without placeholders are checked at load; templated ones when the run is
/// prepared (D90).
fn obligation_errors(what: &str, r: &RunStep, errors: &mut Vec<String>) {
    for name in [&r.opens, &r.closes].into_iter().flatten() {
        if name.contains("{{") || ordo_store::locks::valid_name(name) {
            continue;
        }
        errors.push(format!("{what}: obligation {name:?} is not a valid name"));
    }
}

struct Ctx<'a> {
    config: &'a ProjectConfig,
    scripts: &'a BTreeMap<String, String>,
    inputs: BTreeSet<&'a str>,
    vars: BTreeMap<String, String>,
    errors: Vec<String>,
}

fn duration(what: &str, field: &str, value: Option<&str>, errors: &mut Vec<String>) {
    if let Some(v) = value
        && let Err(e) = parse_duration(v)
    {
        errors.push(format!("{what}: {field}: {e}"));
    }
}

fn templates(what: &str, texts: &[&str], inputs: &BTreeSet<&str>, errors: &mut Vec<String>) {
    for text in texts {
        if let Err(e) = crate::display::check(text, inputs) {
            errors.push(format!("{what}: {e}"));
        }
    }
}

fn lock_names(what: &str, locks: &[String], config: &ProjectConfig, errors: &mut Vec<String>) {
    let allowed: Vec<String> = config
        .resources
        .as_ref()
        .map(|r| r.allowed.clone())
        .unwrap_or_default();
    for lock in locks {
        if lock.contains("{{") {
            continue;
        }
        if !ordo_store::locks::valid_name(lock) {
            errors.push(format!("{what}: lock {lock:?} is not a valid name"));
            continue;
        }
        if !allowed
            .iter()
            .any(|p| ordo_store::locks::pattern_matches(p, lock))
        {
            errors.push(format!(
                "{what}: lock {lock:?} matches no pattern in resources.allowed"
            ));
        }
    }
}

fn run_step_errors(ctx: &mut Ctx, what: &str, r: &RunStep, scope: &Scope) {
    let errors = &mut ctx.errors;
    obligation_errors(what, r, errors);
    let mut display: Vec<&str> = r.locks.iter().map(String::as_str).collect();
    display.extend(r.no_gates.as_deref());
    display.extend(r.opens.as_deref());
    display.extend(r.closes.as_deref());
    templates(what, &display, scope.inputs, errors);
    match ctx.config.executors.get(&r.executor) {
        None => errors.push(format!("{what}: executor {:?} is not defined", r.executor)),
        Some(e) if r.tty && e.handoff != Handoff::File => errors.push(format!(
            "{what}: tty steps need a file hand-off executor; {} uses stdin",
            r.executor
        )),
        Some(_) => {}
    }
    match (&r.file, &r.script) {
        (Some(_), Some(_)) | (None, None) => {
            errors.push(format!("{what}: exactly one of file and script"));
        }
        _ => {}
    }
    let text = script_text(r, ctx.scripts);
    if text.trim().is_empty() {
        errors.push(format!("{what}: the script is empty"));
    }
    if text.contains('\0') {
        errors.push(format!("{what}: the script contains NUL"));
    }
    duration(what, "timeout", r.timeout.as_deref(), errors);
    duration(
        what,
        "expected_duration",
        r.expected_duration.as_deref(),
        errors,
    );
    lock_names(what, &r.locks, ctx.config, errors);
    let mut names = BTreeSet::new();
    for g in &r.gates {
        if let Err(e) = ordo_gate::check_contract_gate(g) {
            errors.push(format!("{what}: {e}"));
        }
        if !names.insert(g.name.as_str()) {
            errors.push(format!("{what}: gate {} is declared twice", g.name));
        }
        gate_reference_errors(what, g, scope, errors);
    }
    for (i, p) in r.parsers.iter().enumerate() {
        if !ordo_gate::parsers::is_scriptless(p.parser) {
            parser_script_errors(&format!("{what}: parser {}", i + 1), p, ctx.scripts, errors);
        } else if p.artifact.is_some()
            || p.file.is_some()
            || p.script.is_some()
            || p.timeout.is_some()
        {
            errors.push(format!(
                "{what}: {} reads the step's output: no artifact, file, script or timeout",
                p.parser.as_str()
            ));
        }
        for g in &p.gates {
            if let Err(e) = ordo_gate::check_parser_gate(p.parser, g) {
                errors.push(format!("{what}: {e}"));
            }
            if !names.insert(g.name.as_str()) {
                errors.push(format!("{what}: gate {} is declared twice", g.name));
            }
            gate_reference_errors(what, g, scope, errors);
        }
    }
    let reason = r.no_gates.as_deref().map(str::trim).unwrap_or_default();
    if r.gates.is_empty() && r.parsers.is_empty() && reason.is_empty() {
        errors.push(format!(
            "{what}: a run step needs at least one gate or a no_gates reason"
        ));
    }
    let mut sets = BTreeSet::new();
    for name in &r.sets {
        if !value_name(name) {
            errors.push(format!(
                "{what}: sets: {name:?} must match [a-z][a-z0-9_.]*"
            ));
        }
        if !sets.insert(name.as_str()) {
            errors.push(format!("{what}: sets: {name} is declared twice"));
        }
        let var = var_name(&r.id, name);
        let at = format!("step {} var {name}", r.id);
        if let Some(other) = ctx.vars.insert(var.clone(), at.clone()) {
            errors.push(format!("{what}: {at} and {other} both become {var} (D38)"));
        }
    }
}

/// A parser script (spec 10.7, D45): exactly one of `file` and `script`, not empty, no NUL;
/// a `timeout` that parses.
fn parser_script_errors(
    what: &str,
    p: &ordo_model::pipeline::ParserSpec,
    scripts: &BTreeMap<String, String>,
    errors: &mut Vec<String>,
) {
    if p.file.is_some() == p.script.is_some() {
        errors.push(format!("{what}: exactly one of file and script"));
    }
    let text = parser_script_text(p, scripts);
    if text.trim().is_empty() {
        errors.push(format!("{what}: the script is empty"));
    }
    if text.contains('\0') {
        errors.push(format!("{what}: the script contains NUL"));
    }
    duration(what, "timeout", p.timeout.as_deref(), errors);
}

/// A gate's references (D39) and where it uses a parser set (D78: only as a whole `set` operand).
fn gate_reference_errors(
    what: &str,
    g: &ordo_model::GateSpec,
    scope: &Scope,
    errors: &mut Vec<String>,
) {
    let recorder = Recorder(RefCell::new(Vec::new()));
    if ordo_gate::compare::resolve_gate(g, &recorder).is_none() {
        errors.push(format!("{what}: gate {}: an unterminated ${{", g.name));
    }
    for path in recorder.0.into_inner() {
        if let Some(e) = reference_error(&path, scope) {
            errors.push(format!("{what}: gate {}: {e}", g.name));
        }
    }
    errors.extend(
        set_site_errors(g)
            .into_iter()
            .map(|e| format!("{what}: gate {}: {e}", g.name)),
    );
}

/// D78: a reference to a parser set stands only as a whole `set` operand.
pub fn set_site_errors(g: &ordo_model::GateSpec) -> Vec<String> {
    ordo_gate::reference_sites(g)
        .into_iter()
        .filter(|(path, whole)| {
            let name = path
                .strip_prefix("self.parsed.")
                .or_else(|| path.split_once(".parsed.").map(|(_, n)| n));
            !whole && name.is_some_and(ordo_gate::parsers::is_set_value)
        })
        .map(|(path, _)| {
            format!("${{{path}}} is a parser set: only a whole set operand may reference it (D78)")
        })
        .collect()
}

/// Whether a gate or reference anywhere in the pipeline names `ansible.changed_tasks` of step
/// `id` (spec 10.7: computed only then).
pub fn wants_changed_tasks(p: &Pipeline, id: &str) -> bool {
    let own = format!("steps.{id}.parsed.ansible.changed_tasks");
    let steps = main_steps(p).map(|(_, s)| s).chain(p.finally.iter());
    for step in steps {
        let Some(r) = step.as_run() else { continue };
        let gates = r
            .gates
            .iter()
            .chain(r.parsers.iter().flat_map(|x| &x.gates));
        for g in gates {
            let paths = ordo_gate::refs::paths(g);
            if r.id == id
                && (g.name == "ansible.changed_tasks"
                    || paths
                        .iter()
                        .any(|x| x == "self.parsed.ansible.changed_tasks"))
            {
                return true;
            }
            if paths.contains(&own) {
                return true;
            }
        }
    }
    false
}

fn template_errors(pipe: &Pipeline, errors: &mut Vec<String>) {
    let Ok(mut value) = serde_json::to_value(pipe) else {
        return;
    };
    let blank = |v: &mut serde_json::Value, key: &str| {
        if let Some(o) = v.as_object_mut() {
            o.remove(key);
        }
    };
    for key in ["title", "locks"] {
        blank(&mut value, key);
    }
    let step_lists = ["stages", "finally"];
    for list in step_lists {
        let Some(items) = value.get_mut(list).and_then(|v| v.as_array_mut()) else {
            continue;
        };
        for item in items {
            let steps: Vec<&mut serde_json::Value> = match item.get_mut("steps") {
                Some(serde_json::Value::Array(steps)) => steps.iter_mut().collect(),
                _ => vec![item],
            };
            for step in steps {
                // D64: scripts are never scanned, inline or from a file.
                for key in ["locks", "opens", "closes", "no_gates", "script"] {
                    blank(step, key);
                }
            }
        }
    }
    let text = value.to_string();
    if text.contains("{{") {
        errors.push(
            "{{ is allowed only in title, locks, opens, closes, no_gates and scripts (spec 7.1, D64)"
                .into(),
        );
    }
}

/// A choices command (D36): a defined executor, exactly one of `file` and `script`, a script
/// that is not empty, and a valid `timeout`.
fn choices_command_errors(
    what: &str,
    c: &ordo_model::pipeline::ChoicesCommand,
    config: &ProjectConfig,
    scripts: &BTreeMap<String, String>,
    errors: &mut Vec<String>,
) {
    let what = format!("{what}: choices.command");
    if !config.executors.contains_key(&c.executor) {
        errors.push(format!("{what}: executor {} is not defined", c.executor));
    }
    if c.file.is_some() == c.script.is_some() {
        errors.push(format!("{what}: exactly one of file and script"));
    }
    if let Some(f) = &c.file
        && let Err(e) = check_path(f, true)
    {
        errors.push(format!("{what}: file: {e}"));
    }
    let text = choices_script_text(c, scripts);
    if text.trim().is_empty() {
        errors.push(format!("{what}: the script is empty"));
    }
    if text.contains('\0') {
        errors.push(format!("{what}: the script contains NUL"));
    }
    duration(&what, "timeout", Some(&c.timeout), errors);
}

fn input_errors(
    pipe: &Pipeline,
    config: &ProjectConfig,
    scripts: &BTreeMap<String, String>,
    errors: &mut Vec<String>,
) {
    let mut mangled = BTreeMap::new();
    for (name, spec) in &pipe.inputs {
        let what = format!("inputs.{name}");
        if !value_name(name) {
            errors.push(format!("{what}: names match [a-z][a-z0-9_.]*"));
        }
        if let Some(other) = mangled.insert(input_name(name), name) {
            errors.push(format!(
                "{what}: {name} and {other} both become {}",
                input_name(name)
            ));
        }
        let choice = spec.input_type == InputType::Choice;
        if choice != spec.choices.is_some() {
            errors.push(format!(
                "{what}: choices go with type = \"choice\", and only there"
            ));
        }
        if spec.multi && !choice {
            errors.push(format!("{what}: multi is only for choices"));
        }
        let string = spec.input_type == InputType::String;
        if string != spec.pattern.is_some() {
            errors.push(format!(
                "{what}: pattern is required for type = \"string\", and only there"
            ));
        }
        if let Some(p) = &spec.pattern
            && let Err(e) = Regex::new(p)
        {
            errors.push(format!("{what}: pattern: {e}"));
        }
        let Some(choices) = &spec.choices else {
            continue;
        };
        match (&choices.glob, &choices.command) {
            (Some(g), None) => {
                if let Err(e) = check_path(g, false) {
                    errors.push(format!("{what}: choices.glob: {e}"));
                }
            }
            (None, Some(c)) => choices_command_errors(&what, c, config, scripts, errors),
            _ => errors.push(format!(
                "{what}: exactly one of choices.glob and choices.command"
            )),
        }
    }
}

fn approve_errors(
    what: &str,
    show: &[String],
    visible: &BTreeMap<&str, &RunStep>,
    errors: &mut Vec<String>,
) {
    for item in show {
        let parts = item.rsplit_once('.');
        let ok = parts.is_some_and(|(step, kind)| {
            visible.contains_key(step) && matches!(kind, "gates" | "output" | "infos")
        });
        if !ok {
            errors.push(format!(
                "{what}: show {item:?}: expected <earlier run step>.gates|output|infos (D29)"
            ));
        }
    }
}

fn kind_errors(pipe: &Pipeline, errors: &mut Vec<String>) {
    match pipe.kind {
        PipelineKind::Pipeline => {
            if pipe.for_each.is_some() || pipe.stale_after.is_some() {
                errors.push("for_each and stale_after are only for probes".into());
            }
        }
        PipelineKind::Probe => {
            probe_errors(pipe, errors);
            match &pipe.stale_after {
                None => errors.push("a probe needs stale_after".into()),
                Some(d) => duration("probe", "stale_after", Some(d), errors),
            }
        }
    }
}

/// What a probe may not have (D148): a refresh goes on without a human, reads only as far as its
/// author keeps it to that, and has nothing to fill another input in with.
fn probe_errors(pipe: &Pipeline, errors: &mut Vec<String>) {
    for (_, s) in main_steps(pipe) {
        if let Step::Approve(a) = s {
            errors.push(format!("step {}: a probe has no approve steps", a.id));
        }
    }
    let each = pipe.for_each.as_ref();
    match each.map(|n| pipe.inputs.get(n)) {
        None => {}
        Some(Some(i)) if i.input_type == InputType::Choice && !i.multi => {}
        Some(Some(i)) if i.input_type == InputType::Choice => {
            errors.push("for_each names a multi choice: one value per run is meant".into());
        }
        Some(_) => errors.push("for_each must name a choice input".into()),
    }
    for name in pipe.inputs.keys().filter(|n| Some(*n) != each) {
        errors.push(format!(
            "inputs.{name}: a probe has no input but the one for_each names"
        ));
    }
    let main = main_steps(pipe).map(|(_, s)| s);
    for r in main.chain(&pipe.finally).filter_map(Step::as_run) {
        probe_step_errors(r, errors);
    }
}

fn probe_step_errors(r: &RunStep, errors: &mut Vec<String>) {
    let mut refuse = |why: &str| errors.push(format!("step {}: {why}", r.id));
    if r.tty {
        refuse("a probe has no tty steps");
    }
    if r.when == Some(FinallyWhen::Offer) {
        refuse("a probe has no finally step with when = \"offer\"");
    }
    if r.opens.is_some() || r.closes.is_some() {
        refuse("a probe opens and closes no obligation");
    }
    if r.timeout.is_none() {
        refuse("a step of a probe needs a timeout");
    }
    for (i, p) in r.parsers.iter().enumerate() {
        if p.timeout.is_none() && !ordo_gate::parsers::is_scriptless(p.parser) {
            refuse(&format!(
                "parser {}: a probe's parser script needs a timeout",
                i + 1
            ));
        }
    }
    let gates = r.parsers.iter().flat_map(|p| &p.gates).chain(&r.gates);
    for g in gates.filter(|g| g.is_waivable()) {
        refuse(&format!("gate {}: a probe has no waivable gates", g.name));
    }
}

/// The semantic errors of one pipeline; forbid matches separately.
pub fn check_pipeline(
    config: &ProjectConfig,
    pipe: &Pipeline,
    scripts: &BTreeMap<String, String>,
) -> (Vec<String>, Vec<String>) {
    let mut ctx = Ctx {
        config,
        scripts,
        inputs: pipe.inputs.keys().map(String::as_str).collect(),
        vars: BTreeMap::new(),
        errors: Vec::new(),
    };
    if !ident(&pipe.id) {
        ctx.errors
            .push(format!("id {:?}: ids match [a-z][a-z0-9-]*", pipe.id));
    }
    if pipe.title.trim().is_empty() {
        ctx.errors.push("title is empty".into());
    }
    kind_errors(pipe, &mut ctx.errors);
    input_errors(pipe, config, scripts, &mut ctx.errors);
    template_errors(pipe, &mut ctx.errors);
    lock_names("locks", &pipe.locks, config, &mut ctx.errors);
    let mut display: Vec<&str> = pipe.locks.iter().map(String::as_str).collect();
    display.push(&pipe.title);
    templates("pipeline", &display, &ctx.inputs, &mut ctx.errors);
    if pipe.stages.is_empty() {
        ctx.errors
            .push("a pipeline needs at least one stage".into());
    }
    let mut ids = BTreeSet::new();
    let mut stage_ids = BTreeSet::new();
    let mut visible: BTreeMap<&str, &RunStep> = BTreeMap::new();
    let inputs = ctx.inputs.clone();
    for stage in &pipe.stages {
        if !ident(&stage.id) || !stage_ids.insert(stage.id.as_str()) {
            ctx.errors
                .push(format!("stage {:?}: invalid or repeated id", stage.id));
        }
        if stage.steps.is_empty() {
            ctx.errors.push(format!("stage {}: no steps", stage.id));
        }
        for step in &stage.steps {
            let what = format!("step {}", step.id());
            if !ident(step.id()) || !ids.insert(step.id()) {
                ctx.errors.push(format!("{what}: invalid or repeated id"));
            }
            match step {
                Step::Approve(a) => approve_errors(&what, &a.show, &visible, &mut ctx.errors),
                Step::Run(r) => {
                    if r.when.is_some() {
                        ctx.errors
                            .push(format!("{what}: when is only for finally steps"));
                    }
                    let scope = Scope {
                        inputs: &inputs,
                        visible: &visible,
                        own: r,
                    };
                    run_step_errors(&mut ctx, &what, r, &scope);
                }
            }
            if let Step::Run(r) = step {
                visible.insert(r.id.as_str(), r);
            }
        }
    }
    for step in &pipe.finally {
        let what = format!("finally step {}", step.id());
        if !ident(step.id()) || !ids.insert(step.id()) {
            ctx.errors.push(format!("{what}: invalid or repeated id"));
        }
        let Step::Run(r) = step else {
            ctx.errors
                .push(format!("{what}: finally steps are run steps"));
            continue;
        };
        if r.when.is_none() {
            ctx.errors.push(format!(
                "{what}: when = \"always\" or \"offer\" is required"
            ));
        }
        let scope = Scope {
            inputs: &inputs,
            visible: &visible,
            own: r,
        };
        run_step_errors(&mut ctx, &what, r, &scope);
    }
    artifact_errors(config, pipe, &mut ctx.errors);
    let mut hits = Vec::new();
    let runs = main_steps(pipe)
        .map(|(_, s)| s)
        .chain(pipe.finally.iter())
        .filter_map(Step::as_run);
    for (name, spec) in &pipe.inputs {
        let Some(c) = spec.choices.as_ref().and_then(|c| c.command.as_ref()) else {
            continue;
        };
        for hit in forbid_hits(config, choices_script_text(c, scripts)) {
            hits.push(format!("inputs.{name} choices.command: {hit}"));
        }
    }
    for r in runs {
        for hit in forbid_hits(config, script_text(r, scripts)) {
            hits.push(format!("step {}: {hit}", r.id));
        }
        for (i, p) in r.parsers.iter().enumerate() {
            for hit in forbid_hits(config, parser_script_text(p, scripts)) {
                hits.push(format!("step {} parser {}: {hit}", r.id, i + 1));
            }
        }
    }
    (ctx.errors, hits)
}

/// An artifact as the pipeline declares it.
struct Produced<'a> {
    step: &'a str,
    executor: &'a str,
}

/// Artifacts (spec 11.8, D43, D83): names unique and valid, `ORDO_ARTIFACT_<NAME>` unique,
/// paths in the D32 grammar naming a file, producers on an executor with `[artifacts]`,
/// consumers after their producer (finally steps: any main step) on the producer's executor.
fn artifact_errors(config: &ProjectConfig, pipe: &Pipeline, errors: &mut Vec<String>) {
    let mut produced: BTreeMap<&str, Produced> = BTreeMap::new();
    let mut mangled: BTreeMap<String, &str> = BTreeMap::new();
    let main: Vec<&RunStep> = main_steps(pipe).filter_map(|(_, s)| s.as_run()).collect();
    let finally: Vec<&RunStep> = pipe.finally.iter().filter_map(Step::as_run).collect();
    // Main steps first, in order; finally steps see every main step's artifacts.
    for r in main.iter().chain(&finally) {
        let what = format!("step {}", r.id);
        consume_errors(&what, r, &produced, errors);
        for p in &r.produces {
            let has_root = config
                .executors
                .get(&r.executor)
                .is_some_and(|e| e.artifacts.is_some());
            if !has_root {
                errors.push(format!(
                    "{what}: artifact {}: executor {} has no [artifacts]",
                    p.name, r.executor
                ));
            }
            if !value_name(&p.name) {
                errors.push(format!(
                    "{what}: artifact {:?}: names match [a-z][a-z0-9_.]*",
                    p.name
                ));
            }
            if let Err(e) = check_path(&p.path, false) {
                errors.push(format!("{what}: artifact {}: {e}", p.name));
            } else if p.path.ends_with('/') {
                errors.push(format!("{what}: artifact {}: a path names a file", p.name));
            }
            if let Some(other) = mangled.insert(mangle(&p.name), &p.name) {
                errors.push(format!(
                    "{what}: artifacts {other} and {} both become ORDO_ARTIFACT_{}",
                    p.name,
                    mangle(&p.name)
                ));
            }
            let entry = Produced {
                step: &r.id,
                executor: &r.executor,
            };
            produced.insert(&p.name, entry);
        }
        // A parser names an artifact of its own step or an earlier one, on its executor (D83).
        for (i, p) in r.parsers.iter().enumerate() {
            let Some(name) = &p.artifact else { continue };
            let what = format!("{what}: parser {}", i + 1);
            match produced.get(name.as_str()) {
                None => errors.push(format!(
                    "{what}: artifact {name} is not produced by this or an earlier step"
                )),
                Some(o) if o.executor != r.executor => errors.push(format!(
                    "{what}: artifact {name} lives on executor {} (D83)",
                    o.executor
                )),
                Some(_) => {}
            }
        }
    }
}

fn consume_errors(
    what: &str,
    r: &RunStep,
    produced: &BTreeMap<&str, Produced>,
    errors: &mut Vec<String>,
) {
    for name in &r.consumes {
        let Some(p) = produced.get(name.as_str()) else {
            errors.push(format!(
                "{what}: consumes {name}, which no earlier step produces"
            ));
            continue;
        };
        if p.executor != r.executor {
            errors.push(format!(
                "{what}: consumes {name} from step {}: a consumer uses the producer's executor {} (D83)",
                p.step, p.executor
            ));
        }
    }
}

/// Checks every pipeline of the definitions; errors name the pipeline's file.
pub fn check_definitions(config: &ProjectConfig, defs: &Definitions) -> Result<(), PipelineError> {
    let mut errors = Vec::new();
    let mut hits = Vec::new();
    for loaded in defs.pipelines.values() {
        let (e, h) = check_pipeline(config, &loaded.pipeline, &defs.scripts);
        errors.extend(e.into_iter().map(|e| format!("{}: {e}", loaded.path)));
        hits.extend(h.into_iter().map(|h| format!("{}: {h}", loaded.path)));
    }
    if !errors.is_empty() {
        return Err(PipelineError::Invalid(errors));
    }
    if !hits.is_empty() {
        return Err(PipelineError::Forbidden(hits));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = "schema = 1\nid = \"p\"\nname = \"p\"\n[executors.sh]\nprogram = \"sh\"\nargs = [\"-s\"]\nhandoff = \"stdin\"\ndialect = \"sh\"\nos = \"linux\"\ntarget = \"local\"\n[resources]\nallowed = [\"host:*\"]\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[[policy.forbid]]\npattern = 'sops\\s+-d'\nreason = \"no decryption\"\n[policy.release]\ndefault = \"required\"\n";

    const BASE: &str = r#"schema = 1
id = "demo"
kind = "pipeline"
title = "demo {{ inputs.stack }}"
locks = ["host:{{ inputs.stack }}"]
[inputs.stack]
type = "string"
pattern = '^[a-z]+$'
[[stages]]
id = "pre"
  [[stages.steps]]
  id = "check"
  type = "run"
  executor = "sh"
  script = "ordo_set before x"
  sets = ["before"]
  gates = [{ name = "n", eq = "${inputs.stack}" }]
[[stages]]
id = "gate"
  [[stages.steps]]
  id = "look"
  type = "approve"
  show = ["check.gates", "check.output"]
[[stages]]
id = "real"
  [[stages.steps]]
  id = "apply"
  type = "run"
  executor = "sh"
  script = "true"
  gates = [{ name = "same", eq = "${steps.check.vars.before}" }, { name = "rc", int = { eq = "${steps.check.rc}" } }]
[[finally]]
id = "cleanup"
when = "always"
type = "run"
executor = "sh"
script = "true"
no_gates = "cleanup"
"#;

    fn check(text: &str) -> (Vec<String>, Vec<String>) {
        let config = crate::project_from_toml(PROJECT).unwrap_or_else(|e| panic!("{e}"));
        let pipe = crate::pipeline_from_toml("x.toml", text).unwrap_or_else(|e| panic!("{e}"));
        check_pipeline(&config, &pipe, &BTreeMap::new())
    }

    fn errors(text: &str) -> String {
        check(text).0.join("\n")
    }

    #[test]
    fn a_valid_pipeline_has_no_errors() {
        assert_eq!(check(BASE), (Vec::new(), Vec::new()));
    }

    #[test]
    fn obligation_names_are_checked_at_load_unless_templated_d90() {
        let step = "  script = \"ordo_set before x\"\n";
        let with = |extra: &str| BASE.replace(step, &format!("{step}{extra}"));
        assert_eq!(errors(&with("  opens = \"arm:host.a\"\n")), "");
        assert_eq!(errors(&with("  closes = \"arm:{{ inputs.stack }}\"\n")), "");
        let bad = with("  opens = \"arm host\"\n");
        assert!(
            errors(&bad).contains("obligation \"arm host\" is not a valid name"),
            "{}",
            errors(&bad)
        );
        let unknown = with("  opens = \"arm:{{ inputs.nope }}\"\n");
        assert!(!errors(&unknown).is_empty());
    }

    #[test]
    fn references_follow_d39() {
        let later = BASE.replace("${inputs.stack}", "${steps.apply.gates.same}");
        assert!(
            errors(&later).contains("not an earlier run step"),
            "{}",
            errors(&later)
        );
        let undeclared = BASE.replace("${steps.check.vars.before}", "${steps.check.vars.after}");
        assert!(errors(&undeclared).contains("not in step check's sets"));
        let gate = BASE.replace("${steps.check.rc}", "${steps.check.gates.nope}");
        assert!(errors(&gate).contains("declares no gate nope"));
        let input = BASE.replace("${inputs.stack}", "${inputs.other}");
        assert!(errors(&input).contains("no input"));
        let unknown = BASE.replace("${inputs.stack}", "${env.HOME}");
        assert!(errors(&unknown).contains("D39"));
        let parsed = BASE.replace("${inputs.stack}", "${self.parsed.tf.add}");
        assert!(errors(&parsed).contains("no parser of step check exposes tf.add"));
        let title = BASE.replace("demo {{ inputs.stack }}", "demo {{ inputs.nope }}");
        assert!(errors(&title).contains("not run.id or a declared input"));
        let open = BASE.replace("${inputs.stack}", "${inputs.stack");
        assert!(errors(&open).contains("unterminated"));
        let own = BASE.replace("${inputs.stack}", "${self.vars.before}");
        assert_eq!(errors(&own), "");
    }

    /// The `apply` step with an ansible-recap parser carrying `gates`.
    fn with_recap(gates: &str) -> String {
        BASE.replace(
            "  script = \"true\"\n  gates",
            &format!(
                "  script = \"true\"\n  parsers = [{{ parser = \"ansible-recap\", gates = [{gates}] }}]\n  gates"
            ),
        )
    }

    #[test]
    fn parser_gates_and_parsed_references_follow_d39_and_d78() {
        let ok = with_recap(r#"{ name = "ansible.alpha.failed", int = { eq = 0 } }"#);
        assert_eq!(errors(&ok), "");
        let unknown = with_recap(r#"{ name = "ansible.nope", int = { eq = 0 } }"#);
        assert!(
            errors(&unknown).contains("ansible.nope"),
            "{}",
            errors(&unknown)
        );
        let twice = with_recap(r#"{ name = "same", int = { eq = 0 } }"#);
        assert!(errors(&twice).contains("gate same is declared twice"));
        let set = with_recap(r#"{ name = "ansible.changed_tasks", set = { empty = true } }"#);
        assert_eq!(errors(&set), "");
        let not_set = with_recap(r#"{ name = "ansible.changed_tasks", eq = "x" }"#);
        assert!(!errors(&not_set).is_empty());
        let own = with_recap(
            r#"{ name = "ansible.alpha.ok", int = { eq = "${self.parsed.ansible.alpha.changed}" } }"#,
        );
        assert_eq!(errors(&own), "");
        let in_text = with_recap(
            r#"{ name = "ansible.alpha.ok", eq = "a ${self.parsed.ansible.changed_tasks}" }"#,
        );
        assert!(errors(&in_text).contains("D78"), "{}", errors(&in_text));
        let script = BASE.replace(
            "  script = \"true\"\n  gates",
            "  script = \"true\"\n  parsers = [{ parser = \"terraform-plan\", script = \"x\" }]\n  gates",
        );
        assert_eq!(errors(&script), "");
        let both = script.replace(
            "script = \"x\" }",
            "script = \"x\", file = \".ordo/p.sh\" }",
        );
        assert!(errors(&both).contains("parser 1: exactly one of file and script"));
        let empty = script.replace("script = \"x\" }", "script = \" \", timeout = \"soon\" }");
        let e = errors(&empty);
        assert!(
            e.contains("the script is empty") && e.contains("timeout"),
            "{e}"
        );
        let art = script.replace("script = \"x\" }", "script = \"x\", artifact = \"nope\" }");
        assert!(errors(&art).contains("artifact nope is not produced"));
        let forbidden = script.replace("script = \"x\" }", "script = \"sops -d s\" }");
        assert!(check(&forbidden).1.iter().any(|h| h.contains("parser 1")));
        let extra = BASE.replace(
            "  script = \"true\"\n  gates",
            "  script = \"true\"\n  parsers = [{ parser = \"ansible-recap\", timeout = \"1m\" }]\n  gates",
        );
        assert!(errors(&extra).contains("no artifact, file, script or timeout"));
    }

    #[test]
    fn changed_tasks_is_wanted_only_when_named() {
        let load =
            |t: &str| crate::pipeline_from_toml("x.toml", t).unwrap_or_else(|e| panic!("{e}"));
        let plain = load(&with_recap(
            r#"{ name = "ansible.alpha.failed", int = { eq = 0 } }"#,
        ));
        assert!(!wants_changed_tasks(&plain, "apply"));
        let named = load(&with_recap(
            r#"{ name = "ansible.changed_tasks", set = { empty = true } }"#,
        ));
        assert!(wants_changed_tasks(&named, "apply"));
        assert!(!wants_changed_tasks(&named, "check"));
    }

    #[test]
    fn finally_steps_may_name_any_main_step_and_need_when() {
        let refs = BASE.replace(
            "no_gates = \"cleanup\"",
            "gates = [{ name = \"x\", eq = \"${steps.apply.gates.same}\" }]",
        );
        assert_eq!(errors(&refs), "");
        let without = BASE.replace("when = \"always\"\n", "");
        assert!(errors(&without).contains("when = \"always\" or \"offer\" is required"));
        let main = BASE.replace(
            "  id = \"apply\"\n",
            "  id = \"apply\"\n  when = \"offer\"\n",
        );
        assert!(errors(&main).contains("only for finally steps"));
    }

    #[test]
    fn declared_vars_must_not_collide_after_mangling() {
        let two = BASE
            .replace("id = \"check\"", "id = \"a-b\"")
            .replace("steps.check.", "steps.a-b.")
            .replace("show = [\"check.gates\", \"check.output\"]", "show = []")
            .replace(
                "  id = \"apply\"\n  type = \"run\"\n",
                "  id = \"apply\"\n  type = \"run\"\n  sets = [\"x\"]\n",
            )
            .replace("sets = [\"before\"]", "sets = [\"c\"]")
            .replace("vars.before", "vars.c")
            .replace("id = \"apply\"", "id = \"a\"")
            .replace("sets = [\"x\"]", "sets = [\"b.c\"]");
        assert!(
            errors(&two).contains("both become ORDO_VAR_A_B_C"),
            "{}",
            errors(&two)
        );
    }

    #[test]
    fn approve_steps_show_earlier_run_steps_only() {
        let later = BASE.replace("\"check.output\"", "\"apply.output\"");
        assert!(errors(&later).contains("D29"));
        let kind = BASE.replace("\"check.output\"", "\"check.stderr\"");
        assert!(errors(&kind).contains("D29"));
    }

    #[test]
    fn templating_outside_display_fields_and_p1b_features_are_refused() {
        let script = BASE.replace(
            "script = \"true\"\n  gates",
            "script = \"echo '{{ run.id }}'\"\n  gates",
        );
        assert!(
            !errors(&script).contains("{{ is allowed only"),
            "D64: an inline script may contain {{{{"
        );
        let executor = BASE.replacen("executor = \"sh\"", "executor = \"{{ inputs.stack }}\"", 1);
        assert!(errors(&executor).contains("{{ is allowed only"));
        let artifacts = BASE.replace(
            "  script = \"true\"\n  gates",
            "  script = \"true\"\n  produces = [{ name = \"p\", path = \"p.bin\" }]\n  gates",
        );
        assert!(errors(&artifacts).contains("executor sh has no [artifacts]"));
        let multi = BASE.replace(
            "type = \"string\"\npattern = '^[a-z]+$'",
            "type = \"choice\"\nchoices.glob = \"x/*/\"\nmulti = true",
        );
        assert!(!errors(&multi).contains("multi"), "{}", errors(&multi));
    }

    fn check_with_root(text: &str) -> String {
        let project = format!(
            "{PROJECT}[executors.sh.artifacts]\nroot = '/r'\nconsole_root = '/r'\n[executors.other]\nprogram = \"sh\"\nhandoff = \"stdin\"\ndialect = \"sh\"\nos = \"linux\"\ntarget = \"local\"\n"
        );
        let config = crate::project_from_toml(&project).unwrap_or_else(|e| panic!("{e}"));
        let pipe = crate::pipeline_from_toml("x.toml", text).unwrap_or_else(|e| panic!("{e}"));
        check_pipeline(&config, &pipe, &BTreeMap::new())
            .0
            .join("\n")
    }

    #[test]
    fn artifacts_follow_d43_and_d83() {
        let produce = |decl: &str| {
            BASE.replace(
                "  id = \"check\"\n  type = \"run\"\n",
                &format!("  id = \"check\"\n  type = \"run\"\n  produces = [{decl}]\n"),
            )
        };
        let consume = |text: String, step: &str, list: &str| {
            text.replace(
                &format!("  id = \"{step}\"\n  type = \"run\"\n"),
                &format!("  id = \"{step}\"\n  type = \"run\"\n  consumes = [{list}]\n"),
            )
        };
        let ok = consume(
            produce(r#"{ name = "plan", path = "tf/plan.bin", sensitive = true }"#),
            "apply",
            r#""plan""#,
        );
        assert_eq!(check_with_root(&ok), "");
        let path = produce(r#"{ name = "plan", path = "../plan.bin" }"#);
        assert!(
            check_with_root(&path).contains("artifact plan"),
            "{}",
            check_with_root(&path)
        );
        let dir = produce(r#"{ name = "plan", path = "tf/" }"#);
        assert!(check_with_root(&dir).contains("a path names a file"));
        let twice = produce(r#"{ name = "a.b", path = "x" }, { name = "a_b", path = "y" }"#);
        assert!(check_with_root(&twice).contains("both become ORDO_ARTIFACT_A_B"));
        let unknown = consume(BASE.to_owned(), "apply", r#""nope""#);
        assert!(check_with_root(&unknown).contains("which no earlier step produces"));
        let early = consume(
            produce(r#"{ name = "plan", path = "p" }"#),
            "check",
            r#""plan""#,
        );
        assert!(check_with_root(&early).contains("which no earlier step produces"));
        let other = consume(
            produce(r#"{ name = "plan", path = "p" }"#),
            "apply",
            r#""plan""#,
        )
        .replace(
            "  executor = \"sh\"\n  script = \"true\"\n  gates",
            "  executor = \"other\"\n  script = \"true\"\n  gates",
        );
        assert!(
            check_with_root(&other).contains("(D83)"),
            "{}",
            check_with_root(&other)
        );
        let finally = produce(r#"{ name = "plan", path = "p" }"#).replace(
            "when = \"always\"\n",
            "when = \"always\"\nconsumes = [\"plan\"]\n",
        );
        assert_eq!(check_with_root(&finally), "");
    }

    #[test]
    fn inputs_rules_and_probes_are_checked() {
        let no_pattern = BASE.replace("pattern = '^[a-z]+$'\n", "");
        assert!(errors(&no_pattern).contains("pattern is required"));
        let probe = BASE.replace("kind = \"pipeline\"", "kind = \"probe\"");
        let e = errors(&probe);
        assert!(
            e.contains("no approve steps") && e.contains("stale_after"),
            "{e}"
        );
    }

    /// A probe with all that one may have (D148).
    const PROBE: &str = r#"schema = 1
id = "disk"
kind = "probe"
title = "disk of {{ inputs.host }}"
stale_after = "6h"
for_each = "host"
locks = ["host:{{ inputs.host }}"]
[inputs.host]
type = "choice"
choices.glob = ".ordo/hosts/*"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "look"
  type = "run"
  executor = "sh"
  locks = ["host:x"]
  script = "ordo_set seen x"
  timeout = "30s"
  sets = ["seen"]
  parsers = [{ parser = "ansible-recap" }]
  gates = [{ name = "free", int = { ge = 10 } }]
[[finally]]
id = "tidy"
when = "always"
type = "run"
executor = "sh"
script = "true"
timeout = "30s"
no_gates = "cleanup"
"#;

    #[test]
    fn a_probe_that_would_need_a_human_or_an_input_is_refused_d148() {
        assert_eq!(check(PROBE), (Vec::new(), Vec::new()));
        let step = "  timeout = \"30s\"\n  sets";
        let more = |extra: &str| (step, format!("  {extra}\n{step}"));
        let approve = "[[stages.steps]]\n  id = \"ok\"\n  type = \"approve\"\n  show = []\n";
        let input = "[inputs.more]\ntype = \"bool\"\n[[stages]]";
        let offer = "when = \"offer\"".to_owned();
        for ((from, to), why) in [
            (
                ("[[finally]]", format!("{approve}[[finally]]")),
                "step ok: a probe has no approve steps",
            ),
            (more("tty = true"), "step look: a probe has no tty steps"),
            (
                ("{ ge = 10 }", "{ ge = 10 }, waivable = true".into()),
                "step look: gate free: a probe has no waivable gates",
            ),
            (
                ("when = \"always\"", offer),
                "step tidy: a probe has no finally step with when = \"offer\"",
            ),
            (
                more("opens = \"arm\""),
                "step look: a probe opens and closes no obligation",
            ),
            (
                more("closes = \"arm\""),
                "step look: a probe opens and closes no obligation",
            ),
            (
                ("type = \"choice\"", "type = \"choice\"\nmulti = true".into()),
                "for_each names a multi choice",
            ),
            (
                ("[[stages]]", input.into()),
                "inputs.more: a probe has no input but the one for_each names",
            ),
            (
                ("for_each = \"host\"\n", String::new()),
                "inputs.host: a probe has no input but the one for_each names",
            ),
            (
                (step, "  sets".into()),
                "step look: a step of a probe needs a timeout",
            ),
            (
                (
                    "timeout = \"30s\"\nno_gates",
                    "no_gates".into(),
                ),
                "step tidy: a step of a probe needs a timeout",
            ),
            (
                (
                    "{ parser = \"ansible-recap\" }",
                    "{ parser = \"terraform-plan\", artifact = \"plan\", script = \"x\" }".into(),
                ),
                "step look: parser 1: a probe's parser script needs a timeout",
            ),
            (
                (
                    "{ parser = \"ansible-recap\" }",
                    "{ parser = \"ansible-recap\", gates = [{ name = \"ansible.a.failed\", int = { eq = 0 }, waivable = true }] }".into(),
                ),
                "step look: gate ansible.a.failed: a probe has no waivable gates",
            ),
            (
                ("stale_after = \"6h\"\n", String::new()),
                "a probe needs stale_after",
            ),
        ] {
            assert_eq!(PROBE.matches(from).count(), 1, "{from}");
            let e = errors(&PROBE.replace(from, &to));
            assert!(e.contains(why), "{why}: {e}");
        }
    }

    #[test]
    fn an_unparseable_expected_duration_is_a_load_error_not_a_zero_window() {
        let step = "  script = \"true\"\n  gates";
        let ok = BASE.replace(
            step,
            "  script = \"true\"\n  expected_duration = \"10m\"\n  gates",
        );
        assert_eq!(errors(&ok), "");
        for bad in ["soon", "0m", "10", "-5m", "1d"] {
            let text = BASE.replace(
                step,
                &format!("  script = \"true\"\n  expected_duration = \"{bad}\"\n  gates"),
            );
            assert!(
                errors(&text).contains("expected_duration"),
                "{bad}: {}",
                errors(&text)
            );
        }
    }

    #[test]
    fn a_forbidden_script_is_a_policy_hit_not_an_error() {
        let bad = BASE.replace(
            "script = \"true\"\n  gates",
            "script = \"sops -d x\"\n  gates",
        );
        let (e, hits) = check(&bad);
        assert!(e.is_empty(), "{e:?}");
        assert_eq!(hits.len(), 1, "{hits:?}");
    }
}
