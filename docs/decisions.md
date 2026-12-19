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
- globset: `dirty_ignore`, `choices.glob` and `pipelines` globs (`*`, `**`, `?`, `[...]`; `/` separator; case-insensitive
  on Windows, case-sensitive on Linux).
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

Sources (V21, pending): Terraform documentation on sensitive values in saved plan files and in `terraform show -json`
output; to be cited from developer.hashicorp.com when V21 is settled.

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

