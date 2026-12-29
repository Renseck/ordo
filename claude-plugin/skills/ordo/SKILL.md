---
name: ordo
description: Use in a project with .ordo/project.toml when the human must run something (a command on a host, a deploy, a check, a pipeline), when an ordo submission or run id has to be followed or reported, and when writing a plan whose steps the human runs in a terminal.
---

# ordo

ordo runs pipelines and ad-hoc blocks for the human. You prepare and submit them, and you read the results. The human
approves each run in the operator client (`ordo console` or `ordo approve`), and it runs there. The project's own
instructions win over this skill where they conflict.

## The flow

1. `ordo pipelines` and `ordo executors`: what this project has. A pipeline that does the job goes before a block.
2. `ordo validate <file|->`: checks a submission without queueing it.
3. `ordo submit pipeline <id> --input <name>=<value>` or `ordo submit block <file|->`: queues it and prints its id.
4. Tell the human the id, what the step does, and how to open it: the folder of the project, written out, and there
   `ordo console` (2 Queue) or `ordo approve <id>`.
5. `ordo wait <id> --json`, in the background: it ends with the run. Tell the human the state that the run ended in.
6. When a step ran and the run is not released: `ordo wait <id> --until released --json`, in the background.
7. `ordo show <id> --json`, then report.

`--project <dir>` goes behind the subcommand (`ordo submit block - --project <dir>`): the permission rules match a
command from its start.

## What is known already

Before you ask the human for a step that only looks something up, read `ordo status --probes --json`. When a probe has
the fact, use it. Report a stale result as stale, with its age and the reason. The values and infos of a run that was
not released are withheld there too. A refresh is the human's: `ordo refresh`.

## What is queued already

`ordo status` gives the title of each queued entry, also of one that another session submitted. `ordo show <id>` gives an
entry that has no run yet as it was submitted: a block with its script and gates, a start request with its pipeline and
inputs. Use it to tell the human which step waits for them. It is no approval, and what runs can differ from it. Once there
is a run, `ordo show` gives the run. `damaged` means that the file cannot be read as a submission: tell the human.

## Writing a block

A block is one step, as JSON. `ordo schema submission` prints the schema.

```json
{
  "schema": 1,
  "kind": "block",
  "title": "free space on the host",
  "context": "plan step 6",
  "submitted_by": "claude-code",
  "executor": "host",
  "script": "ordo_gate avail_b \"$(df -B1 --output=avail / | tail -1 | tr -d ' ')\"",
  "timeout": "10m",
  "gates": [{ "name": "avail_b", "int": { "ge": 1000000000 } }],
  "outcomes": [{ "when": "avail_b is below 1 GB", "action": "stop; free space first" }]
}
```

- `executor` is a name from `ordo executors`. `script` is in that executor's dialect.
- The step has gates, or `no_gates` with the reason why nothing can be checked. A gate that is declared must be
  printed exactly once.
- Print a value only with the helpers that ordo puts in front of the script: `ordo_gate <name> <value>`,
  `ordo_info <name> <value>` (shown, not checked) and `ordo_set <name> <value>`. A name matches `[a-z][a-z0-9_.]*`,
  a value is one line.
- The helpers exist in the shell that the executor starts. A script that opens another shell on another machine passes
  `$ORDO_NONCE` and the inputs on explicitly.
- A step that needs a terminal has `"tty": true` and an executor with the file hand-off. It reads a secret with echo
  off: what is echoed is in the record.
- `"waivable": true` only where the human may let a failed gate pass with a note.
- `outcomes` is the decision table for the human: what each result means and what they do then.
- `locks` names resources that `.ordo/project.toml` allows.
- A loop that waits for something has an end of its own, in the script.
- Do not use what `[[policy.forbid]]` in `.ordo/project.toml` forbids.

## Waiting

There are two waits, both in the background and without `--timeout`. The exit code of each is the outcome of the run.

1. `ordo wait <id> --json` ends when the run ends. Always start with this one.
2. `ordo wait <id> --until released --json` ends when the human releases the record. Start it only after the first one, when
   its answer has `"released": false` and `"next": "release"`. It never ends for a run that nobody releases, so a failed run
   is reported before it. A run that was refused before anything ran (`rejected`, for example `policy-dirty`) has nothing
   to release: report its reason, and start no second wait.

- When the tool stops the command itself because of a time limit, that is no outcome of the run: start the same wait
  again.
- In the foreground, give `--timeout` a time below the tool's own limit. Exit 6 then means "not finished yet".
- `waiting` and `blocked` are no faults. A run of a refresh waits for its turn; a blocked run waits for a lock, for the
  lock order or for the end of a blackout window. Report the reason, and start nothing in its place.

## Reporting

- Quote the gates from `ordo show <id> --json`: name, expected, actual and result. That table is complete; the tail of
  a log is not.
- `unknown_on_target` means that the outcome on the target is not known. It never means "not executed".
- Exit 4 with "operator client not running" means "not recorded yet".
- Before the release you know only the state, the exit code and whether each gate passed. Say that the output is
  withheld until the human releases the run (`ordo release <run>`, or in the console 1 Needs you). After the second wait
  you have the values.
