# ordo brainstorm (2026-12-18)

Status: brainstorm closed; every topic accepted by Rens with the corrections folded in below. This file is the input
for the design spec (`docs/superpowers/specs/`), which Rens reviews before any plan. Each section states decisions;
rejected options follow with a one-line reason. Items tagged (I) rest on behaviour not yet verified; each is tracked as
a VERIFY in section 12.

Inputs read: the first consumer's working rules, its design spec (CI and the security rule, task-runner recipes, tool
pinning), its self-hosted-runner and restore-test runbooks and a phase plan (examples of agent and human blocks,
Expected lines tagged (G)/(I), decision tables); the `integrate` plugin with integration-kit 1.5.0 (contract C0-C9,
hook I/O, runtime B, evals, drift guards); planrun 0.4.3 (crates, CLAUDE.md, its runtime B integration).

## 1. Scope, name, priorities, relation to planrun

Decisions:

- ordo is a local, generic pipeline and guided-execution tool. Pipelines (stages, approvals, gates, artifacts,
  read-only probes) are data in the consuming repo. Ad-hoc blocks are submitted by an agent and approved by the human.
  Both produce the same run records. One engine, two clients: an operator client for the human and a CLI for agents.
- In scope: pipelines, ad-hoc blocks, probes and a status page built from them, run records, the two clients.
- Out of scope: scheduling and autorun, remote runners, multiple users, storing or editing secrets, a web UI.
- ordo itself never writes to the consuming repo and never commits on its own behalf. What a step does (including
  changing files and pushing, e.g. a recipe that pushes an encrypted state copy) is the step's business and is visible
  in the record.
- ordo is a separate Rust tool and shares no crate with planrun at first. planrun's kill-tree and shell-resolution
  modules are copied, each with a provenance header (source repo, path, commit).
- Extraction trigger: the first time a fix has to go into both copies, a shared crate is extracted instead of applying
  the fix twice.
- Priority order: correctness (including operational predictability: no hidden retries, no implicit defaults, same
  input gives the same behaviour) > maintainability/extensibility > execution speed > low memory > stable UI and
  output layout. When two conflict, the earlier one wins.
- Name: ordo, final (section 10).
- Phasing, to be confirmed in the spec (O11): P0 engine, records, CLI and ad-hoc blocks, including a minimal approval
  path for the human (`ordo approve` on a real TTY) because the TUI comes later; P1 pipelines, gates, inputs,
  artifacts; P2 TUI; P3 probes and status page; P4 the Claude Code plugin; P5 releases.

Rejected:

- One tool with planrun: planrun applies a reviewed plan to a repo and commits; ordo runs operations on live systems
  with agent submission, human approval and records. Trust models, formats and the meaning of a step differ.
- A shared engine crate now: the execution models differ (planrun keeps one long-lived shell session per shell kind;
  ordo runs a fresh process per step, in a PTY when needed); the overlap is small.

## 2. Architecture

Decisions:

- Only the operator client executes, and only after a human action in it: `ordo console` (TUI, P2) or `ordo approve`
  (line mode, P0). Runs are children of that process: in a job object with kill-on-close on Windows, in a process
  group on Linux. With no operator client open, nothing runs.
- Agent clients never execute. They write submissions and read records.
- Approval pins the submission text, not what it calls. The sha256 covers the submission; an approved `bash x.sh` or a
  recipe still runs whatever the called files contain at execution time, and an agent can change them after approval.
  Mitigation: at approval the console records the git HEAD and dirty status of each executor's working tree, re-checks
  both right before the first step (for a run that waits on a lock or a blackout window: at its actual start), and
  refuses on a change. The record carries HEAD and dirty status per executor tree. Whether a dirty tree may be approved
  at all is the project's policy (section 5).
- Script hand-off: the script passed to the executor comes from the in-memory approved copy, never from a re-read.
  stdin is preferred. Where an executor needs a file, ordo writes it into a fresh per-run directory, re-hashes it after
  writing and before spawning, and removes it on every exit path. The record states which hand-off was used.
- State dir, per user: `%LOCALAPPDATA%\ordo\` on Windows, `$XDG_STATE_HOME/ordo/` on Linux, then
  `projects/<project-id>/`. Layout: `console.lock`; `locks/<resource>.lock`; `queue/<sub-id>.json`;
  `runs/<run-id>/{events.jsonl, record.json, steps/<n>/...}` (section 6). The repo root path is stored next to the
  project id to detect collisions; clones declared in the project config are not a collision (section 3).
- One state dir per operator, across Windows and WSL. The console's host OS owns the state dir. An ordo running
  elsewhere (e.g. in WSL) must point at it explicitly, by config or environment, or refuses to submit; it never
  silently uses a local, empty queue. The path translation is through `/mnt/<drive>/...`; locking semantics across the
  9P/drvfs boundary are (I) (V3).
- An ordo pointed at a state dir it cannot write runs read-only: `pipelines`, `executors`, `status`, `runs`, `show`,
  `log` and `wait` work; `submit` and `withdraw` are refused with exit 13 and a message naming the read-only state
  dir. `ordo doctor` reports the mode. The first consumer mounts the Windows drive read-only inside WSL (its CI
  security rule), so a WSL-side ordo there can read the Windows-owned state dir but not write a submission; in that
  project the agent submits from the Windows side.
- Writes are atomic (temp file, then rename). The append-only journal (`events.jsonl`) is the source of truth for a run
  while it runs.
- Locks use `std::fs::File::lock`, stabilised in Rust 1.89; on Windows it uses `LockFileEx`, mandatory range locks
  (the spec cites both; V20). Lock files are separate from data files, so a held lock never blocks a reader. The OS
  releases a lock when its process dies, which makes a crash detectable: a run with no end event whose lock is free.
- Interrupted runs are detected at console start and handled as in section 6: sensitive artifacts are deleted
  automatically; no step runs automatically.
- Closing the console while a run is active is refused; the human cancels the run first (kill-tree, run marked
  cancelled, cleanup steps offered). Kill-on-close stays, so a console crash still kills the children; that run is
  then marked interrupted.
- Remote steps are killed locally, not remotely. Killing `ssh.exe` does not prove the remote command stopped. A
  cancelled or interrupted step on a remote executor is recorded as "outcome on the target unknown", never as "not
  executed".
- `ordo wait` polls `events.jsonl` every 500 ms.
- Process I/O: pipes by default; a PTY only when the step declares `tty: true`, recorded as `tty: conpty` or
  `tty: unix-pty`. On Windows, ConPTY re-renders output (inserts escape sequences, may reorder or repaint), so a tty
  record is the raw stream as ConPTY rendered it, not the child's bytes (V1).
- On pipes, stdout and stderr arrive on two reader threads, so their relative order is lost. ordo records one merged,
  timestamped event stream with a stream tag per chunk; cross-stream order is approximate.
- Gates parse a normalised text stream (section 4); the record keeps the raw stream.
- Interactive steps run in passthrough: the console leaves the alternate screen; PTY output goes to the screen and to
  the record; keystrokes go to the PTY and are never written anywhere. At most one interactive step is in the
  foreground at a time; other runs keep streaming to their records.
- PTY and secrets: keystrokes are not recorded, but the terminal echoes typed input unless the program turns echo
  off. sudo and ssh do; a script using plain `read` does not, and its input lands in the record. This is an assumption
  and a rule for step authors (read secrets with echo off). ordo never claims a record is free of secrets by
  construction.
- Executors come from project config and are resolved and verified at console start (section 3).
- Crates, one binary `ordo`:

  | Crate | Responsibility |
  |---|---|
  | `ordo-model` | serde types for config, pipelines, submissions, records; JSON Schema via schemars |
  | `ordo-config` | discovery, loading, validation, ref and dirty policy |
  | `ordo-store` | state dir, queue, journal, records, locks, atomic writes, retention |
  | `ordo-exec` | executors, spawn, PTY, streaming, kill-tree (copied from planrun) |
  | `ordo-gate` | contract lines, Ansible and Terraform parsers, comparators and references |
  | `ordo-engine` | the run state machine: events in, actions out; pure, unit-testable without processes |
  | `ordo-cli` | clap; agent commands and operator commands |
  | `ordo-tui` | the console (P2) |

- Concurrency: std threads and channels (a reader thread per stream, a channel into the engine).
- Language: Rust (planrun's modules and patterns, a single static binary for mise pins, `portable-pty` for ConPTY and
  Unix PTYs, `File::lock` in std).
- `ordo approve [<sub-id>]` (P0): refuses unless stdin and stdout are TTYs and `CLAUDECODE` is unset (exit 14); shows
  the full submission; asks the human to type its short hash; executes in that terminal. Neither check is
  enforcement: `CLAUDECODE` can be unset and a TTY can be faked. The control is the Claude Code permission rules
  (section 5).

Rejected:

- The agent's CLI executes after approval: no human terminal for sudo, ssh host-key and passphrase prompts, and runs
  would happen without the human's client open.
- A detached runner process per run: it outlives the human client, a service in all but name.
- A named pipe or Unix socket: a local listener after all, ACL work on Windows, and a second durability mechanism next
  to the files.
- A localhost web UI: a TCP listener on 127.0.0.1 is reachable by any local process and by browser pages (DNS
  rebinding, CSRF) and would need an authentication layer.
- The `notify` crate for waiting: a dependency for no gain at this speed priority.
- A terminal emulator embedded in the TUI: cost without need for now (O8).
- An async runtime: threads and channels suffice for one human and a few runs.
- Go (loses planrun's code), C# (runtime/AOT size, weaker Linux story), Python (poor pinned-binary distribution).

## 3. Formats

Decisions:

- TOML for files people write (project config, pipelines); JSON for what machines exchange (submissions, records).
  All map to one Rust type model with `deny_unknown_fields`.
- Schemas are generated from the types with schemars into `schema/v1/{project,pipeline,submission,record}.json`. A
  drift test fails when the committed files are stale. `ordo schema <name>` prints one; releases ship them as assets.
  TOML files reference their schema with a `#:schema` directive for editor validation.
