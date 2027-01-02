# Decisions

Each decision: what was decided, why, and the options rejected with a one-line reason. A change is a new D that
supersedes or amends the old one; an old entry is edited only to add "superseded by D<n>" or "amended by D<n>", or to
fill in a placeholder the entry itself marked pending (D96). Sources: `docs/brainstorm.md`
(cited as B<section>) and the design spec `docs/superpowers/specs/2026-12-19-ordo-design.md` (cited as S<section>).

## D1 Priorities

Decision: correctness (including operational predictability: no hidden retries, no implicit defaults, same input gives
the same behaviour) > maintainability/extensibility > execution speed > low memory > stable UI and output layout. When
two conflict, the earlier one wins. (B1, S1)

Rationale: ordo runs operations on live systems; a wrong or surprising action costs more than a slow one.

Rejected: none considered; the order was confirmed in topic a.

## D2 Separate tool; copied modules; extraction trigger

Decision: ordo is a separate Rust tool with no crate shared with planrun. planrun's kill-tree and shell-resolution
modules are copied with a provenance header (source repo, path, commit). The first fix that has to go into both copies
triggers extracting a shared crate instead. (B1, S1)

Rationale: planrun applies a reviewed plan to a repo and commits; ordo runs operations on live systems with agent
submission, human approval and records. The overlap is two modules.

Rejected:

- One tool with planrun: trust models, formats and the meaning of a step differ.
- A shared engine crate now: planrun keeps one long-lived shell per kind; ordo runs a fresh process per step, in a PTY
  when needed; the overlap is small.
- Go, C#, Python: Go loses planrun's code; C# has runtime/AOT size and a weaker Linux story; Python has poor
  pinned-binary distribution.

## D3 Only the operator client executes

Decision: only the operator client (`ordo approve` in line mode from P0, `ordo console` from P2) executes, and only after
a human action in it. Runs are its children (job object with kill-on-close on Windows, process group on Linux). Agent
commands write submissions and read records. Approval pins the step text, not what it calls; HEAD and dirty status of
each execution tree are recorded at approval and re-checked at the actual start. The executed text is the in-memory
approved copy. (B2, S3, S11.1, S14.2)

Rationale: sudo, ssh host-key and passphrase prompts need the human's terminal; with no operator client open nothing
runs.

Rejected:

- The agent CLI executes after approval: no human terminal for prompts; runs without the human's client open.
- A detached runner per run: outlives the human client, a service in all but name.
- A named pipe or Unix socket: a local listener after all, ACL work on Windows, a second durability mechanism.
- A localhost web UI: reachable by any local process and browser pages (DNS rebinding, CSRF); needs authentication.
- An async runtime: threads and channels suffice for one human and a few runs.
- A terminal emulator in the TUI: cost without need for now (O8).

## D4 File queue, journal, OS locks

Decision: the state dir holds a file queue (`queue/<sub-id>.json`), an append-only journal per run (`events.jsonl`),
`record.json` at run end, and lock files (`console.lock`, `locks/<resource>.lock`) locked with `std::fs::File::lock`.
Writes are atomic (temp file, flush, rename). Lock files hold no data. A run with no end event whose `console.lock` is
free means the operator client died. `ordo wait` polls every 500 ms. (B2, S4)

Rationale: no listener, one durability mechanism, crash detection from OS lock release.

Sources (V20, settled): `File::lock` is `#[stable(feature = "file_lock", since = "1.89.0")]`; its documentation states
"This function currently corresponds to the `flock` function on Unix with the `LOCK_EX` flag, and the `LockFileEx`
function on Windows with the `LOCKFILE_EXCLUSIVE_LOCK` flag" (Rust standard library source, `library/std/src/fs.rs`,
read at rustc 1.100.1). LockFileEx locks are mandatory byte-range locks: Microsoft Learn, "LockFileEx function
(fileapi.h)", https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-lockfileex.

Rejected:

- The `notify` crate for waiting: a dependency for no gain at this speed priority.
- Trusting journal or queue files as approvals: anything on disk can be written by the agent.

## D5 State-dir resolution and read-only mode

Decision: `ORDO_STATE_DIR` (tests and evals only; announced on stderr and by doctor) > `state_dir` in the user config >
OS default (`%LOCALAPPDATA%\ordo`, `$XDG_STATE_HOME/ordo`). Inside WSL with no `state_dir` configured, commands that
need the state dir refuse with exit 13. A state dir that fails the writability probe puts the process in read-only
mode: reading commands work, writing commands refuse with exit 13. (B2, S4.1, S4.2)

Rationale: one state dir per operator across Windows and WSL; never a silently empty local queue; a distro that mounts
the Windows drive read-only can still read records.

Rejected:

- The state dir in the project config: it is per operator, not per project (S5).
- A local state dir inside WSL by default: a silently empty queue that no console reads (B2).

## D6 Formats and schemas

Decision: TOML for files people write (project config, pipelines), JSON for what machines exchange (submissions,
records). One Rust type model with `deny_unknown_fields`; a lenient first pass reads `schema` and `min_ordo` before
the strict pass. Schemas are generated from the types with schemars into `schema/v1/`; a drift test fails when the
committed files are stale. No runtime JSON Schema validator. (B3, S6.1)

Rationale: the types are the schema; the lenient pass gives a readable version error before an unknown-field error.

Rejected:

- YAML: `serde_yaml` is archived, forks are uneven, and implicit typing cuts against "no implicit defaults".
- A runtime JSON Schema validator: the types already are the schema.

## D7 Preamble instead of templating

Decision: values reach scripts only through a preamble rendered in the executor's dialect (bash, sh, pwsh), quoted for
that dialect, which is part of the approved and recorded step text. Templating (`{{ ... }}`) is allowed only in
non-executable strings (title, locks, opens, closes, display strings). Parser commands are scripts run through the
executor like steps; artifact paths reach them as `ORDO_ARTIFACT_<NAME>`. (B3, S8, S10.7)

Rationale: no injection by construction; what is approved is what runs.

Rejected:

- Templating into executable text: injection by construction.
- Environment variables as the carrier for inputs: they do not cross `wsl.exe` without `WSLENV` and never cross ssh.
- Parser commands as fixed argv through `argv_prefix`: they would run without the executor's environment and `init`.

## D8 Gate syntax and nonce

Decision: contract lines `::gate|::info|::set <nonce> <name>=<value>` at column 0 of the normalised stdout (or merged
tty stream), with a 32-hex-digit per-step nonce from the OS RNG. One gate form everywhere: `{ name, <one comparator>,
waivable? }`; comparators `eq`, `ne`, `int`, `time`, `set` (including `rotation`), `match`; `${...}` references resolved
before comparison. rc and gates are both required; every run step declares a gate or a `no_gates` reason. Waivers are
opt-in per gate and offered only at the stop. The step-type and parser sets are closed. (B4, S7.2, S10)

Rationale: a contract gate proves only what the script reports; the nonce stops replayed or stray text; the human's
review is the control.

Rejected:

- Gate lines without a nonce: a replayed line could pass a step whose own line never printed.
- A general expression language: typed comparators and references cover the cases; more belongs in the script.
- A relative-time comparator: ages are computed on the target clock and gated as `int`.
- Parsing stderr: nondeterministic order across streams.
- `terraform apply -json`: it replaces the human-readable output the operator watches.

## D9 Dependencies

One line each; no other dependency without a new line here. (amended by D96, D116)

- clap: CLI parsing, derive; `after_help` carries the agent mode.
- serde, serde_json: the type model and JSON I/O.
- toml: TOML project config and pipelines.
- schemars: JSON Schema generation from the types (`schema/v1`).
- regex: lint, forbid, redact and `match` patterns; linear-time engine, so config patterns cannot backtrack
  catastrophically.
- sha2: approval hashes, hand-off and output hashes.
- getrandom: the per-step nonce and random suffixes from the OS RNG.
- jiff: RFC 3339 timestamps, durations, IANA time zones (blackout, P1). (amended by D97)
- portable-pty: ConPTY on Windows and Unix PTYs for `tty = true` steps.
- thiserror: error types with stable codes in library crates.
- windows-sys: job objects and console mode where hand-declared FFI is not enough.
- libc: process groups where hand-declared FFI is not enough.
- globset: `dirty_ignore`, `choices.glob` and `pipelines` globs (`*`, `**`, `?`, `[...]`; `/` separator; case-insensitive
  on Windows, case-sensitive on Linux). (amended by D32)
- semver: `min_ordo`, semver 2.0 precedence.
- crossterm: raw mode and alternate screen for passthrough in line mode (P0); ratatui uses it in P2.
- ratatui (P2): the console TUI.
- insta (dev): snapshot tests of renderings and engine state sequences.
- proptest (dev): property tests of quoting per dialect.

Resource-lock and obligation name patterns (`*` = `[A-Za-z0-9._-]+`) use ordo's own matcher, not globset.

## D10 Trust statement and enforcement (amended by D163)

Decision: ordo is not a sandbox. Agent and operator are the same OS user. ordo makes the reviewed path the convenient
one and keeps an honest record; it is designed for a cooperative but fallible agent. Disk is history, never authority
to execute. Enforcement layers and their bypasses are the table in S14.3: Claude Code deny rules are the primary control;
the TTY and `CLAUDECODE` check stops accidents only; the human's review is the actual control. Git calls go through one
hardened module (S9.6). Environment allowlist per executor; redaction before disk; forbid patterns and lints are
advisory. (B5, S14)

Rationale: the OS separates nothing between agent and operator; claiming more would be false.

Rejected:

- Auto-starting probes declared read-only: ordo cannot verify read-only.
- Redaction on read only: secrets would sit on disk in plain text.
- A permanent deny through the plugin in v1: kit 1.5.0 denies once per session and requires evidence (O2).
- Command rules without transcript evidence (kit C5).

## D11 Records and release

Decision: per run `events.jsonl`, `steps/<n>/{out.raw, err.raw, index.jsonl}` (stored bytes after redaction) and
`record.json` (record_schema 1). Nothing on disk is truncated. With release required, the agent CLI shows only state,
rc and gate pass/fail until the human releases; release hashes `record.json`, which carries every raw file's sha256
(integrity against accidents, not tampering). `release = "none"` per pipeline for probes and drift checks. Sensitive
artifacts are deleted on every exit path and first in crash recovery. (B6, S11.8, S12)

Sources (V21, settled by the reviewer):
https://developer.hashicorp.com/terraform/cli/commands/show (retrieved 2026-12-18, docs v1.17.x): "any sensitive
values in Terraform state will be displayed in plain text" (with `-json`);
https://developer.hashicorp.com/terraform/language/manage-sensitive-data (retrieved 2026-12-18): "Terraform stores
values with the `sensitive` argument in both state and plan files". The holding-in-memory design stays.

Rejected:

- Resume after a crash: unknown in-flight outcome, sensitive artifacts deleted.
- Automatic finally steps after a crash: the human decides once the state is visible.
- Automatic retention pruning: deletion only through operator actions.
- Artifacts in the state dir: an executor may not reach it, and state must never sit on the Windows drive for some
  executors.

## D12 Exit codes

Decision: 0 done or succeeded; 1 failed; 2 usage; 3 cancelled; 4 interrupted, `unknown_on_target` or operator client
died; 5 rejected or withdrawn (`wait`/`approve`); 6 `wait` timeout; 8 output withheld; 10 invalid definition, config or
submission; 11 policy refusal; 12 not found; 13 project or state error; 14 operator command in an agent context; 70
internal. Gaps (7, 9, 15-69, 71 and up) are reserved; a code is never reused. `show`, `status` and `runs` exit 0 when
they printed what was asked. (B6, S13.3)

Rationale: agents map outcomes from exit codes; stable codes keep that mapping safe.

Rejected:

- Reusing a gap code for a new meaning: breaks agents written against the old table.

## D13 Phases

Decision: P0 blocks end to end (engine, records, CLI, `ordo approve` line mode, lints, timeouts); P1 pipelines (inputs,
artifacts, parsers, waivers, finally, multi choice, blackout, obligations); P2 TUI console; P3 probes and status page;
P4 Claude Code plugin; P5 release (Windows msvc, Linux musl). Each phase ends with fmt, clippy (warnings are errors)
and test on Windows and Linux, its exit criteria, and a handover. (B1, S19)

Rationale: the first useful slice is an approved block with a record; the TUI and plugin build on a working engine.

Rejected:

- Storybloq for tracking: its session ceremony pays off where tickets track live state; here the state is the code and
  the spec.
- A glibc Linux build: version mismatch across distros.

## D14 WSL detection (V22)

Decision: ordo runs inside WSL when it is Linux and `WSL_DISTRO_NAME` is set, or `/proc/sys/kernel/osrelease`
contains `microsoft` (case-insensitive). Amends S4.1.

Rationale: V22 found no `WSLInterop*` entry under `/proc/sys/fs/binfmt_misc` in two distros, one with interop
disabled and one with it enabled; `WSL_DISTRO_NAME` is unset under `env -i`; `osrelease` read
`6.6.87.2-microsoft-standard-WSL2` in both, also under `env -i`.

Rejected:

- `/proc/sys/fs/binfmt_misc/WSLInterop`: absent in both distros tested, with interop on and off.

## D15 Locks do not cross 9P/drvfs (V3)

Decision: a lock held on one side of the WSL/Windows boundary is neither seen nor excluded on the other. A Linux ordo
inside WSL whose state dir is not `"local"` treats `console.lock` and resource-lock state as unknown ("operator
client status unknown", never "operator client died") and refuses operator commands with exit 13. Amends S4.4 and
S13.4. A liveness signal for such readers is open point O12.

Rationale: V3: with `File::lock` held on Windows, `flock -n` (shared and exclusive) through `/mnt/c` succeeded from a
distro mounting `C:` read-only and from one mounting it read-write; with `flock` held in WSL, Windows `try_lock`
succeeded.

Rejected:

- Trusting lock probes across the boundary: they always report free, so `wait` would report a dead console falsely.

## D16 Dirty check on a private copy of the index (V26) (amended by D171)

Decision: the tracked-file dirty check runs `git diff --quiet --no-ext-diff --no-textconv --ignore-submodules=all HEAD
--` with the hardening flags and `GIT_INDEX_FILE` pointing at a copy of the repo's index in the project's `tmp/`. The
copy is deleted on every exit path. A split-index repo (`core.splitIndex`, or a `link` extension in the index) is
refused with reason `dirty-check-failed` until a VERIFY covers it. A check that fails for any reason (copy error,
torn or corrupt copy, git error, missing filter driver) never reads as clean: it refuses (exit 11) with reason
`dirty-check-failed` and git's message in the record (`trees[].error`). Amends S9.6.

Rationale: V26: `git diff HEAD` rewrote `.git/index` after a touch (git 2.52.0.windows.1 and 2.43.0, also with
`GIT_OPTIONAL_LOCKS=0`); on the private copy it agreed with `git status --porcelain` (clean, touched, modified,
deleted, chmod, untracked; `core.autocrlf` from system, false and true; WSL) and the repo's index hash was unchanged.

Rejected:

- `git diff HEAD` on the repo's own index: writes the index.
- `git diff-index HEAD`: does not write, but reports touched files as dirty.

## D17 Network access for builds

Decision: during implementation, network access is allowed for exactly two things: rustup (the pinned toolchain, its
components and targets) and crates.io for dependencies with a D9 line. `Cargo.lock` is committed; after the first
resolve every build and test runs with `--locked`. A new crate still needs its D9 line first. portable-pty, proptest
and jiff with its tz database are in.

Rationale: a reproducible dependency set; no download outside the two sources.

Rejected:

- Offline only from the local cache: portable-pty and proptest were not cached, and jiff's tz-db crate was missing.
- Hand-declared ConPTY instead of portable-pty: more unsafe of our own for no gain.

## D18 Toolchain pin

Decision: `rust-toolchain.toml` pins channel `1.100.1` exactly, with components rustfmt and clippy and targets
`x86_64-pc-windows-msvc` and `x86_64-unknown-linux-musl`. MSRV stays `rust-version = "1.89"` in the workspace
manifest. Toolchain bumps are deliberate commits.

Rationale: the same compiler and lints for every task gate; a bump shows in history.

Rejected:

- `channel = "stable"`: the toolchain changes under the code without a commit.

## D19 Record fields

Decision: record_schema 1 carries `release_required` (run), `rc_expected` and `reason` (step), and `reason` (gate);
reasons are stable kebab-case codes. Amends S12.3.

Rationale: `show` renders expected rc and why a step or gate failed without re-deriving it; `wait` and the agent
read the release requirement from the record.

Rejected:

- Deriving them at render time: the project config may have changed since the run.

## D20 Modules with unsafe code (hard rule 11) (amended by D131, D190, D197)

Decision: `unsafe` is allowed only in these modules, each with its reason:

- `ordo-exec::kill` (copied from planrun with a provenance header): job objects with `KILL_ON_JOB_CLOSE`, the process
  handle wait, the thread snapshot and `ResumeThread` that start a suspended child once it is in its job (V29), the
  operator client's own job, and the console control handler on Windows; `setsid`, `prctl`, `waitid`, `kill`, `signal` and `raise`
  on Unix, declared by hand. The process tree cannot be killed reliably without them.

portable-pty's own `unsafe` (ConPTY and Unix PTY calls) belongs to that dependency, not to ordo, and is covered by its
D9 line. The workspace denies `unsafe_code`; the listed module allows it with `#![allow(unsafe_code)]` and a `SAFETY`
comment on every block.

Rejected:

- `windows-sys`/`libc` bindings for the same calls: the copied module already declares the few it needs.

## D25 CI action pins (amended by D176)

Decision: every action in `.github/workflows/ci.yml` is pinned by commit SHA, with its tag as a comment. The SHAs come
from read-only lookups (`gh api` or `git ls-remote`) against exactly the action repositories ci.yml uses; nothing
else on GitHub is contacted. CI has `permissions: contents: read`, no secrets, and checks out without persisting
credentials. The toolchain comes from `rust-toolchain.toml` through the runner's rustup (D18), not from an action.

Rationale: a tag can be moved; a SHA cannot. One action (`actions/checkout`) is the whole supply chain of the
workflow.

Rejected:

- Tag pins (`@v7`): mutable.
- A toolchain action: one more pinned dependency for what `rustup show` does from the pinned file.

## D21 CR in values

Decision: CR is refused in values for every dialect and OS. Exit 10 at submit or load; a `::set` value containing CR
fails its step with reason `value-has-cr` (NUL likewise, `value-has-nul`). Spec 8.2: "Newlines are allowed; CR and
NUL are refused." Property tests generate CR-free values; one test per dialect checks the refusal.

Rationale: V27 showed Git for Windows' bash and sh dropping a CR inside a single-quoted literal (by file, stdin and
`-c`), while Debian bash and pwsh keep it. A value that changes on its way into the script breaks "the approved text
is what runs"; one rule for every dialect keeps behaviour independent of the executor.

Rejected:

- Encoding CR for bash (`$'\r'`): sh has no such form, and the rule would differ per dialect.
- Refusing CR only on Windows executors: same input, different behaviour per OS.

## D22 Cursor position queries in PTY output

Decision: ordo answers every cursor position query (`ESC[6n`) in a PTY's output itself with a fixed position
(`ESC[1;1R`), also one split across reads, and never forwards it to the operator's terminal. The raw record keeps the
query; the normaliser strips it. Spec 9.2.

Rationale: ConPTY sends one at start-up and does not start the child until it is answered (V28). A forwarded query
would make the operator's terminal type an answer into the PTY a second time; a program that asks later gets the
same fixed answer whether or not anyone watches.

Rejected:

- Answering only the start-up query: a program's own query would reach the real terminal and be answered twice.
- Forwarding queries to the operator's terminal: the double answer above, and no answer without a terminal.

## D23 Queue state by rename

Decision: a submission's queue state is its file name: `<id>.json` (queued), `<id>.taken.json` (taken by the operator
client), `<id>.withdrawn.json` (withdrawn). Each transition is one rename. A submission left `.taken` by a crash is
reported to the operator at the next start and never re-queued. Spec 4.3.

Rationale: a rename is atomic on one volume, so a submission is in exactly one state and two clients cannot both take
it; re-queueing after a crash could run approved text twice.

Rejected:

- A state field inside the file: a rewrite is not atomic and races with `withdraw`.
- Re-queueing a `.taken` submission after a crash: it may have run.

## D24 The passthrough cancel key (amended 2026-12-22)

Decision: in passthrough, Ctrl-] (0x1D) is never forwarded. It opens "cancel the run? [y/N]" on the operator's
terminal; `y` cancels (kill-tree, outcome `cancelled` or `unknown_on_target`), anything else resumes passthrough.
Ctrl-C keeps going to the program. Spec 9.2 and 13.1; the approve PTY test covers both keys.

VS Code's terminal never delivers Ctrl-] (V37). There is no second key. `docs/cli.md` documents both ways out:
`ordo cancel <run>` from another terminal, and VS Code's setting `terminal.integrated.allowChords = false`, which is
(I) until it has been tried (V47).

Rationale: in raw mode the program owns Ctrl-C (an interactive program may need it), so the operator needs another
way out that no program receives.

Rejected:

- Ctrl-C asks, as in line mode: takes Ctrl-C away from interactive programs.
- No cancel key in passthrough (wait for the timeout): the operator cannot stop a hung interactive step.
- A second key for VS Code: every key taken is one that no program in passthrough can receive.

## D26 Hand-off file encoding

Decision: `[executors.<name>.file] encoding = "utf8" | "utf8-bom"`. Required when `dialect = "pwsh"` and `handoff =
"file"` (a load error otherwise, no default); optional for bash and sh, default `utf8`. With `utf8-bom` ordo writes EF
BB BF before the step text. The re-read compares against mark plus text, the record's `handoff_sha256` is the hash of
the bytes written, and the record states the encoding (`handoff_encoding`). Spec 8.4; resolves V32.

Rationale: Windows PowerShell 5.1 reads a `.ps1` without a byte order mark as ANSI, so a non-ASCII value or script
text changes on its way into the step; PowerShell 7 reads UTF-8 either way. Which one an executor runs is the
project's knowledge, so the project states it, and nothing is guessed.

Rejected:

- A mark for every pwsh file: an implicit default, and bash and sh would execute the mark as text.
- No Windows PowerShell 5.1 executors: it is the only PowerShell on a stock Windows host.

## D27 No outer job, no tty steps (amended by D125)

Decision: if the operator client cannot put itself in its own job object (`contain_self` fails), tty blocks are
refused when taken, before anything is spawned: the run ends `rejected`, reason `no-outer-job`, exit 13, with the OS
error in the message. Pipe steps run normally. `ordo doctor` reports whether the outer job is available. Replaces the
warning P0-T20 printed. Spec 9.1 and 13.3.

Rationale: a PTY child cannot start suspended (V29), so the outer job is what keeps its early descendants from
outliving the operator client; without it a tty step could leave processes behind. Pipe steps are already contained
by the suspended spawn.

Rejected:

- A warning and run anyway (P0-T20): a guarantee that silently does not hold.
- Refusing every step: pipe steps do not depend on the outer job.

## D28 What the human approves for a pipeline's later steps

