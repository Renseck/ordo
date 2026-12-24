//! 4 Pipelines (spec 17.3): every pipeline as its definition has it, and its start. A start goes
//! through the input form, the choices and the approval of `ordo start`; nothing is decided here.

use std::sync::Arc;

use clap::ArgMatches;
use ordo_exec::visible::field;
use ordo_model::facts::{InputFacts, PipelineFacts};
use ordo_model::pipeline::{FinallyWhen, Pipeline, PipelineKind, RunStep, Step};
use ordo_model::project::ReleaseMode;
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::board::{Act, Board, Lines, Look, Tabbed};
use crate::items::{Item, Items};
use crate::list::{Cell, Column};
use crate::read::{Defined, Definitions};
use crate::theme::Theme;

/// The tab as the human left it.
#[derive(Default)]
pub(crate) struct PipelinesTab {
    items: Items,
    /// What the entries were made of.
    of: Option<Arc<Defined>>,
    /// Why there are none.
    error: Option<String>,
}

const COLUMNS: [Column; 4] = [
    Column {
        title: "pipeline",
        width: Some(28),
    },
    Column {
        title: "kind",
        width: Some(10),
    },
    Column {
        title: "inputs",
        width: Some(34),
    },
    Column {
        title: "title",
        width: None,
    },
];

const NEEDS_REF: &str = "needs definitions ref";

impl PipelinesTab {
    pub(crate) fn update(&mut self, defined: Option<&Arc<Defined>>) {
        let Some(defined) = defined else {
            self.of = None;
            self.items.unread();
            return;
        };
        if self.of.as_ref().is_some_and(|of| Arc::ptr_eq(of, defined)) {
            self.items.describe();
            return;
        }
        self.of = Some(Arc::clone(defined));
        let read = defined.read.as_ref();
        let list = read.and_then(|d| d.pipelines.as_ref().map(|p| (d, p)));
        self.error = list.as_ref().err().map(|f| told(f));
        let list = list.map(|(d, p)| p.pipelines.iter().map(|p| item(d, p)).collect());
        self.items.set(list.unwrap_or_default());
    }

    /// What was typed and is not a pipeline.
    pub(crate) fn missing(&mut self) -> Option<String> {
        self.items.missing()
    }
}

/// A failure with its exit code.
pub(crate) fn told(f: &ordo_operator::Fail) -> String {
    format!("exit {}: {}", f.exit.code(), f.message)
}

impl Tabbed for PipelinesTab {
    fn board(&mut self) -> &mut Board {
        &mut self.items.board
    }

    fn select(&mut self, id: &str) -> bool {
        self.items.select(id)
    }

    /// The form asks for every value; one typed in the palette is told, never dropped in silence.
    fn given(&mut self, args: &ArgMatches) -> Result<Option<Act>, String> {
        match args.try_get_many::<String>("inputs") {
            Ok(Some(_)) => {
                Err("Enter starts it; type the values of --input in its form".to_owned())
            }
            _ => Ok(None),
        }
    }

    fn enter(&self) -> Option<Act> {
        self.items.selected().map(|i| Act::Start(i.id.clone()))
    }

    fn key(&mut self, key: char) -> Option<Option<Act>> {
        if key != 'J' {
            return None;
        }
        let list = self.of.as_ref()?.read.as_ref().ok();
        let list = list.and_then(|d| d.pipelines.as_ref().ok());
        Some(Some(match list {
            Some(list) => {
                let json = serde_json::to_value(list).unwrap_or_default();
                Act::Read("ordo pipelines --json".to_owned(), json.to_string())
            }
            None => Act::Say(self.error.clone().unwrap_or_default()),
        }))
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let n = self.items.board.list.len();
        let title = match self.error {
            Some(_) => "Pipelines: CANNOT BE READ".to_owned(),
            None => format!("Pipelines: {n}"),
        };
        let look = Look {
            title,
            columns: &COLUMNS,
            empty: match (&self.error, &self.of) {
                (Some(why), _) => why,
                (None, None) => "the definitions are being read",
                (None, Some(_)) => "the project defines no pipeline",
            },
            entry: "Pipeline",
        };
        self.items.board.draw(f, area, look, theme);
    }
}

fn item(of: &Definitions, p: &PipelineFacts) -> Item {
    let inputs: Vec<&str> = p.inputs.iter().map(|i| i.name.as_str()).collect();
    let inputs = match inputs.is_empty() {
        true => "none".to_owned(),
        false => inputs.join(", "),
    };
    let mark = match p.needs_definitions_ref {
        true => format!("({NEEDS_REF}) "),
        false => String::new(),
    };
    Item {
        id: p.id.clone(),
        part: "",
        cells: vec![
            Cell::Text(p.id.clone()),
            Cell::Text(kind(p.kind).to_owned()),
            Cell::Text(inputs),
            Cell::Text(format!("{mark}{}", p.title)),
        ],
        text: describe(of, p),
    }
}

