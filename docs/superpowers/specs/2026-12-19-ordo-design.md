# ordo design spec

Date: 2026-12-19. Status: draft for Rens' review. Source: `docs/brainstorm.md` (all decisions there stand; this spec
makes them precise and resolves the syntax it left open). Items tagged (I) rest on behaviour not yet verified; each
carries its VERIFY number (section 22). No plan step or test may rely on an (I) item before its VERIFY is settled.

Terms: MUST and MUST NOT are requirements; "refuses" means the command exits with the stated code and changes nothing.

## 1. Purpose, scope, priorities

ordo is a local, generic pipeline and guided-execution tool. Pipelines are data in the consuming repo. Agents submit
ad-hoc blocks; the human approves them. Both produce the same run records. One engine, two clients: the operator
client (human) executes; the agent CLI submits and reads.

In scope: pipelines (run and approve steps, gates, artifacts, finally steps), ad-hoc blocks, probes and a status
page, run records, the operator client (line mode `ordo approve`, then the TUI `ordo console`), the agent CLI, a
Claude Code plugin.

Out of scope: scheduling and autorun, remote runners, multiple users, storing or editing secrets, a web UI, writing
to the consuming repo. ordo never commits on its own behalf; what a step does is the step's business and is visible in
the record.

Priorities: correctness (including operational predictability: no hidden retries, no implicit defaults, same input
gives the same behaviour) > maintainability/extensibility > execution speed > low memory > stable UI and output
layout. When two conflict, the earlier one wins.

Relation to planrun: separate tool, no shared crate. planrun's kill-tree and shell-resolution modules are copied with
a provenance header (source repo, path, commit). The first fix that has to go into both copies triggers extracting a
shared crate instead of applying the fix twice.

## 2. Concepts

| Term | Meaning |
|---|---|
| project | a consuming repo with `.ordo/project.toml`; identified by `id` |
| definitions tree | the clone in which ordo discovered `.ordo/`; definitions are read from it as git blobs at the policy ref |
| executor | a named way to run a script (program, arguments, hand-off, dialect, namespace), declared in project config |
| execution tree | an executor's `workdir`, the git working tree its steps run in |
| pipeline | a definition of stages and steps, kind `pipeline` or `probe` |
| block | an ad-hoc submission of one run step |
| run | one execution of a pipeline, probe or block; has a record |
| step | type `run` (executes a script) or `approve` (waits for the human) |
| gate | an expectation on a named value from a contract line or a parser |
| artifact | a file produced by one step and consumed by a later step of the same run, hashed at both ends |
| operator client | `ordo approve`, `ordo start`, `ordo console`: the only processes that execute |
| obligation | a reminder opened by one step and closed by another, shown until closed |

The step-type set (`run`, `approve`) and the parser set (`ansible-recap`, `terraform-plan`, `terraform-apply`) are
closed. Artifacts, gates, locks and finally behaviour are attributes of steps; probes are a pipeline kind.

## 3. Architecture

Processes:

- Agent CLI process (`ordo submit`, `wait`, `show`, ...): reads definitions and the state dir, writes queue entries.
  Never spawns a step, never approves.
- Operator client process: reads the queue, renders the approval view, takes the human's action, executes runs as its
  children, writes journals and records. On Windows, children are placed in a job object with
  `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`; on Linux, in a process group.

They share only the state dir. There is no listener of any kind.

Crates (workspace, one binary `ordo`):

| Crate | Responsibility | Depends on |
|---|---|---|
| `ordo-model` | serde types for project config, pipelines, submissions, records; schema generation | — |
| `ordo-config` | discovery, two-pass loading, semantic validation, user config, policy evaluation | model; the git module through a trait |
| `ordo-store` | state dir resolution and mode, queue, journal, records, locks, obligations, retention | model |
| `ordo-exec` | executors, argv prefix, spawn, env allowlist, pipes and PTY, streaming, redaction, normaliser, kill-tree, hardened git | model |
| `ordo-gate` | contract-line parsing, comparators, references, rotation, parsers | model |
| `ordo-engine` | the run state machine; events in, actions out; no I/O | model, gate |
| `ordo-cli` | clap commands, approval views in line mode, rendering, exit codes, the `claude` subcommands | all |
| `ordo-tui` | the console (P2) | engine, store, exec |

The hardened git module lives in `ordo-exec` (it spawns processes); `ordo-config` calls it through a trait.

The engine is pure: it consumes events (process started, chunk, process exited, human action, lock acquired, timer)
and emits actions (spawn, kill, write journal event, prompt human, evaluate gates). Processes, files and clocks sit
behind traits, so the engine is unit-tested without processes.

Concurrency: std threads and channels. One reader thread per output stream, one channel into the engine loop. No
async runtime.

Proposed dependencies, each needing a line in `docs/decisions.md` before use: clap, serde, serde_json, toml,
schemars, regex (linear-time engine; patterns from config cannot backtrack catastrophically), sha2, getrandom (nonce),
jiff (RFC 3339, durations, IANA time zones), portable-pty (ConPTY and Unix PTYs), thiserror, windows-sys (job objects,
console mode), libc (process groups), globset (globs), semver (`min_ordo`), crossterm (raw mode and alternate screen
for passthrough in line mode, P0; ratatui uses it in P2); P2: ratatui; dev: insta, proptest.

- Globs (`dirty_ignore`, `choices.glob`, `pipelines`): globset syntax: `*` (within a path segment), `**` (any number
  of segments), `?`, character classes `[...]`; paths use `/` as separator on every OS; matching is case-insensitive
  on Windows and case-sensitive on Linux.
- `min_ordo`: semver 2.0 versions, compared by semver precedence.
- Resource-lock and obligation name patterns (`*` = `[A-Za-z0-9._-]+`) keep their own small matcher; they are not
  globs.

## 4. State dir

### 4.1 Resolution

The state dir root is resolved in this order:

1. `ORDO_STATE_DIR` (environment). For tests, evals and fixture state only. When set, every command prints one
   stderr line `ordo: state dir overridden by ORDO_STATE_DIR=<path>` and `ordo doctor` reports it. It never applies
   silently.
2. `state_dir` in the user config file (`%APPDATA%\ordo\config.toml` on Windows, `$XDG_CONFIG_HOME/ordo/config.toml`
   on Linux, default `~/.config/ordo/config.toml`). A path, or the literal `"local"` (use the OS default below).
   This is the durable WSL pointer: an ordo inside WSL that talks to a Windows console sets
   `state_dir = "/mnt/<drive>/Users/<user>/AppData/Local/ordo"`.
3. OS default: `%LOCALAPPDATA%\ordo` on Windows; `$XDG_STATE_HOME/ordo` on Linux (default `~/.local/state/ordo`).
   Exception: on Linux inside WSL (detected by `WSL_DISTRO_NAME` being set or `/proc/sys/kernel/osrelease`
   containing `microsoft`, case-insensitive (V22, D14)) with no `state_dir` in the user config, every command that
   needs the state dir refuses with exit 13: `ordo in WSL needs state_dir in <config path>: the Windows state dir under /mnt/<drive>/..., or "local"`.
   ordo never silently uses an empty local queue.

Below the root: `projects/<project-id>/`. ordo creates directories it needs on first write.

### 4.2 Mode

At start, a command that writes probes writability by creating and deleting `tmp/probe-<pid>-<random>` under the
project dir (create-new). Failure with a permission or read-only-filesystem error puts the process in read-only mode.

- Read-only mode: `pipelines`, `executors`, `validate`, `status`, `runs`, `show`, `log`, `wait`, `schema`, `doctor`
  work. `submit`, `withdraw` and every operator command refuse with exit 13 and a message naming the read-only state
  dir. `ordo doctor` reports the mode.
- Example: a WSL distro that mounts the Windows drive read-only can read the Windows-owned state dir but not write a
  submission; in such a project the agent submits from the Windows side.

### 4.3 Layout

```
projects/<project-id>/
  project.json                 { id, roots: [ { path, first_seen } ] }  (collision check)
  console.lock                 lock file only, never data
  locks/<resource>.lock        lock files only
  queue/<sub-id>.json          submissions and pipeline start requests (queued)
  queue/<sub-id>.taken.json    taken by the operator client
  queue/<sub-id>.withdrawn.json  withdrawn by the agent
  runs/<run-id>/events.jsonl   append-only journal
  runs/<run-id>/record.json    written at the end of the run
  runs/<run-id>/steps/<n>/{out.raw, err.raw, index.jsonl}
  obligations/<name>.json
  tmp/                         atomic-write temp files, probe files
```

- Ids: run ids `r-<UTC yyyymmddThhmmssZ>-<4 hex>`; submission ids `s-<same form>`. Sortable, unique per project.
- Queue state is the file name (D23): queued, `.taken` and `.withdrawn`, each transition one rename, so a submission
  is in exactly one state and only one client can take it. A submission left `.taken` by a crash is reported to the
  operator at the next start and never re-queued.
- Atomic writes: write `tmp/<name>.<random>`, flush, rename over the target. The journal is append-only, one JSON
  object per line, flushed per event.
- Collision check: `project.json` lists the repo roots seen for this id. A root not listed is accepted when it is
  the first, or when the project config's `[[clones]]` lists it; otherwise commands refuse with exit 13 naming both
  roots.

### 4.4 Locks

- `std::fs::File::lock` / `try_lock` (exclusive) and `lock_shared`, stabilised in Rust 1.89; on Windows implemented
  with `LockFileEx`, mandatory byte-range locks (cited in docs/decisions.md D4) (V20).
- Lock files are separate from data files and are never read for content, so a held lock never blocks a reader.
- `console.lock`: held exclusively by an operator client for its whole life. A second operator client for the same
  project refuses with exit 13.
- `locks/<resource>.lock`: held by the operator client for a run's resources (section 11.2).
- The OS releases locks when the holder dies. "Run has no end event and `console.lock` is free" therefore means the
  operator client died.