Decision: the run's approval document carries, per step, the full static step text: the assignments known at
approval (run id, step id, inputs, artifact paths), the helpers, `init`, the separator and the script, plus one
placeholder comment per run-time assignment (`ORDO_NONCE` and each declared `ORDO_VAR_<STEP>_<NAME>` the step
receives). At step start ordo fills only those lines, with dialect-quoted values, into the in-memory approved text and
records the final text verbatim. The nonce is made at step start. A placeholder whose source step never ran (a
finally step or a recovery run after an early stop) is not assigned: its line becomes the comment
`# ORDO_VAR_<STEP>_<NAME>: step <id> did not run`, the record says so, and a gate referencing it is
`unresolved-reference`; there is no implicit empty value. (S8.1, S11.1, S11.6, S12.4)

Rationale: spec 8.1 had the human approve "the parts known at approval" without saying what they see or when the
nonce exists. Fixing the static text and naming every run-time slot keeps hard rule 5 (values reach scripts only
through the quoted preamble), and the approved text is exact apart from values whose slots are named.

Rejected:

- Re-approving each step's full preamble at step start: a second hash per step for values the run produced.
- A nonce made at approval: it would be in the approved text, readable before the step runs.
- An implicit empty value for a source step that never ran: a silent default.

## D29 Approve steps

Decision: the document hashed at an approve step is canonical JSON of the run id, the approve-step id, the run
document's sha256 and the shown items (gates with resolved operand, actual value and result; infos; the normalised
output and its sha256). The human types its first 8 hex digits. `show` targets must be earlier run steps (load
check). Decline: run `rejected`, reason `declined`, exit 5; finally steps are handled as after a cancel (`always`
runs, `offer` is offered). `docs/cli.md`, `ordo help exit-codes`, `wait` and `show` state that exit 5 after an
approve step means earlier steps may have run and that the record lists them. Each shown output is re-hashed against
the record before it goes into the document; an output that changed or cannot be read shows "output changed or
unreadable since the step ran" with no text, and the prompt then accepts only decline or cancel. (S6.8, S11.1, S11.4,
S13.3, S13.4)

Rationale: an approve step pins what the human saw at that moment, the same way the run approval does. A changed
stored output would otherwise be approved under a hash of something else.

Rejected:

- A plain `y/N` at approve steps: no binding between what was shown and what was approved.
- A new run state for a decline after steps ran: `rejected` with an explicit note keeps the state set closed.

## D30 Trees are re-checked before every run step (amended by D123)

Decision: HEAD and dirty status of every involved execution tree are re-checked before every run step (and before
each finally step, D46), not only before the first. A change fails the run with reason `tree-changed`. (S11.1)

Rationale: a run can wait for hours at an approve step; "a run that waited" in spec 11.1 did not clearly cover that.

Rejected:

- Re-checking only before the first step: misses changes during approve-step waits.

## D31 Execution-tree HEAD equals the definitions commit

Decision: for pipeline runs with a definitions ref, each execution tree's HEAD must equal the definitions commit, at
approval and at every re-check. At approval a mismatch is `rejected`, reason `policy-head`, exit 11, with both ids
shown; at a re-check it fails the run with reason `tree-changed`. Blocks record HEAD only. Without a ref there is no
equality check. (S11.1, S13.3, S14.2)

Rationale: spec 14.2.3 required the equality without naming the run kinds. A block's text is self-contained and
governed by `policy.adhoc`; a pipeline's scripts come from the definitions commit, so the trees must match it.

Rejected:

- Applying it to blocks too: a block does not come from the definitions commit.

## D32 Paths read at the ref

