# ordo command line (P0)

One binary, two kinds of commands. Agents submit and read; only the human, in the operator client, approves and
executes (spec section 14). Every command's `--help` ends with its agent mode.

## Commands

| Command | Agent mode | What it does |
|---|---|---|
| `ordo executors [--json]` | safe | the project's executors |
| `ordo validate <file\|->` | safe | checks a block against the project; queues nothing |
| `ordo submit block <file\|-> [--json]` | safe | queues a block for the human; prints its submission id |
| `ordo withdraw <sub-id>` | safe | withdraws a queued block the operator client has not taken |
| `ordo wait <id> [--until terminal\|released] [--timeout <dur>] [--json]` | safe | waits for a block or run to end, or to be released |
| `ordo status [<id>] [--json]` | safe | the queue and active runs, or one id |
| `ordo runs [--state <s>] [--limit N] [--json]` | safe | runs, newest first |
| `ordo show <id> [--json] [--output]` | safe | a run's record; output and values only after release |
| `ordo log <id> [--step N] [--stream out\|err\|merged] [--text\|--raw] [--tail N]` | safe | a step's stored output; exit 8 before release |
| `ordo schema [<name>] [--write]` | safe | prints a JSON Schema, or regenerates `schema/v1` |
| `ordo doctor [--json]` | safe | what this ordo sees: state dir, mode, project, shells, operator client |
| `ordo help exit-codes` | safe | the exit code table below |
| `ordo approve [<sub-id>]` | interactive | takes a block, shows the approval view, runs it after the human types the short hash |
| `ordo release <run>` | interactive | releases a run's full record to the agent |
| `ordo prune` | interactive | offers runs past `[retention]` for deletion |

`--project <dir>` (every command) names the definitions tree; without it, ordo uses the first `.ordo/project.toml` at
or above the current directory. Ids are submission ids (`s-...`) or run ids (`r-...`); a submission id follows its
run once the human took it. Durations are `<int>(s|m|h)`.

Interactive commands refuse with exit 14 when stdin or stdout is not a terminal, or `CLAUDECODE` is set. This is not
enforcement (spec 14.3).

## Approval in line mode

`ordo approve` recovers runs a dead operator client left behind (hand-off files first, then the run is marked
`interrupted`; nothing runs), lists the queue, takes the chosen block and shows the approval view: the step text in
full (preamble and script), the executor, the tree with HEAD and dirty status, locks, timeout, expected rc, gates,
`no_gates`, outcomes, lints and the release requirement, then the document's sha256. The human types its first 8 hex
digits to approve, or `n` to decline. The run then executes in that terminal; pipe output is shown as it arrives, a
`tty` block gets the terminal (raw mode; keystrokes go to the program and nowhere else). Ctrl-C during a pipe step
asks `cancel the run? [y/N]`; in a `tty` step Ctrl-C belongs to the program. A failed waivable gate asks for a note;
an empty note does not waive. The command exits with the run's code, as `wait` would.

## Release

While a record needs release (`policy.release.default = "required"`), the agent commands show state, rc and gate
pass/fail only: no output, actual values, parsed values, vars or infos. `show` prints `output withheld until release`
and `show --json` carries `"released": false`; `show --output` and `log` exit 8. The human releases with
`ordo release <run>`.

A record counts as released only when its `release` is present and the record, serialised with `release` set to null,
still hashes to `release.sha256`; a journal `released` event alone releases nothing. On a mismatch `show`, `log` and
`wait` treat the record as unreleased, print `ordo: release hash mismatch for <run>` on stderr, and their JSON carries
`"release_mismatch": true`.

## wait

- `--until terminal` (default) returns when the run ended; `--until released` when its record is released (or needs
  no release). Either way it exits with the run's outcome code (0, 1, 3, 4, 5, 10, 11, 13).
- `--json`: `{ "schema": 1, "id", "run", "state", "outcome", "reason", "failed_gates", "released", "next", "note" }`;
  `next` is `start`, `waiver block`, `release` or `none`.
- A queued block with no operator client running: one stderr line `ordo: no operator client running; waiting`, and
  it keeps waiting.
- A started run without an end while `console.lock` is free: exit 4, note `operator client not running; outcome
  recorded at next console start`.
- Inside WSL with a state dir that is not local, lock state cannot be seen (D15): note `operator client status
  unknown`, and it keeps waiting.

## Environment

- `ORDO_STATE_DIR`: overrides the state dir, for tests and evals only. Every command then prints
  `ordo: state dir overridden by ORDO_STATE_DIR=<path>` on stderr.
- `CLAUDECODE`: when set, interactive commands refuse (exit 14).

## Exit codes

| Code | Meaning |
|---|---|
| 0 | done; wait/approve: run succeeded |
| 1 | wait/approve: run failed |
| 2 | usage error |
| 3 | wait/approve: run cancelled |
| 4 | wait/approve: interrupted, unknown_on_target, or the operator client died during the run |
| 5 | wait/approve: rejected (the human declined) or withdrawn |
| 6 | wait: timeout before the condition held |
| 8 | output withheld (not released) |
| 10 | invalid definition, config or submission; wait/approve: the block was invalid when taken |
| 11 | policy refusal (ref, dirty, forbid, git filter); wait/approve: the policy refused the block when it was taken |
| 12 | not found |
| 13 | project or state error (no project, state dir unreachable, read-only state dir for a write, WSL without state_dir, collision, second operator client); wait/approve: a tty block refused without the operator client's own job (D27) |
| 14 | operator command refused in an agent context |
| 70 | internal error |

Gaps (7, 9, 15-69, 71 and up) are reserved; codes are never reused for another meaning. `show`, `status` and `runs`
exit 0 when they printed what was asked, whatever the run's outcome.