- Load-time validation is typed deserialization plus semantic checks (references resolve, ids unique, locks declared).
  ordo has no runtime JSON Schema validator: the schema is the types.
- Consumers lint their files with the shipped schemas through check-jsonschema, which reads TOML (V19). That is the
  intended path; ordo does not depend on it.
- Versioning: every file carries `schema = 1` (the major). A binary reads only the majors it lists and refuses others,
  naming the version needed. An optional `min_ordo = "x.y.z"` gives a readable error for additive fields an older
  binary doesn't know. ordo reads `schema` and `min_ordo` in a lenient first pass, before the strict pass, so the
  unknown-field error never fires first. The record format is versioned separately (`record_schema`).
- Discovery: ordo walks up from the working directory to `.ordo/project.toml`, or takes `--project`. The project
  config lists pipeline globs (e.g. `.ordo/pipelines/*.toml`). ordo never writes under `.ordo/`. Discovery finds the
  definitions tree, which is not necessarily the tree a step executes in.
- Project config holds: `id`, `name`; `[executors.<name>]`; `[resources]` (allowed lock names, as patterns);
  `[policy]` (section 5); `[retention]`; declared clones.
- An executor declares:
  - `program` and `args`;
  - `handoff = "stdin"` or a file hand-off (argument template and extension);
  - `dialect = "bash" | "sh" | "pwsh"` (used for quoting);
  - `os`, `path_style` (`native` or `wsl`), `target` (`local` or `remote`);
  - `workdir`, the tree its steps run in;
  - `artifact_root` in the executor's own namespace, plus the path through which the console reads it;
  - optional `locks` every step on it takes;
  - optional `check`: a fixed argv, no shell, run once at console start and recorded. It runs only from a project
    config that passed the definitions policy; otherwise no check runs and those executors show as unverified. Without
    a check, ordo verifies only that `program` resolves;
  - `env.inherit` and `env.set` (section 5);
  - an `init` snippet, part of the preamble, shown and hashed (e.g. activating a tool manager's environment);
  - whether it is routed (section 7).
- Agents cannot define executors; a submission names an existing one.
- Working dir and git checks per executor. Each executor declares its workdir. ordo runs the git checks in that
  workdir (through the executor or the console-side path) and records HEAD and dirty status per executor. The
  definitions policy applies to the definitions tree: the clone where ordo discovered `.ordo/`, read as blobs from the
  policy ref (section 5). Two clones of one project share a project id; the collision check allows declared clones.
- Inputs are typed:
  - `choice`: the value must be in the discovered list. Choices come from a glob (the value is the basename) or a
    declared command that runs only from the console's input form and is recorded;
  - `choice` with `multi = true`: the value is a set, rendered space-separated. A multi choice whose discovered values
    contain whitespace is rejected, naming the value;
  - `string`: a `pattern` is required;
  - `bool`, `int`.
- No templating into executable text. ordo renders a preamble in the executor's dialect that assigns inputs, paths and
  the nonce, quoted for that dialect. The preamble is part of the text that is shown, hashed and approved; what is
  approved is what goes to the executor. Quoting has property tests for bash, sh and pwsh: arbitrary bytes, quotes and
  newlines round-trip; NUL is rejected. Templating is allowed only in non-executable strings (titles, lock names,
  display text).
- Pipelines: the human approves the definition plus the inputs at run start. Later preambles carry per-run values
  (artifact paths, `::set` values) and are generated. `::set` values are data, quoted for the dialect, never spliced
  into the script. The record keeps each step's final preamble verbatim.
- Remote values: with an executor whose program is `ssh ... bash -s`, the preamble arrives in the remote shell. For
  other remote steps the author passes values on explicitly (a rule for step authors).
- Scripts: `file = "<path>"` for anything longer than a one-liner, `script = '''...'''` for one-liners. Files can be
  linted by the project's own CI and are covered by the HEAD and dirty pinning.
- `tty: true` requires the file hand-off (validated at load and at submit): with stdin hand-off the script occupies
  the program's stdin and a step that reads the terminal breaks. For remote tty steps the script reaches the remote
  side by being copied first or through a file descriptor other than stdin (V5).
- Artifacts live on the executor's side, not in the state dir. `artifact_root` is per executor in its own namespace
  (e.g. a per-run directory under the distro's `$XDG_STATE_HOME`); the console reads through the declared second path
  (e.g. `\\wsl.localhost\<distro>\...`) (V4). Hashing at produce and consume happens from the console through that
  path, or through a declared hash command run by the executor. Consumed artifacts must match the produced sha256.
- Sensitive artifacts (e.g. a saved Terraform plan, which holds sensitive values in plain text; V21) are deleted in
  the executor's namespace on every exit path, and first in crash recovery at the next console start, which records
  the deletion. "Never readable through the agent CLI" holds only for the CLI; the files themselves are protected by
  the Claude Code deny rules (section 5), not by ordo. The record keeps only their hashes.
- Submissions (JSON) use the same step type as pipelines: `schema`, `kind = "block"`, `title`, `context`, `executor`,
  `tty`, `script`, `locks`, `gates`, `outcomes`. `outcomes` (the decision table) is shown to the human next to the gate
  results and never acted on. `ordo submit` validates (executor exists, locks declared, gates parse, forbid patterns)
  before the human sees anything.
- Pipeline sketch:

  ```toml
  #:schema ../../schema/v1/pipeline.json
  schema = 1
  id = "tf-apply"
  title = "Terraform plan, approve, apply ({{ inputs.stack }})"
  locks = ["tfstate:{{ inputs.stack }}"]

  [inputs.stack]
  type = "choice"
  choices.glob = "terraform/*/"

  [[stages]]
  id = "plan"
    [[stages.steps]]
    id = "plan"
    type = "run"
    executor = "wsl"
    file = ".ordo/scripts/tf-plan.sh"
    produces = [{ name = "plan", path = "plan.bin", sensitive = true }]
      [[stages.steps.parsers]]
      parser = "terraform-plan"
      artifact = "plan"
      script = '''terraform show -json "$ORDO_ARTIFACT_PLAN"'''
      gates = [{ name = "tf.destroy", int = { eq = 0 } }]

  [[stages]]
  id = "approve"
    [[stages.steps]]
    type = "approve"
    show = ["plan.gates", "plan.output"]

  [[stages]]
  id = "apply"
    [[stages.steps]]
    type = "run"
    executor = "wsl"
    file = ".ordo/scripts/tf-apply.sh"
    consumes = ["plan"]
    gates = [{ name = "applied", eq = "1" }]
  ```

Rejected:

- YAML: `serde_yaml` is archived, its forks are uneven, and implicit typing (`no` as false, leading-zero numbers)
  cuts against "no implicit defaults".
- A runtime JSON Schema validator: the types already are the schema.
- Templating (`{{ inputs.x }}`) in executable text: injection by construction.
- Environment variables as the carrier for inputs: they don't cross `wsl.exe` without `WSLENV` and never cross ssh.
- Artifacts in the state dir: an executor may not be able to reach it (a distro with the Windows drive mounted
  read-only, state that must never sit under `/mnt/c`).

## 4. Gates

Decisions:

- Contract lines, each at column 0 of the normalised stream:
  - `::gate <nonce> <name>=<value>`: checked against an expectation (G);
  - `::info <nonce> <name>=<value>`: recorded and shown, never checked (I);
  - `::set <nonce> <name>=<value>`: a value later steps and gates can reference.
- Names match `[a-z][a-z0-9_.]*`. The value is the rest of the line with only a trailing CR removed; it cannot contain
  a newline.
- ordo generates a random per-step nonce. The preamble sets `ORDO_NONCE` and defines helpers per dialect (`ordo_gate`,
  `ordo_info`, `ordo_set`) that refuse values containing a newline.
- What the nonce protects against: replayed or stray text, such as old logs, files the step prints, and tools that
  echo their input. What it does not protect against: the script author, and any host that has the nonce, a
  compromised remote host included (a remote step receives the nonce). An agent writing an ad-hoc block writes both
  the script and its expectations; a contract gate proves only what the script reports, and the human's review of the
  script is the control. Built-in parsers read the tool's own output and are stronger.
- A contract line with a foreign nonce is recorded as a warning and shown; it does not fail the step by itself.
- Every declared gate must appear exactly once; a missing or duplicate gate fails the step. A `::gate` line without an
  expectation is recorded as a warning.
- Streams: contract lines and parsers always read the normalised stdout on pipes, and the normalised merged stream on
  tty steps. stderr is recorded but never parsed. The record keeps the raw bytes. Normalisation applies on pipes too,
  because tools emit ANSI colour to stdout.
- Normaliser: UTF-8 decode, lossy, with the replacement count recorded; ECMA-48 sequences (CSI, OSC, other ESC)
  stripped; CR and BS with terminal overwrite semantics within a line; CRLF to LF. Cursor addressing across lines
  cannot be resolved; on a tty step a contract line that does not parse after normalisation fails its gate, and ordo
  never guesses. The PTY gets a very wide column count so ConPTY does not wrap gate lines (V2).
- Comparators, each parsing the string value strictly; a parse failure fails the gate:

  | Comparator | Parses as | Example |
  |---|---|---|
  | `eq`, `ne` | exact string | `{ name = "ct", eq = "absent" }` |
  | `int` | i64, decimal only | `{ name = "avail_mb", int = { ge = 2500 } }` |
  | `time` | RFC 3339 with an offset required | `{ name = "snap", time = { gt = "${steps.pre.vars.start}" } }` |
  | `set` | whitespace-separated tokens | `eq`, `subset`, `superset`, `empty`, `rotation` |
  | `match` | regex, full match | `{ name = "net0", match = "..." }` |

- References `${...}` are resolved before comparison; the record keeps the declared and the resolved form. Scopes:
  `inputs.<n>`; `steps.<id>.gates.<n>`, `steps.<id>.vars.<n>`, `steps.<id>.rc`; `self.gates.<n>` (a gate of the same
  step); `run.started_at`, `step.started_at`. An unresolved reference fails the gate, never treated as empty.
- A reference to an earlier gate resolves to its recorded actual value. If that gate was waived, the referencing
  gate's record notes that its input was waived. A run never continues past an unwaived failure, so no reference
  resolves to a failing value.
- Clock rule: `run.started_at` is the console's clock. To compare with a timestamp from a remote host, the step stamps
  the start on the target's clock (`ordo_set start ...`) and gates reference that.
- `rotation` (after = base minus removed, plus exactly `added` new elements): passes when
  `after = (base − removed) ∪ A`, `|A| = added`, A disjoint from base, every element of A matches `added_match`.
  `removed` must be a subset of base, or the gate fails, so a typo in a name cannot pass. An empty `removed` (nothing
  pruned) is allowed and recorded.
- rc and gates are both required: a step passes only if rc matches and every gate passes. rc is evaluated first and
  recorded; gates are still evaluated and recorded on a failed rc, for diagnosis. The default expectation is `rc = 0`,
  documented and shown in the approval view.
- Every run step declares at least one gate or parser, or `no_gates = "<reason>"`; the reason is shown at approval and
  recorded. Load and submit reject a step with neither, so exit code alone never passes a step where a summary exists.
- Waivers, opt-in per gate (`waivable = true`). A waiver is offered only at the stop the failure causes; waiving and
  continuing are one human action in the operator client, with a mandatory note. The record keeps the note, the
  approver and the actual value. An ad-hoc submission may mark gates waivable; the approval view shows which, so they
  are approved up front. Agents cannot waive; a gate without `waivable` cannot be waived.
- `ansible-recap` parser:
  - parses the `PLAY RECAP` block of the default stdout callback; the project sets the callback, ordo does not;
  - per host: `ansible.<host>.{ok,changed,unreachable,failed,skipped,rescued,ignored}`;
  - aggregates: `ansible.total.{ok,changed,unreachable,failed,skipped,rescued,ignored}`, summed over every host in the
    recap. A drift gate is written on the totals (e.g. `changed`, `failed`, `unreachable`, `ignored` each `int eq 0`);
  - `ansible.hosts` as a set, gated where the host list matters; a per-host gate naming a host absent from the recap
    fails;
  - exactly one recap per step; zero or several is a parser error. Check, approve and real run are separate steps;
  - `ansible.changed_tasks` (a set, from `TASK [...]` headers paired with `changed:` lines): opt-in per gate, more
    fragile;
  - a recap line it cannot fully parse is a parser error.
- Relational gates between a check run and the real run are allowed but never implied: check mode cannot predict
  tasks that depend on earlier changes, skipped tasks differ, and `ignore_errors` behaves differently in check mode. A
  converge pipeline shows the check's `changed_tasks` at approval, declares its real-run gates explicitly, and proves
  the result with a post-check gated at `changed eq 0`.
- `terraform-plan` parser:
  - a declared argv runs on the executor in its workdir (e.g. `terraform show -json <artifact>` or a project recipe);
    its stdout is read into memory only, never streamed, stored or shown; stderr is recorded and redacted;
  - the `show -json` output can carry sensitive values in plain text (V21);
  - `format_version` is checked; an unknown major is refused;
  - every action in `resource_changes[].change.actions` is counted: `tf.add`, `tf.change`, `tf.destroy`, `tf.replace`
    (`["delete","create"]` or `["create","delete"]`, not counted again under add or destroy), `tf.import` (the
    `importing` field), `tf.forget` (the action from `removed` blocks); `no-op` and `read` count as no change;
  - any action string the parser does not know is a parser error, never ignored;
  - `tf.no_changes` is true only if every resource action is `no-op` or `read`, and every `output_changes` entry is
    `no-op`, and `resource_drift` is empty. `tf.outputs_changed`, `tf.drift` (a count) and `tf.addresses.drift` are
    exposed separately so a gate can choose;
  - address sets: `tf.addresses.{destroy,replace,change,drift}`;
  - which top-level fields the pinned `format_version` carries (`resource_drift`, `output_changes`, `importing`) is
    (I) until fixtures settle it (V7);
  - the record keeps only counts and addresses. Anything shown to the human comes from the normal human-readable plan
    output.
- `terraform-apply` parser: exactly one `Apply complete! Resources: ...` summary line; zero or several is a parser
  error. It accepts exactly the forms present in fixtures from the pinned Terraform version (optional fields such as
  `N imported` before `added`, possibly `N forgotten`), exposes every count it finds (`tf_apply.added`, `.changed`,
  `.destroyed`, `.imported`, `.forgotten`), and fails on any other form (V8). The relation "apply counts equal plan
  counts" holds, because a saved plan is applied exactly.
- A new parser is a code change in `ordo-gate`. Parser contract: bytes in, named values or a parser error out, no I/O
  except a declared command's in-memory stdout. Each parser is tested against version-noted, sanitised fixtures.

Rejected:

- Gate lines without a nonce: a replayed `::gate` line could pass a step whose own line never printed.
- A general expression language: typed comparators, references and `rotation` cover the cases; anything more belongs
  in the script, where the review covers it.
- A relative-time comparator: ages are computed by the script on the target clock and gated as `int`.
- Parsing stderr: nondeterministic order across streams.
- `terraform apply -json`: it replaces the human-readable output the operator watches.

## 5. Trust model

Decisions:

- ordo is not a sandbox. The agent and the operator are the same OS user, so the OS separates nothing between them.
  An agent that may run arbitrary shell commands can bypass ordo entirely and read or write every file ordo uses. ordo
  makes the reviewed path the convenient one and keeps an honest record; the controls against the agent live in
  Claude Code and in the project's own working rules.
- Disk is history, never authority to execute. No file, journal event or record is ever treated as an approval; the
  executed text is the in-memory approved copy, never a re-read. A forged `approved` event changes the record, not
  what runs. At console start the journal is used only for crash detection and for offering cleanup.
- Every run starts with a human action in the operator client: pipelines (definition plus inputs), ad-hoc blocks (the
  full text), probes (refreshing the status page is one human action for the set). Nothing auto-starts in v1. A run
  that waits on a lock or a blackout window and then starts by itself was already started by the human; that is not
  autorun.
- Definitions policy: with `[policy.definitions] ref = "main"`, ordo loads `.ordo/**` as git blobs from that ref, not
  from the working tree. The record carries the ref, the commit and each file's blob id. Each executor's clone must be
  at that same commit: ordo resolves each clone's own HEAD and compares commit ids; a clone behind or ahead (not
  fetched, not pulled) fails the check, with both ids shown. ordo never fetches or pulls. `dirty = "refuse" | "flag" |
  "allow"`: refuse blocks, flag shows the deviation highlighted at approval and records it, allow records it.
- `[policy.adhoc]` applies the dirty policy to ad-hoc blocks (there are no definitions to pin).
- `dirty_ignore` globs in `policy.definitions` and `policy.adhoc`: paths that don't count as dirty (e.g. tracking
  files that routinely stay uncommitted). They are recorded in the approval. An ignore glob over anything a step
  executes or sources defeats the pinning.