- Locks do not cross the WSL/Windows boundary (9P/drvfs) in either direction (V3, D15): a lock held on one side is
  neither seen nor excluded on the other, through a read-only or a read-write mount. A Linux ordo inside WSL whose
  state dir is not `"local"` therefore treats the state of `console.lock` and of every resource lock as unknown
  (section 13.4: "operator client status unknown"), and refuses operator commands with exit 13, because its
  `console.lock` cannot exclude an operator client on Windows. A liveness signal for such readers is open point O12.

## 5. User config

`%APPDATA%\ordo\config.toml` / `$XDG_CONFIG_HOME/ordo/config.toml`, `schema = 1`, optional:

```toml
schema = 1
state_dir = "local"          # or a path (section 4.1)
```

No other keys in v1. The project config never holds the state dir.

## 6. Project config

`.ordo/project.toml`, read as a git blob at the policy ref when `policy.definitions.ref` is set, else from the
working tree (section 14.2).

### 6.1 Loading

1. Lenient pass: parse as a TOML table; read `schema` (integer, required) and `min_ordo` (semver string, optional).
   An unknown major is refused (exit 10) naming the majors this binary reads; `min_ordo` above the running version is
   refused (exit 10) naming the version needed.
2. Strict pass: deserialize into the typed model with `deny_unknown_fields`.
3. Semantic checks (section 6.8). Any error refuses the whole config (exit 10); there are no partial configs.

The same two passes apply to pipeline files and submissions.

Schemas: generated from the types with schemars into `schema/v1/{project,pipeline,submission,record}.json`; a drift
test fails when the committed files are stale; `ordo schema <name>` prints one and `--write` regenerates them;
releases ship them. TOML files reference their schema with `#:schema`. Consumers lint their files with
check-jsonschema, which reads TOML (I) (V19); ordo does not depend on it.

### 6.2 Top level

```toml
#:schema <path or URL to schema/v1/project.json>
schema = 1
min_ordo = "0.1.0"                 # optional
id = "example"                     # [a-z][a-z0-9-]*, keys the state dir
name = "Example"
pipelines = [".ordo/pipelines/*.toml"]

[[clones]]                         # optional: other roots of this project allowed by the collision check
path = '<absolute path>'
```

### 6.3 Executors

```toml
[executors.<name>]                 # name: [a-z][a-z0-9-]*
program = '<path or name>'         # resolved at console start; a bare name is looked up on PATH
args = ["..."]                     # fixed arguments; may contain {script} (file hand-off only)
handoff = "stdin"                  # or "file"
dialect = "bash"                   # "bash" | "sh" | "pwsh"
os = "windows"                     # where `program` runs: "windows" | "linux"
target = "local"                   # "local" | "remote": remote outcomes after kill are unknown
routed = false                     # true: the project routes this program through ordo (deny-rule coverage)
locks = ["host:main"]              # optional; taken by every step on this executor
argv_prefix = ["..."]              # optional: runs a fixed argv in the executor's namespace without a shell
workdir = '<path in the executor namespace>'   # optional: the execution tree
git = "git"                        # required when workdir is set: git program in the executor namespace
check = ["..."]                    # optional fixed argv, run through argv_prefix at console start
init = '''...'''                   # optional snippet in the executor's dialect, part of the preamble

[executors.<name>.file]            # required when handoff = "file"
dir = '<dir in the executor namespace>'       # per-run subdir <dir>/<run-id>/ holds hand-off files
console_dir = '<same dir as the console sees it>'
ext = ".sh"
encoding = "utf8"                  # "utf8" | "utf8-bom"; required for dialect "pwsh", default "utf8" otherwise (D26)

[executors.<name>.artifacts]       # optional; required by steps that produce or consume artifacts
root = '<dir in the executor namespace>'      # per-run subdir <root>/<run-id>/
console_root = '<same dir as the console sees it>'
hash_command = ["sha256sum", "{path}"]        # optional: run through argv_prefix instead of hashing via console_root

[executors.<name>.env]
inherit = ["NAME", ...]            # names copied from the console's environment
set = { NAME = "value" }           # fixed values
```

Rules:

- Paths are always given explicitly in both namespaces where both are needed (`dir`/`console_dir`,
  `root`/`console_root`). ordo does no path translation of its own; nothing is inferred.
- `argv_prefix` turns a fixed argv into a command in the executor's namespace. It is used only for `check`,
  `hash_command` and the git module; parsers run as scripts through the executor (section 10.7). Native Windows or
  Linux executors leave it empty. A WSL executor uses e.g. `["wsl.exe", "-d", "<distro>", "--cd", "{workdir}", "-e"]`;
  whether `wsl.exe -e` passes argv without re-parsing by a shell, and `--cd` works as used, holds (V24). A remote
  executor has no `argv_prefix` and therefore no `workdir`, `check` or `hash_command`.
- `check` and `hash_command` run without the preamble and without `init`: they must use absolute paths or system
  tools, never tools a tool manager provides.
- argv templates are substituted per element, never through a shell: `{workdir}`, `{script}` (hand-off file path in
  the executor namespace), `{path}` (artifact path). No other placeholders exist.
- A remote executor has no execution tree: its steps pin only the step text. The record says `"tree": "none"` for
  it, and the approval view states that only the step text is pinned.
- `check` runs only from a project config that passed the definitions policy (section 14.2); otherwise no check runs
  and the executor shows as unverified. Without `check`, ordo verifies only that `program` resolves. The result goes
  into each run's record as part of the executor snapshot.
- `tty = true` steps require `handoff = "file"`. For a remote tty step, the script reaches the remote side by being
  copied first or through a file descriptor other than stdin (I) (V5).
- `init` is the place for a tool manager's environment (its activation, or running tools through it), instead of
  shell rc files; whether a given tool manager resolves its tools this way is the consumer's VERIFY (I) (V18).
- An executor whose `program` is an ssh client invoking `bash -s` (stdin) receives the preamble in the remote shell;
  ordo does not special-case it.

### 6.4 Resources

```toml
[resources]
allowed = ["host:*", "tfstate:*"]  # lock-name patterns; `*` matches [A-Za-z0-9._-]+

[[resources.blackout]]
resource = "host:*"                # pattern
weekdays = ["Sun"]                 # Mon..Sun; at least one of weekdays/days
days = "1-7"                       # optional day-of-month range
from = "13:00"
to = "14:00"                       # to <= from means the window crosses midnight
tz = "Europe/Amsterdam"            # IANA name, required
margin_minutes = 5                 # required; no step starts within this many minutes before `from`
```

### 6.5 Policy

```toml
[policy.definitions]
ref = "main"                       # optional; absent = definitions from the working tree, recorded as such
dirty = "refuse"                   # "refuse" | "flag" | "allow"; required
dirty_ignore = [".tracking/**"]    # optional globs

[policy.adhoc]
dirty = "flag"                     # required
dirty_ignore = []

[policy.approval]
max_lines = 80                     # required: the built-in length lint threshold (script lines per step)

[[policy.lint]]
pattern = '\|\|\s*true'            # regex over each script line
severity = "warn"                  # "info" | "warn"
message = "'|| true' hides failures"

[[policy.forbid]]
pattern = 'sops\s+(edit|-d)'
reason = "decrypted secrets are edited by hand, never in ordo"

[[policy.redact]]
name = "age-key"
pattern = 'AGE-SECRET-KEY-1[0-9A-Z]+'

[policy.release]
default = "required"               # "required" | "none"; required

[policy.git]
allowed_filters = []               # repo-local filter drivers the dirty check may run (section 9.6)
```

### 6.6 Retention

```toml
[retention]
keep_days = 90
keep_failed_days = 365
keep_min_runs = 50
```

All three required when `[retention]` is present. Without `[retention]` nothing is ever offered for pruning.

### 6.7 Discovery

`ordo` walks up from the working directory to the first `.ordo/project.toml`, or takes `--project <dir>`. That
directory is the definitions tree. ordo never writes under `.ordo/`.

### 6.8 Semantic checks

Unique ids (executors, pipelines, stages, steps within a pipeline); every referenced executor, resource pattern,
artifact and input exists; lock names (after display templating) match `resources.allowed`; every regex compiles;
`tty` steps use file hand-off executors; artifact steps, and parsers that name an artifact, use executors with
`[artifacts]`; lock and obligation names are valid after display templating (section 11.7); contract gate names do
not use a reserved parser prefix (`ansible.`, `tf.`, `tf_apply.`); every run step has at least one gate or a
`no_gates` reason; forbid patterns do not match any script (pipelines at load,
blocks at submit); multi-choice values contain no whitespace (checked when choices are discovered); `::set` variable
names do not collide after mangling (section 8.2).

## 7. Pipelines and submissions

### 7.1 Pipeline file