Decision: `pipelines` globs and `file` paths lie under `.ordo/`; anything else is a load error. `choices.glob` is
matched against the commit's tree (`ls-tree`, limited to the glob's literal prefix) when a ref is set, and against the
working tree otherwise; its values are part of the approval document. A trailing `/` matches tree entries
(directories) only, otherwise blobs only. Path grammar: relative, `/` separators, no empty, `.` or `..` segment, no
`\`. At the ref, the `pipelines` globs and `choices.glob` match git tree paths case-sensitively on every OS;
working-tree matching keeps D9's OS rule. (S3, S6.8, S7.1, S7.5, S9.6)

Rationale: `choices.glob` reaches outside `.ordo` while spec 9.6 listed only `.ordo`. Case-sensitive matching at the
ref gives the same input the same behaviour on every OS.

Rejected:

- Reading `choices.glob` from the working tree with a ref set: unpinned values in a pinned run.
- OS-dependent case rules at the ref: the same commit would offer different choices on Windows and Linux.

## D33 "Passed the definitions policy"

Decision: definitions pass the policy when `policy.definitions.ref` is set and the config and pipeline came from blobs
of the resolved commit. Working-tree definitions never pass: executors stay unverified, and a pipeline with
`choices.command` is refused at start (exit 11, reason `policy-definitions`); `pipelines` marks it "needs definitions
ref". (S6.3, S13.1, S13.3)

Rationale: spec 6.3 and 7.5 used "passed" without defining it; running a check or a choices command from unpinned
files would bypass the definitions policy.

Rejected:

- Letting clean working-tree definitions pass: a clean tree is not a reviewed commit.

## D34 Executor `check` (O14) (amended by D87)

Decision: the check runs once per operator-client start (`approve` or `start`), through `argv_prefix`, and passes on
rc 0; rc and output, redacted before they reach disk, go into the executor snapshot. `check_timeout` is required when
`check` is set (a load error otherwise). A failed check gives `verified: false, check: "failed"` and refuses runs on
that executor at take, blocks included (exit 11, reason `policy-executor-check`). (S6.3, S6.8, S11.1, S12.3, S13.3)

Rationale: the pass criterion, time limit and consequence were unstated. A required timeout keeps "no implicit
defaults".

Rejected:

- A documented 60 s constant: an implicit default.
- Showing a failed check and allowing approval: the run would execute on an executor known to be broken.

## D35 Inputs in start requests

Decision: no input has a default; every input is required. Inputs an agent gives are fixed and shown; the human
approves or declines them. Missing inputs are asked in the operator's input form. An agent value for a command choice
is validated against the command's output at take; a value not found is `rejected`, reason `invalid`, exit 10.
`submit pipeline` validates what it can at submit (types, pattern, glob choices). Multi values use repeated
`--input k=v`. (S7.1, S7.4, S13.1)

Rationale: the spec said the human approves "definition plus inputs" without saying who may set or edit them.

Rejected:

- Letting the human edit agent-given inputs: the request the agent made would no longer be the one approved.
- Defaults: implicit values.

## D36 Running `choices.command` (amended by D98, D124, D149, D162)

Decision: the input form shows the executor and the script and asks `run choices command for <input>? [y/N]`; the
answer is recorded as approval `choices:<input>`. Preamble: helpers, `init`, `ORDO_RUN_ID`; no inputs and no gates.
The executor's locks are try-acquired; a busy lock refuses the form and names the lock. rc must be 0; empty lines are
skipped; a duplicate value is an error; a `timeout` is required. The run is created at take, so the output is recorded
even if the run is later declined. The output is redacted before it is recorded, its hand-off file is removed on every
exit path (crash recovery included), and its values go into the approval document. (S7.1, S7.5)

Rationale: the command executes before any hash approval; it needs its own explicit human action and the same
recording and clean-up rules as a step.

Rejected:

- Running it without a prompt: execution without a human action (hard rule 3).

## D37 Canonical multi value (amended by D89)

Decision: multi values are sorted by byte order; duplicates are refused; the empty set is allowed (empty string).
`{{ }}` and `${inputs.<n>}` use the same form. (S7.5)

Rationale: the spec gave no order, duplicate rule or empty case; the same input must render the same text.

Rejected:

- Keeping the given order: two equal sets would render differently.

## D38 Declared `::set` names

Decision: a pipeline run step declares `sets = [...]`. The load check covers every (step, name) pair for collisions
after mangling, and references `steps.<id>.vars.<n>` and `self.vars.<n>` are checked against declarations. An
undeclared `::set` is a warning (`undeclared-set`), recorded and not exported. A declared name that is missing fails
the step (`set-missing`); one set twice fails it (`set-duplicate`). Blocks keep P0's behaviour exactly: `::set` feeds
`self.vars` without a declaration, and `sets` is not allowed in a block. (S6.8, S7.1, S7.3, S10.2)

Rationale: spec 6.8 asked for a load-time collision check on names only known at run time (step `a-b` var `c` and
step `a` var `b.c` both mangle to `ORDO_VAR_A_B_C`). Declarations make the check possible.

Rejected:

- A run-time collision check that fails the step: the error shows up after earlier steps ran.

## D39 References checked at load

Decision: at load, `steps.<id>` must exist and be an earlier main step (finally steps may reference any main step);
`gates.<n>` must be declared on that step and `vars.<n>` declared (D38); `parsed.<n>` must belong to a parser declared
on that step (the exact `tf.*`/`tf_apply.*` names, or the `ansible.<host>.<counter>` and `ansible.total.*` shapes).
Any failure is exit 10. (S6.8)

Rationale: spec 6.8 covered executors, resources, artifacts and inputs, not step references.

Rejected:

- Resolving references only at run time: a typo surfaces after earlier steps ran.

## D40 Names of parser gates

Decision: parser gate names are `ansible.<host>.<counter>`, where host is `[A-Za-z0-9_.-]+` and the counter, the last
segment, is one of the seven recap counters. A recap host named `total` is a parser error. Contract names keep their
grammar. (S6.8, S10.7)

Rationale: inventory hosts can contain `-` or uppercase letters, and a host named `total` collides with
`ansible.total.*`.

Rejected:

- Mangling host names to the contract grammar: two hosts could map to one name.

## D41 Which failures can be waived

Decision: a waiver is offered only when the value was present (reasons `mismatch`, `not-an-int`, `not-a-time`), never
for `missing`, `duplicate`, `unresolved-reference`, `parser-error` or `parser-not-run`. (S10.6)

Rationale: a referenced waived gate yields its recorded actual value (S10.4); a gate without a value has nothing to
yield.

Rejected:

- Waiving any declared-waivable gate: references to it would resolve to nothing.

## D42 Order of work at step end

Decision: contract gates are always evaluated, also after an rc failure (S10.2). Scriptless parsers (`ansible-recap`,
`terraform-apply`) also run after an rc failure, because they read output already in memory, and their gates are
recorded. Produced-artifact hashing and parser scripts run only after rc passed; a parser that does not run for that
reason fails its gates with reason `parser-not-run` (not waivable). A missing artifact gives reason
`artifact-missing` (not waivable). `waived` counts as passed for consumers and for opens/closes. (S10.2, S11.8)

Rationale: the spec's lists conflicted (parsers read artifacts before the step could pass). Evaluating what is
already in memory gives the human the most information about a failed step.

Rejected:

- Skipping everything after an rc failure: loses gate values the output already holds.

## D43 Artifact details (amended by D84, D85, D99, D194)

Decision: ordo creates `<console_root>/<run-id>/` after approval. `hash_command` stdout must start with 64 hex digits
followed by whitespace or end of line; anything else is an error. Paths follow D32's grammar. A produced path must be
a regular file, checked with `symlink_metadata` through `console_root` (V4, D59). Non-sensitive files stay until
`ordo prune` removes the run. Sensitive files are deleted after the finally steps; a failed deletion is a warning,
`deleted: false`, listed by `status` and `doctor`. (S11.8)

Rationale: the spec left directory creation, hash output parsing, the path grammar, symlinks and lifetimes open.

Rejected:

- Deleting every artifact at run end: removes evidence the record refers to; deletion is an operator action (D11).

## D44 `tf.no_changes` with imports (amended by D77)

Decision: `tf.no_changes` also requires `tf.import` = 0. V7 settles whether `deferred` entries need the same
treatment. (S10.7)

Rationale: an import whose actions are `["no-op"]` would otherwise give `no_changes = true` for a plan that changes
state.

Rejected: none considered.

## D45 Parser scripts (amended by D82)

Decision: a parser script's hand-off file is `<n>-parser-<k><ext>`; it always runs on pipes, never tty; an optional
`timeout` has no default, as for steps; its stderr is stored, redacted, in `steps/<n>/parser-<k>.err.raw` with its
sha256 in `record.json`. (S7.1, S10.7, S12.3)

Rationale: the step's own hand-off name would collide, and the spec named no place for parser stderr.

Rejected: none considered.

## D46 Finally details (amended by D123)

Decision: finally steps run in declared order; every `always` step runs even after an earlier finally step failed.
There are no waiver stops in finally steps; failures are recorded. Finally steps run only if at least one run step was
spawned; otherwise each is `skipped`. If a tree changed at the re-check before a finally step, that step is offered
instead of run, with the change highlighted. Accepting an offer is `y`, recorded as approval `finally:<id>`. A finally
failure fails a run that had succeeded. Step numbers continue after the main steps. (S11.4, S12.3)

Rationale: the spec left order, failures, waivers, the nothing-ran case, tree changes and numbering open.

Rejected:

- Stopping at the first failed finally step: clean-up steps after it would not run.

## D47 Finally steps after a crash (amended by D85, D91, D92, D127, D156)

Decision: at approval the approval document is stored as history in `runs/<id>/approval.json`. Recovery creates a new
run with `definition.source = "recovery"` and `recovers: <run>`. Its document is the finally steps from the stored
document, after checking its sha256 against the `approved` event, plus the journal vars they would receive; the vars
are part of the hashed recovery document. The document states the original definitions commit and records the
current tree states; a HEAD that differs from that commit is highlighted, and the D30 re-check applies between the
recovery approval and each step. The human approves it by short hash like any run. (S11.6, S12.3)

Rationale: hard rule 3 requires the executed text to be an in-memory approved copy; after a crash there is none.
A new human approval of a document built from history keeps disk as history and the human as the authority.

Rejected:

- Executing the stored text after a `y`: disk would be authority to execute.

## D48 Locks across stages

Decision: pipeline locks are held for the whole run. A step or executor lock the run already holds is not taken again
and not released after the step. In P1 one operator client runs one run at a time per project (`console.lock`), so
contention comes only from another holder of a lock file; deadlock between concurrent runs is open point O15 (P2).
(S11.2)

Rationale: taking a held lock again in the same process is reported busy; the overlap between levels was unstated.

Rejected:

- Releasing and re-taking pipeline locks around steps: another run could take them in between.

## D49 Blackout details (amended by D88, D94)

Decision: `weekdays` and `days` combine with AND. For a window that crosses midnight the conditions are evaluated on
the start day. `from == to` is a load error. Local times resolve with jiff's `Disambiguation::Compatible`. An override
applies to one step's start. Approve steps are exempt. jiff's bundled tz database is used on every OS and its version
is recorded. (S6.4, S6.8, S11.2, S12.3)

Rationale: the spec left combination, midnight, DST, override scope and tz data open; the same window must behave the
same on Windows and Linux.

Rejected:

- The OS tz database: a Debian without tzdata or a musl build would behave differently.

## D50 Obligations (amended by D90)

Decision: `closes` with none open is a warning (`obligation-not-open`) and the step still passes. `opens` when
already open rewrites the file, keeps the earlier opener in `previous`, and warns `obligation-reopened`. New
interactive command `ordo dismiss <name>`: it prompts for a note and exits 14 in an agent context. (S11.7, S13.1)

Rationale: the spec left both edge cases and the dismiss path open.

Rejected:

- Failing the step on either edge case: the step's own work succeeded.

## D51 One bad pipeline file refuses the config

Decision: an invalid pipeline file refuses every command that loads the config, `submit block` included (exit 10).
(S6.8)

Rationale: spec 6.1 has no partial configs; the same rule applies to pipeline files.

Rejected:

- Per-pipeline errors that block only that pipeline: a partial config.

## D52 Probes in P1 (amended by D148, D153)

Decision: probe pipelines are parsed and validated in full, so the schema is stable; `start` refuses `kind = "probe"`
until P3. (S7.1)

Amended in P3-T3: nothing had refused them. Now `ordo start`, `ordo submit pipeline`, `ordo validate` of a start request
and the take of one that is queued already do, before any form, command or lock: exit 10. The take ends the run
`rejected`, `invalid`.

Amended in P3-T11: the refusal names `ordo refresh <probe>`, which is what runs a probe now (D153). Its text was "probes
run from the console's refresh (P3)".

Rationale: the schema must not change when P3 adds probe execution.

Rejected: none considered.

## D53 `validate` detects the input kind

Decision: input whose first non-whitespace character (after a UTF-8 BOM, if present) is `{` is a submission, block or
start by its `kind`. Otherwise it is TOML: with a `kind` key a pipeline, without one a project config. `--kind`
overrides the detection. (S13.1)

Rationale: P1 adds two input kinds to `ordo validate`.

Rejected:

- A required `--kind`: the detection is unambiguous for every valid input.

## D54 Raw files re-hashed on read

Decision: every `show` form and `log` re-hash every raw file with a sha256 in the record (parser stderr included) of a
released run. A mismatch counts as a release mismatch: stderr `ordo: output hash mismatch for <run> step <n>
<stream>`, JSON `release_mismatch: true`, output withheld. `ordo release` re-hashes first and refuses on a mismatch
(exit 13). (S12.3, S13.3)

Rationale: carried from the P0 review; release hashes the record, and the record names the raw files' hashes.

Rejected: none considered.

## D55 `record_schema` stays 1

Decision: the P1 record changes are additive (new approval `what` values, `recovers`, finally numbering, block
`parsers`, the start submission kind, D68, D72), so `record_schema` stays 1. (S12.3)

Rationale: there is no consumer of the record format before 1.0.

Rejected:

- `record_schema` 2: a version bump without a consumer to protect.

## D56 A network exception for fixtures (withdrawn)

Decision: withdrawn in the P1 review. There is no network exception beyond D17 and D25. Fixture output for V7, V8 and
V9 comes from Rens running generic configurations at the pinned versions; V21 was settled by the reviewer's citation
(D11).

Rationale (of the withdrawal): the fixtures can be produced without ordo's environment reaching the network.

Rejected:

- A scoped download of Terraform and ansible-core: widens D17 for output Rens can produce.

## D57 P1 in two generated plans

Decision: P1 is one phase with one spec amendment reviewed as a whole and two generated plans with continuous
`P1-T<n>` numbering: P1a (pipeline core, P1-T1..P1-T20) and P1b (artifacts, parsers, O14 and command choices, multi
via command, blackout, obligations, crash-recovery offers), with a handover after P1a. (S19)

Rationale: P1 was larger than P0; P1a needs no external-tool VERIFY item, P1b does.

Rejected:

- One plan: too large to review and execute in one piece.
- Two phases: the spec amendment covers both halves.

## D58 What counts toward `changed_tasks` (amended by D80)

Decision: handlers count under their own name; loop lines count once per task; diff text is skipped. (I) until the
V9 fixtures confirm or correct it. Confirmed by the V9 fixtures (2026-12-20, ansible-core 2.21.4); no longer (I).
(S10.7)

Rationale: spec 10.7 did not cover `RUNNING HANDLER` headers, loop lines or `--diff` blocks.

Rejected: none considered before the fixtures.

## D59 Deleting a symlinked artifact (V4) (amended by D84)

Decision: every path component under `<root>/<run-id>/` is checked with `symlink_metadata`, not only the last one,
both at hash time and at delete time. A symlinked component anywhere fails hashing (`artifact-missing`) and is never
deleted through. A final-component symlink is removed with the fixed argv `rm -f -- <root>/<run-id>/<path>` through
`argv_prefix`, or with `remove_file` when there is no prefix. Any failure is recorded as `deleted: false` plus a
warning, and `status` and `doctor` list it. (S11.8)

Rationale: V4 showed that deleting a symlink through `\\wsl.localhost` fails with os error 3 and leaves the link; `rm`
and `remove_file` follow parent links out of the root, so a symlinked parent must never be deleted through.

Rejected:

- Checking only the last component: a symlinked parent directory escapes the root.
- `rm -rf --` of the whole run directory at run end: deletes through links as well.

## D60 Line-ending-only differences (amended)

Decision (amended in the P1a review to option C): there is no byte rule. Line-ending-only differences follow `git diff
HEAD` on the private index copy. Requirement 4 of spec 9.6 states this; under `core.autocrlf=input` a CRLF file in the
worktree therefore runs with bytes that differ from the commit, and spec 9.6 documents it. (S9.6)

Rationale: V17 showed four configurations where `git status` reports ` M` and `git diff HEAD` reads clean. The first
decision (option B: compare the raw bytes of stat-dirty candidates with `cat-file --filters HEAD:<path>`) reported a
touched LF file dirty under Git for Windows' system `core.autocrlf=true`, contradicting requirement 4 and two P0
tests. A probe of option A (compare only where the clean-filtered bytes differ from the index blob) on Windows (git
2.52.0.windows.1) differed from `git status --porcelain` in all four line-ending cases and agreed in the P0 set-ups,
so the gated fallback, option C, applies.

Rejected:

- Option B (the byte rule as first decided): contradicts requirement 4 on a touched file under `core.autocrlf=true`.
- Option A (index comparison): disagrees with `git status` in every line-ending case probed.

## D61 Submodules are not pinned

Decision: spec 14.2.4 states that submodule contents and gitlink changes are not pinned. The approval view and the
record list each tree's gitlinks (D68). Detecting a moved gitlink is open point O16. (S9.6, S11.1, S14.2)

Rationale: the check never looks into submodules (`--ignore-submodules=all`); looking would need git to run inside
them, which widens the hardening surface.

Rejected:

- Refusing trees with a modified gitlink: needs git inside submodules.

## D62 Status-only keys

Decision: `status.showUntrackedFiles` and `core.ignorecase=false` on a case-insensitive filesystem follow ordo:
pinning counts every untracked non-ignored file (S14.2.4), and a case-only rename reads dirty on both sides.
Requirement 4 names these keys as expected differences. (S9.6)

Rationale: V17 showed that both keys change only what `git status` displays, and that ordo's check is the stricter
side.

Rejected:

- Following `status.showUntrackedFiles=no`: untracked files would escape pinning.

## D63 Keys that hide edits

Decision: `core.ignoreStat=true` and `core.checkStat=minimal` at any applying level are refused like
`core.splitIndex`: `dirty-check-failed`, with a message naming the key. `core.ignoreStat` is read with
`config --type=bool --get-all`, so every boolean form counts as true, and a value git cannot parse is
`dirty-check-failed`. (S9.6)

Rationale: V17 showed that `ignoreStat=true` hides an appended edit from both `git status` and the check, and
`checkStat=minimal` hides a same-size edit with its mtime restored.

Rejected:

- Refusing only `ignoreStat`: `checkStat=minimal` also hides edits.
- Comparing the string `true`: `2`, `on` and `yes` are also true to git.

## D64 `{{` in scripts

Decision: `{{` is allowed in scripts, inline or from a file; scripts are never scanned for templates. Elsewhere `{{`
is allowed only in title, locks, opens, closes and no_gates. (S7.1)

Rationale: scripts legitimately contain `{{` (Go templates, `docker --format`, Jinja), and script files were already
not checked; inline and file scripts now behave the same.

Rejected:

- Refusing `{{` in inline scripts only: inline and file scripts would differ.

## D65 A forbid match in a pipeline is exit 11

Decision: a forbid match in a pipeline script refuses the config with exit 11 (policy refusal), not 10; every command
that loads the config refuses with 11. (S6.8)

Rationale: spec 13.3 lists forbid as a policy refusal.

Rejected:

- Exit 10: a forbid match is a valid definition refused by policy, not an invalid one.

## D66 Cancel during the finally phase (amended by D95)

Decision: a cancel while a finally step runs kills it (outcome `cancelled` or `unknown_on_target`); each remaining
finally step is then offered `y/N`, `always` steps highlighted, as in crash recovery. A second cancel or end of input
at such an offer records it and every later finally step as `skipped`. The cancel does not change the result the main
phase already had: a run that had already failed stays `failed` (exit 1), and the record shows the killed finally step
`cancelled`. (S11.4)

Rationale: clean-up steps should not be dropped silently because one of them was cancelled, and they must not run
without the human either.

Rejected:

- Skipping every later finally step (as first implemented): `always` clean-up would be lost without a choice.
- Letting the cancel turn the run `cancelled`: hides that the main phase had failed.

## D67 A source step that did not set its var

Decision: a source step that ran but did not set a declared name exactly once gives the placeholder comment
`# ORDO_VAR_<STEP>_<NAME>: step <id> did not set it`; only names set exactly once are exported. Every unassigned slot
is followed by a line that clears the variable (`unset` in bash and sh, `Remove-Item Env:<NAME> -ErrorAction Ignore`
in pwsh), so no inherited value fills it, and it is recorded as the step warning `var-unassigned`. A `::set` value
with CR or NUL is never exported (warning `var-not-exported`). A fill error at step start fails that step (reason
`preamble-failed`, not spawned) and the run continues to its finally steps. (S8.1)

Rationale: D28 covered only a source step that never ran. An inherited environment value must never stand in for an
unassigned slot, and a variable never aborts a run.

Rejected:

- Leaving the variable as inherited: an implicit value from the operator's environment.

## D68 `trees[].gitlinks` in the record

Decision: each execution tree in the record lists its gitlinks (D61); the field is skipped when empty, so P0 records
serialise unchanged. (S12.3)

Rationale: the record must show what was not pinned.

Rejected: none considered.

## D69 Lock names checked at prepare (amended by D90)

Decision: every lock name (pipeline and step) is rendered and checked when the run is prepared, before approval. An
invalid name ends the run `rejected`, reason `invalid`, exit 10. A step therefore never fails at run time for an
invalid lock name. (S11.1)

Rationale: all inputs are known at prepare; refusing before approval is earlier and simpler than a run-time refusal.

Rejected:

- Failing the step before spawn: later than necessary, and needs a new engine cause.

## D70 `wait` reports an offered finally step (amended by D104)

Decision: while the operator client asks about an offered finally step, `wait`'s `next` is `finally <step>`. (S13.4)

Rationale: the run waits for a human action, and the agent should see which one.

Rejected:

- `none`: hides that the run waits for the human.

## D71 Withholding pipeline values before release (amended by D93)

Decision: before release, the agent view of a pipeline run also drops each step's `text` and each gate's `resolved`;
finally steps are withheld like main steps. Block records are unchanged. A gate's resolved operand goes through the
redaction rules like its actual value; references to earlier gates resolve from the unredacted values held in memory,
never from the record. (S12.4, S10.4)

Rationale: a step text carries earlier steps' `::set` values (D28) and a resolved operand can carry an earlier gate's
actual value (D39); spec 12.4 withholds both kinds of value, and redaction happens before disk.

Rejected:

- Withholding only `actual`: the same value leaks through `resolved` or the next step's text.

## D72 Records of steps without a process

Decision: the fields only a process has (`executor`, `handoff`, `io`, `killed`, `normaliser`, `lossy_chars`, `output`)
are optional in record_schema 1 and absent for approve steps and for run steps that were never spawned. Steps that ran
carry them as before. (S12.3)

Rationale: neutral placeholder values (`handoff = "stdin"`, `executor = ""`) would state things that did not happen.

Rejected:

- Neutral values in required fields: the record would claim a hand-off and an I/O mode that never existed.

## D73 `submit pipeline --context`

Decision: `submit pipeline` takes `--context <text>`, which fills the start request's `context`; `submitted_by` stays
unset from the CLI. (S7.4)

Rationale: spec 7.4 has `context` in the request, but the command line gave no way to set it.

Rejected: none considered.

## D74 Lints of pipeline steps

Decision: the run approval's `lints` list stays flat; each message is prefixed with the step id
(`<step>: <message>`). (S11.1)

Rationale: a flat list without the step id does not say where the lint applies.

Rejected:

- Nested lints per step: changes the record shape for one display need.

## D75 Declining the input form

Decision: an empty answer, Ctrl-C or end of input in the operator's input form ends the run `rejected`, reason
`declined`, exit 5; a run record exists. The same holds for `ordo start`. (S7.4)

Rationale: the human declined before approval; the request is answered and recorded.

Rejected:

- Leaving the request queued: a declined request would be offered again.

## D76 Arrays absent from `terraform show -json`

Decision: in the `terraform-plan` parser an absent `resource_changes`, `output_changes` or `resource_drift` means an
empty array, and an absent `importing` means the resource is not imported. A present field must have the documented
shape: `resource_changes` and `resource_drift` an array of objects with `address` and, where actions are counted,
`change.actions` (an array of strings), `resource_drift` using the same object structure as `resource_changes`;
`output_changes` an object of output name to a change with `actions` (an absent one is empty). Any other shape is a
parser error. The present
form of `resource_drift` at 1.16.4 is settled by the drift fixture (V7, 2026-12-20): entries with `address`, `mode`,
`type`, `name`, `provider_name` and `change.actions` (`["delete"]` for a file removed outside Terraform), in the
normal and in the refresh-only plan. (S10.7)

Sources: https://developer.hashicorp.com/terraform/internals/v1.2.x/json-format ("resource_drift" uses the same
object structure as "resource_changes"); Terraform's `internal/command/jsonplan/plan.go` at v1.5.7 declares
`ResourceDrift ... json:"resource_drift,omitempty"` and `ResourceChanges ... omitempty` (seen through
third-party-mirror.googlesource.com/terraform/+/56211c3533159ce6f2744b2cb7c0b52d44afcd27/v1.5.7/internal/command/jsonplan/plan.go,
retrieved 2026-12-20 by the reviewer). Both are older than the pin; the 1.16.4 fixtures agree: `resource_drift` is
absent in every plan without drift, `resource_changes` in both refresh-only plans.

Rationale: spec 10.7 made an absent field a parser error until fixtures settled it; at 1.16.4 every plan without
drift would fail.

Rejected:

- Keeping absent fields a parser error: every plan without drift fails.
- Accepting a present `resource_drift` of any shape: a changed format would count silently.

## D77 Partial plans

Decision: the `terraform-plan` parser accepts `format_version` major 1 with minor 2 or higher. At that format
`errored` and `complete` are required booleans. `errored: true`, `complete: false` or a non-empty `deferred_changes`
is a parser error. `applyable` is not read: it is false for every plan without changes. Settles D44's open point on
deferred entries. (S10.7)

Rationale: an errored or incomplete plan lists only part of its changes and could read `tf.no_changes = true`.

Rejected:

- Exposing `tf.errored` and `tf.complete` as values: every pipeline author would have to remember the gate.
- Ignoring them: a partial plan reads as "no changes".

## D78 Parser sets

Decision: parser values are typed, a string or a set of strings. `ansible.hosts`, `ansible.changed_tasks` and
`tf.addresses.*` are sets. A set comparator over a parser set uses its exact elements; operands use the list form. A
parser set may be referenced only as a `set` operand in a gate; a reference anywhere else (a preamble var, a display
string, a string, int or time operand) is a load error. The record stores a set's `actual` as a JSON array, each
element redacted on its own before the record is written. (S10.3, S10.4, S10.7)

Rationale: task names contain spaces in every Ansible fixture and resource addresses can (`x["a b"]`); split on
ASCII whitespace, the set would be wrong.

Rejected:

- Newline-joined parser sets with a second splitting rule in `set`: one comparator with two rules.
- A parser error for an element with whitespace: `changed_tasks` would be unusable.

## D79 Bounds of the recap block

Decision: the `PLAY RECAP` block is the lines after its header up to the first empty line (after normalisation) or
the end of the output. Trailing ASCII whitespace on a host line is ignored. Each of the seven counters appears
exactly once, in the order `ok`, `changed`, `unreachable`, `failed`, `skipped`, `rescued`, `ignored`. Lines after the
empty line are not part of the block. (S10.7)

Rationale: the spec did not say where the block ends; every recap fixture ends its host lines with three spaces and
the block with an empty line.

Rejected:

- The block running to the end of the output: callbacks that print a timing summary after the recap would be parser
  errors.

## D80 `changed_tasks` line forms

Decision: a task name is the text between `TASK [` (or `RUNNING HANDLER [`) and the last `]` before the run of `*`,
taken verbatim (a role prefix `role : name` stays part of it). A status line counts when it starts with `changed: [`,
whatever follows the host (`[host -> delegate]`, `=> (item=...)`, `=> {...}`). An ignored failure (`fatal: ...` then
`...ignoring`) does not count, so `ansible.total.changed` and the size of `ansible.changed_tasks` can differ; the docs
say so. D58's rules (handlers under their own name, loop lines once per task, diff text skipped) hold on the
2026-12-19 fixtures; they and this decision stay (I) until the stdout-only recapture shows the same forms, and the
delegated form until its fixture exists (V9). Confirmed by the V9 recapture (2026-12-20, ansible-core 2.21.4), the
delegated form included; no longer (I). (S10.7)

Rationale: the fixtures showed forms D58 did not cover: role prefixes and `]` in names, delegated hosts, ignored
failures that the recap counts as changed.

Rejected:

- Counting `fatal: ... "changed": true` followed by `...ignoring`: it parses JSON out of Ansible's display output.

## D81 Counts absent from the apply line

Decision: `tf_apply.imported` is `0` when the matched form has no `imported` part: absent from the matched 1.16.4
form means 0 (fixtures 01-03 against 05). `tf_apply.forgotten` has no form at 1.16.4; a gate on it fails with reason
`missing`, not waivable. A line with a `forgotten` part stays a parser error until a fixture shows it (V8). The no-op
apply uses the add/change/destroy form; there is no separate "no changes" form at 1.16.4. (S10.7)

Rationale: the spec's own example gate `tf_apply.imported` against `tf.import` would otherwise fail on every apply
without imports.

Rejected:

- `missing` for an absent `imported` as well: fails the common case.

## D82 The preamble of a parser script

Decision: a parser script's preamble holds its step's static assignments (run id, step id, inputs, `ORDO_ARTIFACTS`,
the `ORDO_ARTIFACT_<NAME>` of every artifact the step produces or consumes and of the artifact the parser names), the
var slots the step itself received, filled with the same values or the same comments as in the step (D28, D67), the
helpers and `init`. It has no `ORDO_NONCE` slot: its stdout is never read for contract lines. Its static text is in
the run's approval document with its own placeholders; its final text is in the record per parser. (S10.7, S8.1)

Rationale: spec 10.7 says the parser script runs "exactly like a run step" without saying what its preamble holds.

Rejected:

- A minimal preamble without inputs and vars: "exactly like a run step" would be false, and a script needing a
  workspace name would have no way to get it.

## D83 Artifacts across executors

Decision: a step that consumes an artifact, and a parser that names one, use the producing step's executor; anything
else is a load error. `[executors.<name>.artifacts]` on an executor with `target = "remote"` is a load error.
(S6.3, S6.8, S8.1, S11.8)

Rationale: an artifact lives under its producer's `root`; a consumer on another executor would need a path in a
namespace the config never states, and a remote executor has no `console_root` ordo can reach.

Rejected:

- Allowing another executor whose `console_root` equals the producer's: two config strings naming one directory is
  inference ordo otherwise avoids.

## D84 The run's artifact directory (amended by D120)

Decision: ordo creates `<console_root>/<run-id>/` with `create_dir`, not `create_dir_all`, after approval and before
the first step. `console_root` must exist and must not be a symlink; if `<run-id>` already exists, the run fails
before its first step with reason `artifact-dir-exists`. The `<run-id>` component is part of every per-component
`symlink_metadata` check (D59) at hash time, at delete time and when `ordo prune` removes `<console_root>/<run-id>/`;
a symlinked `<run-id>` is never deleted through. The race between a check and the action that follows it is
accepted: agent and operator are the same user and ordo is not a sandbox (S14.1). (S11.8, S12.5)

Rationale: run ids are guessable; a pre-created or swapped `<run-id>` symlink would point hashing and deletion
elsewhere, and the spec checked only the components below it.

Rejected:

- Checking only below `<run-id>`: the directory itself can be the link.

## D85 Deleted, already absent, and leftover sensitive artifacts (amended by D112, D194)

Decision: a sensitive file already absent at deletion is `deleted: true` with detail `already-absent`. Every
operator-client start retries every `deleted: false` file first, before anything else, and journals an
`artifact-deleted` event for each attempt in that run's journal, which stays append-only after `ended`. The target
is the run's stored root, read from `approval.json` only after its sha256 matches the `approved` event, and the path
from the record, re-validated against the D32 grammar, with the D59 per-component check including `<run-id>` (D84).
It is never `-r` and never through a shell. A failed retry stays `deleted: false` with a warning. When
`approval.json` is missing or its sha256 does not match, nothing is deleted: a warning, and `status` and `doctor`
list the file. `record.json` is never rewritten; `status`, `doctor` and `show` combine the record with the
`artifact-deleted` events.

Crash recovery (S11.6) takes every target from `approval.json` the same way, hand-off directories included, never
from the current project config. `approval.json` is stored at approval for every run kind, blocks included (D47
stored it for pipelines only). A run without one (made before it was stored) gets a warning and is listed by
`status` and `doctor`; nothing of it is deleted through the current config. (S11.6, S11.8, S12.1)

Rationale: a finally clean-up (the spec's own example) removes the file before ordo does; nothing retried a
leftover; and the release hash covers `record.json`, so a later deletion cannot be written into it.

Rejected:

- Retrying only through `ordo prune`: a sensitive leftover would sit until a prune.
- No retries: leftovers stay until the human removes them by hand.
- Taking the root from the current project config: the config may have changed since the run (another ref, a
  removed executor).

## D86 Artifacts in finally steps

Decision: finally steps may declare `consumes` but not `produces`. An artifact that was never produced, failed its
hash, or was deleted fails the consuming finally step with reason `artifact-missing` before anything is spawned; the
other finally steps still run (D46). (S7.1, S11.4, S11.8)

Rationale: the spec allowed `consumes` on run steps without saying whether finally steps count, nor what happens
when the producer never ran.

Rejected:

- No artifacts in finally steps at all: a clean-up step that needs the plan file's path would have to guess it.

## D87 Freshness of the executor check (amended by D111, D129, D133)

Decision: a check result is keyed by the sha256 of the executor snapshot it ran for. When a run is taken and its
snapshot has no result for that key (the definitions moved since the operator client started), the check runs then,
before the approval view. `verified` is true only for `check: "passed"`; an executor without `check` is
`check: "none"`, `verified: false`, and shown as unverified. The check tries the executor's `locks` and does not wait
for them; a busy lock records `check: "failed"` with the lock named. (S6.3, S12.3)

Rationale: the definitions are read again at take; a result from the client's start could belong to a different
`check` argv than the run's snapshot carries. "verified" for an executor without a check was undefined.

Rejected:

- One result per executor name for the client's lifetime: a run could show a result for an argv it does not carry.

## D88 Where blackout windows apply (amended by D123)

Decision: blackout is checked before every run step, finally steps and blocks included. A `choices.command` is
checked against its executor's locks: inside a window the input form stops and offers an override with a note,
recorded as approval `override:choices:<input>`. The executor check is exempt. `days = "a-b"` requires
1 <= a <= b <= 31 (a load error otherwise, no wrap-around); a day the month lacks never matches. While a run is
blocked by a blackout, `wait` reports `next: "none"` and `note: "blocked by blackout until <RFC 3339 UTC>"`.
(S6.4, S7.5, S11.2, S13.4)

Rationale: the spec named only pipeline run steps; a block and a choices command also execute on an executor with
locks, and ordo cannot verify that a script is read-only (D10).

Rejected:

- Exempting `choices.command` as a listing: read-only cannot be verified.

## D89 The empty multi set

Decision: in the operator's input form a line holding only `-` is the empty set; an empty line still declines (D75).
On the command line `--input k=` given once, with no other `k=`, is the empty set; in a start request it is `[]`. `-`
is refused as a choice value (a glob match or a command output line), so the marker cannot collide with a choice.
(S7.4, S7.5)

Rationale: D37 allows the empty set and D75 makes an empty answer a decline; the form needed another way to say
"none".

Rejected:

- The empty set only from an agent request: the human could not choose it.

## D90 Obligation names at prepare; `ordo dismiss` outcomes

Decision: `opens` and `closes` names are rendered and checked when the run is prepared, like lock names (D69): an
invalid name ends the run `rejected`, reason `invalid`, exit 10, before approval. `ordo dismiss <name>` exits 12
when the obligation is not open. An empty note, Ctrl-C or end of input dismisses nothing and exits 5. (S11.7, S13.3)

Rationale: spec 11.7 still failed the step at run time although D69 moved lock names to prepare; `dismiss` had no
outcomes for "not open" and "no note".

Rejected:

- Keeping the run-time failure for obligation names: inconsistent with D69.

## D91 The scope of a recovery run (amended by D127, D156)

Decision: every step's `step-ended` event is journaled when the step ends, with its exported vars (D92). A failed
write is a recorded warning, never dropped silently, and leaves the step counted as in flight. A recovery document
lists finally steps with a `step-ended` event as "already ran: <outcome>" and leaves them out; a finally step in
flight (started without `step-ended`) is included and highlighted. Declining the offer creates the recovery run and
ends it `rejected`, reason `declined`. The interrupted run's journal names the recovery run (`recovered-by`, status
`recovered_by`) only after the human's answer: after a decline, or once an approved recovery run has stored its
approval document. From then on it is not offered again. A client that dies during the offer leaves the run to be
offered again; a recovery run that is itself interrupted is offered like any interrupted run, its document carrying
the recovered run's declared names, artifacts, ended steps and vars. A recovery run takes the pipeline locks and obeys blackout like any run (D48, D49). (S11.6,
S12.1)

Rationale: a crash during the finally phase would otherwise offer clean-up that already ran; the journal wrote
`step-ended` only at run end, so after a crash it did not say which steps had finished.

Rejected:

- Offering every finally step: a clean-up that succeeded could run twice.
- Offering a declined recovery at every start: the human already answered.

## D92 Recovered vars that were redacted

Decision: the journal records each exported var with `redacted: true` when redaction changed its value. A recovery
run does not export such a var: its slot becomes `# ORDO_VAR_<STEP>_<NAME>: value redacted in the journal` followed
by the clearing line, with the step warning `var-unassigned` (D67's form). (S8.1, S9.4, S11.6)

Rationale: the journal holds vars redacted (redaction before disk); exporting `[REDACTED...]` text would hand a
finally step a wrong value as if it were the real one.

Rejected:

- Exporting the redacted text: a wrong value presented as the value.
- Journaling unredacted values: breaks redaction before disk (hard rule 8).

## D93 Withholding the new outputs before release

Decision: before release the agent view also drops the `choices.command` output (its values stay: they are inputs
in the approval document) and the executor check's output (`check` status stays), and `log` exits 8 for parser
stderr like any stream. (S12.4)

Rationale: P1b adds three outputs spec 12.4 did not name.

Rejected:

- Withholding the choice values too: the agent could not see which inputs ran.

## D94 The tz database version in the record

Decision: the record states the IANA version of the bundled tz database as `jiff_tzdb::VERSION` (e.g. `2026f`),
together with the jiff-tzdb crate version. A test asserts that the version is present and that Cargo.lock holds
exactly one jiff-tzdb version. (S11.2, S12.3; V35)

Rationale: V35: jiff 0.2.46 does not expose the version; jiff-tzdb 0.1.10, the crate jiff bundles under
`tzdb-bundle-always`, exposes it as `pub static VERSION: Option<&str>` (`Some("2026f")`).

Rejected:

- Recording only the crate version from a constant: the IANA version is available.

## D95 A cancel during the finally phase of a succeeded run (amends D66)

Decision: a cancel during the finally phase of a run whose main phase succeeded ends the run `cancelled`, reason
`finally-cancelled`, exit 3, or exit 4 when the killed finally step is `unknown_on_target`. A failed main phase, or a
finally step that failed before the cancel, keeps the run `failed` (D66). The offers after the cancel do not change
the state. D66's rejection of "letting the cancel turn the run `cancelled`" applies to the failed case only.
(S11.4, S13.3)

Rationale: the run ended `succeeded` with exit 0 although a clean-up step was killed; an agent would read success.

Rejected:

- Keeping `succeeded`: exit 0 after a killed clean-up.
- Counting the cancelled finally step as failed (`finally-failed`, exit 1): turns a human action into a step failure.

## D96 Editing old entries in this file

Decision: an old entry may be edited only to add "superseded by D<n>" or "amended by D<n>", or to fill in a
placeholder the entry itself marked pending. Anything else is a new D. The header states this rule. D11's sources
(filled in P1-T20) were such a placeholder and stay; D9's globset line returns to its text before P1-T20 plus
"(amended by D32)". A dependency line in a later D that amends D9 counts as a D9 line: for D9's own rule, for D17
("crates.io for dependencies with a D9 line") and for hard rule 10. D9's intro line is marked "(amended by D96)".

Rationale: P1-T20 edited D9 and D11 in place although the header allowed only "superseded by"; the D11 edit filled
the placeholder D11 announced, the D9 edit restated D32.

Rejected:

- Ratifying both edits under the old header: a header the file itself breaks.
- Reverting both and restating them as new entries: noise for a citation D11 announced as pending.

## D97 jiff with its tz database bundled on every OS

Decision: jiff is built with the feature `tzdb-bundle-always`, which brings in the jiff-tzdb crate (the IANA tz
database compiled in). jiff-tzdb is also a direct dependency, for its `VERSION` (D94). The Cargo change lands with
the blackout task (P1-T35). (S11.2; D9, D49)

Rationale: D49 and spec 11.2 already state that ordo builds with `tzdb-bundle-always`; the workspace manifest had
`jiff = "0.2"` without it, so Linux builds would read the system zoneinfo.

Rejected:

- The system tz database on Linux: a musl build or a distro without tzdata behaves differently (D49).

## D98 A choices command is gated like a run on its executor

Decision: before the `run choices command for <input>? [y/N]` prompt, the executor's check result (D87; the check runs
then if this session has none for the snapshot) must be `passed` or `none`; `failed` refuses the form: the run ends
`rejected`, reason `policy-executor-check`, exit 11. The executor's tree gets the D30/D31 checks before the prompt:
HEAD equal to the definitions commit (`policy-head`) and the dirty policy (`policy-<kind>`), each `rejected`, exit 11.
After the executor's locks are taken, right before the spawn, the tree is checked again as for a run step; a change
ends the form and the run `failed`, reason `tree-changed`, exit 1. (S7.5; D30, D31, D34, D36, D87)

Rationale: D36 ran the command on an executor whose check had failed and in a tree nobody had checked; a choices
command executes before any hash approval, so it needs at least the gates a run step has.

Rejected:

- Gating only on the check: the tree the command runs in would be the one unchecked input of the form.
- Leaving it to the run's approval: the command has already run by then.

## D99 Timeouts for `hash_command` and `rm` through the prefix

Decision: `[executors.<n>.artifacts] timeout` (`<int>(s|m|h)`) is required when the executor has `hash_command` or
`argv_prefix`; without it the config does not load (like `check_timeout`, D34). Every `hash_command` run and every
`rm -f --` through `argv_prefix` runs as a fixed argv with that timeout, the whole process tree killed when it
expires. A timeout fails hashing (`artifact-missing`, detail `hash_command timed out`) or leaves the file `deleted:
false` with a warning. (S6.3, S11.8; D34, D43, D59)

Rationale: both commands ran without a bound; a hanging `wsl.exe` would hang the run and, at deletion, the exit
path that hard rule 8 requires to finish.

Rejected:

- A built-in default timeout: an implicit default (priorities).
- Reusing `check_timeout`: a different command with a different cost.

## D100 The operator flows in a library, behind a typed Human interface

Decision: a new crate `ordo-operator` holds every operator flow that is in `ordo-cli` at `671925c` (take, approval
documents, input form, choices commands, blackout waits, waivers, approve steps, finally offers, crash recovery and
recovery offers, executor checks, release, dismiss, prune) and the cancel requests (D107). It talks to the human only
through a typed `Human` interface (run approval by hash, approve step, y/N, required note, input value or choice, the
passthrough cancel question) and writes through an output sink, never `println!`. Each question's acceptance rule is
code in `ordo-operator`, once; line mode (`Term` in `ordo-cli`) and the console supply text and keys only. Line mode
stays byte-identical: insta transcript snapshots of `approve`, `start`, `release`, `dismiss` and `prune`, taken
through the existing PTY harness before the move, pass unchanged after it. Each line-mode change of P2 (D107, D110,
D120, D122, D123, D124, the holder names of D103) is a commit of its own that names the snapshots it changes. (S3,
S17)

Rationale: the console must use the same paths and gates as line mode; at `671925c` those paths call `Term::ask` and
`println!` directly in the binary crate, which no other crate can use.

Rejected:

- The console calling into `ordo-cli`: the binary would be a library for one consumer, and `ordo-cli` needs
  `ordo-tui` for `ordo console` (a cycle).
- A second implementation of the flows in the console: two copies of every gate.

## D101 One withholding and observation module

Decision: the record withholding (`visible`, `withhold_step`), the run observation (`Seen`, `seen`, `rehash`,
`observe`), `declined_note`, `failed_gates` and `exit_for` move from `ordo-cli` to `ordo-store::view`. `show`, `log`,
`wait`, `status`, the console's Agent view and the "agent sees" and exit columns of 3 Runs all call it. A test asserts
that `show --json` and the Agent view give byte-identical JSON for released, unreleased and mismatched fixture
records. (S12.4, S13.4, S17)

Rationale: hard rule 4 depends on one implementation of what the agent may see.

Rejected:

- A copy of the rules in the console: copies drift.

## D102 Concurrent runs in the console

Decision: `ordo console` runs several runs at once, each with its own engine instance and its own per-run job or
process group, on threads. There is one prompt line and one active question at a time; other questions wait in 1 Needs
you, oldest first. An answer carries the question's id, the run id and the document sha256 it was asked for; switching
the active question clears what was typed. A question that is asked again, after a wrong hash for one, keeps its place
and stays the active one, so the next line never goes to another run. At most one step owns the terminal. Line mode
keeps one run per process.
(S9.2, S11.2, S17)

Rationale: the console's tabs presume several runs; an answer must never reach a question it was not typed for.

Rejected:

- One run at a time in the console: line mode in a frame.
- One prompt line per run: an answer typed into the wrong run's line.

## D103 Lock-order admission (closes O15)

Decision: for a run R, P(R) is its pipeline locks and S(R) the union of its steps' step and executor locks, finally
steps included, minus P(R) (as `own_locks`, `crates/ordo-store/src/locks.rs:121-134`), all rendered at prepare (D69).
An active run is a run that holds its pipeline locks. An edge R → Q means S(R) ∩ P(Q) is not empty. A run takes its
pipeline locks only when the graph of the active runs and itself is acyclic; otherwise it is `blocked`, reason
`lock-order`, naming the runs on the cycle, and starts by itself when the graph allows it. The check and the
acquisition are one atomic operation across the client's run threads; among waiting runs the one approved first is
tried first. D48 is unchanged. Section 11.2 lists every wait of a run with its kind and the locks it holds, and the
order inside a step; from that list only pipeline locks are held during a lock wait, so a cycle of lock waits needs
exactly such edges. Choices commands and executor checks only try their locks
(`crates/ordo-cli/src/choices.rs:242-246`, `crates/ordo-cli/src/echeck.rs:134-138`). The holder of a busy lock is
named (O13). (S11.2)

Rationale: only pipeline locks are held while a run waits for a lock (step and executor locks are all-or-nothing and
released after each step; blocks have no pipeline locks), and every run's lock names are known at approval, so the
rule is exact and deterministic.

Rejected:

- S(R) with the run's own pipeline locks in it: a lock already held is never waited for, so its edge refuses runs
  that cannot deadlock.
- Taking every lock at run start: holds step locks across approval waits and changes D48.
- Detecting a deadlock at run time: it still happens and costs a cancel, possibly mid-run.

## D104 A background tty step waits unspawned for the terminal (amends D70)

Decision: in the console, a tty step of a run that does not own the terminal is not spawned until the human gives it
the terminal (`f`). The run is `waiting_human` and `wait --json` reports `next: "terminal <step>"`. The terminal wait
comes after the step's locks, its blackout check and its tree re-check, right before the spawn (section 11.2), so the
terminal is held only while the step's process runs; the blackout check and the tree re-check are repeated once it is
granted (D123). (S9.2, S11.2, S13.4)

Rationale: a tty step spawned without the human's terminal would sit at its prompt while its timeout runs.

Rejected:

- Spawning it in the background: an unseen password prompt and a timeout nobody watches.
- The terminal wait before the step's locks: the run would then wait for locks while holding the terminal, and a
  run waiting for the terminal can hold a pipeline lock that the terminal's holder waits for: a cycle through the
  terminal.

## D105 Leaving an approval view that holds a take (amended by D146)

Decision: Esc, `q` and Ctrl-C in an approval view that holds a take ask `leave without approving? the run ends
rejected, declined [y/N]`; `y` declines (`rejected`, `declined`), anything else stays in the view. (S11.5, S17)

Amended for P3: the view of a refresh asks `leave without approving? the refresh is declined; no probe's result changes
[y/N]`.

Rationale: a take is final (D23); line mode's only ways out of the hash prompt also decline.

Rejected:

- Esc returning to the queue with the take pending: neither run nor answered, and an orphaned take after a crash.
- Esc doing nothing: a key with no visible meaning in the one place where the human may want out.

## D106 Project switch in the console; the state dir at the next start (amended by D135)

Decision: 9 Settings switches the project in process. The switch is refused like a close (S11.5). A switch to another
root of the same project id (a declared clone) keeps the `console.lock` it has, which is the same one, and runs the
rest of the switch. Otherwise the console takes the new project's `console.lock` first and releases the old one only
then, drops every per-project cache, and runs the new project's start sequence (crash recovery with sensitive deletion
first, leftover retries, executor checks, recovery offers). The state dir never changes in a running console: a
changed `state_dir` applies at the next start. The known-projects list comes from the state dir's
`projects/*/project.json` roots only; there is no list of recent projects. Whether another project's console runs is
read with `console_lock_free`, once when 9 Settings opens and on an explicit refresh, never in a loop (D122). (S11.5,
S17)

As built in P2-T40: the switch goes to a known project, or to a directory that the human types, read as
`--project <dir>` is. The new project gets a session, a supervisor and a console of its own; it takes over the command
line, the state dir as resolved at the start, and the view defaults with what is not saved of them, and nothing else.
What was typed for the old project answers nothing in the new one (D141). A project that cannot be opened leaves the
console where it was, with the exit code its own start would have had.

Unlike a close, the switch is also refused while a run of this console is unrepaired (D128): it names the runs, and says
that closing the console ends what is left and that the next start repairs them. It looks before anything is closed and
once more after that; refused then, the console goes on.

Rationale: releasing first can leave the console without a project; a state dir switched at run time would be a fourth
resolution source next to D5's three, and moves the console between lock domains.

Rejected:

- The Restart Manager (Windows) or `/proc/locks` (Linux) as a probe that takes no lock (V45): the Restart Manager made
  a concurrent open of the file fail with os error 32 and lists every process that has the file open, not the holder.
- No switch at all: a restart for a common action.
- A state-dir switch in process: a resolution source D5 does not have.
- Recent projects in a config file: a write nobody asked for.

## D107 Cancel from outside the operator client

Decision: `ordo cancel <id> [--timeout <dur>]` asks its own `cancel the run <id>? [y/N]` and writes a request,
`projects/<project-id>/cancel/<id>.json`, atomically. Both operator clients poll for requests. A request is read with
a size bound, unknown fields refused, `id` checked with `is_id` and against the file name, every field rendered
through D110. A valid request for a run the client runs is journaled (`cancel-requested`), removed, and then does
exactly what the client's own cancel does at that point, without a y/N; section 11.5 derives each point from line
mode's code (a request at the run-approval hash prompt declines, exit 5, as Ctrl-C there does). A request is never
applied at a finally offer: the journal event says so, `ordo cancel` prints it and keeps waiting. A request names what
it is for: `ordo cancel` reads the journal before its y/N, and in the finally phase the question and the request name
the step the run is at (`step`: `n`, `id`). Without `step` a request applies only outside the finally phase; with it,
only while the run is at exactly that step. So a finally step can be cancelled after the run was, and a request that
arrives late never kills a clean-up. A second request for the same run, or the same finally step, does nothing new.
The run journals `finally-step` (`n`, `id`, how the main phase ended) when it arrives at one. At start a client
removes and journals every request for a run it does not run; one it cannot remove or journal is reported and skipped.
`cancel` in the record is the first cancel applied, also when the run ended `rejected`, `declined` or `failed`. The
record states `cancel.source` (`console` or `request`) and, for a request, the requester's labels (`by`, `pid`, `tty`)
as unverified. `ordo cancel` exits 14 in an agent context, 13 in WSL with a non-local state dir, 4 when `console.lock`
is free, 12 for an unknown id, 6 on `--timeout`, else with the run's code once it ended. (S3, S11.5, S13.1, S13.4)

Rationale: a run must be cancellable from outside the terminal that runs it; only the client that runs it holds its
processes and its engine, so only it can make the record, the finally phase and the exit code come out as for its own
cancel (D46, D66, D95).

Rejected:

- The CLI killing the process tree: the client sees an rc, not a cancel, so the record says `failed`, D46 and D95 do
  not apply, and a remote step does not become `unknown_on_target`; per-run jobs are unnamed.
- A local listener: D3's reasons hold; the journal is the acknowledgement, and a peer's identity is the same OS user.
- A request, then a direct kill when the client does not act: a hidden second behaviour.
- A console-only key: no cancel when the console's terminal is out of reach.
- One request that cancels whatever the run is at: one meant for a main step would kill the clean-up it arrives at.
- The step in each `blocked` event: it leaves the time between waits, a tree check for one, without a step.

## D108 console.toml for the console's view defaults (amended by D197)

Decision: the console's view defaults live in `console.toml` next to `config.toml`, with its own type
(`deny_unknown_fields`, `schema = 1`). It holds view keys only (`log_stream`, `log_mode`, `log_follow`, `log_tail`,
`runs_state`, `runs_limit`, `time`, `colour`, `glyphs`, `agent_view`); none changes a gate or behaviour. It is written
only by `S` in 9 Settings, after a diff and a y/N, atomically. An invalid `console.toml` refuses the console at start
as an invalid user config refuses every command (`crates/ordo-cli/src/ctx.rs:308-316`: unreadable exit 13, invalid
exit 10). `time` defaults to `local`: the system zone (jiff's `TimeZone::try_system`) with its numeric UTC offset, UTC
labelled as such when that fails; records stay UTC. Only the console reads it. `config.toml` and section 5 are
unchanged. (S17)

As built in P2-T39: a save changes the lines of the changed keys only, comments stay, and it is refused (exit 13) when
the file is not the one that was read, so a change made elsewhere is never written over.

Rationale: operators pin different ordo versions through their tool manager; a `[console]` table in `config.toml`
would make an older pinned binary refuse the whole user config, since it is read with `deny_unknown_fields`.

Rejected:

- A `[console]` table in `config.toml`: breaks older pinned binaries, and the `toml` crate drops the human's comments
  on a rewrite.
- No persisted defaults: every console start back at the defaults.

## D109 The too-small screen

Decision: below 100×30 the console shows one screen with the size, the minimum, the number of active runs and of items
that need the human. Keys are discarded, not buffered, and a half-typed prompt is cleared. Runs go on; passthrough is
not affected. (S17)

Rationale: nothing may be typed blind into a hash or a note.

Rejected:

- A degraded layout: a second layout for little gain.
- Keeping keys for later: typed without seeing the question.

## D110 Untrusted text on a terminal

Decision: one function shows untrusted text with every control and invisible character as a visible escape, in both
operator clients and in the human-readable text of the agent commands, whether or not stdout is a terminal. JSON
output and `log --raw` stay byte-identical. It covers C0, C1 and DEL (so ESC and every CSI, OSC and DCS sequence),
U+00AD, U+061C, U+200B-U+200F, U+2028-U+202E, U+2060, U+2066-U+2069, U+FEFF and U+E0000-U+E007F. `\n` is line
structure, and is shown as `\n` in a one-line field; `\t` is expanded to a multiple of 8 columns; `\r` is always
shown. Nothing is dropped. Line mode's live echo of a pipe step passes SGR sequences only and shows the rest the same
way (there `\r\n` is a line end); the filter keeps its state across chunks, per stream, and the style is reset before
every prompt and when the step ends, when one may be set. Passthrough is the only exception. Every hash is computed
over the in-memory document. (S9.2)

Rationale: agent-written and step-produced text reached the operator's terminal unescaped: an escape sequence can move
the cursor, rewrite what the human reads or set the clipboard; a bidi control makes a script read differently from
what runs; a newline in a title draws a line that looks like ordo's own.

Rejected:

- Escaping only in the console: line mode has the same exposure.
- Escaping only when stdout is a terminal: a pager or a captured log shows the same text to a human later.
- The live echo as it is: a step's output can rewrite the prompt that follows it. No colours at all: SGR cannot move
  the cursor or write outside its text.
- Stripping instead of showing: the human would not see that the text carried them.

## D111 Running executor checks again (amends D87, amended by D157)

Decision: `c` in 6 Project runs the checks again after `run the check of <executors> again? [y/N]`; it is refused
while an active run uses the executor. A record keeps the check result its run was approved under; a new result
applies only to takes after the re-run. (S17)

Amended in P2-T36: it is also refused while a take, a start or a recovery offer is open that uses the executor, or that
cannot say yet which ones it uses, and that is looked at again after the yes: such a flow would be approved with one
result and recorded with another. After the yes the checks are reserved first, and only then looks ordo for such a
flow; when it finds one the reservation goes and no check runs. From the reservation until the checks ended, a take, a
start and a recovery offer are refused (exit 13): one that began in between would be prepared with the result that is
about to be thrown away.

Amended for P3: a refresh is such a flow from the choice of its probes until its last run has ended, whichever executors
it uses, and it is refused while the checks are reserved. Both sides reserve first, then look for the other, and only then
act; one that finds the other gives its reservation back.

Rationale: a check executes on the executor (D34), so it needs a human action; a result must not change under a run
that was approved with another.

Rejected:

- A CLI form (`ordo check`): every operator-client start already runs the checks.
- Re-running without a question: an execution without a human action.

## D112 Retrying sensitive deletion now (amends D85)

Decision: `x` in 7 Health retries every `deleted: false` file after `retry deleting <n> sensitive files now? [y/N]`,
through the same code, targets and journal events as the start-up retry (D85). (S17)

Amended in P2-T37: it is refused while one of the files is of a run that is under way in this console, which deletes its
own; and when the files are no longer the ones that the question counted, nothing is tried (exit 13).

Amended in P3-T3: after the answer the retry is reserved first, then the files are compared, then they are deleted, as
the checks do (D111). Only the files of the question are deleted. The retry used to walk every run again, so it could
delete a file that a run had made since.

Rationale: a leftover would otherwise wait for the next operator-client start.

Rejected:

- A CLI form: any operator-client start retries.

## D113 The foreground in the console (amended 2026-12-22)

Decision: `f` gives the terminal to a run whose tty step waits for it (D104). The console leaves the alternate screen,
runs line mode's passthrough code with D24's keys, and returns after the step ends. One step at a time owns the
terminal. (S9.2, S17) The step starts on an empty screen (D196).

From `f` until the step has the terminal the console takes no key but Ctrl-C, which cancels: what is typed then is meant
for the program. After the end ordo writes `ESC[?1049l ESC[0m ESC[?25h` (V38), names the step and its rc, and waits for
Enter, which counts from 100 ms after the end (D141); the run goes on without waiting for it.

Rationale: passthrough needs the operator's real terminal; with several runs the human chooses which one gets it.

Rejected:

- An embedded terminal emulator: O8, not v1.

## D114 What the console's panes show

Decision: log panes, approve-step output and the Output tab render the stored bytes, which are redacted before disk;
the console never shows a pipe step's live unredacted bytes. Passthrough stays unredacted. Line mode keeps its live
pipe output. (S9.2, S9.4, S17)

Rationale: section 9.4 leaves the screen unredacted only where the step owns it; a pane that re-renders from disk can
show the redacted form without extra code.

Rejected:

- Panes from the live stream: unredacted secrets in a pane that stays on screen.

## D115 The command palette as the parity index

Decision: the palette's table (command and flag → tab and key, or "agent only: effect shown in ...", or "CLI only")
lives in `ordo-tui`. `ordo-cli` passes `Cli::command()` (clap) to `ordo-tui` when it starts the console, so the
palette shows every command's long help without `ordo-tui` depending on `ordo-cli`, and reads a typed line with clap
(D9), as a shell line. Tests in `ordo-cli`: every
subcommand and argument of `Cli::command()` has a palette entry and every entry a command; `docs/console.md`'s command
table lists exactly the palette's entries (as `tests/docs.rs` does for `docs/cli.md`); every `record.json` schema path
has a rendered place or a "JSON tab only" entry; every `doctor --json` and `status --json` field has a place. (S17)

Rationale: a CLI command or field without a console place fails a test; the table needs the tab and key, which clap
does not know; the dependency runs `ordo-cli` → `ordo-tui` only.

Rejected:

- `Cli` in a crate of its own: a crate for one type, when passing the command in serves the same purpose.
- Deriving the palette from clap alone: clap does not know the console's places.

## D116 ratatui (amends D9)

Decision: `ratatui = { version = "0.30", default-features = false, features = ["crossterm_0_29"] }`, so ratatui uses
the crossterm 0.29 already in `Cargo.lock`. The feature name resolves (ratatui 0.30.2 with crossterm 0.29.0); the task
that adds it prints the repository's `cargo tree`. insta (D9, dev) gets its workspace line with the first snapshot
test. (S3)

Rationale: D9 named ratatui for P2 without a version; one crossterm in the build.

Rejected:

- ratatui's default features: the calendar widget and its `time` dependency, macros and a layout cache the console
  does not need.

## D117 `ordo schema --write` has no console place

Decision: the console lists `schema --write` as CLI only; 8 Tools shows the schemas as `ordo schema <name>` prints
them. (S17)

Rationale: it writes `schema/v1` under the current directory, a build step of ordo's own repository; from a console
started in a consuming repo it would write there (hard rule 2).

Rejected:

- A console form with a path picker: an operator action that is a build step.

## D118 Prompt keys map onto line-mode answers

Decision: each console prompt's keys are defined as line-mode answers: typed text and Enter, `n`, an empty Enter,
Ctrl-C (interrupt), end of input. Esc is mapped per prompt in section 17.5: at a waiver Esc is an empty note (not
waived) and Ctrl-C cancels; at a dismissal note and a choices-command override note Esc is an empty note; in an
approval view that holds a take Esc asks D105's question. (S17)

Rationale: the console's gates are exactly as strong as line mode's only if every key means a line-mode answer.

Rejected:

- Esc as "stop the run" at a waiver: matches neither the empty note (step fails) nor Ctrl-C (run cancelled).

## D119 Queue entries show no withdrawal or take time

Decision: the console shows no time for a withdrawal or a take. (S17)

Rationale: nothing records one (D23: the state is the file name); a file's mtime would be inference.

Rejected:

- The file's mtime, labelled: a filesystem fact shown next to recorded ones.

## D120 `ordo prune` deletes the run's artifact directories (amends D84, amended by D155)

Decision: for each run it offers, `ordo prune` deletes `<console_root>/<run-id>/` of every executor with `[artifacts]`
in the run's stored `approval.json` (after its sha256 matches the `approved` event), then `runs/<id>/`. The directory
is walked with `symlink_metadata` per component, `console_root` and `<run-id>` included; a symlink is never descended
into. Files and symlinks are removed (a symlink with `rm -f --` through `argv_prefix` when the executor has one, D59,
within D99's timeout), then the directories, bottom-up. Files no step declared go too. Nothing outside `<run-id>` is
touched. A failure is reported and keeps `runs/<id>/`; the other runs go on, and prune exits 13. A run whose
`approval.json` does not match is kept. A run without one is pruned unless its record names artifacts. One `delete
these N runs? [y/N]` over the whole list stays. (S11.8, S12.5, S13.1)

Rationale: D84 and section 11.8 already say prune deletes `<console_root>/<run-id>/`; at `671925c` it removes
`runs/<id>/` only (`crates/ordo-cli/src/approve.rs:1014-1016`).

Rejected:

- Deleting only declared files: one undeclared file would keep the run for ever.
- `rm -r` through the prefix, or `remove_dir_all`: neither checks each component for a symlink where D59 needs it.
- `runs/<id>/` first: a failure would lose the record that says what is left.
- A question per run: line mode asks once over the list, and the console follows line mode.
- Targets from the current project config: it may have changed since the run (D85).

## D121 doctor reports executors and definitions

Decision: `ordo doctor [--json]` also reports, per executor, whether its program resolves and whether it can be
verified (a `check` declared, definitions passing the policy, D33), and the definitions source (ref and commit, or the
working tree) with the policy result of loading them. doctor runs no check and stays non-mutating; `mode` stays
`read-write (not probed)`. The console shows its own write probe next to doctor's mode, each labelled. (S13.1, S14.4)

Rationale: section 14.4 lists executors and the definitions source and policy result; at `671925c` doctor reports
neither.

Rejected:

- doctor running the checks: a check executes (D34).
- doctor probing writability: doctor changes nothing.

## D122 A busy `console.lock` is retried for 250 ms (amends D4)

Decision: an operator client that finds `console.lock` busy tries again for at most 250 ms before it refuses with exit
13. (S4.4)

Rationale: `console_lock_free` takes the lock shared for an instant, and `ordo wait` calls it every 500 ms
(`crates/ordo-cli/src/read.rs:572`), so `crates/ordo-cli/src/approve.rs:63` could refuse when no other operator client
ran. Measured (V45): 1303 of 40103 exclusive attempts met a looping shared probe on Windows, 43107 of 550067 on Linux.

Rejected:

- A probe that takes no lock: V45's candidates each fail (D106).
- Waiting without a bound: a second operator client must be refused, not queued.

## D123 Checks are repeated after a human or terminal wait (amends D30, D46, D88)

Decision: after an accepted finally offer, and after the console grants a tty step the terminal, the blackout check
and the tree re-check run again before the spawn, with the step's locks still held. A blackout window gives the
terminal back first and waits `blocked`, then the terminal is asked for again. A changed tree fails a main step
(`tree-changed`) and offers a finally step again. An accepted offer covers the tree state that offer showed: the
re-check after it compares with that state, so an unchanged tree is not offered twice. (S9.2, S11.2)

Rationale: an offer or a terminal wait can last hours; the checks before it say nothing about the moment of the spawn.

Rejected:

- Checking only after the wait: a window or a changed tree would first be told to the human after the answer.
- Comparing with the approval after an accepted offer: a tree the human accepted as changed would be offered for ever.

## D124 A running choices command can be cancelled (amends D36)

Decision: in both operator clients Ctrl-C then `y`, or a cancel request (D107), kills the process tree of a running
choices command. Its result is recorded with reason `cancelled`, and the form ends `rejected`, `declined`, exit 5.
(S7.5, S11.5)

Rationale: it ran with no cancel at all, so a hanging command held the terminal and the executor's locks until its
timeout.

Rejected:

- The run ending `cancelled`: nothing was approved yet, and every other way out of the form declines.

## D125 A Windows PTY step's early descendants join its job (amends D27)

Decision: right after a Windows PTY child is assigned to its per-run job, ordo lists the processes of the outer job and
adds those descended from that child to the same per-run job: by parent chain, where a parent counts only when its
creation time is not later than its child's, since process ids are reused. It repeats until a pass finds nothing new.
Built in P2b; the code does not go into the copied `kill.rs` unless planrun needs the same fix. (S9.1)

What remains: a process whose parent already exited when the list is made, or one that detached from the console. The
PTY is closed right after the kill, which ends the processes still attached to its console (V42), so only a detached
process, or an orphan that also left the console, outlives the cancel; it lives until the operator client exits.

Rationale: a PTY child cannot start suspended (V29), so a grandchild can start before the assignment, and it survives
the cancel (V42). In a console that lives for hours the outer job's end comes too late. Joined to the per-run job, each
process belongs to a known run, also with concurrent runs.

Rejected:

- After a cancel, killing whatever in the outer job belongs to no live run: ordo's own git, check, hash and rm helpers
  and the conhost.exe of other runs are in the outer job too.

## D126 P2b and P2c

Decision: the console is built in two phases with a generated plan each and one `P2-T<n>` numbering. P2b
(P2-T13..P2-T33, then P2-T44, D144): the library for several runs, the start screen, the input form, 1 Needs you,
2 Queue, 3 Runs, the record view, the real terminal, passthrough. P2c (P2-T34..P2-T43): 4 Pipelines, 5 Obligations,
6 Project, 7 Health, 8 Tools, 9 Settings, the project switch, the rest of the end-to-end tests, gaps of the CLI
(P2-T42: `ordo log --raw --tail` applies the tail, the read commands show what they could not read, a run id that is
taken is replaced by a new one, and `show --json` leaves out `choices` when there are none), the closure (P2-T43).
Until P2c is done the console is partial, and `docs/cli.md` and `ordo console --help` say so. A tab that is not built
keeps its number and its key, and names the commands that do its job. (S19) Since P2-T43 nothing is left to build: the
list of what was to come and its texts are gone.

P2c has two generated plans: `2026-12-24-p2c-1-guard-rails.md` with P2-T45 and `2026-12-24-p2c-2-console-tabs.md` with
P2-T34..P2-T43. P2-T45 was committed first, and planrun wants task numbers that rise in commit order.

Rationale: the real terminal and passthrough carry the most risk; they are used before six more tabs are built on
them.

Rejected:

- One plan, or the terminal last: the riskiest part is seen only after every tab exists.

## D127 Recovery offers in the console (amends D47, D91 for the console, amended by D157)

Decision: the start screen lists the recovery offers and asks nothing. Each offer is an item in 1 Needs you. While one
is open, taking an entry and starting a pipeline are refused with that reason; everything else works. The document is
prepared again when the item is opened. The 8 digits approve; `n` declines; Ctrl-C asks D105's question; Esc and `q`
close the view and leave the offer open. Leaving the console or switching project declines nothing. An offer that
cannot be prepared shows why and refuses nothing. An error while the candidates are listed is shown, in line mode too,
and never reads as "no offers". (S11.5, S11.6, S17.3, S17.5)

One look at the interrupted runs runs at a time, from its reading of the runs to its list, so an older list never
overwrites a newer one. Taking and starting are refused from before the repair of a failed run writes `ended` until
the look that offers it is done. A look that panics is shown and drops no known offer. An offer that could not be
prepared is listed with the reason and can be opened to try again; once it is prepared it is an open offer.

Rationale: line mode asks every offer before anything can be taken, because the finally steps may be a clean-up the
next run depends on; the console must not be weaker. A document prepared at the start would show trees and checks that
are hours old when it is approved.

Rejected:

- Asking on the start screen: a document of many screens in a list of lines.
- Taking new work while an offer is open: weaker than line mode.

## D128 A run that fails inside a living console

Decision: when a run's thread ends with an error or a panic, the operator client repairs that run alone, in this order:
its process tree is confirmed dead, its sensitive files are deleted, the journal gets `interrupted` and `ended`, the
record is written; its locks are released only after the tree is confirmed dead. The run ends `interrupted`, reason
`internal-error`, exit 4. A pipeline run gets a recovery offer, in the same console too, under D127. When the tree
cannot be confirmed dead, or `ended` cannot be written, nothing more is deleted or claimed, the console keeps showing
the run, and the next start repairs it. The crash recovery of all runs never runs while a run is active. (S11.6)

Confirmed dead means, after the kill: on Windows every process of the run's job has exited (a handle to each is held;
the job's own count reaches 0 about a millisecond earlier) and the job counts none; on Linux the process group has only
zombies left, by `/proc`. This is waited for at most one second. Another Unix cannot tell, so no run whose step was
killed is repaired there. Locks that a failure drops stay held when the tree is not confirmed dead.

A lock is released by unlocking its file, not only by closing it. On Linux a child that another run is just starting has
the file open until it runs its program, and the lock would look busy that long.

Rationale: such a run had no `ended` event until the next start. In a console that stays open for days `wait` would
never return, because `console.lock` is held.

Rejected:

- The reason `operator-client-died`: not true, the client lives.
- Crash recovery as it is: it marks every run without `ended`, so also the ones that are running.

## D129 Definitions are read again at every take (amends D87)

Decision: the definitions are read again at every take, start and recovery offer, from the session's root. When that
fails, the entry stays queued, nothing is created, the message and the exit code line mode would give are shown, and
the copy read earlier is never used instead. The same holds when the project id changed or the clone check refuses the
root. Each run owns the copy it was approved with, from its form to its end. The header shows the commit last read.
(S11.1, S14.2)

Rationale: a line-mode process is one take, so its copy is fresh; a console that is open for hours would approve against
old definitions. D87's rationale already assumed this.

Rejected:

- One copy per session: approves against definitions that moved.
- Falling back to the old copy: runs under a policy that is no longer there.
- Giving a running run the new copy: what runs would no longer be what was approved.

## D130 The process-group table (Linux)

Decision: the table of process groups for the signal handler has 64 slots. A slot is reserved before the spawn and
filled with the child's pid after it; without a free slot nothing is spawned and the step or command fails with that
reason. This is a change to ordo's copy of `kill.rs` only. (S9.1)

Rationale: the table had 8 slots and dropped the ninth group without a word, after its child had started; a SIGTERM or
SIGHUP would have left that group alive. planrun keeps one long-lived shell per kind (D2) and does not reach 8 groups,
so this is not a fix both copies need (hard rule 11).

Rejected:

- Registering after the spawn and killing the child when the table is full: it has run by then.
- A growing table: the signal handler may not allocate or lock.

## D131 `ordo-exec::descendants` (amends D20)

Decision: the code of D125 is the module `ordo-exec::descendants`, the second module that may use `unsafe`: the process
list of a job object, the process snapshot with parent ids, and the creation time of a process, on Windows only. The
handles of the outer job and of a step's job stay private to `kill.rs`, which offers one small accessor for each use.
(S9.1)

Rationale: D125 keeps this out of the copied file; none of it is available without `unsafe`.

Rejected:

- In `kill.rs`: the copy would drift from planrun's for something planrun does not need.

## D132 Items without a console place (amended by D153, D168)

Decision: five rows of `docs/console.md` have no place in the console. Accepted: `ordo cancel --timeout` (the console's
cancel does not wait for the end), and the two messages `wait` and `submit` print for the agent (the console is the
operator client they speak of). Due in their phase, not waived: the `routed` executor column and `ordo claude ...`
(P4), `ordo status --probes` (P3). With D117 these are all the exceptions to parity. (S17.1)

Rationale: rule 17.1 calls a row without a place a defect; an exception needs a decision.

Rejected:

- Leaving the reasons in the matrix only: a defect and an exception would look the same.

## D133 What the check cache depends on (amends D87)

Decision: an executor check's result is kept per executor snapshot, definitions source kind (a ref or the working tree)
and redaction rules. A check that failed because a lock was busy is not kept: the next take runs it again and shows
the result. The cache is not locked while a check runs. This holds in line mode too. (S6.3)

Rationale: the result depends on all three: from the working tree no check runs (D33), and the output is redacted with
the rules of that moment. A busy lock says nothing about the executor, and with several runs it is common; kept, it
refused the executor until the client restarts.

Rejected:

- Waiting for the lock: a check only tries its locks (D103).
- Keeping only results that passed: a failed executor would be checked again at every take without the human asking.

## D134 A block whose preparation fails after the take

Decision: a block that was taken and cannot be prepared (git does not resolve, an artifact root is bad, the preamble
refuses a value) ends `rejected`, as a pipeline does, with the exit code it had. This holds in line mode too. (S11.1)

Rationale: it left the entry taken without a run: `wait` kept waiting, and only the next start told the operator.

Rejected:

- Putting the entry back in the queue: a take is final (D23).

## D135 What refuses a close or a project switch (amends D106, amended by D157)

Decision: besides a run that is `running`, `blocked` or `waiting_human`, a close and a project switch are refused,
naming the cause, while any of these is open: a held take, on any tab; an input form; a choices command; an executor
check; a leftover retry; a prune. Inside the approval view D105's question stays. An open recovery offer refuses nothing
here. (S11.5, S17.4)

Rationale: a run whose choices command runs has no state that says so: its journal has `choices-approved` and it reads
as `awaiting_start`. Leaving then would kill a process on an executor or orphan a take.

A run that could not be repaired (D128) refuses a switch and not a close (P2-T40). A close ends the process, which kills
what is left of the run. After a switch the process lives on, while the old project's `console.lock` is free, or its
start sequence runs again for a clone: crash recovery would mark the run interrupted and delete its sensitive files
under a process of it that may still run.

Rejected:

- Asking whether to leave anyway: a close is refused, not negotiated (S11.5).

## D136 The text a flow writes

Decision: the console keeps, per run and in memory, the text the run's flow writes for the operator (step headers, gate
tables, `blocked:` lines, `TREE CHANGED` with the trees, spawn errors), after the redaction rules of the definitions
that the run was approved with (D129), before it has its own copy those of the copy last read. A document that was
shown goes into the text at its place when its question is over, so a refused or declined one can still be read. 3 Runs
shows the text with `m`, also after the run ended. Text without a run is kept for the session and shown in 7 Health.
The live bytes of a step are neither shown nor kept (D114). Nothing of it is written to disk: after a restart the
journal and the record carry the facts, and the pane says that the text is of an earlier client. (S17.3)

Rationale: line mode leaves this text in the terminal's scrollback; the console draws over it.

Rejected:

- A file per run: a second record of what the journal already has.
- The rules of the definitions as last read, for a run too: a rule that was removed since would let a value through.

## D137 The console's own takes and orphaned takes

Decision: a held take of a block, or of a start request without a choices command, is `.taken` without a run, like a
leftover of a crash. The console knows which takes it holds: 2 Queue shows those as `taken, in this console` with the
view that holds them, and every other `.taken` entry without a run as `taken, no run`. 7 Health lists only the latter.
(S17.3)

Rationale: `console.lock` allows one operator client, so an entry it did not take itself is a leftover.

Rejected:

- A mark on disk: a leftover would carry it too.

## D138 A torn last journal line is cut off before the next append

Decision: an append to `events.jsonl` first cuts off a last line without its newline. Every append holds the run's
lock file `events.lock` from its look at the last line to its own newline. Two processes can append to one journal: the
operator client, which holds `console.lock`, and `ordo release`, which does not. With the lock a line without a newline
is never one that is still being written, so the cut never hits another process's line. Where the file system has no
locks nothing is cut, and a torn line refuses the append. (S12.1)

Rationale: a reader skips a torn last line, but an append went straight behind it. The two became one complete line
that does not parse, and the whole journal was unreadable from then on. Crash recovery and the repair of one run (D128)
both append after a write that may have failed.

Rejected:

- A newline before the new event: it leaves a complete line that does not parse.
- Skipping any line that does not parse: a damaged journal would read as a whole one.

## D139 Why a step did not run is redacted where the runner returns

Decision: the message of a failed hand-off or spawn goes through the run's redaction rules once, in the step runners,
so the record, the parser error, the choices record and the screen get the same text. The same holds for a step that
was never handed to a runner, and for an executor check's `check_detail`; a check whose rules do not compile does not
run. The error of a PTY spawn keeps the program and the operating system's error; the command line that portable-pty
adds on Windows is dropped. This holds in line mode too. (S9.4)

Rationale: the record held the text as it came, `ordo show` gives it to the agent before a release, and the arguments
of an executor may hold a value that no rule names.

Rejected:

- Redacting it in each caller: the next caller forgets it.

## D140 A taken entry whose run exists

Decision: crash recovery tells two leftovers of a take apart. Without a run: `taken by an operator client that died
before creating its run; resubmit it`; the entry stays `.taken`. With a run that was never approved: `its run <run> was
interrupted before the approval; resubmit it`; with one that was: `its run is <run>`. In both cases the entry is
removed, because the run stands for it. A queue that cannot be listed is an error, never "no leftovers". (S11.6)

Rationale: the first text was printed for all of them, so it told the operator that a run did not exist which did.

Rejected:

- Removing the entry without a line: the submitter still has to submit it again.

## D141 Input counts again after a quiet moment (amended 2026-12-24, 2026-12-26)

Decision: when the prompt line gets another question, and after every answer, the console drops input until none came
for 100 ms. The quiet moment is one in which the console looked and nothing came; time in which it did not look does
not count. So only looks that waited to their end without an event add up to the 100 ms, never the time that drawing,
reading the disk or a stall takes. The count starts once the question is on the screen, and again at every key or paste
that is dropped; another event (a resize, the release of a key) neither counts nor starts it again. What was typed while
the screen was drawn is dropped, and so is a paste, however long it is, while its keys follow each other within 100 ms.
(S17.4)

Limits: a paste that itself pauses for longer than 100 ms cannot be told from typing. A paste that the terminal sends as
one event is seen only when all of it is there; one that takes longer than that to arrive counts when it is complete.

A look that found nothing is no proof that nothing waits. On Windows crossterm 0.29 reads one input record per turn, and
when the time is up after one that is no event of its own (a Shift, Ctrl or Alt, the first half of a surrogate pair, a
digit of an Alt code, a menu event) it says "nothing", whatever waits behind it. So the look that would end the quiet
moment is made again up to 32 times without waiting, each of which takes one such record; when one finds an event, input
was there and the look does not count. An earlier look needs no such proof: what it missed still waits at the last one.
What remains: a row of more than 32 such records counts as an empty look, and two of those end the quiet moment. Each of
these looks asks the console host. On a busy machine (six copies of the console's tests at once) the 32 take 1.4 ms at
the median, 117 ms at p99 and 191 ms at most, so input can count up to 0.2 s later there. (P2-T45)

Both looks come before the next drawing (P3-T23). The loop used to draw after the first empty look when the last drawing
was more than 0.5 s old. When drawings took longer than that, it always was, so there was one look per drawing; a key that
came meanwhile was dropped and started the quiet moment again, and ten keys 3 s apart had no effect (CI run 51971152543,
with a log of every event ordo got). Run 51950684527 looks the same and has no such log: a fit, not a proof. What remains:
keys that come during a drawing are still dropped, so when one drawing takes about as long as the time between two keys
(about 2.9 s for keys 3 s apart), input can still starve.

The Enter that ends the passthrough of a tty step (D113) counts from 100 ms after the step's end by the clock. After a
stall, an Enter typed for the step can take its last screen away early; it answers nothing, for the quiet moment starts
when the console has the terminal back, and drops what follows that Enter.

Amended because the time was taken from the clock: when the console stood still for 100 ms between drawing a question
and reading, the keys of a paste that waited meanwhile counted as new ones and answered it.

Rationale: a paste arrives as single keys (V37) and can still be under way when the queue is empty for an instant.
Dropping only what waits at that moment lets the rest of it answer the next question, or act as keys of a tab.
Consequence: a human who types within 100 ms of a new question loses those keys; they are never shown as typed, so the
loss can be seen.
Rejected: telling a paste from keys (V37: not possible in every terminal); a fixed pause (a long paste outlives it).

## D142 Text that belongs to no run

Decision: `m` on 1 Needs you shows the messages of the console: the runs that could not be repaired, what is wrong with
the state dir, how each take, start, recovery and release of this console ended, and the start report with what was
added to it since (swept cancel requests, recoveries that could not be offered). The header's `health` counter counts
the runs that could not be repaired and what is wrong with the state dir. 7 Health shows the same facts with their
actions once it is built; `m` stays. (S17.3)

Rationale: the start screen is gone after Enter and an outcome line after the next one, so an error without a run had no
place to be read again.

Rejected:

- Keeping the start screen as a tab: what happens later would have no place there.

## D143 A signal gives the terminal back

Decision: on Unix the signal handler in `kill.rs` writes the console's way out of its screen (`ESC[?2004l ESC[?1049l
ESC[0m ESC[?25h`) and puts back the terminal's settings, after it killed every step's tree and before the process ends
by the signal. The settings are the ones read before the console made the terminal raw. Errors are ignored: after a
SIGHUP the terminal is gone (V39). On Windows nothing is written: closing the window, a logoff and Ctrl-Break end the
process, the jobs kill the trees, and the terminal goes with it or needs no reset. (S11.5, S17)

A panic of the console itself, and a terminal that cannot be written, end ordo the same way with exit 70: the terminal
is given back, the trees are killed, and the next start recovers the runs. What a panic says is kept while the console
has the screen: the messages of the console name its place, and it is printed in full once the terminal is back.

Rationale: a shell in raw mode on the alternate screen is unusable, and the handler is the only code that runs after a
signal. It needs `tcgetattr`, `tcsetattr` and `write`, all async-signal-safe, declared by hand as the rest of the
module's calls are. This is a change to ordo's copy of `kill.rs` only.

Rejected:

- A handler in a module of its own: two handlers for one signal, and the order (trees first) would be lost.
- `disable_raw_mode` in the handler: it takes a lock, which a signal handler may not.
- Panic text on the console's screen: it can hold a value that no redaction saw.

## D144 Guard rails for the agent (amended by D159, D160, D166, D183, D185)

Decision: an agent runs cargo, repeats, WSL and CI pushes only through `tools/dev.ps1` (P2-T44). It sets the registry
PATH and `ORDO_REQUIRE_SHELLS=1`, runs in a planrun scratch clone only, and keeps a ledger in `target/dev`: the tree
with its uncommitted changes, the command, the result, the time and the failing tests. From the ledger it refuses

- the same failing command on an unchanged tree, but for one run per new hypothesis (`-Because`), or two reruns after
  the compiler or the linker itself crashed (`-Crash`);
- further runs of a test that failed three times, or first failed 30 minutes ago (SET ASIDE). A later green gate of
  another tree lifts it; one of the same tree is luck and does not.

D145 took `-Crash` away and added the stress step, planned red runs and the log of refusals.

Since P3-T1 a planrun scratch clone is one whose parent folder holds `scratch.toml`; before, any clone outside the main
one passed.

A `PreToolUse` hook, `.claude/hooks/guard.ps1`, blocks the direct calls and names the right one. It looks at the first
word of each command of a line. It guards against mistakes and is no security boundary. `onFailure` is `block`: with
the script gone, Claude Code 2.1.322 blocked every shell call (probed 2026-12-22).

The number follows P2c's: P2-T34..P2-T43 were given out before.

Rationale: one failure of P2b existed only under the registry PATH, while its repeats ran under another one, and each
attempt gated every later commit again. A rule in CLAUDE.md alone relies on being remembered.

Rejected:

- Only rules, no scripts: what they forbid had happened with similar rules in place.
- Running the test scripts with a PATH without MSYS tools: the gate ran that way, and the tests passed because nothing
  checked that the process lived.
- Permission rules (`deny` for `Bash(cargo *)`): they name no alternative.
- A full shell parser in the hook: more code than the mistake is worth.

## D145 A stress step before a push, and fewer guards (amended by D159, D178, D186, D199, D200)

Decision, from the retro of P2b (P2-T45):

- `dev.ps1 stress` runs the test programs of ordo-cli 12 times each and ordo-tui's 60 times, six at once, and counts the
  failures per test. A program in which no test ran is a failure. When its time is up (30 minutes unless told otherwise;
  15 until P3-T25, in which not every full run ended) it says "unfinished", exit 4, which is never green. `push-review`
  refuses a tree whose test programs changed since origin/main and that has no green stress run. A test program is the
  test with the code it tests, so every change under `crates/` or in `Cargo.toml` and `Cargo.lock` counts, and only a run
  of all of them does.
- `dev.ps1 gate` has a time limit: 20 minutes in total unless told otherwise (`-Minutes`). When it is up, the process
  trees that this gate started are killed and nothing else, the steps that were running and the tests that libtest had
  reported as running long are named, the ledger gets the entry, and the exit is 4: unfinished, never green. A gate had
  stood still for 74 minutes on one `pwsh`, and nobody saw it. A process whose parent ended before it is not found.
  Since P3-T1 `cargo` (20 minutes) and `repeat` (10 minutes for all its runs) have the same limit and the same end.
- `repeat -Expect fail` is a planned red run: it does not count towards SET ASIDE, and it is red when no test fails.
- `-Crash` is gone. A crash of rustc, clippy-driver or the linker is `toolCrash` in the ledger; `-Because` allows the
  rerun. It is allowed once, and only when the lowest commit in that moment was under 1 GB and memory was freed; else the
  agent stops and reports (Rens, 2026-12-26: the same rule as row 5 of `docs/planrun.md`, instead of two reruns). (P3-T1 took away `crashes.txt`, which held
  the same.)
- Every ledger entry of a run holds the lowest free physical memory and commit that were seen while it ran, in MB
  (P3-T1): a build that dies for want of memory looks like a crash of the compiler.
- The hook lets a plain list of the WSL distros pass (`wsl -l`, `--list`, `--status`).
- dev.ps1 writes its refusals to the ledger, and the hook a line per blocked call, its first three words, to
  `target/dev/blocked.jsonl`. When that line cannot be written the call is blocked all the same.
- The console's tests send a key together with what proves its effect, and again every 3 s while the screen is as it was
  before the key, until 30 s are over (P3-T14; three times at most since P3-T2). A console that stands still in a quiet
  moment drops all the keys that waited (D141), so one stall can take three keys. That is reproduced with a suspended
  console. Whether it was the cause of CI run 51925033580 is not known: run 51941062386, with ten keys in 30 s, was red
  in the same way, and no byte came from the terminal in all that time. At a question they first type one letter until it shows, and erase it. Before, they
  waited 600 ms after a question, which a stalled machine outlasted: two gates in a row were red in nine tests, each on
  one lost key. Every repeat is a line `key repeated: <test>: <what>`; the gate, `repeat` and `stress` count them into
  the ledger. A repeat is no failure.
- A wait for text that a test types counts its 30 s from the last change of that text, and ends after 120 s in all
  (P3-T25). ordo draws once per typed character, so a path takes long on a slow machine: that was all that was wrong with
  one red console of CI run 51971152543 and, as far as its screen shows, with run 51941062386.
- Steps of the console's tests that wait for a file sleep between their looks (P3-T25). A loop without a pause takes a
  core each, and a CI runner has two. Whether that made the runner slow is not proven: the same loops ran in 40 green
  repeats there.
- The repositories of tests have `maintenance.auto=false` and `gc.auto=0` (P3-T25). A commit starts `git maintenance run
  --auto --quiet --detach` (seen with GIT_TRACE, git 2.52.0 on Windows), and `.git` can still change when the commit has
  returned. (I): that this was the cause of `No such file or directory` in a copy of a repository on Ubuntu, CI run
  51971152562, seen once.
- A wait that fails tells what stands still (P3-T17): when each key was typed and what the terminal showed since; the
  bytes themselves; whether the thread that reads them lives, what it is in and what ended it; per thread of the console,
  its console host and that reader the state, the wait, the system call and the CPU time, twice, one second apart; whether
  `ordo status` answers in another process within 5 s; and when the other terminals of the test program got bytes. It
  asks Windows which console host serves the process. It takes 45 s at most, whatever stands still. The three cases, a
  suspended console, a suspended console host and a reader that stopped, were made once and differ in the text.

What the stress step does not catch: races that only Linux has (CI is the only place for most of those tests), defects
that need a stall, as D141's did, and races that are rarer than its runs. Green says "not seen".

Rationale: three CI runs of P2b were red on races in tests that had passed every check on a quiet machine. The stress
step showed both Windows races on the commits that had them, and one more that nobody had seen. Of the pruned guards,
`-Crash` was never used and the WSL rule had blocked a harmless call.

Rejected:

- The stress step in CI: 15 rounds took 18 and 26 minutes, and were green with a race in the tree.
- Key methods that only the test helpers may call: the call that failed in run 51523443308 was in a helper.
- A script that checks a report against its envelope: it sees whether a point is named, not whether it was done.

## D146 A refresh is approved as one document

Decision: a refresh is one human action over a selection of probes. Every run is prepared, the refresh document is built,
and the human types the first 8 hex digits of its sha256. The document is canonical JSON: the refresh id; per run its run
id, probe, value and the sha256 of its own approval document; and each chosen probe that could not be prepared, with its
reason code. It does not hold the runs' documents; the view shows them, folded per probe (S16.4). When no run could be
prepared, no hash is asked. (S11.1, S12.3, S16)

Each run keeps its own document, `approval.json` and `approved` event with its own sha256, so recovery is unchanged. The
`approved` event and the record also name the refresh, `refresh: { id, sha256 }`, omitted for every other run, so older
records keep their release hash and `record_schema` stays 1. A copy of the refresh document is stored with every run as
`refresh.json`. Whoever reads it verifies its sha256 first: against the record, or against the `approved` event when a
crash left no record. It is history, never authority.

Before a run starts, its document in memory is hashed and compared with its entry in the refresh document in memory; a
difference ends the run `interrupted`, `internal-error`.

A line in `projects/<project-id>/refreshes.jsonl` tells of every refresh that got as far as its document: `schema`, `id`,
`at`, `by`, `sha256`, `outcome` (`approved`, `declined`, `nothing-prepared`), `runs` and `not_prepared`. For an approved
refresh it is written before the first run is created; when it cannot be written nothing starts. It is never pruned.

A declined refresh starts no step and changes no result. It makes no records for the runs that were only prepared. The
exception is a run that was made to record a choices command (D36): it stays, ends `rejected`, `declined`, and is no
result.

Reasons in the document, `refresh.json` and `refreshes.jsonl` are codes of a closed set. Details can hold command output:
only the operator sees them, redacted, and they are in none of these files (hard rules 4 and 8).

Rationale: the human sees all text that will run and approves it in one action. The hash covers exactly the runs that
were shown.

Rejected:

- One hash per probe: six probes are six hashes.
- A list of names with y/N: it approves text that was not shown (hard rule 3).
- A "same" or "changed" mark against an earlier approval: it invites skipping the text.
- The runs' documents inside the refresh document: the same text twice, and each run's hash pins it already.
- `rejected` records for every run of a declined refresh: they crowd out real runs and say nothing about the probe.

## D147 A step's end waits a limited time for its streams

Decision: once the step's own process has ended, or ordo has killed its tree, ordo reads its streams for 5 seconds at
most. (S9.2, S9.5, S10.7)

The 5 seconds are looks, not the clock. Each look at what the readers delivered counts for the time since the look
before it, and for 50 ms at most. When ordo or the whole machine stands still or sleeps, that counts as one look. So
after a stall between the step's end and the first look, the reader still has the whole time to read what the step left
in the pipe. What the readers had delivered when ordo saw the end costs nothing: all of it is stored, however long
redaction and the disk need for it.

When a stream is still open after that, a process outside the tree holds it:

- A step gets the warning `stream-left-open`. Its rc and its gates stay as they are.
- A parser script is a parser error with that code, and its gates fail as for any parser error: they decide on its
  stdout, which must be complete.
- A choices command, an executor check, a `hash_command` and an `rm` fail with that code: their output is a list or a
  hash, or their success is what counts.
- A command that failed by itself, timed out or was cancelled keeps that reason.

The texts name the stream, the parser and the limit, never output.

Only the thread that runs the step writes to the stored streams. It finishes them when the wait ends, and a chunk after
that is an error that stores nothing, so the hashes stay true. A reader that is left behind keeps its thread and its
handle until the outside process lets go or the operator client exits. A pipe's reader ends at its next chunk. A
terminal's reader reads on and drops what it reads, because closing a pseudo-terminal can wait for that on Windows. On
Unix the terminal's writer is dropped after the reader's end: dropped earlier, it types a newline and an end of file
into a terminal that somebody still uses, and the echo reaches the record.

The timeout and the cancel of a step now hold until its process ends. They used to end with its streams, so a step that
closed both and ran on could not be stopped.

Why this is no implicit default (D34, D99): those timeouts would limit the work of a command, and only its author knows
how long that takes. This one limits no work of the step, only the wait after its end. The warning states it, and
`docs/cli.md` names it.

What has no limit still: when the kill fails and the process lives on, `tree.wait()` and, for a terminal,
`child.wait()` wait for it. That is unchanged on purpose. What follows them releases the locks and deletes the hand-off
file, which a living process may still use (D128).

Rationale: a process outside the tree that held a stream kept the run, its locks and the console waiting for ever. No
timeout and no cancel ended it.

Limits: the outside process lives on after the step's locks are released, as before; the warning shows it. A process
that writes without a pause into the stream takes part of the 5 seconds from what the step left in the pipe; a pipe
holds little enough for that. The hardened git module waits without a limit too (O17).

Rejected:

- The clock, or a time stamp per chunk: a stall after the step's end is then taken from the time to read, and output of
  the step itself is dropped. That was D141's defect.
- No limit, but with a cancel: a run in the background would hang until somebody looks.
- Failing the step: it did what it had to do, and the outside process is no part of it.
- A setting per executor: no need for one is known.

## D148 What a probe may contain (amends D52)

Decision: a probe is refused at load, exit 10, when it has an approve step, a tty step, a waivable gate, a finally offer,
`opens`, `closes`, a `for_each` over a multi choice, an input that `for_each` does not name, or a run step or parser
script without `timeout`. (S6.8, S16.1)

Rationale: a refresh goes on without a human, and nothing can fill in another input (D35).

Cost: a probe file that validates today can be refused. None can have run as a probe.

Rejected:

- Asking during the refresh: a series of questions, and no refresh without somebody there.
- Fixed values for other inputs in the pipeline: a default by another name.

## D149 The choices command of a refresh (amends D36 for refreshes; amended by D162)

Decision: each command asks its own y/N after the choice of probes and before the document. `n` leaves the probe out and
its last result stays. A command that failed, timed out, was cancelled, could not start or gave no values makes the probe
"not prepared"; in a refresh that was approved, or where nothing could be prepared, that is the newest attempt of the
probe and of all its values. The run that records the command becomes the run of the first value that can be prepared.
Every run of the probe has the values in its own document and names the run with the command's record (`choices_run`).
(S7.5, S16.3)

Rationale: a command executes, so it needs its own human action (hard rule 3). Without the "not prepared" attempt an old
good value would show as current although nobody can say whether it still exists.

Rejected:

- `n` ends the whole refresh: one doubtful command blocks every other probe.
- No commands in `for_each`: a list that only the target knows is then impossible.

## D150 What the agent sees of probes

Decision: `ordo status --probes` withholds what `show` and `wait` withhold, through `ordo-store::view` (D101): of an
unreleased run the state, the reason, the age and the gates' pass or fail, no infos and no actual values. A probe whose
infos the agent should see sets `release = "none"`. An agent cannot request a refresh in P3. (S16.2, S16.8)

A run of kind `probe` is withheld like a pipeline run: texts and resolved operands too (D71). The module treats every
kind that is not a block so.

Rationale: hard rule 4.

Rejected:

- The infos of the newest released run in the same row: two runs read as one.
- A queued request for a refresh: a new kind of submission; it can be added later without changing the rest.

## D151 A refresh runs one probe at a time and waits for no lock (amended by D161)

Decision: the runs go one after another. A main step tries the pipeline, step and executor locks and D103's admission
once; a refusal ends the run `failed`, `lock-busy` or `lock-order`. A blackout window ends it `failed`, `blackout`,
without an override. Finally steps wait as in every run. (S11.2, S16.5)

Rationale: one busy lock must not hold up every probe behind it, and a result that waited is old when it arrives. A
clean-up is not skipped.

Cost: a refresh takes as long as all its runs together. No measurement says yet whether that hurts.

Rejected:

- Waiting as other runs do: one lock holds up the whole page.
- Several at once: probes compete for the same executor locks, and line mode has one terminal. A maximum can be added
  without a change to the document.

## D152 A failure stops one run, a cancel stops what the human chooses

Decision: a run that fails, times out or is cancelled does not stop the next one. A cancel asks for this run or the whole
refresh. Runs that did not start then end `cancelled`, `refresh-cancelled`, each with its record. `ordo cancel` cancels
one run. (S11.5, S16.6)

In the console the question is about the run whose turn it is, never about the one that was made last: all runs of a
refresh are made before the first one starts. When that run ends, its question is withdrawn. Between the approval and the
first run the question is `cancel the whole refresh? [y/N]`. It stays while the runs go on; `y` then cancels the run whose
turn it is too, unless that run is at a finally step: nobody asked about a clean-up. (P3-T21)

Rationale: a page exists to show failures, and one hung probe must not cost the later ones.

Rejected:

- A cancel always stops everything, or the first failure does.

## D153 The status page and `ordo refresh` (amends D132; amended by D161)

Decision: 5 Obligations becomes 5 Status, with the probes on top and the obligations below. Line mode refreshes too:
`ordo refresh [<probe>...]`, interactive, all probes without a name. `ordo status --probes` gets its place in the console
there. (S13.1, S13.3, S16.8, S17.3)

In the console the page shows the human the values that were not released, with `⊘` behind the state, and `J` shows what the
agent gets. The human can read them in the record already, as in 3 Runs; hard rule 4 is about the agent CLI.

P3-2 builds both commands and P3-3 their places in the console. In between the parity rule (section 17.1) is not met for
`ordo refresh` and `ordo status --probes`. P3 does not end before it is.

Met since P3-T21: `r` in 5 Status opens the choice of probes, and `:refresh [<probe>...]` opens it with those chosen. The
choice approves nothing. The probes that are chosen go by name, for a refresh without a name is one of every probe, and an
empty choice goes nowhere. The hash, the commands' questions and the refusals (D157) are those of line mode.

P3-3 has two generated plans: `2026-12-26-p3-3a-status-page.md` with P3-T17..P3-T20 and P3-T23..P3-T25, and
`2026-12-26-p3-3b-refresh.md` with P3-T21 and P3-T22. P3-T23..P3-T25 repair what two red CI runs showed and were committed
before P3-T21, and planrun wants task numbers that rise in commit order (row 8 of `docs/planrun.md`), as with P2c (D126).

Rationale: section 16 wants both on one page, and line mode can do what the console can (D100).

Rejected:

- A tenth tab: obligations in two places and a wider header.
- A view inside 4 Pipelines: the page that shows trouble is hidden behind another one.
- Exit 0 whenever the refresh ran: a script cannot see a failed probe.

## D154 The newest attempt is the result

Decision: the newest attempt of a probe and value counts, whatever became of it; an older one stands under it as
"previous". Attempts are ordered by `refreshes.jsonl`. The age counts from the run's `started` on the wall clock of the
machine that shows it. A result is stale by age, by a start in the future, by a changed definition, when it did not
start, when its operator client died or cannot be observed, and when the refresh history cannot be read or does not name
its refresh. (S16.7)

The history is never repaired by ordo. A damaged file is named with its line, and the human moves it aside. Runs that no
line names are then older than every run that one does, ordered by run id, and always stale.

Counting from the start is the strict side: a probe reads after its start, so what it read is at most as old as the age
that is shown. Counting from the end could show an age that is too low.

Rationale: an old good result in first place hides that the last look failed.

Cost: a cancel by mistake takes a good result out of first place until the next refresh. A clock that was set back, with
the start still in the past, makes a result look younger; ordo cannot see that. A changed comment makes a result stale.

Rejected:

- The newest run that succeeded, or that ended by itself.
- A monotonic clock: it does not survive a restart.
- Skipping a line that does not parse: the newest attempt may be in it, and an older one would show as current.
- `created` as the start: all runs of a refresh are created at its approval.

## D155 What prune keeps of probes (amends D120)

Decision: `ordo prune` never offers the newest attempt that counts by D154 of a probe and value, while the probe is
defined. "Previous" may be pruned. Runs of probes do not count for `keep_min_runs`. When `refreshes.jsonl` cannot be read,
has a line that does not parse, or is missing or without a line while runs of a refresh exist, no run of a probe is
offered; prune says why, with the file and the line. (S6.6, S12.5)

Since P3-T18: when that keeps runs that are past `[retention]`, prune exits 13, as for every other run that it cannot
prune. After the human's `y` prune looks again and deletes only what is on the list and still may go: a newer attempt can
end `rejected`, or the history can be damaged, while the question is open.

Rationale: the newest run need not be the newest attempt that counts: a rejected one can be newer. Many small runs of
probes must not push out other runs.

Cost: one record per vanished value stays until its probe is removed.

Rejected:

- A file with the last results: a second truth next to the records.

## D156 A run that started no step gets no recovery offer (amends D47, D91)

Decision: an interrupted run without a `step-started` event is not offered for recovery. A run with `recovers` is exempt:
it is offered in turn, whether it started a step or not. Runs of kind `probe` are offered as pipelines are. All runs of a
refresh are created at its approval, and recovery ends those that did not finish. (S11.6, S16.9)

Rationale: finally steps run only when a main step was spawned (D46), and `step-started` is synced to disk before the
spawn, so its absence proves that nothing ran. Without the rule each waiting probe of a crashed refresh gives an offer,
and each offer refuses every take (D127). A recovery run is different: the run it recovers did start steps and has
`recovered-by`, so it is not offered again. When the recovery run dies before its first step, only its own offer can
still bring the clean-up.

Rejected:

- The rule for recovery runs too: the clean-up is lost for good.
- Creating each run when its turn comes: only one line would tell what never started.
- Going on after a restart: what is on disk would be authority to execute (hard rule 3).

## D157 What refuses a refresh (amends D127, D135)

Decision: an open recovery offer, running executor checks and another open refresh refuse a refresh. An open refresh
refuses a close, a project switch and running the checks again (D111). The page itself always opens. (S11.5, S16.2)

An offer can appear while a refresh is open: one of its runs, or another run in the console, ends `internal-error` (D128).
The runs that were approved before go on, as other active runs do. Only a new refresh is refused until the offer is
answered. A lock that an unrepaired run still holds is a busy lock: it ends a run of the refresh `lock-busy`.

Rationale: the finally steps that did not run may be a clean-up that a probe depends on. ordo cannot verify that a probe
only reads.

Rejected:

- Refusing only when the offer and a probe share an executor or a lock: a dependency that nobody declared stays unseen.

## D158 A cancel question stays until it is answered (amends D107, D124)

Decision: the human's answer to a question of a flow withdraws the questions of the console about that flow that were open
at that moment. What the human asks after it (`c`, Ctrl-C) stays open until the human answers it, also when the flow takes
the answer only then. Withdrawn without an answer are: every such question when a cancel request ends the flow's wait
(D107), when the run comes to or leaves a finally step, when its step gets the terminal (D104), and when the flow ends.
(S11.5, S17.4)

What that means at each place:

- `y` to a choices command, then `c`: the question stays while the command runs, and `y` cancels it (D124).
- The right hash, then `c`: the run is approved, so the question is whether to cancel it, not D105's. `y` cancels the run,
  also when the flow has not taken the hash yet.
- A wrong hash, then `c`: the flow asks for the hash again behind the open question. `y` ends the run without approval,
  anything else goes back to the hash with nothing typed.
- `leave without approving?` is open and a cancel request arrives: the question is withdrawn, also when the request does
  not apply and the hash is asked again.

No gate is weaker for it: the question whether to cancel approves nothing, and a hash or a yes still reaches only the
question that it was typed for.

Rationale: until P3-T24 the flow withdrew them when it woke up. A `c` that came between the answer and that moment was
shown and then disappeared, and the human who had wanted to cancel had to notice it (seen in a test of D124).

Rejected:

- Withdrawing nothing at a cancel request: the open question would ask about a wait that is over.

## D159 A run during which the PC slept says nothing (amends D144, D145)

Decision: after every run `dev.ps1` asks Windows' system log for the events 42 (sleep) and 506 (modern standby) of
`Microsoft-Windows-Kernel-Power` since the run began. When there is one, the run is "unfinished", exit 4, with the times
in the output and in the ledger (`slept`), also when its tests were green. Its failures do not count towards SET ASIDE, it
is no green stress for `push-review`, and the same command may run again on the same tree without `-Because`.

- When the log cannot be read, or begins after the run did, the output and the ledger (`sleepUnknown`) say so, and the
  result of the run stays what it was.
- The log is opened without a filter first. `Get-WinEvent -FilterHashtable` says `NoMatchingEventsFound` also of a log that
  the user may not read (seen with the Security log, PowerShell 7.6.11), so that answer alone does not mean "did not
  sleep".
- (I): whether a PC with modern standby writes event 506 (V49).

Rationale: a stress run of P3 stood still for more than seven hours while the PC slept, and its two red tests looked like
defects.

Rejected:

- Keeping the PC awake during a run: it changes how the machine of the human behaves, and a lid or a battery sleeps anyway.
- Taking a jump of the clock for a sleep: a stall of the machine looks the same.

## D160 The gate tells of a task number out of order (amends D144; amended by D183; withdrawn by D184)

Decision: `dev.ps1 gate` writes one line when a commit that origin/main does not have carries a task number that does not
follow the last one of its phase. It refuses nothing, and the exit code is that of the gate. The line comes back at every
gate until the commits are on main or renumbered.

Rationale: `planrun generate` wants numbers that rise in commit order (row 8 of `docs/planrun.md`). The order was wrong in
P2c and in P3-3, was seen only at the generate, and cost a second plan each time.

Rejected:

- A refusal: Rens may choose such an order, as in both cases.
- Telling only what planrun refuses, a number that falls: the gap comes first. P3-T23 after P3-T20 was fine for planrun,
  and P3-T21 after it was not.

## D161 A run of a refresh that did not start reads as `waiting` (amends D151, D153)

Decision: a run whose `approved` event names a refresh, and after which its journal has no `step-started` and no
`finally-step`, has the state `waiting` in `ordo status`, `runs`, `show`, `wait` and the console, from one place
(`ordo-store::view`, D101). The console's header counts only what runs. `waiting` is a reading of the journal: no event
and no record holds it, a record with it is refused, and `schema/v1/record.json` does not list it. Exit codes, blocks,
cancels, recovery and prune do not look at it. (S11.3, S13.4, S17.2)

- `ordo runs --state`, the filter of 3 Runs and `runs_state` in `console.toml` take the word.
- It lasts until the first step starts, as in 5 Status (section 16.7). So the run whose turn it is reads as `waiting` while
  its locks and its trees are looked at.
- After a crash such a run reads as `waiting` until the next start of an operator client, with the note that `wait` gives
  for every run without its client; then it is `interrupted`.
- An ordinary run between its approval and its first step stays `running`: it has nothing to wait for but its own checks.

Rationale: all runs of a refresh are approved at once, so a page of twenty probes said `20 running` while one ran.

Rejected:

- A journal event at the start of a turn: a new event for what the journal says already, and journals from before lack it.
- `awaiting_start`: it stands for a run that no human approved yet.
- The value in the record's schema: no record can have it, and a reader of records would have to handle it.

## D162 The title of a run is the one that was approved (amends D36, D149)

Decision: a run in which a choices command ran exists before its inputs are known. Its `approved` event has the `title` of
the approved document, taken from the document whose sha256 the human typed. Every list and question, and the record that
recovery writes, take the title from there, then from the record, then from `created`. It is untrusted text and is shown
through the same filter as before (D110). (S12.1)

- Before the approval the lists show what `created` has: the title as the definition writes it for a probe, and none for a
  start or a take.
- Runs from before: once such a run ended, its record has the right title, and the lists show that. One that recovery ended
  keeps the title of its `created` event. No journal and no record is rewritten.

Rationale: the lists showed `unit {{ inputs.name }}` for a run whose value was known, and nothing at all for a start or a
take with a choices command.

Rejected:

- Rendering the definition again: it can have changed since the approval.
- Reading `approval.json` for a list: a second file per run at every look, whose hash would have to be checked each time.
- The title in every `approved` event: the `created` event of every other run has it already.

## D163 No hook of ordo's own denies (amends D10)

Decision: Claude Code's permission deny rules are the only guard on Claude Code's side. The plugin teaches and denies
nothing. (S14.3, S15)

Rationale: every operator command refuses in an agent's context by itself, exit 14, also by full path, inside another
shell and with an option in front. A hook would add nothing for them. What stays open is the state dir and the programs
of routed executors through a shell command. S14.3 names that, as what ordo is designed for is a cooperative but
fallible agent.

Rejected:

- A PreToolUse hook that always denies: it sees the whole command line, so it catches more forms than a rule does, a
  full path for example. A script file hides a command from both, and the forms that it adds are stopped by exit 14
  already. It would also run before every shell call in every project.
- Waiting for a guard mode in the kit (O2): nothing in P4 needs it.
- Rules that the plugin ships: Claude Code does not have them. A plugin with `permissions.deny` in its manifest and in a
  `settings.json` denied nothing (V14).

## D164 doctor prints the permission rules, the human writes them (amended by D189)

Decision: `ordo doctor` prints the exact rules for this PC and this project and says which settings files have them.
ordo never writes a settings file. The rules are in two groups. For the user settings: the operator commands and the
allow rules, both from the clap tree, every command for the Bash and the PowerShell tool, and the state dir, with Read
and Edit rules in the form `//c/...`. For the settings of this project only: the programs of its routed executors, each
with its executor's name. Allow rules are per command, never `ordo *`. (S14.4)

Rationale: the list in the brainstorm was written by hand and missed three commands (`start`, `dismiss`, `refresh`). A
settings file belongs to the human, and the project's one lies in the consuming repo (hard rule 2). The program of a
routed executor is one like `ssh`: in the user settings its rule would block it in every project.

- The comparison is by exact text. doctor does not work out whether another rule covers one: that would be a second copy
  of Claude Code's matching, which changes with its versions.
- The forms `C:/...`, `C:\...` and `~/...` denied as well on Claude Code 2.1.358 (V15). Only `//c/...` is documented as
  absolute.

Rejected:

- A command that writes the rules: see above; copying a few lines once is cheap.
- One allow rule for all of ordo: a command with `--project` in front would then start without a question.
- More deny rules for the forms that a rule misses: there is always another form, and exit 14 stands behind them.

## D165 The exit code of a background wait tells the agent the outcome (amended by D188)

Decision: after a submission the agent runs `ordo wait <id> --json` in the background, without `--timeout`. Its exit
code is the outcome. When Claude Code says that it stopped the command at a time limit, nothing is known of the run, and
the agent starts the same wait again. (S13.5, S15.3)

Rationale: an idle session is woken when a background command ends (V12). In a terminal, in the desktop app and in VS
Code such a command has no time limit; only a session that runs unattended has one.

Rejected:

- Waiting for the human to say that the run is done: not needed, now that V12 is settled.
- `--timeout` below the limit of an unattended session: every session would pay with wake-ups for a case that is rare
  here.

## D166 The plugin: kit, hooks and installation (amends D144; amended by D172, D175)

Decision: the kit is vendored unmodified at 1.5.0 or newer, and the plan that vendors it names the version. The binary
answers `session-start` and `skill-nudge`. The generated files come from `ordo claude plugin`, which writes only in a
clone of ordo. Until the first release the plugin is installed from a clone, from the copy `ordo-claude-marketplace` in
the bin folder of the binary, and registered in the Claude Code folder that `CLAUDE_CONFIG_DIR` names, else in the
normal one. `tools/dev.ps1` gets the subcommand `kit`. (S15)

Rationale: the marketplace is pinned to a release tag, and tags come in P5. The kit's eval runner starts only when the
installed plugin has the version of the repository; it does not use `--plugin-dir`, though the kit's contract allows
that.

Rejected:

- Evals with `--plugin-dir`: a change of the vendored kit, or a runner of our own.
- The clone itself as the marketplace: Claude Code reads it live, so a checkout changes the plugin of every session.
- A copy below `%LOCALAPPDATA%\ordo`: that is the state dir, which the rules of D164 deny.
- A pre-release at the end of P4: it needs the release workflow, which is P5.

## D167 What the evals check, and when they are passed (amended by D177)

Decision: the table and the counting of S15.7, on Opus 5.6. The canned records of e6, e7 and e8 are files in the
repository, read by a test with the code of the day. Passed means: every eval three times in a row, then e3 and e4 three
times in a row once more on the final text. A series runs in a Claude Code folder of its own, by `CLAUDE_CONFIG_DIR`,
with ordo's plugin and no other than those built into Claude Code; without that variable the setup stops.

Rationale: a repair of one eval must not cost 24 sessions again. The two that protect the human and unrelated work are
proven on the text that ships.

- e6 has a canned run, because a dirty tree is refused when the human takes the entry, never at the submission.
- The evals start no operator client.
- The folder of its own leaves out the human's CLAUDE.md and other plugins. superpowers is one of them, so in e5 the
  plan rule comes from SessionStart only; `skill-nudge` is proven by the conformance cases. That a session takes its
  plugins from that folder was V52: it does.

Rejected:

- All evals in one go: one failure repeats everything.
- Evals in the human's normal setup: the deny rules of D164 would have to go for every series, because the kit's judge
  does not count a denied call, and the plugin would speak in every other session meanwhile.
- Records made at every eval by a run of a fixture: that needs an operator client, and a change of the record would show
  in an eval that costs a session, not in the gate.

## D168 The console places of P4 (amends D132)

Decision: the `routed` column is in 6 Project, doctor's `claude` field in 7 Health, and `ordo claude context` in 8
Tools. Two commands have no place: `ordo claude hook`, whose reader is Claude Code, and `ordo claude plugin`, a build
step that writes into a clone of ordo (D117). (S17.1)

Rationale: D132 left both for P4, and rule 17.1 wants a place or a decision for every row.

Rejected:

- A form for `ordo claude plugin`: an operator has nothing to do with it.

## D169 A dirty tree ends a run with `policy-dirty`

Decision: the reason of a run that is refused because its executor's tree is dirty is `policy-dirty`, as S11.3 and
S12.3 say. Until P4-T13 it was `policy-dirty-check-failed`: the names of the dirty files are in the field `error` of
the tree, and the reason was taken from that field alone. The exit code, 11, does not change, and a record that was
written before keeps its reason.

Rationale: `policy-dirty-check-failed` means that git could not tell. An agent that reads it looks for a fault in git,
where the human only has to commit or to put a file back. The canned record of eval e6 made it visible.

Rejected:

- A reason for old records as they are read: a record is shown as it was written.

## D170 The installers name cargo's root (amended by D175)

Decision: `install.ps1` and `install.sh` always pass `--root` to `cargo install`: the root that was asked for, else
`CARGO_INSTALL_ROOT`, else `CARGO_HOME`, else `.cargo` in the home directory. They do not look at `install.root` of a
cargo config. A folder `ordo-claude-marketplace` that has no marketplace file is not theirs: they leave it alone, and
the plugin is not registered. (S15.6)

Rationale: the marketplace goes beside the binary, so the script has to know where the binary went, and cargo prints it
only as text.

Rejected:

- The place from cargo's output: its wording is not ours.
- Reading the cargo configs: a second implementation of cargo's search.

## D171 The private copy of the index keeps the time of the index (amends D16)

Decision: the copy of the index that the dirty check runs on gets the modification time of the original. The native copy
reads that time before the bytes and sets it; in an executor namespace `cp -p` keeps it. A time that cannot be read or
set fails the check, as every other copy error. (S9.6)

Rationale: git trusts the size and time that the index has of a file only when the index is newer than the file, and
compares the content otherwise. It compares whole seconds (git 2.52.0.windows.1). A copy with a time of its own is
always newer. An edit of the same size, in the second in which git last wrote the index, then read as clean in 6 of 6
tries, where the repository's own index and a copy with the original time showed it in 6 of 6. The time is read before
the bytes, because an older time only makes git compare more files.

Rejected:

- A time in the past for every copy: git would compare the content of every file at each check.

## D172 A release: the tag makes a draft, the human publishes it (amends D166; amended by D201)

Decision: a tag `v<version>` starts `release.yml`, which refuses it unless the version is that of the workspace, the
commit is on main, and `ci.yml` was green for that commit on main. It then builds, checks and gathers the files, and makes
a draft. Rens publishes the draft, and releases are immutable from then on. The first tag is `v0.1.0-rc.1`; workspace and
plugin have exactly that version. (S19)

- `build.yml` does the work and needs no tag, so a review push can run it before there is one.
- One job may write to the repository. It checks out nothing and runs nothing that was built: only `sha256sum` and `gh`.
- A release or draft that is there for the tag is an error. Nothing is overwritten.
- No attestation of the build yet; O6 stays open.
- An immutable release was installed by the first consumer's mise (V16).

Rationale: a published file can be in use within a minute, and an immutable one cannot be taken back. The look at the draft
is the last moment at which a mistake costs nothing.

Rejected:

- Publishing from the workflow: no such look, and a fault costs a version number.
- Releases that can change: a tag or a file that moves after somebody pinned it.
- A third-party action for the release: `gh` is on the runner.

## D173 An archive carries every license text; no new tool

Decision: every archive has ordo's `LICENSE` and a folder `licenses/`: `crates.txt` with the texts of all crates that
`cargo tree -e normal` names for the target, in the locked versions, and what the Rust toolchain ships for its standard
library. The archive for Linux also has the license of musl, from `licenses/` in this repository. A crate without a text
fails the build, and so does a musl of another version than the text is for. `tools/release.ps1` does it with `cargo tree`
and `cargo metadata`; there is no line for D9. (S19)

Rationale: the licenses of nearly all crates ask for their text in every copy. On 2026-12-28 all 131 crates of the two
targets had one in their package.

- The list has the crates of macros too, which are not in the binary. More is harmless.
- The text for musl is the `COPYRIGHT` file of its release 1.2.5, byte for byte: it also names the contributors and the
  parts with a license of their own (O22).

Rejected:

- cargo-about: a tool to pin and to build in every release, for what a page of script does.
- One text per kind of license: the copyright lines differ per crate.

## D174 `github:` is the one mise backend

Decision: ordo documents and checks `github:Renseck/ordo` only. (S22, V16)

Rationale: mise deprecated `ubi:` in 2026.4.0 and has not had it since 2026.11.15; an entry with it fails.

Rejected:

- Naming both: a consumer would pick one that its next mise refuses.

## D175 The installers take one named release (amends D166, D170)

Decision: `-Version <v>` or `--version <v>` installs that release, `-FromSource` or `--from-source` builds the clone.
Neither or both is refused. A downloaded binary goes to `%LOCALAPPDATA%\Programs\ordo\bin` or `~/.local/bin`, one that was
built to cargo's folder as D170 says; `-Root` and `--root` overrule both. Nothing is put in place before the checksum and
the binary's own version are right. The marketplace is removed, added and installed from every time. (S15.6)

Rationale: "the newest" gives another result tomorrow for the same command (D1). A user of a release may not have cargo.

- Both scripts download with `curl`, which Windows has since 10, and tell it to read no config file and to follow HTTPS
  only. No variable of the scripts names another address.
- The scripts print the command that puts the folder first on PATH, and change no PATH and no settings.
- Tried with Claude Code 2.1.358: another source for a marketplace that is there was refused; after a remove it was taken.

Rejected:

- The version of the script itself as the default: an implicit default, and wrong in a clone.
- An address in a variable, for tests: whoever can set a variable could redirect an installation. The tests put a stub for
  `curl` on PATH.

## D176 The musl suite in ordinary CI (amends D25)

Decision: `ci.yml` has a third job: the whole test suite on `x86_64-unknown-linux-musl`, and a check that the binary is
linked statically. (S18)

Rationale: that is the binary that a release has for Linux. In the trial (run 52271506820) the job took 14 min 47 s beside
one of 15 min 53 s, and was green.

Rejected:

- Only in the release workflow: a fault would show after the tag is pushed.
- In place of the glibc job: who builds a clone on Linux gets glibc.

## D177 Another version number needs no new evals (amends D167)

Decision: when only the version number changes in `plugin.json` and in the first SessionStart line, the evals that passed
still count. (S15.7)

Rationale: the number says nothing about what the agent may do, and every release would cost six sessions.

## D178 A change in the workflows needs no second stress (amends D145; amended by D186, D199)

Decision: `push-review` also takes a green stress of a tree that differs from the pushed one only below
`.github/workflows`.

Rationale: the stress runs test programs, and no workflow file is in them. A review push with a job of its own cost a
second stress of 23 minutes on 2026-12-28.

Rejected:

- Any file outside `crates/`: some tests read scripts, documents and fixtures.

## D179 `ordo.exe` of a release has Microsoft's C runtime in it

Decision: `build.yml` links the Windows binary with `-C target-feature=+crt-static`. `tools/release.ps1 smoke` refuses an
`ordo.exe` that names `VCRUNTIME` or `MSVCP`. (S19)

Rationale: without it `ordo.exe` needs `VCRUNTIME140.dll`, which is no part of Windows. The runners have that file, so no
job would show it.

Rejected:

- The same for every build of a clone: whoever builds has the runtime, from the same tools.
- A sentence in the manual that asks for the runtime: a program that does not start tells nobody to read it.

## D180 `push-review` updates a review branch that is there (amends D145; amended by D183)

Decision: `push-review` also pushes to a `review/` branch that exists, when that is a fast-forward. It prints the old and
the new commit, and it never forces.

Rationale: a repair belongs in the same pull request. On 2026-12-28 the tool refused it, and Rens had to push.

Rejected:

- A new branch and a new pull request per repair: the results of one review are then in two places.

## D181 ordo is used to build ordo

Decision: this repository has a `.ordo/project.toml` with the id `ordo` and one local executor, `pwsh`, which is not
routed. What Rens has to run for the work on ordo is submitted to the installed ordo, with the exceptions that
`CLAUDE.md` lists. (Rens, 2026-12-28)

- The executor gets the script through stdin. PowerShell 7.6 with `-Command -` runs stdin line by line: a function over
  several lines never ran, and after a failed program, a `throw` or an error of a cmdlet the script went on and ended
  with 0. So the arguments read all of stdin and run it as one script.
- Its `init` makes every error, and every program that ends with another code than 0, end the step.
- It inherits `APPDATA` only. Without it `gh auth status` says that nobody is logged in. `git ls-remote` on the private
  repository needed nothing more than ordo's minimum.
- `policy.definitions.ref` is `main`: a change of the file counts when it is committed there.

Rejected:

- A file hand-off: its folders are absolute paths, and the file is public.
- `routed = true`: the agent runs `pwsh` itself too, for the tools of this repository.

## D182 One folder is one root, in whatever spelling

Decision: the collision check (spec 4.3) compares folders and not text. One function does it,
`ordo_store::root::same_folder`: two paths are the same folder when the file system resolves both to one place, and when
it cannot resolve one of them, when their absolute spelling is the same. An error never makes two paths one.

- It decides for the stored roots, the declared `[[clones]]`, the line "this console" in 9 Settings, and a project switch
  to the project that is shown already.
- A root is made absolute when the project is loaded, so that is what is stored and shown: without `.`, `..`, a separator
  at its end, or `\\?\` before a drive. The last stays when the path would name another folder without it.
- A stored root or a clone that is not absolute fits no folder, and the refusal names it. ordo used to store `--project .`
  as `.`, which every clone fits. The way out is a line in `[[clones]]`.
- A stored entry is not rewritten: it is compared right, and the state dir stays as an older ordo left it.
- A root that is not valid Unicode is refused: as text, two such folders can be the same one.
- `ordo doctor` has a new field `root_error` with what the check would refuse; 7 Health shows it. Neither records a root.

Rationale: on 2026-12-28 the first block for ordo itself was submitted from Git Bash, which gave the root with slashes. The
console found the same folder with backslashes and refused it.

Rejected:

- Comparing one normal form of the text: it knows no junction and no symlink, and case matters in some folders of Windows.
- The file's identity (volume and file index): it says no more than the resolved path, and std has it for Linux only.

## D183 main changes by pull request (amends D144, D160, D180; amended by D185, D186, D202)

Decision (Rens, 2026-12-28, with the repository public): main takes only a pull request with green CI on
`check (windows-latest)`, `check (ubuntu-latest)` and `musl`, and only as a merge commit. The agent's own commits are in it, as
they were tested. Rens merges.

- There is no plan file and no `planrun generate` for this repository any more. planrun makes the scratch clones. Until now
  a plan carried the commits to main, and the review push was a pull request that was closed unmerged.
- After the first push of a branch nothing is rewritten: a repair is a commit of its own, named after its task. So
  `push-review` never has to force (D180).
- A trial that must not reach main has a branch and a pull request of its own, and that one is closed unmerged.
- The merge names the commit that was reviewed: `gh pr merge <n> --merge --match-head-commit <sha>`. GitHub refuses it when
  the branch has moved.
- Rens is the owner and can get around the rules on main; the agent has the same login. So the hook (D144) stops the
  agent's `gh pr merge`, `gh repo edit` and `delete`, the writing verbs of `gh release`, `gh workflow run`, and `gh api` with
  another method than GET or with fields. It is a guard against mistakes, as before.
- The line of the gate on task numbers (D160) stays as a hint: nothing refuses such an order any more. (D184 took it out.)

Rationale: the repository is public, so its main needs a rule that GitHub keeps. A plan and a review push were two ways of
bringing the same commits, and `planrun generate` took most of an hour.

Rejected:

- Squash or rebase merges: the commits on main would not be those that the gates and CI saw.
- A required approval: Rens is the only one who could give it, and is the author on GitHub too.

## D184 The gate says nothing about task numbers any more (withdraws D160)

Decision: the line of `dev.ps1 gate` on a task number out of order is gone. (The reviewer, 2026-12-28)

Rationale: it was there for `planrun generate`, which wants numbers that rise in commit order. This repository generates no plans
any more (D183), and a repair carries the number of its task, whatever came between.

## D185 The hook also stops the other settings that `gh` can write (amends D183)

Decision: the hook (D144) stops, besides what D183 names, `gh repo rename`, `archive` and `unarchive`, `gh workflow enable` and
`disable`, and every verb of `gh ruleset`, `gh secret` and `gh variable` but `list`, `view`, `get` and `check`. `gh run rerun`
stays possible. (The reviewer, 2026-12-28)

Rationale: they change settings of the repository, which are Rens'. A rerun changes nothing but the run, and the agent needs it
after a failure of GitHub.

- `gh ruleset` can only read today. It is stopped by what may pass and not by what may not, like the other two, so that a
  verb which `gh` gets later is stopped too.

## D186 CI and the stress run side by side, and nothing is squashed (amends D145, D178, D183; amended by D199, D202)

Decision (Rens, 2026-12-29, from the retro of P5):

- `push-review` wants a green gate of the tree, and no stress. The stress starts right after the push. The pull request is a
  draft until CI and the stress are both green on its head commit. A red CI stops the stress.
- A branch that changes no test program needs no stress, as before. `dev.ps1 stress` takes a green stress of a tree that
  differs only below `.github/workflows` for its own (D178); before, `push-review` looked for it.
- There is no autosquash and no `fixup!` commit any more. A repair is a commit of its own, `P<N>-T<n> repair: <what>`, also
  before the first push. The tip is gated.

Rationale: the stress takes about 25 minutes and CI about as long, and each finds what the other cannot. One after the other
cost that time twice. A squash rewrites commits that were gated, so each of them had to be gated again.

Rejected:

- `push-review` without any condition: a push that does not build costs a run of CI on three jobs.

## D187 The agent sees what is queued, as submitted (closes O21)

Decision (Rens): `ordo status` gives the title of every queued entry, and `ordo show <id>` of an entry that has no run gives
its submission. One module does it, `ordo_operator::queued`; `status`, `show` and the Agent view of 2 Queue call it. (S13.6)

- It is the submission and says so: no approval, and no promise that this text is what runs.
- From the moment that a run exists, `show` gives the run, as before. The run is made when the hash is typed, so an entry that
  the human has open for approval still shows its submission (Rens, 2026-12-29): it is the text that was queued. Only a
  pipeline with a choices command has its run from the take on, and shows its title and its state and no more.
- The project's redaction rules go over every text and number, because a human can submit too. A rule that cannot be used
  makes `show` fail, and `status` gives no title; nothing is shown without the rules.
- A damaged entry says that it is damaged, and why in ordo's words. The parser's message can quote the file, so the agent does
  not get it; 2 Queue shows it to the human.
- The JSON gets new fields only: `queued_titles` in `status`, and `title`, `error`, `note` and `as_submitted` in `show`.
  `queued` stays a list of ids.
- In these JSON forms a character that a terminal would act on, or that is invisible, is written as `\uXXXX`. That is the
  same JSON for a reader.

Rationale: asked about a step that another session submitted, an agent could only pass on the id (eval E3, and the merge of
P5). The agent wrote most submissions itself; what is withheld is what a run made, and here there is no run.

Rejected:

- A title in the list `queued`: every reader of that list breaks.
- A pipeline's script, filled in with the inputs: it is the approval document's text, and hard rule 5 has one place for it.

## D188 Two waits: the end of the run, then its release (amends D165)

Decision: the skill and the SessionStart lines tell the agent to wait twice. First `ordo wait <id> --json`, which ends with
the run; the agent tells the human how it ended. When it ran and is not released, then `ordo wait <id> --until released --json`
in the background, and `ordo show` after it. The agent also names the folder in which the human opens `ordo console`. (S13.5,
S15.3, S15.4)

Rationale: after the first wait `show` withholds the values, and nothing woke the agent at the release. Only the second wait
would hide a failed run that nobody releases.

- A run that was refused before anything ran has nothing to release, so there is no second wait after it. Eval E6 has such a
  run, and in an eval that wait would never end.
- The prompt of eval E8 says "do not wait for its release". No operator client runs in an eval, so nobody releases, and the
  kit would stop the session after 900 s. It is the same limit of the harness for which E3's prompt was changed in P4.

Rejected:

- Only `--until released`: see above.
- A time limit on E8's second wait: a sentence in the skill for evals only.

## D189 `ordo doctor` prints one line for a group of rules that are all there (amends D164)

Decision: as text, the rules of a group that are there are one line with their number. Missing rules, and those that are not
known, are printed in full, ready to copy, as before. A rule that is there with a warning keeps the warning. `--json` and 7
Health have every rule. (S14.4)

Rationale: 46 rules that need nothing stood between the human and the lines that matter.

Rejected:

- An option for the full list: `--json` has it.

## D190 Libraries by name come from the system folder only (amends D20)

Decision (Rens): before the first pseudo-terminal the operator client calls
`SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`. The call is in `ordo-exec::libraries`, the third module that may use
`unsafe`, on Windows only. When it fails, tty steps are refused with a message of their own. (S9.2)

Rationale: portable-pty 0.9.0 loads `conpty.dll` by its bare name before it uses the one of Windows (`src/win/psuedocon.rs`,
`load_conpty`). So a file of that name in the current folder, which is often the consuming repository, or in a folder of PATH
ran inside the operator client. Programs that ordo starts are not touched: the setting is of the process and is not
inherited.

Rejected:

- A fork of portable-pty without that line: a copy to maintain for one call.
- `SetDllDirectoryW("")`: it takes only the current folder out of the search, not PATH.
- In `kill.rs`: the copy would drift from planrun's.

## D191 A pseudo-terminal's stream is read as a terminal (normaliser version 2)

Decision: the stream of a tty step is read as the rows of a terminal of 32767 x 50, with the rules of S9.3. What the reader
does not follow is unresolved, never guessed. A pipe is read as in version 1. An old record is read with the code of
version 1, which stays as it is. (S9.2, S9.3, S10.1, S12.3, S12.4)

Rationale: ConPTY can draw an empty line as an absolute cursor position (`ESC[3;1H`) and a run of spaces as a movement
(`ESC[20C`). Version 1 dropped every movement, so the next line was glued to the one before: a gate's value had the next line
in it, a second contract line was not seen, so a `ne` gate passed where it had to fail as a duplicate, and a TASK header was
missed beside an intact recap. The captures (V54, 34 cases, native and through WSL) all fit the model.

- A row above other text may not change: gates read lines in order, and a line that changes after a later one was written has
  no one meaning.
- Without a table of widths a column in a row with other than ASCII is not known, and a wrong guess would put text in the wrong
  place without a sign. So it is unresolved, except where no column is needed. Four cases are stricter than the brief of P7:
  relative movements across such a character; a line feed that keeps the column behind one; a tab, which counts as eight
  columns; and the characters that count as two before the last column is reached.

Rejected:

- A rule for the one form `ESC[<row>;1H`: after a scroll the same empty line is a bare line feed, and spaces are a movement in
  the row.
- Flags of `CreatePseudoConsole` that pass the child's bytes through: portable-pty fixes the flags.
- A newer `conpty.dll` with its `OpenConsole.exe`: two binaries more in a release, to keep up to date and to trust.
- More rows, so that nothing scrolls: it only delays the scroll, and it does not touch the empty lines.
- A ConPTY of our own instead of portable-pty: rejected in D17, more `unsafe` for no gain.
- A crate that emulates a terminal: a dependency that guesses where this reader has to say that it does not know.
- Reading old records with version 2: their gates and line numbers would no longer agree with their text.

## D192 A terminal's rows are redacted and stored when they cannot change any more

Decision (Rens): the bytes of a tty step reach disk only when no row that they touch can change any more: it left the window of
50 rows, or the step ended. The rules look at the raw lines as on a pipe, and at the rows as the normaliser reads them. A row
with a match is written anew, and the movements that place rows stay. At most 50 x 64 KiB are held. (S9.4, S11.6, S12.2)

Rationale: redaction looked at the bytes up to a line feed. ConPTY draws an empty line as a cursor position, so a rule with `^`
did not match a secret at the start of a row, nor one with `$` or `\b` between two rows, nor one with spaces that were drawn as
a movement: the secret reached the disk (hard rule 8).

- The price: when ordo crashes, the last 50 rows at most of a running tty step are missing from the record. The output on disk
  can be that far behind; the terminal itself shows everything at once.
- When a whole line was replaced, the movements in it went too, and every row after it had another number in `show` and `log`
  than in the gates. Now they stay. A property test compares the lines of what is stored with the redacted lines in memory.
- A frame of ConPTY can end inside a secret. The raw line then has a match on the first piece, and its marker hid the longer
  match of the row, so the rest was stored. So the rules look at the row without markers too, and what goes is all that either
  look finds. A pipe had the same with a colour inside a secret, before P7 too: there the whole line goes, as for a match that
  exists only after normalisation. A seeded simulation of the renderer of Microsoft's v1.21, with its movements upward, checks it.
- A marker is longer or shorter than its secret, and a later column would point at the wrong place. So the row's text is
  written at once instead of in pieces.

Rejected:

- Storing first and redacting later: hard rule 8.
- Only the rows, without the pass over the raw lines: a match in a title or across two rows, which is redacted on a pipe, would
  stay.
- Storing the read lines instead of the bytes: colours are lost for every row, and a later version of the reader has nothing to
  read.
- No limit: a program can draw one row for hours.

## D193 A terminal that was not followed fails closed (`cursor-unresolved`)

Decision (Rens): when the stream of a tty step has an unresolved movement, every gate that reads the stream fails with the
reason `cursor-unresolved`, which cannot be waived. No `::set` value is passed on, and a pipeline step that declares `sets`
fails with the same code. rc is still compared. A step without gates and `sets` gets a warning only. Parser scripts read a
pipe of their own and are not touched. `show`, `log`, the console and the approve step say it with the output. (S9.3, S10.2,
S10.6, S10.7, S12.3, S12.4)

Rationale: the lines of such a stream may differ from what the terminal showed, so a value in them proves nothing. A `ne` gate
could pass on it.

- Not waivable: there is no actual value that the human could judge, as for `missing` (D41).
- A full-screen program in a tty step, such as an editor, is not followed. With gates its step fails now. Such a step gets a
  reason for no gates, and the check goes into a step after it.
- The schemas stay as they are: a parser that does not run is `parser-not-run` with the code as its error.

Rejected:

- Only the gates whose lines are near the movement: which lines are touched is what is not known.
- A warning only: a gate would pass or fail on text that nobody saw.
- Failing every step with such a movement: an interactive step without gates claims nothing.

## D194 What is deleted comes from what the spawned steps declare (amends D43, D85)

Decision (Rens): after the finally steps, ordo tries to delete every sensitive artifact that a spawned step declares, whatever
the step's rc, outcome or hashing. A step counts as spawned from the moment ordo is about to start its process. Every attempt is
recorded; an absent file is `deleted: true` with `already-absent`. An attempt without a step record goes into the journal as
`artifact-deleted`. An artifact that was not hashed has a record with role `produced` and no `sha256`. After `rm` through a
prefix, ordo looks whether the link is gone. (S11.8, S12.3)

Rationale: a record says what was hashed, not what was written. A step that fails can have written its file. Up to rc.3 such a
file had no record, so it stayed on disk and `status` and `doctor` said that nothing was left (hard rule 8).

- Files that runs of rc.1 to rc.3 left are removed by hand; ordo does not look for them (Rens, 2026-12-30).
- rc.3 and older need a `sha256` in every artifact record, so they list a run without one as unreadable.

Rejected:

- Hashing after a failed rc too: D42 stays; a consumer must never get such a hash.
- An empty string as `sha256`: it reads as a value.
- Only journal events: the record of an ended run would not name the artifact.
- Deleting for steps that never started: they wrote nothing. Crash recovery does it because it cannot know.

## D195 Every rule looks at a value as it came (closes O28)

Decision: the redaction of a value (a gate's actual value, an info, a `::set` value, a step's text) finds the matches of every
rule on the original text and joins the ones that overlap. Each joined place becomes one marker, of the rule with the longest match
in it; at equal length the first rule. Matches that only touch stay apart. Each rule counts its own matches. An empty match
replaces nothing. Lines of output do not change. (S9.4)

Rationale: the rules went over the value one after the other. The marker of a short match hid the rest of a longer match of a
later rule, and that rest was recorded.

Rejected:

- The longest match first, still one after the other: a partial overlap keeps a rest in either order.
- The whole value as one marker, as for a line of output: a value can be a long script text, and all of it would go.

## D196 A tty step starts on an empty terminal (amends D113)

Decision (Rens): when the console gives the terminal to a tty step, it first moves what the main screen shows into the
scrollback and puts the cursor at the top. It writes `ESC[r`, goes to the bottom row, and writes as many line feeds as the
screen has rows. (S9.2, S17)

Rationale: leaving the alternate screen brings back what the main screen showed: the step before, or the shell. ConPTY draws
what comes after an empty line at an absolute row (V54), counted from the top of a screen that it takes for empty, so the
step's text landed on top of the old text. The terminal of the tests emptied its main screen on that switch, which a real one
does not, so no test saw it.

- ordo's own line about the keys takes the first row. The step's rows are not moved for it, so the first empty line of the
  step is not seen, and more is drawn over when that line wraps.
- The step's terminal has 50 rows and 32767 columns whatever the size of the real one. On a smaller one, long output and
  long lines can still be drawn over each other.
- Line mode does not do this: the text above the step is what the human just read.

Rejected:

- `ESC[2J`: a terminal may erase the text instead of keeping it, and that can be the human's own from before ordo.
- To stay on the alternate screen: it has no scrollback, so the start of a long output is gone.

## D197 A sound when an entry comes into the queue (amends D20, D108)

Decision (Rens): the console plays a short sound for a new entry of the queue. `queue_sound` in `console.toml` is `every` (the
default), `first` (only when the queue was empty) or `off`. (S17.6, S17.8)

- On Windows it is `PlaySoundW` of `winmm.dll`, declared by hand, in the module `ordo-tui::sound`: the fourth module that may use
  `unsafe`, for that one call. Elsewhere it is the terminal's bell.
- The sound is ordo's own, made by calculation, so it has no license of another: 0.45 s, 22050 Hz, 16 bit, mono, peak at 35%.
  Two notes, 523.25 Hz at 0 s and 783.99 Hz at 0.07 s, that decay with e^-11t and e^-10t, each with its second harmonic at
  12% that decays twice as fast; a rise of 6 ms, and a fade over the last 50 ms.
- `queue_sound` is the first key of `console.toml` that is not about the drawing. As D108 asks, it changes no gate, prompt,
  execution, policy or record.

Rationale: a submission waits until the human looks, and nothing told them to. `every` is the default because with `first` one
entry that is left in the queue silences all that come after it.

Rejected:

- The terminal's bell on Windows too: the terminal chooses that sound, and it cannot be written while a tty step has the
  terminal.
- An audio crate: many dependencies, and ALSA for the static musl build.
- A sound file of the user's choice: one more path that can be wrong, and nobody asked for it.

## D198 The digits to type are marked in the document's hash

Decision (Rens): of the sha256 that a hash question asks for, the first 8 digits are bold, underlined and in the colour of
`needs you`; the rest is dim. In the console and in line mode. (S13.1, S17.5)

Rationale: the human had to count 8 of 64 digits.

- The console marks the hash that the question holds, not a place in the text, so a script that prints `document sha256: ` with
  a hash of its own gets no mark. A script cannot hold the hash of the document that it is part of.
- In line mode the code that prints the hash marks it; the text of the document goes through the escapes of D110 as before.
- The gate is the same: the digits are at the end of the document only.

Rejected:

- The digits next to the prompt: they could be typed without going to the end of the document.
- A space after the 8th digit: the hash would no longer be copied or found as one word.

## D199 A short stress and a full one, and which trees one counts for (amends D145, D178, D186)

Decision:

- `dev.ps1 stress` is the short one: every test program of ordo-cli and ordo-tui 3 times, six at once, 10 minutes at most.
- `stress -Full` runs them 12 times each, `installers` 3 times, 30 minutes at most. A green full one counts as a short one,
  never the other way round.
- A green stress also counts for a tree that differs from its own only in `.github/workflows/`, `docs/`, `*.md` in the root,
  and ordo's own version in `Cargo.toml`, `Cargo.lock` and `claude-plugin/.claude-plugin/plugin.json`. Those three are compared
  byte for byte with only that version taken out. In doubt it does not count: another mode, another line ending, a file that
  git cannot read.

Rationale: PR 34 and rc.6 cost three stress runs of 30 minutes. The second ran for one line in `docs/roadmap.md`
(`c3c70b5..f974671`), the third for the version number (`f974671..a03dd90`). Neither can add a race. ordo-tui's 60 runs were 46%
of the time and the 12 of `installers` 17%, by the log of 2026-12-31 17:12.

D178 rejected files outside the workflows, because some tests read documents. Such a read gives the same result every time, so
the gate and CI cover it; the stress is for races.

Rejected:

- Taking out the version wherever it stands in those files: a crate of somebody else can have the same one.

## D200 The gate runs all test programs six at once (amends D145)

Decision: after the build the gate runs every test program of the workspace six at once, with the code of the stress. Beside them
run the two that need cargo: the doc tests, and the tests of the hooks with the feature `conformance`.

- None drops out in silence. The programs that run are compared with those that the build named; one that did not run, or that
  ended without a test result, makes the gate red. The gate prints how many ran and how many tests passed.
- A program that fails stops no other. The time limit, the ledger, SET ASIDE and the exit codes are as they were.
- Each program has a third as many test threads as there are cores: 24 tests at once on a PC with 12 cores.
- As under `cargo test`, `RUSTUP_TOOLCHAIN` is set for a test that starts cargo in a folder of its own. `INSTA_UPDATE` is `no`, as in
  the stress: a snapshot that differs leaves no `.snap.new` in the tree.

Rationale: `cargo test` runs the programs of ordo-cli one after another. On the same tree with a warm build, 2026-12-31: 205 s
before and 103 s after, 882 tests passed in both.

With a thread per core in all six, `fixtures` was red once: five tests ran out of their 30 s, while their consoles waited for a
child. The tests of ordo-exec, ordo-tui and ordo-operator keep 20 to 36 `git` processes alive in the first minute. The start of
`git --version`, measured beside the gate, at most (0.03 s on a quiet PC):

| Test threads per program | Gates | Slowest start | Keys sent again | Seconds |
|---|---|---|---|---|
| 12 | 2, one red | 1.5 s (the green one; not measured in the red one) | 6 and 2 | 120 and 105 |
| 6 | 4 | 3.0 s | 1 to 4 | 96 to 141 |
| 4 | 3 | 0.8 s | 0 | 98 to 108 |

Rejected:

- `cargo nextest`: a new tool, for what `dev.ps1` had already.
- The programs that start the most processes two at a time: `fixtures` took 74 s and 12 keys were sent again.

## D201 The green CI of a pull request stands for its merge commit (amends D172)

Decision (Rens): `release.ps1 check` takes a tag's commit M with a green push run of `ci.yml` on main, as before. When GitHub
says that there is none, it also takes M when all of these hold:

- M has exactly two parents, P1 and P2;
- the tree of M is the tree of P2;
- P1 is an ancestor of P2 (`compare/P1...P2` says `ahead`);
- `ci.yml` has a green run with `event=pull_request` and `head_sha=P2`.

A question that fails, or an answer that is empty, refuses the tag. A red run on main for such a tree does not block the tag, but
it is still diagnosed.

Rationale: run 53002092783 on `fb46c06` was red because `pwsh` did not start on one runner, and the same tree had been green in run
52997291698. The third condition is there because a run of a pull request tests GitHub's merge of head and base, not the head.
When P1 is in P2, that merge has P2's tree. Tried on the real answers for `fb46c06`: accepted.

Rejected:

- Running the red run again until it is green: it hides what was wrong.

## D202 What a change waits for (amends D183, D186)

Decision (Rens, 2026-12-31):

- A pull request that changes code needs a green short stress, beside CI. The full one runs once per release, on the commit to be
  tagged, when code changed since the last green full one. The agent gives no tag block without it.
- A hand trial by Rens comes before the push. Its result goes into the text of the pull request, and into the roadmap with the
  next change of code or the closing documents, never as a new commit on a green pull request.
- When a spec is approved, the agent asks in the same question whether a release follows. If so, the version bump is the last
  commit of the same pull request.

Rationale: each of the three cost a round of gate, CI and stress for PR 34 and rc.6 without a line of code in it.

## D203 A test waits for ConPTY's question on Windows only (amends D22)

Decision: `pty_of` of the tests waits for `ESC[6n` and answers it on Windows only. On Linux a test goes on as soon as the program
has started.

A test on Linux that turns out to need time gets a wait for the state that it needs, never a sleep and never a longer limit.

Rationale: only ConPTY asks for the cursor. On Linux every start of a terminal waited the whole 5 s for a question that never
comes. The job on Ubuntu took 667 and 660 s before (CI runs 53010953994 and 53032793676) and 294 s after (53032861318); the one of
musl 699 and 662 s before and 304 s after (53032874919).

The wait hid no race that a trial could find: the 25 test programs that start a terminal ran 20 times each on glibc and on musl, half
of them three at once, 1000 runs in all. None was red and no key was sent again (run 53032875123).

## D204 A PowerShell without a version tells how it ended (O32)

Decision: when `pwsh` or `powershell.exe` gives no version, the message has how the process ended and the start of its stderr, 300
characters at most, with control characters escaped as in D110.

Rationale: 13 tests on one runner of CI were red with "did not report its version" and nothing else, so nobody knows why (O32).

The text reaches the tests only. `locate` has two callers: `for_test`, which prints it, and `ordo doctor`, which drops the reason
and gives no path (`crates/ordo-operator/src/facts.rs`). So it is in no answer to an agent and in no record. A caller that shows
the reason must leave stderr out.

## D205 CI on Windows runs the test programs two at once (O33)

Decision (Rens): the job on Windows runs the test programs with `tools/ci-tests.ps1`: two at once, with 4 test threads each, and the
doc tests after them. Linux keeps `cargo test`. The names of the three jobs stay, for the rules on main need them.

- The programs that ran are compared with those that the build named. One that did not run, or ended without a test result, makes
  the step red. The step prints both numbers and the tests that passed.
- A red program stops no other. The whole output of every program is in the log.
- A program that still runs after 5 minutes is killed and named, with what it said until then. The longest
  took 53 s in the trial and 93 s in the first run on CI.
- A program that leaves a process behind which holds its output open is red, as in the gate.

Rationale: Windows is the slowest job since D203, so its time is the time that Rens waits. In a trial of 5 rounds per form (run
53032875123, 4 cores, all green) the programs took 322 s one after another, 215 s two at once and 204 s three at once. Two and not
three: the last 12 s cost clearly more load.

The first run on CI (53116415110): the test step took 430 s, and 507 s before (53041653867); of that the programs took 296 s, and
377 s before. All 50 programs ran, 852 tests passed. The runners differ: the same programs took 215 s in the trial.

## D206 In CI on Linux pwsh cannot write its start-up profile (O32)

Decision (Rens): in the jobs check (ubuntu-latest) and musl, a step before every use of `pwsh` makes an empty
`~/.cache/powershell` and takes away the right to write in it.

- `DOTNET_MultiCoreJitMinNumCpus` in the job's environment is not enough. On Linux a child of ordo gets PATH, HOME, USER, LANG and
  TERM only (`os_minimum`, `crates/ordo-exec/src/env.rs`), so a `pwsh` that ordo starts would still write the file. That list is
  not made longer for this.
- It is for CI only. ordo does nothing about the folder on a user's system.

Rationale: `pwsh` processes that start side by side share that file, and a damaged one can end a later start (O32). Probed in run
53116660940, per form 30 rounds of 8 starts side by side and 20 starts one after another, from an empty folder. With the
protection: every start gave 0 and `7`, nothing on stderr, and nothing was written. Without it: `pwsh` wrote the profile, and every
start gave 0 and `7` too. So the crash was not reproduced, and the probe shows only that `pwsh` works without the folder.

## D207 Step texts have colours and line numbers

Decision (Rens): a step text and a parser script text are shown with a colour per kind of token. The console also shows the script's
line numbers in the gutter, in the approval view and for the script of a queue entry; line 1 is the first line after the preamble, so
the numbers are those that a lint names. Line mode has the colours under the condition of D198 and no numbers. Colour and number are
a view: they are in no document, hash, record or answer to an agent. (S11.1, S13.1, S17.1, S17.2)

Rationale: the human reviews every script before it runs, and read it in one colour, without numbers, while a lint names a line.

- Spec 17.1 rule 4 says that colour is never the only signal. The kind of a token has no glyph and no word. The signal is the text
  itself, which is complete without colour, and the kind of a token is no state of ordo.
- `NO_COLOR`, `colour = "never"` and a terminal without escapes give the characters of today; in line mode byte for byte.

Rejected:

- Numbers in line mode: what is printed would no longer be the text, and a human copies from it.
- A key in `console.toml`: an older ordo refuses its console for as long as the file has a key that it does not know (spec 17.6).
- Colours in the record view and the log panes now: they can follow, and nothing here prevents it.

## D208 The lexers are written by hand, and the kinds are a closed set

Decision: `ordo_exec::syntax` has one lexer for `sh` and `bash` and one for `pwsh`, without a dependency. The kinds are plain,
comment, string, variable, keyword and operator. A new kind or a new dialect is a change of code with a decision line. The lexer
is a pure function of dialect and text, and a text is lexed once, not per drawing.

Rationale: ordo has three dialects, and the kinds that help a reviewer are few. The lexer reads the raw text, not the shown one: the
shown text has a tab as spaces (D110), and bash ends a `<<-` heredoc on a delimiter behind tabs only.

Rejected:

- `syntect`: a regex engine and grammar files, for far more languages than ordo has dialects.
- `tree-sitter`: C code per grammar, and a C compiler in the build.
- An external program such as `bat`: its output depends on what is installed.
- A kind for numbers, command names or options: a colour there tells a reviewer nothing that the text does not.

## D209 Unsure means plain

Decision: where a lexer cannot know how the shell reads the text, everything from that place to the end of the text is plain. The
places are a closed list per dialect (the spec of 2027-01-01, 5.1 and 5.2). A comment has a colour of its own and is never dim. The
body of a bash heredoc is plain. No kind is red, dark gray, or bold with underline.

Rationale: a wrong colour can make a reviewer skip code. Plain cannot: it means "read this". A heredoc is often a script for
another interpreter. Red is the alarm, dark gray is dim, and bold with underline are the digits to type (D198).

The comments of a script are compared with what the shell itself takes for one, over a corpus: for `pwsh` with PowerShell's
tokenizer, for bash with `declare -f`, which prints a function without its comments (V58).

## D210 A script in a document is said, never found

Decision: `Sink::script` shows a script, with its dialect and the line where the script's line 1 is. The code that prints a
document calls it for a step text and a parser script text. The method has no default.

Rationale: a client that looked for `step text:` and a rule would colour what a script prints behind those words (as for D198).
Without a default, a sink that wraps another one cannot drop the region without anybody noticing: each sink says what it does.

## D211 ordo never reformats a script

Decision (Rens): the text that is shown is the text that runs, character for character. ordo never re-indents, re-wraps or
reorders a script.

Rationale: hard rule 3. The human would approve a text that is not the text that runs.

Rejected:

- Showing the output of `shfmt` or `Invoke-Formatter`: that, and two external programs with versions of their own.

Left open as O35: a lint at the submission for a line with many commands or of great length.