- A refusal has a reason, for example `policy-dirty`. Report the reason, and leave it to the human what happens next.

## Never

- Run an interactive command, in whatever form. Name it as the human's step.
- Read or write ordo's state dir.
- Run the program of a routed executor yourself. `ordo executors` says which are routed.
- Retry a failed run on your own.
- Submit again to get past a refusal, or change, commit or stash the tree for that purpose.

## Steps that stay with the human

A step that is no terminal command (a setting in a web page, a key on paper or in a password manager, a physical
action) stays an instruction for the human, with its reason. So does an action that the project keeps out of tools.

## Commands and exit codes

Generated from ordo's command line. Edit the commands' help, not this list.

<!-- BEGIN GENERATED: ordo claude plugin (do not edit by hand) -->
| Command | Agent mode | What it does |
|---|---|---|
| `ordo schema [OPTIONS] [NAME]` | safe | Print a JSON Schema, or regenerate schema/v1 with --write |
| `ordo executors [OPTIONS]` | safe | List the project's executors |
| `ordo validate [OPTIONS] <FILE>` | safe | Check a block submission against the project without queueing it |
| `ordo pipelines [OPTIONS]` | safe | List the project's pipelines with their inputs and discovered choices |
| `ordo submit block [OPTIONS] <FILE>` | safe | Submit an ad-hoc block (JSON, spec 7.3) for the human to approve; prints its id |
| `ordo submit pipeline [OPTIONS] <ID>` | safe | Queue a pipeline start request (spec 7.4); inputs not given are asked for when the human takes it; prints its id |
| `ordo withdraw <ID>` | safe | Withdraw a queued submission the operator client has not taken yet |
| `ordo wait [OPTIONS] <ID>` | safe | Wait for a submission or run to end (or be released) |
| `ordo status [OPTIONS] [ID]` | safe | The project's queue and active runs, one submission or run, or the probes |
| `ordo runs [OPTIONS]` | safe | List runs, newest first |
| `ordo show [OPTIONS] <ID>` | safe | Show a run's record (output and values only after release), or a queued submission as submitted |
| `ordo log [OPTIONS] <ID>` | safe | Print a step's stored output (exit 8 before release) |
| `ordo doctor [OPTIONS]` | safe | What this ordo sees: state dir, mode, project, shells, operator client |
| `ordo claude hook <HOOK>` | safe | Answer a hook of ordo's plugin; Claude Code runs it, with the event on stdin. It always exits 0 |
| `ordo claude context` | safe | Print the lines that ordo's plugin adds at the start of a Claude Code session |
| `ordo claude plugin [OPTIONS]` | safe | Write the generated files of ordo's Claude Code plugin. Works only at the top of a clone of ordo |
| `ordo help [TOPIC]` | safe | Help on a topic: exit-codes, or a command's help with `ordo <command> --help` |
| `ordo approve [ID]` | interactive | Take a queued submission, show it, and run it here once the human types its hash |
| `ordo start [OPTIONS] <PIPELINE>` | interactive | Start a pipeline here: asks for missing inputs, shows the approval document, runs it once the human types its hash |
| `ordo refresh [PROBES]...` | interactive | Refresh the probes: shows every run in one document, and runs them one after another once the human types its hash |
| `ordo release <RUN>` | interactive | Release a run's full record to the agent |
| `ordo cancel [OPTIONS] <ID>` | interactive | Ask the operator client that runs a run to cancel it, and wait for the run to end |
| `ordo prune` | interactive | Offer runs past [retention] for deletion; runs named by an open obligation are kept |
| `ordo console` | interactive | The operator client as a full-screen console: the queue, approvals, runs and records |
| `ordo dismiss <NAME>` | interactive | Dismiss an open obligation with a note |

| Exit code | Meaning |
|---|---|
| 0 | done; wait/approve: run succeeded |
| 1 | wait/approve: run failed; refresh: a run failed or was cancelled, or a probe was not prepared |
| 2 | usage error |
| 3 | wait/approve: run cancelled; refresh: all of it was cancelled |
| 4 | wait/approve: interrupted, unknown_on_target, or the operator client died during the run |
| 5 | wait/approve: rejected (the human declined) or withdrawn; after a decline at an approve step, earlier steps may have run and the record lists them (D29); dismiss: no note, nothing dismissed (D90); refresh: declined |
| 6 | wait: timeout before the condition held |
| 8 | output withheld (not released) |
| 10 | invalid definition, config or submission; wait/approve: the block was invalid when taken |
| 11 | policy refusal (ref, dirty, forbid, git filter, HEAD not at the definitions commit (D31), failed executor check (D34), definitions not from a ref (D33), a choices command with definitions that did not pass the policy); wait/approve: the policy refused the run when it was taken |
| 12 | not found; dismiss: the obligation is not open (D90) |
| 13 | project or state error (no project, state dir unreachable, read-only state dir for a write, WSL without state_dir, collision, second operator client, release refused on a raw-file hash mismatch (D54)); wait/approve: a tty block refused without the operator client's own job (D27) |
| 14 | operator command refused in an agent context |
| 70 | internal error |

Gaps (7, 9, 15-69, 71 and up) are reserved; codes are never reused.
<!-- END GENERATED -->
