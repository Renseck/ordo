# Decisions

Each decision: what was decided, why, and the options rejected with a one-line reason. A change is a new D that
supersedes the old one; old entries are never edited except to add "superseded by D<n>". Sources: `docs/brainstorm.md`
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

One line each; no other dependency without a new line here.

- clap: CLI parsing, derive; `after_help` carries the agent mode.
- serde, serde_json: the type model and JSON I/O.
- toml: TOML project config and pipelines.
- schemars: JSON Schema generation from the types (`schema/v1`).
- regex: lint, forbid, redact and `match` patterns; linear-time engine, so config patterns cannot backtrack
  catastrophically.
- sha2: approval hashes, hand-off and output hashes.
- getrandom: the per-step nonce and random suffixes from the OS RNG.
- jiff: RFC 3339 timestamps, durations, IANA time zones (blackout, P1).
- portable-pty: ConPTY on Windows and Unix PTYs for `tty = true` steps.
- thiserror: error types with stable codes in library crates.
- windows-sys: job objects and console mode where hand-declared FFI is not enough.
- libc: process groups where hand-declared FFI is not enough.
- globset: `dirty_ignore`, `choices.glob` and `pipelines` globs (`*`, `**`, `?`, `[...]`; `/` separator; in the working
  tree case-insensitive on Windows, case-sensitive on Linux; at the policy ref, `pipelines` and `choices.glob` match git
  tree paths case-sensitively on every OS, D32).
- semver: `min_ordo`, semver 2.0 precedence.
- crossterm: raw mode and alternate screen for passthrough in line mode (P0); ratatui uses it in P2.
- ratatui (P2): the console TUI.
- insta (dev): snapshot tests of renderings and engine state sequences.
- proptest (dev): property tests of quoting per dialect.

Resource-lock and obligation name patterns (`*` = `[A-Za-z0-9._-]+`) use ordo's own matcher, not globset.

## D10 Trust statement and enforcement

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

## D16 Dirty check on a private copy of the index (V26)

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

## D20 Modules with unsafe code (hard rule 11)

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

## D25 CI action pins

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

## D24 The passthrough cancel key

Decision: in passthrough, Ctrl-] (0x1D) is never forwarded. It opens "cancel the run? [y/N]" on the operator's
terminal; `y` cancels (kill-tree, outcome `cancelled` or `unknown_on_target`), anything else resumes passthrough.
Ctrl-C keeps going to the program. Spec 9.2 and 13.1; the approve PTY test covers both keys.

Rationale: in raw mode the program owns Ctrl-C (an interactive program may need it), so the operator needs another
way out that no program receives.

Rejected:

- Ctrl-C asks, as in line mode: takes Ctrl-C away from interactive programs.
- No cancel key in passthrough (wait for the timeout): the operator cannot stop a hung interactive step.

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

## D27 No outer job, no tty steps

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

## D30 Trees are re-checked before every run step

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

## D34 Executor `check` (O14)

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

## D36 Running `choices.command`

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

## D37 Canonical multi value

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

## D43 Artifact details

Decision: ordo creates `<console_root>/<run-id>/` after approval. `hash_command` stdout must start with 64 hex digits
followed by whitespace or end of line; anything else is an error. Paths follow D32's grammar. A produced path must be
a regular file, checked with `symlink_metadata` through `console_root` (V4, D59). Non-sensitive files stay until
`ordo prune` removes the run. Sensitive files are deleted after the finally steps; a failed deletion is a warning,
`deleted: false`, listed by `status` and `doctor`. (S11.8)

Rationale: the spec left directory creation, hash output parsing, the path grammar, symlinks and lifetimes open.

Rejected:

- Deleting every artifact at run end: removes evidence the record refers to; deletion is an operator action (D11).

## D44 `tf.no_changes` with imports

Decision: `tf.no_changes` also requires `tf.import` = 0. V7 settles whether `deferred` entries need the same
treatment. (S10.7)

Rationale: an import whose actions are `["no-op"]` would otherwise give `no_changes = true` for a plan that changes
state.

Rejected: none considered.

## D45 Parser scripts

Decision: a parser script's hand-off file is `<n>-parser-<k><ext>`; it always runs on pipes, never tty; an optional
`timeout` has no default, as for steps; its stderr is stored, redacted, in `steps/<n>/parser-<k>.err.raw` with its
sha256 in `record.json`. (S7.1, S10.7, S12.3)

Rationale: the step's own hand-off name would collide, and the spec named no place for parser stderr.

Rejected: none considered.

## D46 Finally details

Decision: finally steps run in declared order; every `always` step runs even after an earlier finally step failed.
There are no waiver stops in finally steps; failures are recorded. Finally steps run only if at least one run step was
spawned; otherwise each is `skipped`. If a tree changed at the re-check before a finally step, that step is offered
instead of run, with the change highlighted. Accepting an offer is `y`, recorded as approval `finally:<id>`. A finally
failure fails a run that had succeeded. Step numbers continue after the main steps. (S11.4, S12.3)

Rationale: the spec left order, failures, waivers, the nothing-ran case, tree changes and numbering open.

Rejected:

- Stopping at the first failed finally step: clean-up steps after it would not run.

## D47 Finally steps after a crash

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

## D49 Blackout details

Decision: `weekdays` and `days` combine with AND. For a window that crosses midnight the conditions are evaluated on
the start day. `from == to` is a load error. Local times resolve with jiff's `Disambiguation::Compatible`. An override
applies to one step's start. Approve steps are exempt. jiff's bundled tz database is used on every OS and its version
is recorded. (S6.4, S6.8, S11.2, S12.3)

Rationale: the spec left combination, midnight, DST, override scope and tz data open; the same window must behave the
same on Windows and Linux.

Rejected:

- The OS tz database: a Debian without tzdata or a musl build would behave differently.

## D50 Obligations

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

## D52 Probes in P1

Decision: probe pipelines are parsed and validated in full, so the schema is stable; `start` refuses `kind = "probe"`
until P3. (S7.1)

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

## D58 What counts toward `changed_tasks`

Decision: handlers count under their own name; loop lines count once per task; diff text is skipped. (I) until the
V9 fixtures confirm or correct it. (S10.7)

Rationale: spec 10.7 did not cover `RUNNING HANDLER` headers, loop lines or `--diff` blocks.

Rejected: none considered before the fixtures.

## D59 Deleting a symlinked artifact (V4)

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

## D66 Cancel during the finally phase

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

## D69 Lock names checked at prepare

Decision: every lock name (pipeline and step) is rendered and checked when the run is prepared, before approval. An
invalid name ends the run `rejected`, reason `invalid`, exit 10. A step therefore never fails at run time for an
invalid lock name. (S11.1)

Rationale: all inputs are known at prepare; refusing before approval is earlier and simpler than a run-time refusal.

Rejected:

- Failing the step before spawn: later than necessary, and needs a new engine cause.

## D70 `wait` reports an offered finally step

Decision: while the operator client asks about an offered finally step, `wait`'s `next` is `finally <step>`. (S13.4)

Rationale: the run waits for a human action, and the agent should see which one.

Rejected:

- `none`: hides that the run waits for the human.

## D71 Withholding pipeline values before release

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
