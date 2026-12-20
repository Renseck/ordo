# ordo

A local pipeline and guided-execution tool: pipelines (stages, approvals, gates, artifacts, probes) defined as data in
the consuming repo, and ad-hoc blocks submitted by agents and approved by the human, with verbatim run records. One
engine, two clients: the operator client (`ordo console`, `ordo approve`) executes; agents only submit and read.
Decisions so far: `docs/brainstorm.md`; the design spec goes in `docs/superpowers/specs/`. Decisions with reasons:
`docs/decisions.md` (cited as D<n>).

## Priorities

Correctness (including operational predictability: no hidden retries, no implicit defaults, same input gives the same
behaviour) > maintainability/extensibility > execution speed > low memory > stable UI and output layout. When two
conflict, the earlier one wins.

## Hard rules

1. Generic only. Code, schemas, tests and fixtures contain nothing specific to a consuming project. Docs may name a
   consumer and describe its needs, never its files, paths, hostnames, IPs, resource addresses or secrets. Fixtures
   from real output are sanitised (hostnames, IPs, resource addresses, anything resembling a secret) before they are
   committed.
2. ordo never writes to the consuming repo and never commits on its own behalf. What a step does is the step's
   business and is visible in the record.
3. Only the operator client executes, and only after a human action in it. Disk is history, never authority to
   execute: no file, journal event or record is ever treated as an approval, and the executed text is the in-memory
   approved copy, never a re-read.
4. The agent CLI never executes, never approves, and never shows unreleased output, actual gate values or infos.
5. No templating into executable text. Values reach scripts only through the dialect-quoted preamble.
6. Every git invocation goes through the one hardened git module (no fsmonitor, no hooks, no protocol, GIT_* cleared,
   env allowlist, no pager).
7. Keystrokes are never recorded; nothing claims a record is free of secrets.
8. Sensitive artifacts are deleted on every exit path and first in crash recovery; redaction happens before anything
   reaches disk.
9. The step-type and gate-parser sets are closed: a new type or parser is a code change with a decision line.
10. No new dependency without a line in docs/decisions.md.
11. unsafe only in modules listed in docs/decisions.md with the reason; the copied kill-tree module keeps its
    provenance header (source repo, path, commit). The first fix needed in both this copy and planrun's means
    extracting a shared crate instead.
12. Schemas are generated from the types; the committed `schema/v1/*.json` must match (drift test).
13. No spec, plan step or test relies on unverified tool or OS behaviour. Such behaviour is tagged (I) and tracked as a
    VERIFY in docs/roadmap.md until a test or probe settles it.

## Commands

    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    cargo run -p ordo-cli -- schema --write      # regenerate schema/v1 after a type change
    cargo run -p ordo-cli -- claude plugin       # regenerate the plugin after a command or rules change

The gate for every task: fmt, clippy (warnings are errors) and test, with ORDO_REQUIRE_SHELLS=1 locally.

## Code conventions

- Library code: no unwrap/expect. Every public item has a doc comment.
- Errors and diagnostics have stable kebab-case codes; CLI exit codes are the documented table, never reused.
- Prefer enums over strings; keep functions flat (guard clauses, at most three levels of nesting).
- The engine is pure: events in, actions out; processes, files and clocks are behind traits.
- Tests never touch the real state dir (ORDO_STATE_DIR) or the user's git config. Tests set CLAUDECODE and other env
  only on child processes or through injected env, never on the test runner's process.

## Working with Rens

- Workflow: brainstorm, then design spec (Rens reviews), then implementation plan, then execution block by block.
- Propose before editing; nothing is written without Rens' go. Exception: specs under docs/superpowers/** are written
  without a prior go; Rens reviews them as a whole.
- Plans are generated, never hand-written: implement the approved spec in a planrun scratch clone, one commit per
  task, then `planrun generate`. Never edit a generated plan. No plan step runs tests only to see them fail.
- Before `planrun generate`, read docs/planrun.md and follow it exactly. Never retry a form it lists as failed. A
  failure it does not list: stop and report it; do not experiment.
- One commit per task, message `P<N>-T<n>: <title>`. Never commit, push or rewrite history unless asked.
- Commit messages end with a Co-Authored-By: Claude trailer.
- Direct and technically precise, no flattery. Anything to paste elsewhere goes in a code block. Refer to code as
  path:line.
- Rens works on Windows with PowerShell 7; commands in plans are PowerShell 7.
- When a phase is done, write `docs/handovers/YYYY-MM-DD-p<N>-to-p<N+1>.md`; a new session starts from the latest.

## Reporting to the reviewer

- Everything meant for the reviewer goes into `response.md` in the root of the main clone, overwritten each turn:
  reports, diffs verbatim, probe output, proposals, the changed-files list. `/response.md` is git-ignored.
- The chat keeps only what Rens must run (one block at a time, its first line naming the terminal) and a one-line
  status.