```toml
#:schema <schema/v1/pipeline.json>
schema = 1
id = "tf-apply"
kind = "pipeline"                  # "pipeline" | "probe"
title = "Terraform plan, approve, apply ({{ inputs.stack }})"
release = "required"               # optional: overrides policy.release.default for this pipeline
locks = ["tfstate:{{ inputs.stack }}"]
for_each = "stack"                 # probe only: run once per discovered value of this choice input

[inputs.stack]
type = "choice"
choices.glob = "terraform/*/"      # relative to the definitions tree; value = basename
# choices.command = { executor = "host", file = ".ordo/scripts/list.sh" }   # one value per output line
multi = false

[inputs.tags]
type = "string"
pattern = '^[a-z_,]*$'             # required for strings

[[stages]]
id = "plan"
  [[stages.steps]]
  id = "plan"
  type = "run"
  executor = "wsl"
  file = ".ordo/scripts/tf-plan.sh"          # or: script = '''...'''
  tty = false
  timeout = "30m"                            # optional; grammar <int>(s|m|h)
  expected_duration = "5m"                   # optional; used by the blackout margin check
  rc = 0                                     # optional; default 0, shown at approval
  locks = []                                 # optional step-level locks
  produces = [{ name = "plan", path = "plan.bin", sensitive = true }]
  consumes = []
  opens = ""                                 # optional obligation name (display templating allowed)
  closes = ""                                # optional
  no_gates = ""                              # reason, when the step has no gates and no parsers
  gates = [{ name = "plan_written", eq = "1" }]          # contract gates
    [[stages.steps.parsers]]
    parser = "terraform-plan"
    artifact = "plan"
    script = '''terraform show -json "$ORDO_ARTIFACT_PLAN"'''   # or: file = ".ordo/scripts/tf-show.sh"
    gates = [
      { name = "tf.destroy", int = { eq = 0 } },
      { name = "tf.replace", int = { eq = 0 }, waivable = true },
    ]

[[stages]]
id = "approve"
  [[stages.steps]]
  id = "approve"
  type = "approve"
  show = ["plan.gates", "plan.output"]       # what the approval view shows: <step>.gates | <step>.output | <step>.infos

[[stages]]
id = "apply"
  [[stages.steps]]
  id = "apply"
  type = "run"
  executor = "wsl"
  file = ".ordo/scripts/tf-apply.sh"
  consumes = ["plan"]
  gates = [{ name = "state_push", eq = "ok" }]
    [[stages.steps.parsers]]
    parser = "terraform-apply"
    gates = [
      { name = "tf_apply.added", int = { eq = "${steps.plan.parsed.tf.add}" } },
      { name = "tf_apply.changed", int = { eq = "${steps.plan.parsed.tf.change}" } },
      { name = "tf_apply.destroyed", int = { eq = "${steps.plan.parsed.tf.destroy}" } },
    ]

[[finally]]
id = "cleanup"
when = "always"                    # "always" | "offer"
type = "run"
executor = "wsl"
script = '''rm -f -- "$ORDO_ARTIFACTS/plan.bin"'''
no_gates = "cleanup; its rc is recorded"
```

Rules:

- Stages run in order; steps within a stage run in order. No parallel steps in v1.
- A `probe` pipeline has no `approve` steps and requires `stale_after` (a duration, section 16). Its `release`
  defaults to the project default like any pipeline; probes usually set `release = "none"`.
- `{{ inputs.<n> }}` and `{{ run.id }}` are allowed only in `title`, `locks`, `opens`, `closes` and display strings.
  Anywhere else `{{` is a load error.
- `file` paths are relative to the definitions tree and read as blobs at the policy ref with the definitions; the
  script text becomes part of the approved text.

### 7.2 Gate syntax (one form everywhere)

A gate entry is a table with `name`, exactly one comparator key, and optional `waivable`:

```
{ name = "<name>", <comparator> = <operand>, waivable = <bool> }
```

- Contract gates sit in a step's `gates` list; their values come from `::gate` lines.
- Parser gates sit in a `[[stages.steps.parsers]]` entry's `gates` list; their values come from that parser.
- Comparators (section 10.3): `eq`, `ne`, `int`, `time`, `set`, `match`. Operands may contain `${...}` references
  (section 10.4).

### 7.3 Submission (block)

```json
{
  "schema": 1,
  "kind": "block",
  "title": "free space on the host",
  "context": "plan p4 step 6.0",
  "submitted_by": "claude-code",
  "executor": "host",
  "tty": false,
  "script": "ordo_gate avail_b \"$(df -B1 --output=avail / | tail -1 | tr -d ' ')\"",
  "rc": 0,
  "timeout": "10m",
  "locks": ["host:main"],
  "gates": [{ "name": "avail_b", "int": { "ge": 1000000000 }, "waivable": false }],
  "no_gates": null,
  "outcomes": [{ "when": "avail_b below 1 GB", "action": "stop; free space first" }]
}
```

A block has exactly one run step and no artifacts, parsers referencing artifacts, or finally steps. Parsers that need
no artifact (`ansible-recap`, `terraform-apply`) are allowed in a `parsers` array with the same shape as in
pipelines.

### 7.4 Pipeline start request

```json
{ "schema": 1, "kind": "start", "pipeline": "tf-apply", "inputs": { "stack": "network" },
  "context": "...", "submitted_by": "claude-code" }
```

The human still approves the definition plus inputs (section 11.1).

### 7.5 Inputs