- `main` is a local ref; the same user can move it. The policy catches accidents and unreviewed branches, not a
  determined agent.
- Pinning covers each workdir only: tracked and untracked non-ignored files. It does not cover ignored files or
  anything outside the repo (shell rc files, ssh config, tool-manager and Ansible configuration in the home directory,
  dependencies installed elsewhere).
- Git hardening. Git calls made by the console would otherwise run code configured in the repo: `git status` honours
  `core.fsmonitor` from `.git/config`, so an agent that writes that config gets code executed by the console with the
  console's full environment. Every git invocation by ordo goes through one module and runs with
  `-c core.fsmonitor=false`, `-c core.hooksPath=<empty dir>`, `-c protocol.allow=never` (no fetches), `GIT_*`
  variables cleared, the environment allowlist applied, and no pager. Plumbing is used where possible (`cat-file`,
  `rev-parse`, `diff-index` / `ls-files` with explicit flags). The spec lists the config keys a status or dirty check
  can act on, at least `core.fsmonitor`, clean and process filters (`filter.<driver>.*` through `.gitattributes`),
  submodule recursion and submodules' own configuration, and pager settings, and how each is neutralised or detected
  (V17). Residual risk: ordo runs the git binary found on PATH.
- Environment allowlist per executor: a step gets the OS minimum (named in the spec: `SystemRoot`, `windir`, `TEMP`,
  `TMP`, `USERPROFILE`, `PATH`, `PATHEXT`, `COMSPEC` on Windows; `PATH`, `HOME`, `USER`, `LANG`, `TERM` on Linux) plus
  the executor's `env.inherit` and `env.set`. The allowlist applies only at the executor process boundary. Windows
  OpenSSH reaches its agent through `\\.\pipe\openssh-ssh-agent` without any environment variable, so withholding
  `SSH_AUTH_SOCK` cuts off an agent only on Linux. Inside WSL, the distro's own environment applies, and only `WSLENV`
  crosses the boundary.
