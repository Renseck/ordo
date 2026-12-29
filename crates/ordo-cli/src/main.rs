//! The `ordo` binary: agent commands (submit and read) and operator commands (approve, release,
//! prune). Every command carries its agent mode in `after_help` (spec section 13.1).

mod agent;
mod cancel;
mod claude;
mod line;
mod out;
#[cfg(test)]
mod parity;
mod probes;
mod read;
mod term;

use crate::out::{note, say};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

pub(crate) use ordo_operator::ctx;
pub(crate) use ordo_store::exit;

use exit::{CmdResult, Exit, Fail};

/// ordo: local pipelines and approved blocks. Agents submit and read; the human approves and
/// runs.
#[derive(Parser)]
#[command(name = "ordo", version, about, disable_help_subcommand = true)]
struct Cli {
    /// The definitions tree (the directory holding .ordo/project.toml); default: the first one
    /// at or above the current directory.
    #[arg(long, global = true)]
    project: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Submit {
    /// Submit an ad-hoc block (JSON, spec 7.3) for the human to approve; prints its id.
    #[command(after_help = "Agent: safe")]
    Block {
        /// The submission file, or - for stdin.
        file: String,
        /// Print {"schema":1,"id":...}.
        #[arg(long)]
        json: bool,
    },
    /// Queue a pipeline start request (spec 7.4); inputs not given are asked for when the human
    /// takes it; prints its id.
    #[command(after_help = "Agent: safe")]
    Pipeline {
        /// The pipeline id.
        id: String,
        /// An input value, <name>=<value>; repeat for more.
        #[arg(long = "input")]
        inputs: Vec<String>,
        /// Where the request comes from; shown at approval and recorded.
        #[arg(long)]
        context: Option<String>,
        /// Print {"schema":1,"id":...}.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum Claude {
    /// Answer a hook of ordo's plugin; Claude Code runs it, with the event on stdin. It always exits 0.
    #[command(after_help = "Agent: safe")]
    Hook {
        /// session-start or skill-nudge.
        hook: String,
    },
    /// Print the lines that ordo's plugin adds at the start of a Claude Code session.
    #[command(after_help = "Agent: safe")]
    Context,
    /// Write the generated files of ordo's Claude Code plugin. Works only at the top of a clone of
    /// ordo.
    #[command(after_help = "Agent: safe")]
    Plugin {
        /// Write nothing; name the files that differ (exit 1).
        #[arg(long)]
        check: bool,
    },
}

#[derive(Subcommand)]
enum Command {
    /// Print a JSON Schema, or regenerate schema/v1 with --write.
    #[command(after_help = "Agent: safe")]
    Schema {
        /// pipeline, project, record or submission; all of them with --write and no name.
        name: Option<String>,
        /// Write schema/v1/<name>.json under the current directory instead of printing.
        #[arg(long)]
        write: bool,
    },
    /// List the project's executors.
    #[command(after_help = "Agent: safe")]
    Executors {
        /// JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Check a block submission against the project without queueing it.
    #[command(after_help = "Agent: safe")]
    Validate {
        /// The file (a block or start request, a pipeline, a project config), or - for stdin.
        file: String,
        /// What it is, instead of the detection (D53): block, start, pipeline or project.
        #[arg(long)]
        kind: Option<String>,
    },
    /// List the project's pipelines with their inputs and discovered choices.
    #[command(after_help = "Agent: safe")]
    Pipelines {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Queue a submission for the human.
    #[command(subcommand, after_help = "Agent: safe")]
    Submit(Submit),
    /// Withdraw a queued submission the operator client has not taken yet.
    #[command(after_help = "Agent: safe")]
    Withdraw {
        /// The submission id.
        id: String,
    },
    /// Wait for a submission or run to end (or be released).
    #[command(after_help = "Agent: safe")]
    Wait {
        /// A submission or run id.
        id: String,
        /// terminal (default) or released.
        #[arg(long, default_value = "terminal")]
        until: String,
        /// Give up after this long: <int>(s|m|h); exit 6.
        #[arg(long)]
        timeout: Option<String>,
        /// JSON output.
        #[arg(long)]
        json: bool,
    },
    /// The project's queue and active runs, one submission or run, or the probes.
    #[command(after_help = "Agent: safe")]
    Status {
        /// A submission or run id.
        id: Option<String>,
        /// The newest result of every probe, and why it is stale when it is.
        #[arg(long, conflicts_with = "id")]
        probes: bool,
        /// JSON output.
        #[arg(long)]
        json: bool,
    },
    /// List runs, newest first.
    #[command(after_help = "Agent: safe")]
    Runs {
        /// Only runs in this state.
        #[arg(long)]
        state: Option<String>,
        /// At most this many.
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Show a run's record (output and values only after release), or a queued submission as submitted.
    #[command(after_help = "Agent: safe")]
    Show {
        /// A submission or run id.
        id: String,
        /// The record as JSON.
        #[arg(long)]
        json: bool,
        /// Append the normalised output (exit 8 before release).
        #[arg(long)]
        output: bool,
    },
    /// Print a step's stored output (exit 8 before release).
    #[command(after_help = "Agent: safe")]
    Log {
        /// A submission or run id.
        id: String,
        /// The step number.
        #[arg(long, default_value_t = 1)]
        step: u32,
        /// out, err or merged.
        #[arg(long, default_value = "out")]
        stream: String,
        /// Normalised text (default).
        #[arg(long, conflicts_with = "raw")]
        text: bool,
        /// The stored bytes.
        #[arg(long)]
        raw: bool,
        /// Only the last N lines.
        #[arg(long)]
        tail: Option<usize>,
    },
    /// What this ordo sees: state dir, mode, project, shells, operator client.
    #[command(after_help = "Agent: safe")]
    Doctor {
        /// JSON output.
        #[arg(long)]
        json: bool,
    },
    /// ordo's Claude Code plugin: what it says, and its generated files.
    #[command(subcommand, after_help = "Agent: safe")]
    Claude(Claude),
    /// Help on a topic: exit-codes, or a command's help with `ordo <command> --help`.
    #[command(after_help = "Agent: safe")]
    Help {
        /// The topic: exit-codes.
        topic: Option<String>,
    },
    /// Take a queued submission, show it, and run it here once the human types its hash.
    #[command(after_help = "Agent: interactive")]
    Approve {
        /// The submission id; without it, choose from the queue.
        id: Option<String>,
    },
    /// Start a pipeline here: asks for missing inputs, shows the approval document, runs it once
    /// the human types its hash.
    #[command(after_help = "Agent: interactive")]
    Start {
        /// The pipeline id.
        pipeline: String,
        /// An input value, <name>=<value>; repeat for more.
        #[arg(long = "input")]
        inputs: Vec<String>,
    },
    /// Refresh the probes: shows every run in one document, and runs them one after another once the
    /// human types its hash.
    #[command(after_help = "Agent: interactive")]
    Refresh {
        /// The probes; without one, all of them.
        probes: Vec<String>,
    },
    /// Release a run's full record to the agent.
    #[command(after_help = "Agent: interactive")]
    Release {
        /// The run id.
        run: String,
    },
    /// Ask the operator client that runs a run to cancel it, and wait for the run to end.
    #[command(after_help = "Agent: interactive")]
    Cancel {
        /// A run id, or the submission it was taken from.
        id: String,
        /// Stop waiting after this long: <int>(s|m|h); exit 6. The request stays.
        #[arg(long)]
        timeout: Option<String>,
    },
    /// Offer runs past [retention] for deletion; runs named by an open obligation are kept.
    #[command(after_help = "Agent: interactive")]
    Prune,
    /// The operator client as a full-screen console: the queue, approvals, runs and records.
    ///
    /// Everything the other commands do has a place in it; `:` takes them as they are typed here. It
    /// needs a terminal of 100x30 or more.
    #[command(after_help = "Agent: interactive")]
    Console,
    /// Dismiss an open obligation with a note.
    #[command(after_help = "Agent: interactive")]
    Dismiss {
        /// The obligation name.
        name: String,
    },
}

fn main() -> ExitCode {
    // Before clap: its exit code 2 for an argument it does not know would refuse a call.
    if let Some(hook) = claude::hook::asked(std::env::args_os().skip(1)) {
        return claude::hook::run(&hook);
    }
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            let usage = e.use_stderr();
            return if usage { Exit::Usage } else { Exit::Ok }.into();
        }
    };
    let project = cli.project.as_deref();
    let result = match cli.command {
        Command::Schema { name, write } => schema(name.as_deref(), write),
        Command::Executors { json } => agent::executors(project, json),
        Command::Validate { file, kind } => agent::validate(project, &file, kind.as_deref()),
        Command::Pipelines { json } => agent::pipelines(project, json),
        Command::Submit(Submit::Block { file, json }) => agent::submit_block(project, &file, json),
        Command::Submit(Submit::Pipeline {
            id,
            inputs,
            context,
            json,
        }) => agent::submit_pipeline(project, &id, &inputs, context.as_deref(), json),
        Command::Withdraw { id } => agent::withdraw(project, &id),
        Command::Wait {
            id,
            until,
            timeout,
            json,
        } => read::wait(project, &id, &until, timeout.as_deref(), json),
        Command::Status {
            probes: true, json, ..
        } => probes::status(project, json),
        Command::Status { id, json, .. } => read::status(project, id.as_deref(), json),
        Command::Runs { state, limit, json } => read::list(project, state.as_deref(), limit, json),
        Command::Show { id, json, output } => read::show(project, &id, json, output),
        Command::Log {
            id,
            step,
            stream,
            text: _,
            raw,
            tail,
        } => read::log(project, &id, step, &stream, raw, tail),
        Command::Doctor { json } => read::doctor(project, json),
        Command::Claude(Claude::Hook { hook }) => return claude::hook::run(&hook),
        Command::Claude(Claude::Context) => claude::context(),
        Command::Claude(Claude::Plugin { check }) => claude::plugin(check),
        Command::Help { topic } => help(topic.as_deref()),
        Command::Approve { id } => line::approve(project, id.as_deref()),
        Command::Start { pipeline, inputs } => line::start(project, &pipeline, &inputs),
        Command::Refresh { probes } => line::refresh(project, &probes),
        Command::Release { run } => line::release(project, &run),
        Command::Cancel { id, timeout } => line::cancel(project, &id, timeout.as_deref()),
        Command::Prune => line::prune(project),
        Command::Dismiss { name } => line::dismiss(project, &name),
        Command::Console => line::console(project),
    };
    match result {
        Ok(exit) => exit.into(),
        Err(fail) => {
            note!("ordo: {}", fail.message);
            fail.exit.into()
        }
    }
}

/// `ordo help [exit-codes]`.
fn help(topic: Option<&str>) -> CmdResult {
    match topic {
        Some("exit-codes") => {
            for (exit, meaning) in Exit::TABLE {
                say!("{:>3}  {meaning}", exit.code());
            }
            say!("{}", Exit::GAPS);
            Ok(Exit::Ok)
        }
        Some(other) => Err(Fail::new(
            Exit::Usage,
            format!("no help topic {other:?}; topics: exit-codes; commands: ordo <command> --help"),
        )),
        None => {
            use clap::CommandFactory;
            let _ = Cli::command().print_long_help();
            Ok(Exit::Ok)
        }
    }
}

/// `ordo schema [<name>] [--write]`.
fn schema(name: Option<&str>, write: bool) -> CmdResult {
    let names: Vec<&str> = match name {
        Some(n) => vec![n],
        None if write => ordo_model::SCHEMA_NAMES.to_vec(),
        None => {
            return Err(Fail::new(
                Exit::Usage,
                "name a schema (pipeline, project, record, submission) or pass --write",
            ));
        }
    };
    for n in &names {
        let Some(text) = ordo_model::schema_json(n) else {
            let known = ordo_model::SCHEMA_NAMES.join(", ");
            return Err(Fail::new(
                Exit::NotFound,
                format!("no schema {n:?}; known: {known}"),
            ));
        };
        if !write {
            print!("{text}");
            let _ = std::io::stdout().flush();
            continue;
        }
        let dir = PathBuf::from("schema").join("v1");
        let path = dir.join(format!("{n}.json"));
        std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(&path, text))
            .map_err(|e| Fail::new(Exit::Internal, format!("{}: {e}", path.display())))?;
        say!("wrote {}", path.display());
    }
    Ok(Exit::Ok)
}