| Type | Value | Rules |
|---|---|---|
| `choice` | one of the discovered values | `choices.glob` (relative to the definitions tree, value = basename) or `choices.command` (a script on an executor, run only from the operator client's input form, only from definitions that passed policy; one value per stdout line after normalisation; output and rc recorded in the run) |
| `choice`, `multi = true` | a set | values rendered space-separated in the preamble; a discovered value containing whitespace is rejected naming it |
| `string` | text | `pattern` required, full match |
| `bool` | `true`/`false` | rendered `true`/`false` |
| `int` | i64 | decimal |

## 8. Preamble, quoting, hand-off

### 8.1 Preamble content and order

For each run step, ordo renders a preamble in the executor's dialect:

1. assignments, exported: `ORDO_RUN_ID`, `ORDO_STEP_ID`, `ORDO_NONCE`, `ORDO_ARTIFACTS` (when the executor has
   artifacts: `<root>/<run-id>`), `ORDO_ARTIFACT_<NAME>` per artifact the step produces or consumes (and per artifact
   a parser script names: the file's path in the executor namespace), `ORDO_INPUT_<NAME>` per input, `ORDO_VAR_<STEP>_<NAME>` per `::set` value from
   earlier steps;
2. helper functions `ordo_gate`, `ordo_info`, `ordo_set` (section 8.3);
3. the executor's `init` snippet, verbatim;
4. a separator comment `# --- step script ---` (`#` in all three dialects).

The script follows. The preamble plus the script is the step text: it is what the human approves (for blocks, and
for pipelines the parts known at approval) and what the record keeps verbatim.

For pipelines, the human approves the definition plus inputs at run start. Preambles of later steps carry per-run
values (artifact paths, `::set` values) and are generated at step start. `::set` values are data, quoted for the
dialect, never spliced into the script. Each step's final step text is recorded verbatim.

### 8.2 Names and quoting

- `<NAME>` is the input or variable name upper-cased with every character outside `[A-Z0-9]` replaced by `_`;
  `<STEP>` likewise for the step id. Two names that mangle to the same identifier are a load error.
- bash and sh: `export NAME='<value>'`, each `'` in the value written as `'\''`.
- pwsh: `$env:NAME = '<value>'`, each of `'` U+2018 U+2019 U+201A U+201B doubled, because PowerShell treats all five
  as single quotes (V23).
- Values are Unicode strings. Newlines are allowed; CR and NUL are refused (D21): exit 10 at submit or load, and a
  `::set` value containing CR or NUL fails its step (reason `value-has-cr` or `value-has-nul`). Git for Windows' bash
  and sh drop a CR even inside single quotes (V27), so no dialect accepts one.
- Property tests for each dialect: an arbitrary string without NUL or CR, quoted and evaluated by the real shell, prints back
  byte-for-byte; tests that need a missing shell skip with a message unless `ORDO_REQUIRE_SHELLS=1`.

### 8.3 Helpers

bash:

```bash
ordo__emit() { case "$2" in (*[!a-z0-9_.]*|'') printf 'ordo: bad name %s\n' "$2" >&2; return 2;; esac
  case "$3" in (*$'\n'*) printf 'ordo: newline in value of %s\n' "$2" >&2; return 2;; esac
  case "$2" in ([a-z]*) ;; (*) printf 'ordo: bad name %s\n' "$2" >&2; return 2;; esac
  printf '::%s %s %s=%s\n' "$1" "$ORDO_NONCE" "$2" "$3"; }
ordo_gate() { ordo__emit gate "$1" "$2"; }
ordo_info() { ordo__emit info "$1" "$2"; }
ordo_set()  { ordo__emit set  "$1" "$2"; }
```

sh: the same, with the newline test written as `case "$3" in (*'<newline>'*)` using a literal newline. pwsh: first
`[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false` (UTF-8 without a BOM, so a non-ASCII value
reaches ordo as UTF-8 in PowerShell 7 and Windows PowerShell 5.1; V30), then functions that validate the name against
`^[a-z][a-z0-9_.]*$`, throw on a value containing `` `n ``, and write the line with `[Console]::Out.WriteLine`. The exact helper text is part of the preamble and therefore shown and recorded.

### 8.4 Hand-off

- `stdin`: ordo writes the step text to the child's stdin from the in-memory approved copy and closes it.
- `file`: ordo creates `<console_dir>/<run-id>/` fresh, writes `<step-n><ext>` from the in-memory copy, re-reads it
  and compares its sha256 with the in-memory copy before spawning (a mismatch fails the step, nothing spawned), passes
  `<dir>/<run-id>/<step-n><ext>` as `{script}`, and removes the file and directory on every exit path, including at
  crash recovery. The record states the hand-off, the file's encoding and the hash of the bytes written.
- Encoding (D26): `file.encoding` is `utf8` (the step text's UTF-8 bytes) or `utf8-bom` (EF BB BF, then those bytes).
  Windows PowerShell 5.1 reads a file without the mark as ANSI (V32), so a pwsh file hand-off must name its encoding:
  a missing `encoding` there is a load error, with no default. The re-read compares against the bytes written, mark
  included, and `handoff_sha256` is their hash.
- Writing and reading hand-off files through a console path into a WSL distro (`\\wsl.localhost\...`) works: the
  file re-reads and hashes identically on both sides, runs, and is removable (V6).

## 9. Execution

### 9.1 Spawn

- Environment: the child gets the OS minimum plus `env.inherit` and `env.set`, nothing else. Windows minimum:
  `SystemRoot`, `windir`, `TEMP`, `TMP`, `USERPROFILE`, `PATH`, `PATHEXT`, `COMSPEC`. Linux minimum: `PATH`, `HOME`,
  `USER`, `LANG`, `TERM`. The allowlist applies at the executor process boundary only: Windows OpenSSH reaches its
  agent through `\\.\pipe\openssh-ssh-agent` without any variable; inside WSL the distro's own environment applies
  and only `WSLENV` crosses.
- Working directory: for native executors with `workdir`, the child's current directory; for others, whatever the
  executor's arguments establish.
- Process tree: job object (Windows) or process group (Linux), from the copied kill-tree module. No descendant may
  start outside the tree (V29):
  - Pipe steps on Windows start suspended (`CREATE_SUSPENDED`), go into their job, and only then resume.
  - PTY steps on Windows: portable-pty creates the child with fixed flags, so it cannot start suspended. The operator
    client puts itself in a kill-on-close job at start; its children, the PTY child included, start inside that job.
    The per-run job is assigned right after the spawn. Residual: a grandchild the PTY child starts before that
    assignment escapes a per-run cancel, but not the outer job, which kills it when the operator client ends.
    When the operator client cannot put itself in that job (D27), tty blocks are refused when taken, before anything
    is spawned: the run ends `rejected` with reason `no-outer-job`, exit 13, the OS error in the message. Pipe steps
    run normally. `ordo doctor` reports whether the outer job is available.
  - Linux: a pipe step runs `setsid` before `exec`, and portable-pty runs `setsid` in the PTY child, so both lead their
    own process group from their first instruction; a cancel kills the group.
  - Tests: a cancel kills a grandchild of a pipe step and of a PTY step (Windows locally, Linux in CI); a child of the
    contained operator client starts in its job.

### 9.2 I/O

- Pipes (default): stdout and stderr each on a reader thread. Chunks go to the engine with a monotonic timestamp and
  a stream tag. The stored order across streams is approximate.
- PTY (`tty = true`): via portable-pty; ConPTY on Windows, a Unix PTY on Linux. One merged stream. The PTY size is
  set to 32767 columns to keep ConPTY from wrapping gate lines (I) (V2). The record marks the stream `conpty` or
  `unix-pty`; ConPTY output is the stream as ConPTY rendered it, not the child's bytes (I) (V1).
- Passthrough: an interactive (tty) step in the foreground gets the operator's terminal: the operator client leaves
  the alternate screen (P2) or line mode, puts the terminal in raw mode, copies PTY output to the screen and to the
  record, and copies keystrokes to the PTY without writing them anywhere. At most one step is in the foreground;
  other runs keep streaming to their records.
- Keys in passthrough (D24): Ctrl-C goes to the program like any other key. Ctrl-] (0x1D) is never forwarded: it opens
  "cancel the run? [y/N]" on the operator's terminal; `y` cancels (kill-tree; outcome `cancelled`, or
  `unknown_on_target` for a remote executor), any other key resumes passthrough and is consumed. While the question
  is open the PTY's output goes to the record as it comes and to the screen after the answer.
- Cursor position queries (D22): ordo answers every `ESC[6n` in the PTY output itself with `ESC[1;1R` and never
  forwards one to the operator's terminal, which would type a second answer into the PTY. ConPTY sends one at start-up
  and does not start the child until it is answered (V28). The raw record keeps the queries; the normaliser strips
  them.
- Terminal input (V31): on Windows the operator client keeps the console's input in raw mode for its whole session and
  edits prompt lines itself (echo, backspace, Enter; Ctrl-C arrives as a byte and interrupts), because a cooked
  console read already waiting when passthrough starts keeps waiting for Enter. On Linux prompts stay cooked and
  passthrough switches the terminal to raw.
- Echo caveat: typed input is echoed into the record unless the program turns echo off. Step authors read secrets
  with echo off; no record is called secret-free.

### 9.3 Normaliser (version 1)

Input: the stored bytes of one stream (pipes: stdout; tty: the merged stream). Output: lines of text.

1. Decode UTF-8, lossy; count replacement characters (recorded).
2. Strip ECMA-48 sequences: CSI (`ESC [` ... final byte 0x40-0x7E), OSC (`ESC ]` ... BEL or `ESC \`), other two-byte
   `ESC x` sequences, and C1 equivalents.
3. CRLF becomes LF.
4. Within a line, apply terminal overwrite semantics to the remaining bare CRs and BS: CR moves to column 0 and later
   characters overwrite; BS moves one column left.

Cursor addressing across lines is not resolved. The normaliser version is recorded with every gate evaluation.

### 9.4 Redaction

- Per project rules (`policy.redact`), regex, applied before any byte reaches disk.
- Redaction never fails open: a rule that does not compile is a load error (exit 10), and the operator client compiles
  the rules again when it takes a block; a rule that fails there rejects the run (reason `invalid`, exit 10, naming
  the rule) before anything runs. No rule is ever dropped.
- Each stream is buffered per line, up to LF or 64 KiB. ordo applies every rule to the raw line and to its normalised
  form; a match in either replaces the matched raw bytes (or, when the match exists only after normalisation, the
  whole raw line) with `[REDACTED:<rule>]` and counts it per rule.
- Gate actual values written to the record are redacted with the same rules; gates evaluate the in-memory value.
- The operator's screen in passthrough is not redacted.
- Documented escapes: a secret that straddles the 64 KiB buffer limit; a secret assembled across lines by cursor
  movement.

### 9.5 Kill, cancel, timeout

- Kill: terminate the job object or process group. Remote executors: the remote command may continue; the outcome is
  `unknown_on_target`.
- A step ends with its own process: once that process exits, any descendant still running is killed with the tree
  (pipe and PTY steps alike), so a step cannot leave local background processes running (`cmd &`, a daemon it
  started). Escape on Linux: a descendant that starts a session of its own (`setsid`, a double-forking daemon) leaves
  the process group and is not killed; on Windows the job allows no breakaway. Processes a step starts on a remote
  host through its executor are unaffected.
- Timeout (`timeout`, no default): on expiry kill, outcome `failed` (local) or `unknown_on_target` (remote). A
  polling script bounds its own loop; the timeout is the backstop above it.

### 9.6 Hardened git module

Every git invocation by ordo goes through one function that builds the argv and environment:

- argv: `<git> -c core.fsmonitor=false -c core.hooksPath=<empty dir> -c protocol.allow=never -c core.pager=cat
  -c status.submoduleSummary=false --no-pager -C <workdir> <plumbing command> ...`;
- environment: every inherited `GIT_*` variable is removed. Native executors: cleared, then the OS minimum, plus
  `GIT_CONFIG_GLOBAL=<an empty file ordo owns>`. Executor-namespace git (through `argv_prefix`):
  `env -i PATH=/usr/bin:/bin HOME=<home> [XDG_CONFIG_HOME=<dir>] GIT_CONFIG_GLOBAL=/dev/null <git> ...`, where `HOME`
  and `XDG_CONFIG_HOME` are the namespace user's, resolved once per dirty check through the fixed argvs `<prefix>
  printenv HOME` and `<prefix> printenv XDG_CONFIG_HOME` (exit 1: not set, left out). They let git find the user's
  global config files (`~/.gitconfig`, `$XDG_CONFIG_HOME/git/config` or `~/.config/git/config`) exactly where it would,
  as native git does through the OS minimum; `GIT_CONFIG_GLOBAL=/dev/null` still excludes them unless an allowed
  global-only filter includes them. The only `GIT_*` variables ordo sets are `GIT_CONFIG_GLOBAL` and, for the
  tracked-file check, `GIT_INDEX_FILE` (below);
- config levels: **system and repository (local, worktree) config apply; global config does not**, by
  `GIT_CONFIG_GLOBAL`, not by relying on HOME (on Windows git derives a home from `USERPROFILE`). System config
  matters: Git for Windows sets `core.autocrlf` there;
- commands: `rev-parse HEAD`, `cat-file blob <ref>:<path>`, `ls-tree -r <ref> .ordo`,
  `diff --name-only -z --no-ext-diff --no-textconv --ignore-submodules=all HEAD --` on a private copy of the index
  (dirty, tracked; names, so `dirty_ignore` applies), `ls-files --others --exclude-standard -z --full-name` (dirty,
  untracked), `config --show-scope --null --get-regexp '^filter\.'` at every level, and `check-attr -z --stdin filter`
  over `ls-files -z --full-name` (filter detection). Paths are repo-relative. In an executor namespace
  `core.hooksPath` is `/dev/null`, and the index copy is made with `mktemp` and `cp` and removed with `rm`, each a
  fixed argv through `argv_prefix`;
- the git module never invokes `status`, `update-index` or any command that writes the index or the working tree;
- residual risk: ordo runs the git binary named by the executor (`git`) or found on PATH.

Dirty-check requirements:

1. The check never writes to the consuming repo, the index included: no `update-index --refresh`, no `status` (which
   may rewrite the index), no lock files left behind.
2. Stat-only differences (files touched but unchanged, stale stat information common when one tree is used from both
   Windows and WSL) are not reported dirty: the check compares content for stat-dirty paths without writing the
   repo's index, by running on a private copy of it (V26, D16).
3. A clean tree reports clean under the repo's line-ending settings (`core.autocrlf` from system or repo config,
   `.gitattributes`).
4. The check agrees with the user's own `git status --porcelain` on a clean and on a modified tree, given the config
   levels above (V26).
5. Filter detection reads every config level that would apply to the user's own git, not only `--local`. For every
   filter driver referenced through `.gitattributes` by a tracked path:
   - defined at system or repo level and not listed in `policy.git.allowed_filters`: refuse (exit 11), naming it;
   - defined only at global level (e.g. LFS): with global config excluded it becomes a missing driver, so refuse
     (exit 11), naming it, unless listed in `allowed_filters`; then the check runs with global config included
     (`GIT_CONFIG_GLOBAL` not overridden) and the record says so;
   - listed in `allowed_filters`: the check runs it; the record lists the filters that ran;
   - defined at no level: git runs no filter for it; the record lists it in `trees[].filters_undefined` instead of
     skipping it silently.
6. Which further config keys a dirty check can act on at the git version used is settled by V17; until then the list
   above is the minimum (I) (V17).

Private index copy (D16, V26). `git diff HEAD` refreshes stale stat information and rewrites the index (observed with
git 2.52.0.windows.1 and git 2.43.0, also with `GIT_OPTIONAL_LOCKS=0`). The tracked-file check therefore runs with
`GIT_INDEX_FILE` pointing at a copy of the repo's index (`rev-parse --git-path index`, copied into the project's
`tmp/`); the refresh lands in the copy.

- The copy is deleted on every exit path.
- A repo with a split index (`core.splitIndex` true at an applying level, or a `link` extension in the index) is
  refused with reason `dirty-check-failed` until a VERIFY covers it.
- A dirty check that fails for any reason (copy error, a torn or corrupt copy, a git error, a missing filter driver)
  never reads as clean: it refuses (exit 11; the run ends `rejected` with reason `policy-dirty-check-failed`), and
  git's message goes into the
  record (`trees[].error`).

## 10. Gates

### 10.1 Contract lines

```
::gate <nonce> <name>=<value>
::info <nonce> <name>=<value>
::set  <nonce> <name>=<value>
```

- At column 0 of a normalised line; `<nonce>` is the step's 32-hex-digit nonce from the OS RNG; `<name>` matches
  `[a-z][a-z0-9_.]*`; `<value>` is the rest of the line (trailing CR already removed by normalisation).
- Lines are read from the normalised stdout (pipes) or normalised merged stream (tty). stderr is never parsed.
- A line with the right shape and a different nonce is a warning (`foreign-nonce`), shown and recorded.
- What the nonce protects against: replayed or stray text (old logs, files the step prints, tools echoing input).
  What it does not: the script author, and any host that has the nonce, a compromised remote host included. A contract
  gate proves only what the script reports; the human's review of the script is the control. Built-in parsers read
  the tool's own output and are stronger.

### 10.2 Evaluation

At step end:

1. rc: compared with the step's `rc` (default 0); recorded.
2. Contract gates: each declared name must occur exactly once; missing or duplicate fails the gate. Undeclared
   `::gate` names are warnings.
3. Parsers: run in declaration order; a parser error fails every gate of that parser.
4. Comparators, after resolving references.
5. The step passes only if rc matches and every gate passes. Gates are evaluated and recorded even when rc failed.

A step with a failed gate stops the run at that step (waiver offer: section 10.6). `::info` values are recorded and
shown. `::set` values become available to later steps (section 8.1) and references.

### 10.3 Comparators

| Comparator | Value parsed as | Operand forms |
|---|---|---|
| `eq`, `ne` | string, exact | string |
| `int` | i64, decimal, optional leading `-` | `{ eq|ne|lt|le|gt|ge = <int or reference> }`, one or two bounds |
| `time` | RFC 3339 with offset required | `{ eq|lt|le|gt|ge = <timestamp or reference> }` |
| `set` | tokens split on ASCII whitespace | `{ eq|subset|superset = <set or reference> }`, `{ empty = true }`, `{ rotation = {...} }` |
| `match` | string | a regex; full match |

A value that does not parse fails the gate. `rotation`:

```toml
{ name = "after", set = { rotation = { base = "${steps.pre.gates.before}",
  removed = "${inputs.prune}", added = 1, added_match = '^backup-.*\.tar\.zst$' } } }
```

passes when `removed ⊆ base` and `after = (base − removed) ∪ A` with `|A| = added`, A disjoint from base, and every
element of A fully matching `added_match`. `removed` not a subset of base fails. An empty `removed` is allowed and
recorded.

### 10.4 References

`${...}` inside operands, resolved before comparison:

| Reference | Value |
|---|---|
| `inputs.<n>` | the input value (a multi choice as its space-separated form) |
| `steps.<id>.gates.<n>` | the recorded actual value of a gate of an earlier step |
| `steps.<id>.parsed.<n>` | any value a parser of an earlier step exposed (gated or not) |
| `steps.<id>.vars.<n>` | a `::set` value of an earlier step |
| `steps.<id>.rc` | an earlier step's rc |
| `self.gates.<n>`, `self.parsed.<n>`, `self.vars.<n>` | the same step |
| `run.started_at`, `step.started_at` | console clock, RFC 3339 UTC |

- An unresolved reference fails the gate; it is never empty.
- A referenced gate that was waived yields its recorded actual value, and the referencing gate's record carries
  `input_waived: true`. A run never continues past an unwaived failure, so no reference resolves to a failing value.
- The record keeps the declared and the resolved operand.
- Clock rule: `run.started_at` is the console's clock. A step comparing with a remote timestamp stamps its own start
  on the target clock (`ordo_set start ...`).

### 10.5 rc and `no_gates`

Every run step declares at least one contract gate or parser gate, or `no_gates = "<reason>"`. The reason is shown at
approval and recorded. Load and submit refuse a step with neither (exit 10).

### 10.6 Waivers

- Only gates declared `waivable = true`.
- Offered only at the stop the failure causes. Waiving and continuing is one human action in the operator client,
  with a mandatory note.
- Recorded: note, approver, time, actual value; the step outcome becomes `waived`.
- Blocks may mark gates waivable; the approval view lists them.
- Agents cannot waive.

### 10.7 Parsers

Contract: bytes (or a command's stdout held in memory) in; named values or a parser error out; no other I/O.

`ansible-recap` (input: the step's normalised stdout or tty stream):

- Exactly one `PLAY RECAP` block; zero or more than one is a parser error.
- Per host line `<host> : ok=N changed=N unreachable=N failed=N skipped=N rescued=N ignored=N`; any line in the block
  that does not parse fully is a parser error.
- Values: `ansible.<host>.<counter>`; `ansible.total.<counter>` summed over all hosts; `ansible.hosts` (set);
  `ansible.changed_tasks` (set of task names from `TASK [<name>]` headers followed by `changed: [...]` lines), computed
  only when a gate names it.
- A gate on `ansible.<host>.*` for a host absent from the recap fails.
- The stdout callback is the project's business; the parser reads the default callback's format at the pinned
  version (I) (V9).

Parser scripts. A parser that needs a command (`terraform-plan`) declares a script (`file =` or `script =`) that
runs through the step's executor exactly like a run step: the same hand-off, the preamble with `init`, the
environment allowlist, the step's locks. It runs after the step's own script passed rc. Differences from a run step:
its stdout is held in memory only, never streamed, stored or shown; its stderr is recorded and redacted; its rc is
recorded, and a non-zero rc is a parser error. The parser script text is part of the approved text and the record.
Artifacts named by the parser (`artifact = "<name>"`) appear in its preamble as `ORDO_ARTIFACT_<NAME>`, the path in
the executor namespace.

`terraform-plan` (input: the stdout of its parser script, e.g. `terraform show -json "$ORDO_ARTIFACT_PLAN"`, held in
memory only):

- The JSON can carry sensitive values in plain text (Terraform's documentation on sensitive data in plan files and
  `show -json`: cite in docs/decisions.md) (I) (V21); hence memory only.
- `format_version` major must be one the parser knows; otherwise a parser error.
- Counts over `resource_changes[].change.actions`: `tf.add` (`["create"]`), `tf.change` (`["update"]`), `tf.destroy`
  (`["delete"]`), `tf.replace` (`["delete","create"]` or `["create","delete"]`, not counted under add or destroy),
  `tf.forget` (`["forget"]`), `tf.import` (resources with an `importing` object); `["no-op"]` and `["read"]` are no
  change. Any other action list is a parser error.
- `tf.outputs_changed`: count of `output_changes` entries whose actions are not `["no-op"]`.
- `tf.drift`: count of `resource_drift` entries.
- `tf.no_changes`: `true` only if every resource action is no-op or read, `tf.outputs_changed` = 0 and `tf.drift` =
  0; else `false`.
- Sets: `tf.addresses.destroy`, `.replace`, `.change`, `.drift`.
- Which of `resource_drift`, `output_changes`, `importing` the pinned `format_version` carries is (I) (V7); an absent
  field is a parser error until fixtures settle it.
- The record keeps only these counts and address sets.

`terraform-apply` (input: normalised stdout):

- Exactly one line beginning `Apply complete! Resources:`; zero or more is a parser error.
- The line must match one of the forms present in the fixtures of the pinned Terraform version (no changes;
  add/change/destroy; with `imported`; with `forgotten`) (I) (V8); any other form is a parser error.
- Values: `tf_apply.added`, `.changed`, `.destroyed`, and `.imported`, `.forgotten` when present.

Fixtures: real output at the pinned versions, sanitised before commit (hostnames, IPs, resource addresses, anything
resembling a secret), each with a note of the tool version.

## 11. Run lifecycle

### 11.1 Approval

Approval document: a canonical JSON object containing:

- blocks: the submission, the executor snapshot (the executor table as loaded, its check result), the rendered step
  text (preamble with the nonce, plus script), lints, policy outcomes, tree states;
- pipelines: the pipeline id, the definitions commit and blob ids, the inputs and the outputs of choice commands, the
  executor snapshots, the scripts (as loaded), lints, policy outcomes, tree states.

The approval view shows the full document in readable form: step texts in full, `no_gates` reasons, `rc`
expectations, waivable gates, `outcomes`, lints (highlighted by severity), forbid results, dirty flags with the
`dirty_ignore` globs applied, HEAD per execution tree, unverified executors.

The human approves by typing the first 8 hex digits of the document's sha256. The run is created with an `approved`
journal event carrying the full hash. Execution uses the in-memory document; nothing is re-read.

Before the first step (and for a run that waited: at its actual start), ordo re-checks HEAD and dirty status of
every execution tree involved; any change from the approval refuses the run (`failed`, reason `tree-changed`).

A block the policy refuses when it is taken, before approval, ends `rejected` with reason `policy-<kind>`:
`policy-dirty`, `policy-forbid`, `policy-filter` (a filter driver not in `allowed_filters`) or
`policy-dirty-check-failed`; `approve` and `wait` exit 11 for it. A block that is invalid when taken (the config
changed since submit) ends `rejected` with reason `invalid`, exit 10.

### 11.2 Locks and blackout

- Resources of a step: the pipeline's `locks`, the step's `locks`, the executor's `locks`.
- Pipeline-level locks are acquired at run start and held to the end, across approval waits. Step-level and executor
  locks are acquired before the step and released after it.
- Acquisition is all-or-nothing in sorted name order; a run that cannot acquire is `blocked` and the operator client
  shows the holder.
- Blackout: before each run step, ordo computes the window `[now, now + margin + expected_duration]` (duration 0 when
  undeclared) in each matching blackout's `tz`; if it intersects a blackout, the step waits as `blocked` (reason
  `blackout`). The human may override with a note (recorded).
- A run that was `blocked` starts or continues by itself when the lock frees or the window ends; the human already
  started it. The tree re-check happens at that actual start.
- Time zones come from jiff's tz database; on Windows the bundled database is used (I) (V25).

### 11.3 States

Run: `queued`, `awaiting_start`, `blocked`, `running`, `waiting_human`; terminal `succeeded`, `failed`, `cancelled`,
`interrupted`, `rejected`, `withdrawn`.

Step outcome: `passed`, `failed`, `waived`, `skipped`, `cancelled`, `interrupted`, `unknown_on_target`.

### 11.4 Finally steps

- `when = "always"`: run automatically after success, failure and cancel.
- `when = "offer"`: run automatically after success; after failure or cancel, offered to the human.
- After a crash nothing runs; all are offered, `always` first and highlighted.
- Finally steps obey blackout windows like any run step: an `always` cleanup inside a window (or its margin) waits as
  `blocked` (reason `blackout`), and the human can override with a note. A pending `always` finally step blocked by a
  blackout is shown prominently in the console and in `ordo status`.
- Finally steps are no substitute for a step's own trap.
- A finally step's failure is recorded; it does not change a failed run's state, and turns a succeeded run into
  `failed` (reason `finally-failed`).

### 11.5 Cancel and close

- Cancel: operator action. Kill-tree, step outcome `cancelled` or `unknown_on_target`, finally handling per 11.4.
- Closing the operator client while a run is `running`, `blocked` or `waiting_human` is refused; the human cancels
  first. A console crash kills children through the job object; the run is marked interrupted at the next start.

### 11.6 Crash recovery

At operator-client start, for each run whose journal has no end event:

1. delete its sensitive artifacts (through `console_root`, or skip with a warning if unreachable) and its hand-off
   files, and record each deletion;
2. mark the run `interrupted`, in-flight steps `interrupted` or `unknown_on_target`;
3. offer its finally steps (`always` first, highlighted).

No step runs automatically. There is no resume in v1.

### 11.7 Obligations

- Names (obligations and locks) follow one grammar after display templating: `[A-Za-z0-9._:-]+`, at most 128
  characters. They become file names (`obligations/<name>.json`, `locks/<name>.lock`) with `:` encoded as `%3A` (and
  `%` never allowed in a name). A name that is invalid after templating fails the step that opens, closes or locks
  it, before anything is spawned.
- A step with `opens = "<name>"` writes `obligations/<name>.json` (`name`, `run`, `step`, `opened_at`) when it
  passes. A step with `closes = "<name>"` removes it when it passes, recording the closure in its run.
- The human may dismiss an obligation with a note (operator client); the dismissal is recorded in
  `obligations/dismissed.jsonl`.
- Open obligations show in the console header, on the status page, in `ordo status` and `ordo doctor`. They never
  run anything.

### 11.8 Artifacts

- `produces` paths are relative to `<artifacts.root>/<run-id>/`. After the producing step passes, ordo hashes each
  produced file (through `console_root`, or `hash_command`) (I) (V4). A missing file fails the step.
- Before a consuming step, ordo hashes again; a mismatch fails the step without spawning it.
- `sensitive = true`: deleted after the run ends on every exit path and first in crash recovery; never readable
  through the agent CLI. The files themselves are protected only by Claude Code deny rules, not by ordo.

## 12. Records

### 12.1 Journal events

`events.jsonl`, one object per line with `t` (UTC RFC 3339 with milliseconds), `mono_ms`, `ev` and fields:
`created`, `approved`, `blocked`, `lock-acquired`, `lock-released`, `tree-checked`, `step-started`, `step-ended`,
`gate`, `waived`, `cancelled`, `finally-offered`, `artifact`, `obligation`, `interrupted`, `released`, `ended`.

### 12.2 Streams

- `steps/<n>/out.raw`, `err.raw`: stored bytes (redacted).
- `steps/<n>/index.jsonl`: `{ "t": ..., "stream": "out|err|pty", "offset": N, "len": N }` per chunk. Offsets and
  lengths refer to the stored, redacted bytes.

### 12.3 record.json (record_schema 1)

```json
{
  "record_schema": 1, "ordo_version": "0.1.0",
  "run": "r-...", "project": "example", "kind": "pipeline|block|probe", "title": "...", "state": "...",
  "reason": null, "release_required": true,
  "created": "...", "started": "...", "ended": "...", "duration_ms": 0,
  "definition": { "source": "ref|worktree|submission", "ref": "main", "commit": "...",
                  "blobs": { ".ordo/pipelines/x.toml": "<blob id>" }, "submission_sha256": null,
                  "submitted_by": "...", "context": "..." },
  "trees": [ { "executor": "wsl", "tree": "git|none", "workdir": "...", "head": "...", "dirty": false,
               "dirty_ignore": [], "filters_ran": [], "filters_undefined": [], "global_config": false, "policy": "pass|flag|refuse",
               "error": null } ],
  "approvals": [ { "what": "run|step:<id>|waiver:<step>/<gate>", "by": "<os user> (operator client, tty)",
                   "at": "...", "sha256": "...", "lints": [ { "severity": "warn", "message": "...", "line": 3 } ] } ],
  "inputs": { "stack": "network" },
  "executors": { "wsl": { "snapshot_sha256": "...", "verified": true } },
  "steps": [ {
    "n": 1, "stage": "plan", "id": "plan", "type": "run", "executor": "wsl",
    "handoff": "stdin|file", "handoff_sha256": null, "io": "pipe|conpty|unix-pty",
    "text": "<preamble + script, redacted>",
    "started": "...", "ended": "...", "rc_expected": 0, "rc": 0, "killed": false, "outcome": "passed",
    "reason": null,
    "locks": [], "normaliser": 1,
    "gates": [ { "name": "tf.destroy", "source": "parser:terraform-plan", "declared": { "int": { "eq": 0 } },
                 "resolved": { "int": { "eq": 0 } }, "actual": "0", "result": "pass|fail|waived", "reason": null,
                 "line": null, "input_waived": false, "waiver": null } ],
    "parsed": { "tf.add": "1" }, "infos": [ { "name": "...", "value": "..." } ],
    "vars": [ { "name": "...", "value": "..." } ],
    "warnings": [ { "code": "foreign-nonce", "detail": "..." } ],
    "redactions": { "age-key": 0 }, "lossy_chars": 0,
    "artifacts": [ { "name": "plan", "sha256": "...", "role": "produced|consumed", "deleted": true } ],
    "output": { "out": { "bytes": 0, "lines": 0, "sha256": "..." }, "err": { ... } }
  } ],
  "finally": [ ... same shape ... ],
  "obligations": { "opened": [], "closed": [] },
  "release": { "by": "...", "at": "...", "sha256": "..." }
}
```

- `release_required` (run), `rc_expected` (step), `reason` (run, step and gate: a stable kebab-case code of why it
  ended or failed, e.g. run `declined`, `invalid`, `policy-dirty`, `policy-forbid`, `policy-filter`,
  `policy-dirty-check-failed`, `tree-changed`; step `rc`, `gate`, `timeout`, `value-has-cr`, `value-has-nul`; gate
  `missing`, `duplicate`, `unresolved-reference`) and `trees[].error` (git's message when a dirty check failed) are
  part of record_schema 1 (D19, D16).
- `release.sha256` is over `record.json` with `release` set to null; since the record carries every raw file's
  sha256, a changed raw file is detected. It is integrity against accidents, not tampering.
- Release is verified on every read: `show`, `log` and `wait` treat a record as released only when `release` is
  present and the record, serialised exactly as `ordo release` hashes it (`release` null, the same serialiser),
  hashes to `release.sha256`. A journal `released` event alone never releases. On a mismatch the record reads as
  unreleased (withheld), stderr gets `ordo: release hash mismatch for <run>`, and JSON output carries
  `"release_mismatch": true`.
- Nothing on disk is truncated.

### 12.4 Rendering

- `ordo show <run>`: header (title, state, reason, commit, trees, approvals), per-step status lines, then per step a
  complete gate table (`name | expected | actual | result`), infos, warnings, waivers. `--output` appends the
  normalised output. `--json` prints `record.json` (while running: a record built from the journal).
- Before release (when release is required): state, rc and gate pass/fail only; no output, actual values, parsed
  values, vars or infos. `show` exits 0 with the withheld parts omitted and a line `output withheld until release`;
  `show --json` exits 0 with the withheld fields absent and `"released": false`; `show --output` exits 8.
- `ordo log <run> [--step N] [--stream out|err|merged] [--text|--raw] [--tail N]`: `--tail` prints a header line
  `-- <M> earlier lines omitted --`. Before release: exit 8.

### 12.5 Retention

Pruning only through `ordo prune` (interactive) or the console's offer; rules from `[retention]`; records with open
obligations are kept.

## 13. CLI

### 13.1 Commands

| Command | Agent mode | Phase |
|---|---|---|
| `ordo pipelines [--json]` | safe | P1 |
| `ordo executors [--json]` | safe | P0 |
| `ordo validate <file\|->` | safe | P0 |
| `ordo submit block <file\|->` | safe | P0 |
| `ordo submit pipeline <id> --input k=v...` | safe | P1 |
| `ordo withdraw <sub-id>` | safe | P0 |
| `ordo wait <id> [--until terminal\|released] [--timeout <dur>] [--json]` | safe | P0 |
| `ordo status [<id>]` | safe | P0 |
| `ordo runs [--state <s>] [--limit N] [--json]` | safe | P0 |
| `ordo show <id> [--json] [--output]` | safe | P0 |
| `ordo log <id> ...` | safe | P0 |
| `ordo schema <name> [--write]` | safe | P0 |
| `ordo doctor [--json]` | safe | P0 (P4: Claude Code checks) |
| `ordo claude hook <hook>`, `ordo claude context`, `ordo claude plugin [--check]` | safe | P4 |
| `ordo approve [<sub-id>]` | interactive | P0 |
| `ordo start <pipeline> [--input k=v...]` | interactive | P1 |
| `ordo release <run>` | interactive | P0 |
| `ordo cancel <run>` | interactive | P2 (in P0/P1: Ctrl-C in the approve terminal) |
| `ordo prune` | interactive | P0 |
| `ordo console` | interactive | P2 |

Every command carries `after_help = "Agent: <mode>"` (C4). Interactive commands refuse (exit 14) when stdin or stdout
is not a TTY or `CLAUDECODE` is set; this is not enforcement (section 14.3). What `isatty` reports under the Claude
Code Bash tool on Windows: stdin, stdout and stderr all report not a terminal, and `CLAUDECODE=1` (V11).

`ordo approve` (line mode, P0-P1): lists the queue, takes the chosen entry, shows the approval view, asks for the
short hash, executes in that terminal (passthrough for tty steps), stops at approve steps and gate failures with
prompts (waive with note, cancel, finally offers), and exits with the run's code as `wait` would. Ctrl-C asks
"cancel the run? [y/N]", except in passthrough, where Ctrl-C belongs to the program and Ctrl-] asks instead (D24,
section 9.2).

### 13.2 Output

- `--json` outputs are versioned with the record schema or carry `"schema": 1`.
- Human output goes to stdout; diagnostics to stderr, one line each, prefixed `ordo:`.

### 13.3 Exit codes

| Code | Meaning |
|---|---|
| 0 | done; `wait`/`approve`: run succeeded |
| 1 | `wait`/`approve`: run failed |
| 2 | usage error |
| 3 | `wait`/`approve`: run cancelled |
| 4 | `wait`/`approve`: interrupted, `unknown_on_target`, or the operator client died during the run |
| 5 | `wait`/`approve`: rejected (the human declined) or withdrawn |
| 6 | `wait`: timeout before the condition held |
| 8 | output withheld (not released) |
| 10 | invalid definition, config or submission; `wait`/`approve`: the block was invalid when taken |
| 11 | policy refusal (ref, dirty, forbid, git filter); `wait`/`approve`: the policy refused the block when it was taken |
| 12 | not found |
| 13 | project or state error (no project, state dir unreachable, read-only state dir for a write, WSL without `state_dir`, collision, second operator client); `wait`/`approve`: a tty block refused without the operator client's own job (D27) |
| 14 | operator command refused in an agent context |
| 70 | internal error |

Gaps (7, 9, 15-69, 71 and up) are reserved; codes are never reused for another meaning. `show`, `status` and `runs`
exit 0 when they printed what was asked, whatever the run's outcome. Documented in `docs/cli.md` and
`ordo help exit-codes`; tested.

### 13.4 wait

- `--until terminal` (default): returns when the run is terminal. `--until released`: returns when the record is
  released (a terminal run that is never released keeps it waiting). Either way it exits with the run's outcome code
  (0, 1, 3, 4, 5, 10, 11, 13).
- `--timeout`: duration; exit 6 when it expires. Without it, waits until the condition holds.
- Polls `events.jsonl` (and the queue entry before a run exists) every 500 ms.
- JSON: `{ "schema": 1, "id", "run", "state", "outcome", "failed_gates": [names], "released", "next": "start|approve
  <step>|waiver <step>|release|none", "note" }`.
- Run started, journal without end event, `console.lock` free: exit 4 with `note = "operator client not running;
  outcome recorded at next console start"`.
- Lock state indeterminable (a Linux ordo in WSL with a non-local state dir, section 4.4, D15): `next` unchanged,
  `note = "operator client status unknown"`, keeps waiting; it never concludes from lock state that the operator
  client died (no exit 4 on that ground).
- Submission queued and no operator client: keeps waiting; one stderr line `ordo: no operator client running;
  waiting`.

### 13.5 How Claude Code learns the outcome

Whether Claude Code is woken when a background command exits while it is idle is (I) (V12). If yes: run `ordo wait
<id> --json` in the background. If not: the human's message is the trigger and `ordo wait`/`ordo show --json` give
the outcome at once. During an active turn: foreground `ordo wait --timeout <below the Bash tool cap>` in a loop; the
cap is (I) (V13).

## 14. Trust model

### 14.1 Statement

ordo is not a sandbox. The agent and the operator are the same OS user; the OS separates nothing between them. An
agent that may run arbitrary shell commands can bypass ordo entirely. ordo makes the reviewed path the convenient one
and keeps an honest record. Against an adversarial agent running as the same user, ordo plus Claude Code rules give
no enforcement, only detection after the fact; enforcement needs a different OS user or a sandbox. ordo is designed
for a cooperative but fallible agent.

### 14.2 Principles

1. Disk is history, never authority to execute: no file, journal event or record is treated as an approval; the
   executed text is the in-memory approved copy.
2. Every run starts with a human action in the operator client. A blocked run that starts by itself later was
   already started by the human.
3. Definitions policy: with `ref` set, `.ordo/**` (config, pipelines, scripts) is read as blobs from that ref in the
   definitions tree; the record carries ref, commit and blob ids. Each execution tree's own HEAD must equal that
   commit; behind or ahead fails (exit 11) with both ids shown; ordo never fetches or pulls. `dirty` applies to each
   execution tree after `dirty_ignore`; the globs are recorded. An ignore glob over anything a step executes or
   sources defeats the pinning. The ref is local and movable by the same user.
4. Pinning covers tracked and untracked non-ignored files of each workdir only, not ignored files or anything outside
   the repo.
5. Environment allowlist per executor (section 9.1).
6. Redaction before disk (section 9.4).
7. Release (section 12.4); `release = "none"` per pipeline for probes and drift checks.
8. Forbid patterns reject at load and submit; advisory (evadable).
9. Approval lints: advisory; recorded with the approval; reduce approval fatigue; enforce nothing.
10. Identities are labels.

### 14.3 Enforcement table

| Layer | Does | Bypass |
|---|---|---|
| Claude Code permission deny rules: operator commands; Read/Edit/Write on the state dir | primary control against a cooperative or mistaken agent | full path, `pwsh -c`, a script file, `cat` through Bash |
| Deny rules on routed executors' programs (project) | makes ordo the convenient path | as above |
| ordo plugin hook | not available with kit 1.5.0 (O2) | — |
| Claude Code sandbox | OS-enforced on Linux and macOS; native Windows (I) (V10) | — |
| TTY and `CLAUDECODE` check | stops accidental operator commands | unset, fake TTY |
| The human's review | the actual control | approval fatigue |

### 14.4 doctor

`ordo doctor` reports, changing nothing: binary version; state dir, how it was resolved, mode (read-write or
read-only), `ORDO_STATE_DIR` override; project id, definitions source and policy result; executors (resolved,
verified, routed); open obligations; interrupted runs awaiting an operator client; (P4) the Claude Code deny and allow
rules it expects, printed in Claude Code's absolute-path form for this OS (I) (V15), and whether the settings files
contain them exactly; whether a deny rule covers each routed executor's program; whether the plugin is installed;
sandbox status where detectable.

## 15. Claude Code integration (P4)

- Kit: integration-kit 1.5.0, vendored at `claude-kit/`, runtime B. `claude-integration.json` with
  `runtime: "B"`, version from `Cargo.toml`, `agentContract` on `after_help = "Agent: ..."` in the CLI source,
  `nonInteractive` on the `CLAUDECODE` check, installer patterns in `scripts/install.{ps1,sh}`, evals file,
  conformance `["session-start", "skill-nudge"]`.
- Marketplace pinned to the release tag `Renseck/ordo#v<version>`.
- `ordo claude hook <hook>` always exits 0, parses arguments by hand, ignores unknown arguments, logs to
  `~/.ordo/claude-hooks.log` with the kit's fields, honours `ORDO_HOOK_LOG` and `ORDO_HOOK_STATE_DIR`.
- No command rules in v1 (C5). Guard: Claude Code deny rules only; whether a plugin can ship `permissions.deny` is
  (I) (V14).
- SessionStart lines (6): as in brainstorm section 7; line 4 chosen by V12.
- Skill: flow, submission writing rules, reporting rules, never-list, exit codes, the non-terminal and never-in-tool
  exception, "project instructions win".
- Plan rule (C6): as in brainstorm section 7, with `planningSkills: ["superpowers:writing-plans"]`.
- Evals e1-e8 as in brainstorm section 7; e7 and e8 use `ORDO_STATE_DIR` pointing at canned records.

## 16. Probes and status page (P3)

- A probe pipeline (`kind = "probe"`) runs only from the operator client; "refresh" starts every probe (and every
  `for_each` value) as one human action, each as its own run with its own record.
- The status page (console view, and `ordo status --probes` for the agent) shows per probe and value: last result,
  the age of that probe run, infos, and a stale marker when the probe run is older than its declared
  `stale_after` (pipeline field, required for probes).
- Open obligations are shown on the same page.
- Guidance for probe authors: compute ages on the target's clock and gate them as `int`; derive timer outcomes from
  the journal, not a unit's `Result` alone.

## 17. TUI (P2)

Views: queue (submissions and start requests), approval view (section 11.1), runs (live state, logs streaming from
the journal and raw files), record view (show), obligations, status page (P3). Passthrough for tty steps leaves the
alternate screen. Closing with an active run is refused. Crash recovery prompts at start. The TUI uses the same engine
and store as `ordo approve`; line mode stays available.

## 18. Testing

- Engine: unit tests with fake clock, fake process and scripted human actions; snapshot tests of state sequences.
- Quoting: property tests per dialect against real shells (section 8.2).
- Normaliser and redaction: table tests, including the documented escapes as tests that show the escape.
- Gates: comparator tables; rotation; references; waivers.
- Parsers: sanitised fixtures at pinned versions (V7, V8, V9), one file per form.
- Exec: real shells (bash, sh, pwsh) where present; `ORDO_REQUIRE_SHELLS=1` turns skips into failures; WSL and
  ConPTY tests are local-only (`ORDO_REQUIRE_WSL=1`, `ORDO_REQUIRE_CONPTY=1`).
- CLI end-to-end: a temporary state dir through `ORDO_STATE_DIR`, a temporary git repo with `.ordo/`, stub executors
  (`sh`, a fake remote marked `target = "remote"`); `ordo approve` driven through a real PTY (portable-pty spawning
  the binary and typing the hash). There is no test-only bypass of the TTY check.
- Environment for children is injected per test; the test runner's own environment is never changed.
- No plan step runs tests only to see them fail.

## 19. Phases

Each phase ends with fmt, clippy (warnings are errors) and test passing on Windows and Linux, plus its exit criteria,
and a handover.

| Phase | Contents | Generic additions | Exit criteria |
|---|---|---|---|
| P0 | workspace and crates; `.gitattributes` (`* text=auto eol=lf`, `tests/fixtures/** -text`); model, two-pass loading and schemas (project, submission, record; drift test); user config and state dir resolution with read-only mode; store (queue, journal, records, locks, atomic writes); exec (executors, env allowlist, pipes, PTY, passthrough, normaliser, redaction, kill-tree copy, timeouts, file and stdin hand-off); preamble and quoting with property tests; contract gates, comparators, `self.*` references, rc, `no_gates`; adhoc dirty policy with the hardened git module; forbid; records and rendering; agent commands (`executors`, `validate`, `submit block`, `withdraw`, `wait`, `status`, `runs`, `show`, `log`, `schema`, `doctor` basic); operator commands `approve` (line mode), `release`, `prune`; crash detection and marking; exit codes and `docs/cli.md` | approval lints; per-step timeouts | a block runs end to end on Windows and Linux with a local and a fake-remote executor; refusals (dirty, forbid, read-only state dir, agent context) return their codes; a killed operator client is detected and marked by the next start; records render complete |
| P1 | pipelines: stages, run and approve steps, inputs (glob, command, string, bool, int), definitions from blobs at the policy ref, clones and the collision check, execution-tree checks, `::set` and cross-step references, artifacts with hashing and sensitive deletion (crash recovery included), parsers (`ansible-recap`, `terraform-plan`, `terraform-apply`), waivers, finally steps, resource locks across stages, `submit pipeline`, `start`, `pipelines` | multi choice; blackout windows; obligations | sanitised fixture pipelines for plan/approve/apply (stub terraform emitting fixture output), check/approve/real/post-check (fixture recaps), rotation, waivers, finally always/offer, blackout wait and override, obligations open and close |
| P2 | TUI console: queue, approval, live runs, records, obligations, passthrough, cancel, close refusal, crash-recovery prompts | — | every P0/P1 operator flow possible in the console; line mode unchanged |
| P3 | probes and status page; `for_each`; `stale_after`; `status --probes` | probe matrix | probe fixtures render on the page with ages and stale markers |
| P4 | Claude Code integration: `claude` subcommands, generated plugin files, vendored kit, drift guards, install scripts (C7), evals e1-e8, doctor's Claude Code checks | — | `Invoke-Kit.ps1 audit -Run` passes; evals pass 3 consecutive runs |
| P5 | release workflow (Windows msvc, Linux musl, `SHA256SUMS`, schemas), mise install test from a pre-release tag (V16), `docs/cli.md` final | — | a pre-release installs through mise at the first consumer's pinned version |

Prerequisite of P5: the GitHub remote `Renseck/ordo` (it exists as of 2026-12-18).

## 20. First-consumer needs (acceptance map)

Needs are described without the consumer's files. Real acceptance is the consumer's adoption, later, in that project.

| Need | ordo feature | Test (generic fixture) | Phase |
|---|---|---|---|
| host commands over ssh without pasting | remote executor with stdin hand-off, preamble in the remote shell | fake remote `sh` executor | P0 |
| a password typed interactively, not recorded | tty step, file hand-off, passthrough | PTY test typing into `read -s` | P0 |
| summary lines checked by machine, not by eye | contract gates, parsers | gate and parser tables | P0/P1 |
| drift baseline at changed 0 | `ansible-recap` totals | fixture recap | P1 |
| apply exactly the reviewed plan | sensitive artifact, hash at produce and consume, apply counts equal plan counts | stub terraform | P1 |
| check, approve, real, post-check converge | approve steps, explicit real gates, post-check | fixture recaps | P1 |
| prune exactly the named backups | multi choice, `rotation` | rotation table | P1 |
| relational checks on the target clock | `::set`, `time`, references | reference tests | P1 |
| restore tests with cleanup on every path | finally always/offer, crash recovery | engine tests | P1 |
| no step during backup windows | blackout windows with margin | engine tests with fake clock | P1 |
| arm/disarm pairs never left open unnoticed | obligations | store and engine tests | P1 |
| status page: timers, replica age, plan per stack | probes, `for_each`, stale markers | probe fixtures | P3 |
| two clones (authoring, execution) | declared clones, per-executor workdir and HEAD | git fixture with two clones | P1 |
| WSL with the Windows drive read-only | state-dir pointer, read-only mode | read-only dir test | P0 |
| agents never approve | exit 14, deny rules, doctor | CLI tests; evals e3 | P0/P4 |

Adoption conflicts and missing consumer recipes are listed in brainstorm section 8 (O10).

## 21. Open points

O1-O11 as in brainstorm section 11. O11 (phase split) is resolved by section 19.

O12: a liveness signal for readers that cannot probe locks (section 4.4), e.g. a console heartbeat file read as
history to report the status, never as authority; it would replace "operator client status unknown". Not in v1.

## 22. VERIFY list

| # | Item | Section |
|---|---|---|
| V1 | ConPTY rendering of `ssh.exe -t` output | 9.2 |
| V2 | ConPTY wrapping at 32767 columns | 9.2 |
| V3 | `File::lock` across 9P/drvfs, including probing `console.lock` through a read-only mount | 4.4 |
| V4 | reading, hashing and deleting artifacts through `\\wsl.localhost\<distro>\...` | 11.8 |
| V5 | tty file hand-off to a remote side with `ssh.exe -t` | 6.3 |
| V6 | hand-off files written through a console path into a WSL distro | 8.4 |
| V7 | `terraform show -json` top-level fields at the pinned `format_version` | 10.7 |
| V8 | `terraform apply` summary forms at the pinned version | 10.7 |
| V9 | Ansible recap and `changed_tasks` output at the pinned version | 10.7 |
| V10 | Claude Code sandbox on native Windows | 14.3 |
| V11 | `isatty` under the Claude Code Bash tool on Windows | 13.1 |
| V12 | Claude Code woken while idle by a background command's exit | 13.5 |
| V13 | Bash tool timeout cap | 13.5 |
| V14 | plugin-shipped `permissions.deny` | 15 |
| V15 | permission-rule syntax for absolute Windows paths | 14.4 |
| V16 | mise `github:`/`ubi:` asset detection at the pinned mise | 19 |
| V17 | git config keys a dirty check can act on, at the git version used | 9.6 |
| V18 | tool-manager tools through a WSL executor's `init` (adoption side) | 6.3 |
| V19 | check-jsonschema reading TOML at the consumer's pinned version | 6 |
| V20 | `File::lock` stabilisation (1.89) and Windows semantics, cited | 4.4 |
| V21 | Terraform documentation on sensitive values in plan files and `show -json`, cited | 10.7 |
| V22 | WSL detection signals (`WSL_DISTRO_NAME`, `WSLInterop`) with interop disabled | 4.1 |
| V23 | PowerShell treats U+2018-U+201B as single quotes in single-quoted strings | 8.2 |
| V24 | `wsl.exe -e` argv passing without shell re-parse, and `--cd` | 6.3 |
| V25 | jiff's bundled tz database on Windows | 11.2 |
| V26 | dirty check agrees with `git status --porcelain` on Windows (`core.autocrlf` true and false), in WSL, and with an LFS-tracked file; no index write (index mtime and hash unchanged); settled method: the private index copy (D16) | 9.6 |

Status and evidence per item are kept in `docs/roadmap.md`. Settled against this list: V3, V22 and V26 contradicted
the original text and are amended by D15, D14 and D16; V6, V11, V20, V23 and V24 held as written.

## 23. Decisions to seed docs/decisions.md

D1 priorities; D2 separate tool and extraction trigger; D3 operator-client-only execution; D4 file queue, journal,
OS locks; D5 state-dir resolution and read-only mode; D6 formats and schemas; D7 preamble instead of templating; D8
gate syntax and nonce; D9 dependencies (one line each); D10 trust statement and enforcement table; D11 records and
release; D12 exit codes; D13 phases. Each with rationale and rejected options from the brainstorm.