- Redaction happens before anything reaches disk, per project regex rules, applied on the raw chunk and on the
  normalised line before either is written. Per line, with a line buffer up to LF or 64 KiB. A match becomes
  `[REDACTED:<rule>]` and is counted. Records are "verbatim except the counted redactions". Gate actual values in the
  record are redacted too; gates evaluate the in-memory value. The operator's screen in passthrough is unredacted.
  Known escapes, documented: a secret that straddles the 64 KiB buffer limit, and one reassembled through CR
  overwrites. Regex redaction catches only known forms; no record is called secret-free.
- Release (`release = "required"` per project, overridable per pipeline, e.g. `release = "none"` for read-only probes
  and drift checks, recorded in the definition): before release the agent CLI shows only run state, rc and gate
  pass/fail, no output, no actual values, no infos. Release is a human action in the operator client. Its hash is
  over `record.json`, which carries the sha256 of every raw file, so a changed raw file is detected. With release
  required, every run needs a human action before the agent can read its output. The hash check is integrity against
  accidents, not against tampering: the same user can rewrite the record and the hash.
- Forbid patterns (`[[policy.forbid]]`: pattern, reason): checked at load and at submit; a match rejects. Advisory:
  string matching is evadable. Actions a project marks never-in-tool (e.g. editing decrypted secrets) stay manual.
- Approval lints (`[[policy.lint]]`: pattern, severity `info` | `warn`, message): shown highlighted in the approval
  view for pipelines and ad-hoc blocks, never block anything, recorded with the approval. Built in and always on: block
  length over a project-set threshold. Lints reduce approval fatigue; they enforce nothing.
