//! The `ordo` binary: agent commands (submit and read) and operator commands (approve, release,
//! prune). Every command carries its agent mode in `after_help` (spec section 13.1).

mod agent;
mod approve;
mod ctx;
mod exit;
mod runs;
mod term;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use exit::{CmdResult, Exit, Fail};

/// ordo: local pipelines and approved blocks. Agents submit and read; the human approves and
/// runs.
#[derive(Parser)]
#[command(name = "ordo", version, about)]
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
}

#[derive(Subcommand)]
enum Command {
    /// Print a JSON Schema, or regenerate schema/v1 with --write.
    #[command(after_help = "Agent: safe")]
    Schema {
        /// project, record or submission; all of them with --write and no name.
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
        /// The submission file, or - for stdin.
        file: String,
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
    /// Take a queued submission, show it, and run it here once the human types its hash.
    #[command(after_help = "Agent: interactive")]
    Approve {
        /// The submission id; without it, choose from the queue.
        id: Option<String>,
    },
    /// Release a run's full record to the agent.
    #[command(after_help = "Agent: interactive")]
    Release {
        /// The run id.
        run: String,
    },
    /// Offer runs past [retention] for deletion.
    #[command(after_help = "Agent: interactive")]
    Prune,
}

fn main() -> ExitCode {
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
        Command::Validate { file } => agent::validate(project, &file),
        Command::Submit(Submit::Block { file, json }) => agent::submit_block(project, &file, json),
        Command::Withdraw { id } => agent::withdraw(project, &id),
        Command::Approve { id } => approve::approve(project, id.as_deref()),
        Command::Release { run } => approve::release(project, &run),
        Command::Prune => approve::prune(project),
    };
    match result {
        Ok(exit) => exit.into(),
        Err(fail) => {
            eprintln!("ordo: {}", fail.message);
            fail.exit.into()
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
                "name a schema (project, record, submission) or pass --write",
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
        println!("wrote {}", path.display());
    }
    Ok(Exit::Ok)
}
