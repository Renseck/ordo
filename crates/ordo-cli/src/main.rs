//! The `ordo` binary: agent commands (submit and read) and operator commands (approve, release,
//! prune). Every command carries its agent mode in `after_help` (spec section 13.1).

mod exit;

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
    #[command(subcommand)]
    command: Command,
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
    let result = match cli.command {
        Command::Schema { name, write } => schema(name.as_deref(), write),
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