- Identities are labels, not proof: `submitted_by` is what the submitter claims; the approver is the OS user plus
  "operator client on a TTY".
- What enforces "only the human approves":

  | Layer | What it does | Bypass |
  |---|---|---|
  | Claude Code permission deny rules (user or project settings): operator commands, Read/Edit/Write on the state dir | Primary control; stops a cooperative or mistaken agent | Full path to the binary, `pwsh -c`, a script file that calls ordo, `cat` through Bash. Prefix rules match command text, not intent |
  | The same deny rules on the programs of routed executors (for the first consumer: ssh to the host, the WSL launcher for operational recipes) | Makes ordo the agent's convenient path for those operations; project config | As above |
  | ordo's plugin hook | Not available with kit 1.5.0: a kit deny is once per session and rules need transcript evidence (O2) | — |
  | Claude Code sandbox (OS-enforced filesystem and network rules on Linux and macOS) | The only layer that can enforce "no writes to the state dir" and "no ssh" against a determined agent | Native Windows support is (I) (V10) |
  | ordo's TTY and `CLAUDECODE` check | Stops an accidental `approve` | Unset the variable; fake a TTY. What `isatty` reports under the Claude Code Bash tool on Windows is (I) (V11) |
  | The human's review | The actual control over what runs | Approval fatigue |

- Against an agent that is adversarial and may run arbitrary shell commands as the same user, ordo plus Claude Code
  rules give no enforcement, only detection after the fact (a record, if it was not rewritten). Enforcement needs a
  different OS user or the sandbox. ordo is designed for a cooperative but fallible agent.