fn kind(kind: PipelineKind) -> &'static str {
    match kind {
        PipelineKind::Pipeline => "pipeline",
        PipelineKind::Probe => "probe",
    }
}

fn describe(of: &Definitions, p: &PipelineFacts) -> String {
    let mut out = Lines::default();
    out.add("title", &p.title);
    out.add("kind", kind(p.kind));
    out.add("file", &p.path);
    if p.needs_definitions_ref {
        let why = "a choices command runs only from a definitions ref, and the project has none";
        let end = "a start ends with exit 11, policy-definitions";
        out.add("REFUSED", &format!("{NEEDS_REF}: {why}; {end}"));
    }
    let Some(whole) = of.whole.iter().find(|w| w.id == p.id) else {
        return out.0;
    };
    let (release, from) = match whole.release {
        Some(r) => (r, "the pipeline's own"),
        None => (of.config.policy.release.default, "the project's default"),
    };
    let release = match release {
        ReleaseMode::Required => "required",
        ReleaseMode::None => "none",
    };
    out.add("release", &format!("{release}   ({from})"));
    out.add("locks", &or_none(&whole.locks));
    if p.inputs.is_empty() {
        out.add("inputs", "none");
    }
    for i in &p.inputs {
        out.add("input", &input(i, whole));
    }
    for stage in &whole.stages {
        out.head(&format!("stage {}", field(&stage.id)));
        for s in &stage.steps {
            step(&mut out, s);
        }
    }
    if !whole.finally.is_empty() {
        out.head("finally");
    }
    for s in &whole.finally {
        step(&mut out, s);
    }
    out.0
}

pub(crate) fn or_none(list: &[String]) -> String {
    match list.is_empty() {
        true => "none".to_owned(),
        false => list.join(", "),
    }
}

fn input(i: &InputFacts, whole: &Pipeline) -> String {
    let mut out = format!("{}: {}", i.name, i.input_type.as_str());
    if i.multi {
        out.push_str(", several values");
    }
    if let Some(pattern) = &i.pattern {
        out.push_str(&format!(", pattern {pattern}"));
    }
    if let Some(choices) = &i.choices {
        out.push_str(&format!(" [{}]", choices.join(", ")));
    }
    let spec = whole.inputs.get(&i.name).and_then(|s| s.choices.as_ref());
    if let Some(command) = spec.and_then(|c| c.command.as_ref()) {
        let what = "values from a command that the form offers to run";
        out.push_str(&format!(", {what} on {}", command.executor));
    }
    out
}

fn step(out: &mut Lines, step: &Step) {
    match step {
        Step::Run(run) => out.add(&format!("  {}", field(&run.id)), &describe_run(run)),
        Step::Approve(a) => out.add(&format!("  {}", field(&a.id)), "approve: waits for you"),
    }
}

fn describe_run(r: &RunStep) -> String {
    let gates = r.gates.len() + r.parsers.iter().map(|p| p.gates.len()).sum::<usize>();
    let mut out = vec![format!("run on {}", r.executor)];
    match r.when {
        Some(FinallyWhen::Always) => out.push("always".to_owned()),
        Some(FinallyWhen::Offer) => out.push("offered after a failure".to_owned()),
        None => {}
    }
    out.push(match (&r.no_gates, gates) {
        (Some(why), 0) => format!("no gates: {why}"),
        (_, 1) => "1 gate".to_owned(),
        (_, n) => format!("{n} gates"),
    });
    if r.tty {
        out.push("tty".to_owned());
    }
    if let Some(t) = &r.timeout {
        out.push(format!("timeout {t}"));
    }
    if !r.locks.is_empty() {
        out.push(format!("locks {}", r.locks.join(" ")));
    }
    if !r.produces.is_empty() {
        let names = r.produces.iter().map(|p| match p.sensitive {
            true => format!("{} (sensitive)", p.name),
            false => p.name.clone(),
        });
        out.push(format!("produces {}", names.collect::<Vec<_>>().join(" ")));
    }
    if !r.consumes.is_empty() {
        out.push(format!("consumes {}", r.consumes.join(" ")));
    }
    if let Some(name) = &r.opens {
        out.push(format!("opens {name}"));
    }
    if let Some(name) = &r.closes {
        out.push(format!("closes {name}"));
    }
    out.join(", ")
}