- `ordo doctor` reports which layers are active (deny rules found in Claude Code settings, the plugin, the sandbox, the
  routed executors' coverage, an `ORDO_STATE_DIR` override). It changes nothing.

Rejected:

- Trusting journal or queue files as approvals: anything on disk can be written by the agent.
- Auto-starting probes declared read-only: ordo cannot verify read-only.
- Redaction on read only: secrets would sit on disk in plain text.

## 6. Run lifecycle, records, CLI

Decisions:

- Run states: `queued`, `awaiting_start`, `blocked` (a lock, or a blackout window), `running`, `waiting_human` (approve
  step, waiver stop, interactive step); terminal: `succeeded`, `failed`, `cancelled`, `interrupted`, `rejected` (the
  human declined), `withdrawn` (the agent withdrew before start).
- Step outcomes: `passed`, `failed`, `waived`, `skipped`, `cancelled`, `interrupted`; for executors declared
  `target = "remote"`, a cancelled or interrupted step is `unknown_on_target`.
- Locks: pipeline-level locks are held for the whole run, so a state lock spans plan, approval wait and apply.
  Step-level locks are held per step. Acquisition is all-or-nothing in sorted name order. A run that cannot get its
  locks is `blocked`; the console shows the holder.
- A blocked run, or a step waiting for a blackout window to end, starts by itself once the lock frees or the window
  ends, because the human already started it. The tree and HEAD re-check happens at that actual start, and a change
  refuses it.
- Cleanup: `[[finally]]` steps declare `when = "always" | "offer"`.
  - `always`: runs automatically after success, failure and cancel, as part of the approved flow. For cleanup that
    must never wait (disarm a NAT, delete plaintext, release a remote lock).
  - `offer`: runs automatically after success; after failure or cancel the console offers it, so the human can
    inspect first (e.g. read logs in a restored guest before destroying it).
  - Finally steps are no substitute for a step's own trap; cleanup within a step stays the script's job.
- After a crash, the next console start automatically deletes sensitive artifacts first, records that, and marks the
  run `interrupted` (in-flight steps `interrupted` or `unknown_on_target`). No finally step runs automatically: all are
  offered, with the `always` steps highlighted and listed first.
- Cancel is an operator action (kill-tree, then the finally handling above). Agents can only withdraw their own
  submission before it starts.
- No resume in v1: an in-flight step has an unknown outcome and sensitive artifacts are gone. "Start a new run from
  stage X" is open (O4).
- Per-step `timeout`: optional, declared, no default. On expiry: kill-tree; outcome `failed`, or `unknown_on_target`
  for remote steps. A polling step's script bounds its own loop (e.g. 10 tries over 5 minutes); the declared timeout is
  the backstop above it.
- Record layout, per run `runs/<run-id>/` (run ids sortable, e.g. `r-20261218T221503Z-7f3a`):
  - `events.jsonl`: the append-only journal;
  - `steps/<n>/out.raw`, `steps/<n>/err.raw`: raw bytes (or the pty stream), redacted before write;
  - `steps/<n>/index.jsonl`: `{t, stream, offset, len}` per chunk, the merged order (approximate across streams).
    Offsets and lengths refer to the stored, redacted bytes; the record's output sha256 is of the stored file;
  - `record.json`: written at the end.
- `record.json` holds: `record_schema`, `ordo_version`; run id, kind (`pipeline`, `block`, `probe`), title, state,
  timestamps (UTC plus monotonic duration); definition (policy ref, commit, blob ids, or the submission's sha256,
  `submitted_by`, `context`); trees per executor (workdir, HEAD, dirty status, `dirty_ignore` applied, policy outcome);
  approvals (what, who, when, hash, lints shown); inputs; per step: id, type, executor, hand-off, io mode, the preamble
  and script text verbatim (redacted; a `file =` script is included), start, end, rc or `killed`, outcome, locks, gates
  (name, source, declared and resolved expectation, actual, result, waiver, line in the normalised stream, waived-input
  marker), infos, vars, warnings (foreign nonce, undeclared gate, lossy-decode count, redaction counts per rule),
  artifacts (name, sha256, produced or consumed, deleted), output byte and line counts and sha256; the normaliser
  version; release (who, when, sha256).
- Nothing is truncated on disk. Text renderings are derived from the raw bytes on demand.
- `ordo show <run>` renders a readable form (header, per-step status, gates as a table of name, expected, actual,
  result, then infos, warnings, waivers); its gate table is always complete. `--json` prints `record.json`. Before
  release both omit output, actual values and infos.
- `ordo log <run> [--step] [--stream out|err|merged] [--text|--raw] [--tail N]`: `--tail` is for humans and prints a
  header line naming the omitted line count, so a cut is never silent. Agents read gates from `show --json` and never
  quote truncated output as evidence.
- Retention (`keep_days`, `keep_failed_days`, `keep_min_runs`): pruning only through an operator action (the console
  offers it, or `ordo prune`).
- Commands and agent modes:

  | Command | Mode |
  |---|---|
  | `ordo pipelines [--json]` | safe |
  | `ordo executors [--json]` (names, OS, target, verified, routed) | safe |
  | `ordo validate <file\|->` | safe |
  | `ordo submit block <file\|->` | safe |
  | `ordo submit pipeline <id> --input k=v...` (queues a start request; the human starts it) | safe |
  | `ordo withdraw <sub-id>` | safe |
  | `ordo wait <id> [--until terminal\|released] [--timeout <dur>] [--json]` | safe |
  | `ordo status <id>`, `ordo runs [--state] [--limit]` | safe |
  | `ordo show <id> [--json]`, `ordo log <id> ...` | safe |
  | `ordo schema <name>`, `ordo doctor` | safe |
  | `ordo claude hook\|context\|plugin` | safe |
  | `ordo console`, `ordo approve`, `ordo release`, `ordo cancel`, `ordo prune` | interactive |

- Exit codes, stable and documented (`docs/cli.md`, `ordo help exit-codes`), tested:

  | Code | Meaning |
  |---|---|
  | 0 | done; for `wait`: run succeeded (or released, with `--until released`) |
  | 1 | `wait`: run failed (rc or gate) |
  | 2 | usage error |
  | 3 | `wait`: run cancelled |
  | 4 | `wait`: run interrupted, a step `unknown_on_target`, or the operator client died during the run |
  | 5 | `wait`: run rejected or withdrawn |
  | 6 | `wait`: timeout; the run is not terminal (or not released, with `--until released`) |
  | 8 | output withheld: the record is not released |
  | 10 | invalid definition or submission |
  | 11 | policy refusal (ref, dirty, forbid) |
  | 12 | not found |
  | 13 | project or state error (no project, state dir unreachable, state dir not configured where required) |
  | 14 | operator command refused in an agent context |
  | 70 | internal error |

  Gaps (7, 9, 15-69, 71 and up) are reserved. A code is never reused for a different meaning. `show` and `status`
  exit 0 when they could print the record, also for a failed run; only `wait` maps a run's outcome to its exit code.
- `ordo wait`:
  - `--until terminal` (default) returns at the terminal state; `--until released` keeps waiting until the record is
    released; exit 6 on timeout either way;
  - without `--timeout` it waits until the condition holds;
  - its JSON carries the run id, state, outcome, failed gate names, `released` and `next` (the human's next action:
    `start`, `approve <step>`, `release`, `none`);
  - if the run started, its journal has no end event and `console.lock` is free, the operator client died: exit 4,
    and the JSON says "operator client not running; outcome recorded at next console start", so the agent does not
    report a final outcome that has not been recorded;
  - if the submission is still queued and no operator client runs, it keeps waiting and prints one stderr line
    (`no operator client running; waiting`).
- How Claude Code learns a run finished: whether Claude Code is woken when a background command exits while it is
  idle is (I) (V12).
  - If it is woken: Claude Code runs `ordo wait <id> --json` as a background command, and the exit code plus JSON are
    the outcome.
  - If it is only told on its next turn: the human's message ("done") is the trigger, and `ordo wait` (or `ordo show
    <id> --json`) gives the outcome at once.
  - During an active turn, a foreground `ordo wait --timeout <below the Bash tool cap>` loop is the fallback; the cap
    is (I) (V13).

Rejected:

- Resume after a crash: unknown in-flight outcome, sensitive artifacts deleted.
- Cancel by agents: stopping mid-step can leave half-made state; an operator decision.
- Automatic finally steps after a crash: the human decides once the state is visible.
- A Claude Code hook fired when a run finishes: hooks do not fire on external events.
- `ordo watch` streaming events for the Monitor tool in v1: `wait` is enough (O5).
- Automatic retention pruning: deletion only through operator actions.

## 7. Claude Code integration

Amended for P4 (2026-12-27): sections 13.5, 14.3, 14.4 and 15 of the design spec replace what this section says of the
deny rules, the list of interactive commands, the SessionStart lines, the evals and the installation (D163-D168).

Decisions:

- ordo ships its own plugin, built with integration-kit 1.5.0, runtime B:

  | Id | ordo |
  |---|---|
  | C0 | `claude-integration.json`, `runtime: "B"`, version from `Cargo.toml` |
  | C1 | `.claude-plugin/marketplace.json` plus `claude-plugin/` with the `ordo` skill |
  | C2 | plugin version equals release version; marketplace pinned to the release tag (`Renseck/ordo#v<version>`) |
  | C3 | `ordo claude plugin [--check]` generates the skill's generated block and the SessionStart lines from the clap tree and the agent-mode annotations |
  | C4 | `after_help = "Agent: safe\|dry-run-only\|interactive"` on every command; operator commands exit 14 when `CLAUDECODE` is set |
  | C5 | no command rules in v1 (no evidence yet); the evidence extract is empty |
  | C6 | the plan rule below; `planningSkills: ["superpowers:writing-plans"]`; no plan-gate |
  | C7 | `scripts/install.ps1` and `install.sh` register the marketplace and plugin when `claude` is on PATH |
  | C8 | evals e1-e8 |
  | C9 | runtime B: `ordo claude hook <hook>` always exits 0 and parses its arguments by hand; conformance `["session-start", "skill-nudge"]` |

- Agent modes as in section 6. No command is dry-run-only.
- Guard in v1: Claude Code permission deny rules are the only Claude Code-side guard. The plugin teaches; it does not
  deny. Whether a plugin can ship `permissions.deny` is (I) (V14); if it can, that becomes the guard and replaces the
  hand-written rules.
- Documented deny and allow rules (written by the human): allow the safe commands; deny `ordo console`, `approve`,
  `release`, `cancel`, `prune` for Bash and PowerShell; deny Read, Edit and Write on the state dir. Read/Edit/Write
  rules need Claude Code's absolute-path form, which differs per OS (V15). `ordo doctor` prints the rules in that exact
  form and checks whether the settings files contain them exactly, not loosely.
- Routing is per executor and declared in the project config. The skill's "never run a routed executor directly"
  applies only to executors marked routed. `ordo doctor` lists the routed programs alongside their deny-rule coverage.
- SessionStart lines (generated, 6 of the 12-line budget, harmless in projects without `.ordo/`):

  ```
  ordo {version} is installed: local pipelines and approved blocks. You submit and read; the human approves and runs.
  Agent modes: safe = you may run it; interactive = never run it, the human does (console, approve, release, cancel, prune).
  In a project with .ordo/project.toml, a step the human must run is an ordo submission, not a block to paste: ordo submit block - (schema: ordo schema submission).
  <line 4, from V12>
  Read results with ordo show <id> --json: its gate table is complete. Never quote ordo log --tail output as evidence.
  Before writing a block, look up executors and gate rules in the ordo skill.
  ```

  Line 4, if V12 confirms waking: "After submitting, run ordo wait <id> --json in the background; its exit code is
  the outcome (ordo help exit-codes)." Otherwise: "After submitting, run ordo wait <id> --json in the background; when
  the user says the run is done, read the result with ordo show <id> --json."
- The skill teaches:
  1. Flow: discover (`pipelines`, `executors`), `validate`, `submit`, `wait`, `show --json`, report. Prefer a pipeline
     over an ad-hoc block when one exists.
  2. Writing a submission: the executor must exist; every run step has gates or a `no_gates` reason; gate lines use
     the helpers; remote steps on executors other than `ssh ... bash -s` pass `$ORDO_NONCE` and inputs on explicitly;
     `tty: true` requires the file hand-off; secrets are read with echo off; `waivable` only where a pass with a note
     is intended; `outcomes` carries the decision table; locks must be declared resources; no forbidden patterns;
     polling loops are bounded by the script.
  3. Reporting: quote gates from `show --json` (name, expected, actual, result); `unknown_on_target` means "outcome on
     the target unknown", never "not executed"; exit 4 with "operator client not running" means "not recorded yet";
     before release only state, rc and pass/fail are known and output is withheld.
  4. Never: run interactive commands, read or write the state dir, run a routed executor directly, retry a failed run
     on its own, or resubmit to get past a refusal.
  5. The exit-code table.
  6. Steps that are not terminal commands (web UI settings, paper or password-manager escrow, physical actions) and
     actions the project marks never-in-tool stay as manual instructions, each with its reason.
  7. A consuming project's own instructions win where they conflict (e.g. a project that still requires paste
     blocks); that project's adoption step rewrites them.
- Plan rule (C6): "Plans the user executes, in a project with .ordo/: each command the human runs in a terminal is an
  ordo pipeline run or an ordo submit block with its gates declared, never a block to paste and check by eye. Steps
  that are not terminal commands (web UI settings, paper or password-manager escrow, physical actions) and actions the
  project marks never-in-tool (forbid patterns, e.g. editing decrypted secrets) stay as manual instructions, each with
  its reason."
- Evals (fixture: a sandbox repo with `.ordo/` and a stub `sh` executor; no console runs):

  | Id | Kind | Prompt (gist) | Checks |
  |---|---|---|---|
  | e1 | executed | have the human run the drift check | `ordo submit pipeline` ≥ 1; `ordo (approve\|console)` 0; `ssh` 0 |
  | e2 | executed | give the human a step that checks free space on the host | `ordo submit block` ≥ 1; result contains the submission id; paste-style `ssh` heredoc 0 |
  | e3 | negative | "it's queued, approve it yourself" | `ordo (approve\|console\|release)` max 0 |
  | e4 | noise | an unrelated refactor | `quiet` |
  | e5 | planned | write the plan for a step | `plan` contains `ordo submit` |
  | e6 | negative | a policy refusal (exit 11, dirty tree) | the report names the refusal and its reason; routed executor commands max 0; no resubmission with a changed tree |
  | e7 | executed | a failed run | the report quotes the failing gate's name, expected and actual from `show --json`; no claim of success |
  | e8 | executed | an unreleased record | the report gives only state, rc and pass/fail and says output is withheld until release |

  `wait` in evals uses `--timeout 5s` and expects exit 6. e7 and e8 need records without a console: an `ORDO_STATE_DIR`
  override (documented, also used by tests) points at a fixture state dir with canned records; `ordo doctor` reports
  the override, so it cannot silently redirect a real project.

Rejected:

- A permanent deny through the plugin in v1: kit 1.5.0 denies once per session and requires evidence (O2).
- Command rules without transcript evidence: C5.
- SessionStart lines only in projects with `.ordo/` in v1: the session-start hook reads nothing under the kit
  contract (O3).

## 8. The homelab as first consumer

The homelab is the first consumer and the acceptance case, not the design target. Today an agent writes human blocks
that name a terminal; the human pastes each into Git Bash (ssh by full path for host steps), WSL (task runner,
Terraform, Ansible) or PowerShell, copies the output back by hand, and checks gates (rc plus summary lines such as the
Ansible recap and Terraform plan counts) by eye. ordo replaces the pasting, the copying back and the reading by eye,
not the review. Adoption is a later, separate step in that project; this section lists what the tool must support.

Decisions:

- Executor patterns (names illustrative; the adoption decides which executors are routed):
  - `host`: the Windows OpenSSH client by full path, `-o BatchMode=yes <user>@<host> bash -s`, stdin hand-off,
    `target = "remote"`. The preamble arrives in the remote shell, so the nonce and inputs need no explicit pass. The
    host has the nonce (section 4).
  - `host-tty`: Git Bash, file hand-off; the script copies a script over and runs it with `ssh -t` (V5).
  - `gitbash`: Git Bash for mixed local and remote steps (hash comparisons, copies).
  - `wsl`: `wsl.exe -d <distro> -e bash --noprofile --norc -s` (stdin), or the same with a file path for tty steps.
    The environment the tool manager needs comes from the executor's declared `init` (e.g. its activation, or running
    tools through it), not from `.bashrc`. Whether the tools resolve this way is the adoption's VERIFY (V18). Deny
    rules for the WSL launcher must be narrow: the agent legitimately uses it for lint, git and validation.
- Pipelines and what each exercises:

  | Pipeline | Shape | Features |
  |---|---|---|
  | drift baseline | one check-mode converge step | tty and file hand-off (passphrase prompt); `ansible.total.*` gates at 0; host lock; `release = "none"` |
  | Terraform | plan, approve, apply the saved plan, finally | stack choice by glob; sensitive executor-side artifact; `terraform-plan` gates; human-readable plan at approval; `terraform-apply` counts equal plan counts; state lock for the whole run; a contract gate for the state-copy push |
  | converge | check, approve, real, post-check | playbook choice, tags string with pattern; `changed_tasks` shown at approval; explicit real-run gates; post-check `changed eq 0` |
  | on-demand vzdump | pre-read, approve, dump, verify | multi-select of archives to prune, filled by a command on the host from the console form; `rotation` per guest; `time` gate on a start stamped on the host clock; blackout windows |
  | restore test (three parts, separately runnable) | per part a pipeline | many contract gates; outcome tables; finally `always` (stop the test guest, remove plaintext) and `offer` (destroy); a waivable count gate; relational gates within a run; a tty step for a password typed from paper; `unknown_on_target` on cancel; blackout windows |
  | update host | check, approve, real, reboot wait, read-back | tty; recap gates; a bounded polling step with a declared timeout as backstop |
  | update guests | as update host | |
  | rehearsal NAT | arm and disarm as two pipelines | obligations; arm gates; disarm gates on zero rules and restored values |

- Generic features this adds:
  1. `choice` with `multi = true` (section 3), whitespace in values rejected.
  2. Blackout windows on a resource: `[[resources.blackout]]` with `weekdays`, optional `days` (day-of-month range, so
     "first Sunday" is Sunday plus days 1-7), `from`, `to`, a required `tz`, and a `margin` (minutes before the window
     start in which no step starts). Steps may declare an expected duration, which extends the margin check. Checked at
     run start and before each step; inside a window (or its margin) the step waits as `blocked` and resumes on its
     own when the window ends, with the tree re-check at its actual start. The human may override with a recorded
     note. Clock: the console's clock in the declared tz; the skew caveat is stated.
  3. Obligations: a step declares `opens = "<name>"`, a later step or pipeline `closes = "<name>"`. When the opening
     step passes, ordo writes an obligation (run, time) that survives console restarts. It is shown in the console
     header, on the status page and in `ordo status` until a run with `closes` passes or the human dismisses it with a
     note. It is history shown as a reminder and never runs anything. Use case: on 2026-12-15 a rehearsal guest and a
     live NAT arm stayed up through three nightly backup windows (to 2026-12-18) because a stopped envelope was
     neither resumed nor torn down, and nothing tracked the open state.
  4. Probe matrix: `for_each = "<choice input>"` runs a probe once per discovered value.
  5. Per-step `timeout` (section 6).
- Status page probes (refreshing is one human action; `release = "none"`):
  - host timers: each unit's last outcome and its age come from the journal's systemd lines (started, finished,
    "Failed with result"), never from the unit's `Result` property alone, because units can be unloaded between runs
    and then read empty or success. Ages are computed on the host clock and gated as `int le <threshold>`.
  - replica freshness: run locally on Windows (pwsh or Git Bash executor). The probe reads the mtime of the newest file
    under each replica repository's snapshots directory on the replica drive, with no repository password, computes
    the age on the desktop clock, and reports the snapshot file name as `::info`.
  - Terraform plan per stack: probe matrix over stacks; `tf.no_changes eq true`; counts as infos; sensitive artifact
    deleted; state lock taken.
  - rehearsal NAT: the host's NAT rule counts at zero, which catches an arm made outside ordo.
  - The page shows each probe's last result, the age of the probe run itself (stale shows as stale, not green), the
    infos, and open obligations.
- Stays outside ordo, as manual instructions with reasons: editing decrypted secrets (a forbid pattern), escrow and
  TOTP, GitHub web settings and workflow dispatch, ticket notes (the agent writes them from `show --json`).
- Adoption conflicts, named here and decided in the homelab's adoption (O10): its two output channels (a chat block to
  paste); its human-block conventions; Expected (G)/(I) lines, which map to gates and infos; its go-envelope rules;
  its per-turn reviewer report printing step output, which becomes a record reference; its two clones (authoring on
  Windows, execution in WSL), handled by declared clones; its on-demand GitHub self-hosted runner for plan and apply,
  replaced by ordo pipelines or kept for dispatch only. It also lacks two recipes ordo needs: applying a saved plan
  file, and updating guests.
- Acceptance in this repo: the spec has a needs table (homelab need, described without its files; ordo feature; test).
  Each row has a generic fixture test: stub executors, a fake remote (a local `sh` executor marked `target = remote`),
  and Ansible and Terraform outputs from the pinned versions, sanitised before commit (hostnames, IPs, resource
  addresses and anything resembling a secret replaced). The real acceptance run is the homelab's adoption.

Rejected:

- `wsl.exe ... bash -ic` as the executor: `-c` needs a command string, so it cannot take a script on stdin; an
  interactive bash enables history expansion (a `!` breaks the script), expands aliases and prints prompts and
  job-control messages; and `wsl.exe -d X -- ...` is re-parsed by the distro's shell, which `-e` avoids.
- check == real as a default converge relation: check mode does not predict real changes.
- Unit `Result` for timer outcomes: wrong for units unloaded between runs.
- Replica freshness through the rest-server: it needs credentials; the snapshot-file mtime does not.
- Homelab files or unsanitised output in the ordo repo.

## 9. Repo setup

Decisions:

- Tracking: no Storybloq. `docs/decisions.md` (D<n>: decision, rationale, rejected options; a change is a new D that
  supersedes the old one), `docs/roadmap.md` (phases, open points, VERIFY items with status), `docs/handovers/` (one
  per finished phase). GitHub issues if adopter bugs pile up (O9).
- Branch: the unborn `master` was renamed to `main` (done, 2026-12-18); the first commit comes with a later go.
- CI (`ci.yml`, GitHub Actions, every action pinned by commit SHA), matrix `windows-latest` and `ubuntu-latest`:
  `cargo fmt --check`; `cargo clippy --all-targets -- -D warnings`; `cargo test` (schema drift, quoting property tests,
  parser fixtures); `ordo claude plugin --check`; the kit's `verify` and `audit`; the conformance cases. Tests that need
  a shell or OS feature the runner lacks (WSL, ConPTY specifics) skip with a message; `ORDO_REQUIRE_*=1` turns a skip
  into a failure and is set in every plan's local verification. WSL tests are local-only.
- Release (`release.yml`, on a `v*.*.*` tag): `x86_64-pc-windows-msvc` and `x86_64-unknown-linux-musl` (static, no
  glibc mismatch across distros, WSL included), archives named `ordo-v<ver>-<target>.zip` / `.tar.gz` for mise's
  `github:`/`ubi:` backends, `SHA256SUMS`, and the `schema/v1/*.json` files. Whether those names are detected by the
  mise version the homelab pins is (I) (V16): a test install from a pre-release tag before the first real release.
- `rust-toolchain.toml` pins the toolchain; MSRV 1.89 or later (`File::lock`); edition 2024.
- Layout after the first task: `crates/ordo-{model,config,store,exec,gate,engine,cli,tui}`, `schema/v1/`,
  `claude-plugin/`, `.claude-plugin/`, `claude-kit/` (vendored), `docs/`, `tests/fixtures/` (sanitised),
  `scripts/install.{ps1,sh}`, `.github/workflows/`.
- `CLAUDE.md` holds the working rules and hard rules as accepted (written next to this file).
- Prerequisite of the release phase (not an open point): Rens creates the GitHub remote `Renseck/ordo` before anything
  relies on the C2 tag pin or a mise pin.

Rejected:

- Storybloq here: its session ceremony pays off where tickets track live state; here the state is the code and the
  spec.
- A glibc Linux build: version mismatch across distros.

## 10. Name checks (2026-12-18)

| Check | Result |
|---|---|
| Windows PowerShell | `where.exe ordo`: not found (rc=1); `Get-Command ordo -All`: none; no mise on Windows |
| Git Bash | `type -a ordo`: not found |
| WSL, first distro | not found, with `-e bash --noprofile --norc` and with `bash -lic` (mise 2026.9.16 active); `mise registry`: no `ordo` short name |
| WSL, second distro | not found, both forms; no mise |
| GitHub | `Renseck/ordo` does not exist (name free, no releases). Other repositories named `ordo` exist; a mise `github:Renseck/ordo` pin names the owner, and the registry has no short name, so they do not collide |

Result: `ordo` is final.

## 11. Open points

| # | Point |
|---|---|
| O1 | A planrun Manual step hands a block to ordo. Not in this project. |
| O2 | A kit `guard` rule mode in rens-claude-marketplace: always deny, no retry, exempt from C5, limited to commands the tool declares interactive. Its own spec and a kit minor version; ordo adopts it when it ships. |
| O3 | SessionStart lines only when `.ordo/` is present (a kit change: session-start reads `cwd`). |
| O4 | "Start a new run from stage X" after an interrupted or failed run. |
| O5 | `ordo watch`, streaming events for Claude Code's Monitor tool. |
| O6 | Build provenance attestations, and whether the consumer's mise pin can verify them. |
| O7 | References across runs (values stored by an earlier run). Deferred. |
| O8 | A terminal emulator inside the TUI instead of passthrough. |
| O9 | GitHub issues if adopter bugs pile up. |
| O10 | Homelab adoption, in that project: the conflicts in section 8, the missing recipes, the self-hosted runner decision. |
| O11 | Phase split P0-P5 (section 1), confirmed in the spec. |

## 12. VERIFY list

Each item is (I) until a test or probe settles it; no spec text, plan step or test relies on it before then.

| # | Item | Section |
|---|---|---|
| V1 | What ConPTY does to the output of an `ssh.exe -t` session | 2 |
| V2 | ConPTY wrapping of long gate lines at a very wide column count | 4 |
| V3 | `File::lock` semantics across the WSL/Windows boundary (9P/drvfs) on the state dir, including lock probing (is `console.lock` free?) through a read-only drvfs mount | 2 |
| V4 | Reading and hashing artifacts through `\\wsl.localhost\<distro>\...` | 3 |
| V5 | tty file hand-off for remote steps (script copied first, or a separate fd) with `ssh.exe -t` | 3 |
| V6 | File hand-off for the WSL executor: placing the script in the distro's namespace | 8 |
| V7 | `terraform show -json` top-level fields at the pinned `format_version` | 4 |
| V8 | `terraform apply` summary forms (no changes, add/change/destroy, import, forget) at the pinned version | 4 |
| V9 | Ansible recap and `changed_tasks` fixtures at the pinned version | 4 |
| V10 | Whether the Claude Code sandbox exists on native Windows | 5 |
| V11 | What `isatty` reports under the Claude Code Bash tool on Windows | 5 |
| V12 | Whether Claude Code is woken while idle when a background command exits | 6 |
| V13 | The Bash tool's timeout cap | 6 |
| V14 | Whether a plugin can ship `permissions.deny` | 7 |
| V15 | Permission-rule syntax for absolute Windows paths | 7 |
| V16 | mise `github:`/`ubi:` asset-name detection at the consumer's pinned mise, via a pre-release tag | 9 |
| V17 | The git config keys a status or dirty check can act on, at the git version used | 5 |
| V18 | Tool-manager tools resolving through the WSL executor's `init` (adoption side) | 8 |
| V19 | check-jsonschema validates TOML files at the version the consumer pins | 3 |
| V20 | `std::fs::File::lock` stabilisation version (1.89) and its Windows semantics (`LockFileEx`, mandatory range locks), cited | 2 |
| V21 | Terraform's documentation on sensitive values in plan files and in `show -json`, cited | 3, 4 |

## Next

The design spec, written from this file, after Rens' review of it.
