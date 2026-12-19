<!-- planrun-generate v1 format=assay planrun=0.4.3 base=ae5120308e0936ccc6d083f93802f92b1f36dd0c head=9f5c162cb0984f6eee1744373c8b39c32437f9bb prose=444478dc583cad510af07436604c446c545ade0333ed19f9d79129ec4bb4bebd tasks=1fda290ef4bb,7bd1b55faae5,9ce2cf3b6eb3,14e332853831,e69121c2ea95,53481756a5a7,c60ab08f19d7,0954b9b399d4,aee557f8d594,4a9d8ba2df97,02331c35592d,b5bec25e41b3,74d6f03ab63a,f271ca216626,9caedf8a4310,d336dc562dbb,14b06049a0db,1ef5e024378e,a8dd0a3c2721,d28ab64f04a6 verified=yes reused=0 sha256=24834b08cb013e4921ddf199d8d57a54b0342e030fe7cd694c0a715f5c017c20 -->
# ordo P1a: pipelines end to end

**Goal:** Build ordo's P1a: pipelines defined in the consuming repo run in the operator client with stages, approve steps, waivers, finally steps, per-step preambles with `::set` values, references over the run, execution trees with HEAD equality and re-checks, and the agent commands and records for multi-step runs, including the fixes of the P1a review (D64-D75, F1-F7).

**Spec:** `docs/superpowers/specs/2026-12-19-ordo-design.md`, amended by P1-T1 (D28-D55, D57-D75; D60 as amended in
the P1a review). Decisions with reasons are cited as D<n>; VERIFY items and open points are in `docs/roadmap.md`.

**Shell and environment:** PowerShell 7 on Windows, from the root of the ordo repository at `ae51203` (clean), with
the same tools as P0: rustup (toolchain `1.100.1` with rustfmt, clippy and the `x86_64-unknown-linux-musl` target from
`rust-toolchain.toml`), Git for Windows (`usr\bin\bash.exe`, `sh.exe`), `pwsh` 7 and Windows PowerShell 5.1. No new
crate: every build uses `--locked`.

**Where:** on `main` at `ae51203`; the plan's commits land on main and are pushed after the tree and commit checks.

**The gate** of every task is fmt, clippy with warnings as errors (Windows and the musl target), and the tests, with
`ORDO_REQUIRE_SHELLS=1` so a missing shell fails instead of skipping.

**Not checked locally:** the Linux tests run in CI only (`.github/workflows/ci.yml`): the namespace git tests
(`the_namespace_check_copies_and_removes_its_index_through_fixed_argvs`,
`a_namespace_check_finds_the_user_s_global_only_filter`), `siginfo_is_128_bytes` and
`a_read_only_dir_probes_read_only`, plus the Unix variants of every P1a test. All P1a tests ran on Windows.

**Open after this plan (P1b):** the Terraform and Ansible fixtures (sanitised, kept outside the repository until P1b's
parser tasks commit them; V7 and V9 are settled on them there); artifacts, parsers, obligations, multi choices and choices commands (refused at load
until then); V8's "forgotten" apply count, which Terraform 1.16.4 does not
print (a parser error until a fixture shows it).

## Stated decisions made while building

1. D60 as amended in the P1a review (option C): there is no byte rule. Line-ending-only differences follow `git diff HEAD`. The probe on Windows (git 2.52.0.windows.1) showed option A's index comparison differing from `git status --porcelain` in all four line-ending cases, so A was not implemented. Under `core.autocrlf=input` a CRLF file therefore runs with bytes that differ from the commit; spec 9.6 documents it.
2. D64-D75 are as accepted in the P1a review: `{{` allowed in scripts (D64), a forbid match in a pipeline is exit 11 (D65), a cancel during finally offers the remaining finally steps (D66), `did not set it` (D67), `trees[].gitlinks` (D68), lock names checked at prepare (D69), `next` = `finally <step>` (D70), withholding of pipeline text and resolved operands (D71), process-only record fields optional (D72), `--context` (D73), lints prefixed (D74), and a declined input form (D75).
3. F1: a gate's resolved operand goes through the redaction rules like its actual value; references to earlier gates resolve from the unredacted values held in memory, never from the record.
4. F2: a `::set` value with CR or NUL is never exported (warning `var-not-exported`); a fill error at step start fails that step (`preamble-failed`, not spawned) and the run goes on to its finally steps. An unassigned slot also clears its variable (`unset` in bash and sh, `Remove-Item Env:` in pwsh).
5. F3: `step-started` is written before the spawn; if it cannot be written the step is not spawned and fails with `journal-failed`. F4: a timeout that does not parse at run time is an internal error, never `none`. F5: `core.ignoreStat` is read with `--type=bool`. F7: a queued block or start request that is not valid UTF-8 is `invalid` (exit 10).
6. Approve steps re-hash `out.raw` before showing it: an output that changed or cannot be read shows `output changed or unreadable since the step ran`, no text, and the prompt accepts only `n` or Ctrl-C.
7. D66 keeps the run's first result: a cancel during the finally phase of a run that had already failed leaves the run `failed` (exit 1); the cancelled finally step reads `cancelled`, a declined or interrupted offer reads `skipped`. Spec 11.4 states it.
8. P1-T8 also fixes a P0 bug: with two failed waivable gates the block driver asked only for the first, and the run ended `failed` with reason `engine`. Every failed waivable gate is now asked in turn.
9. P1-T20 brings `docs/decisions.md` up to D75 (D56 recorded as withdrawn, D60 as amended to option C) and updates the roadmap: P1a, V4, V17 (Windows settled, Linux open), V21, V25, V33 (no trigger), V34 settled, V8's forgotten form open, O15 and O16.

## How this plan was verified

Generated by `planrun generate` 0.4.3 from `ae5120308e..9f5c162cb0` of the scratch clone. Every task ran once, unattended, in a worktree at the base (`--auto read,build,modify`), and each task's files after the run are the blobs of its commit; the Files list records them, and the commit gate checks them. DevReady calls were classed with DevReady 1.28.0's effects file.

## Tasks

### P1-T1: docs for P1: spec amendment, reporting to the reviewer

**Goal:** The spec amendment for P1 (D28-D75, sections 21 and 22) and the reviewer reporting rule.

**Files**

- Modify `.gitignore` (blob `e07759e38a8f28c6fec44477ae8bf8239e3fdabc`)
- Modify `CLAUDE.md` (blob `aa0ff231fbd9ad2546fca21a5128051cbf9b1f70`)
- Modify `docs/superpowers/specs/2026-12-19-ordo-design.md` (blob `e1616f8d59f9b456dff1af06b66d11ca8ff21fd2`)

**Step 1 — write the files**

File `.gitignore` (full contents):

```text
/target
/response.md
```

File `CLAUDE.md` (full contents):

```markdown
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
```

File `docs/superpowers/specs/2026-12-19-ordo-design.md` (exact diff; save the block as `$env:TEMP\p1-t1-1.patch`, outside the repository, then apply it):

````diff
diff --git a/docs/superpowers/specs/2026-12-19-ordo-design.md b/docs/superpowers/specs/2026-12-19-ordo-design.md
index 5859691..e1616f8 100644
--- a/docs/superpowers/specs/2026-12-19-ordo-design.md
+++ b/docs/superpowers/specs/2026-12-19-ordo-design.md
@@ -4,6 +4,9 @@ Date: 2026-12-19. Status: draft for Rens' review. Source: `docs/brainstorm.md` (
 makes them precise and resolves the syntax it left open). Items tagged (I) rest on behaviour not yet verified; each
 carries its VERIFY number (section 22). No plan step or test may rely on an (I) item before its VERIFY is settled.
 
+Amended for P1 (2026-12-19): D28-D55 and D57-D63 as decided in the P1 review (D56 withdrawn), D60 amended and
+D64-D75 added in the P1a review; their texts are in the sections they change and in `docs/decisions.md`.
+
 Terms: MUST and MUST NOT are requirements; "refuses" means the command exits with the stated code and changes nothing.
 
 ## 1. Purpose, scope, priorities
@@ -89,8 +92,9 @@ console mode), libc (process groups), globset (globs), semver (`min_ordo`), cros
 for passthrough in line mode, P0; ratatui uses it in P2); P2: ratatui; dev: insta, proptest.
 
 - Globs (`dirty_ignore`, `choices.glob`, `pipelines`): globset syntax: `*` (within a path segment), `**` (any number
-  of segments), `?`, character classes `[...]`; paths use `/` as separator on every OS; matching is case-insensitive
-  on Windows and case-sensitive on Linux.
+  of segments), `?`, character classes `[...]`; paths use `/` as separator on every OS. Against the working tree,
+  matching is case-insensitive on Windows and case-sensitive on Linux. Against git tree paths at the policy ref
+  (`pipelines`, `choices.glob`), matching is case-sensitive on every OS (D32).
 - `min_ordo`: semver 2.0 versions, compared by semver precedence.
 - Resource-lock and obligation name patterns (`*` = `[A-Za-z0-9._-]+`) keep their own small matcher; they are not
   globs.
@@ -230,7 +234,8 @@ locks = ["host:main"]              # optional; taken by every step on this execu
 argv_prefix = ["..."]              # optional: runs a fixed argv in the executor's namespace without a shell
 workdir = '<path in the executor namespace>'   # optional: the execution tree
 git = "git"                        # required when workdir is set: git program in the executor namespace
-check = ["..."]                    # optional fixed argv, run through argv_prefix at console start
+check = ["..."]                    # optional fixed argv, run through argv_prefix at operator-client start
+check_timeout = "30s"              # required when check is set (D34); grammar <int>(s|m|h)
 init = '''...'''                   # optional snippet in the executor's dialect, part of the preamble
 
 [executors.<name>.file]            # required when handoff = "file"
@@ -267,6 +272,16 @@ Rules:
 - `check` runs only from a project config that passed the definitions policy (section 14.2); otherwise no check runs
   and the executor shows as unverified. Without `check`, ordo verifies only that `program` resolves. The result goes
   into each run's record as part of the executor snapshot.
+- Passing the definitions policy (D33) means: `policy.definitions.ref` is set, and the project config and the
+  pipeline were read as blobs of the commit it resolved to. Definitions from the working tree never pass: their
+  executors show as unverified, and a pipeline with a `choices.command` input is refused at start (exit 11, reason
+  `policy-definitions`); `ordo pipelines` marks it "needs definitions ref".
+- Executor check (D34, O14): at each operator-client start (`ordo approve`, `ordo start`), for every executor with
+  `check`, ordo runs the argv through `argv_prefix`, without preamble and `init`, bounded by `check_timeout`
+  (required when `check` is set; a missing one is a load error). rc 0 passes. The rc and the output, redacted before
+  anything reaches disk, go into the executor snapshot (`verified`, `check: "passed" | "failed" | "none"`). A failed
+  check (rc not 0, timeout, spawn error) refuses every run on that executor when it is taken, blocks included: the
+  run ends `rejected`, reason `policy-executor-check`, exit 11.
 - `tty = true` steps require `handoff = "file"`. For a remote tty step, the script reaches the remote side by being
   copied first or through a file descriptor other than stdin (I) (V5).
 - `init` is the place for a tool manager's environment (its activation, or running tools through it), instead of
@@ -285,7 +300,7 @@ resource = "host:*"                # pattern
 weekdays = ["Sun"]                 # Mon..Sun; at least one of weekdays/days
 days = "1-7"                       # optional day-of-month range
 from = "13:00"
-to = "14:00"                       # to <= from means the window crosses midnight
+to = "14:00"                       # to < from: the window crosses midnight; to = from is a load error (D49)
 tz = "Europe/Amsterdam"            # IANA name, required
 margin_minutes = 5                 # required; no step starts within this many minutes before `from`
 ```
@@ -352,6 +367,27 @@ not use a reserved parser prefix (`ansible.`, `tf.`, `tf_apply.`); every run ste
 blocks at submit); multi-choice values contain no whitespace (checked when choices are discovered); `::set` variable
 names do not collide after mangling (section 8.2).
 
+Pipeline checks (P1):
+
+- Paths (D32): `pipelines` globs and every `file =` path lie under `.ordo/`. Every path in a definition (`file`,
+  `produces[].path`) is relative, uses `/`, and has no empty, `.` or `..` segment and no `\`.
+- Declared vars (D38): the mangled `ORDO_VAR_<STEP>_<NAME>` of every declared `sets` name of every step is unique
+  across the pipeline (for example step `a-b` with var `c` and step `a` with var `b.c` both mangle to
+  `ORDO_VAR_A_B_C`: a load error). Blocks have no `sets`.
+- References (D39): `${inputs.<n>}` names an input; `${steps.<id>....}` names an earlier main step (a finally step
+  may name any main step); `gates.<n>` is declared on that step; `vars.<n>` is in that step's `sets`; `parsed.<n>`
+  belongs to a parser declared on that step (the exact `tf.*` and `tf_apply.*` names of section 10.7, or the
+  `ansible.<host>.<counter>`, `ansible.total.<counter>`, `ansible.hosts`, `ansible.changed_tasks` shapes);
+  `self.vars.<n>` is in the step's own `sets`. Any other reference is a load error.
+- Approve steps: every `show` entry names an earlier run step (D29).
+- Parser gate names follow section 10.7 (D40).
+- Blackouts: `to` differs from `from` (D49).
+- `check_timeout` is present when `check` is (D34).
+- One invalid pipeline file refuses the whole config (exit 10), and with it every command that loads the config,
+  `submit block` included; there are no partial configs (D51).
+- A forbid pattern that matches a pipeline's script is a policy refusal (D65): every command that loads the config
+  exits 11, not 10.
+
 ## 7. Pipelines and submissions
 
 ### 7.1 Pipeline file
@@ -369,7 +405,7 @@ for_each = "stack"                 # probe only: run once per discovered value o
 [inputs.stack]
 type = "choice"
 choices.glob = "terraform/*/"      # relative to the definitions tree; value = basename
-# choices.command = { executor = "host", file = ".ordo/scripts/list.sh" }   # one value per output line
+# choices.command = { executor = "host", file = ".ordo/scripts/list.sh", timeout = "1m" }   # one value per output line; timeout required (D36)
 multi = false
 
 [inputs.tags]
@@ -393,11 +429,13 @@ id = "plan"
   opens = ""                                 # optional obligation name (display templating allowed)
   closes = ""                                # optional
   no_gates = ""                              # reason, when the step has no gates and no parsers
+  sets = []                                  # declared ::set names (D38); exported to later steps
   gates = [{ name = "plan_written", eq = "1" }]          # contract gates
     [[stages.steps.parsers]]
     parser = "terraform-plan"
     artifact = "plan"
     script = '''terraform show -json "$ORDO_ARTIFACT_PLAN"'''   # or: file = ".ordo/scripts/tf-show.sh"
+    timeout = "5m"                           # optional, no default (D45)
     gates = [
       { name = "tf.destroy", int = { eq = 0 } },
       { name = "tf.replace", int = { eq = 0 }, waivable = true },
@@ -441,10 +479,17 @@ Rules:
 - Stages run in order; steps within a stage run in order. No parallel steps in v1.
 - A `probe` pipeline has no `approve` steps and requires `stale_after` (a duration, section 16). Its `release`
   defaults to the project default like any pipeline; probes usually set `release = "none"`.
+- Probes in P1 (D52): probe pipelines are parsed and validated in full; `ordo start` and `ordo approve` refuse
+  `kind = "probe"` until P3 (exit 10, "probes run from the console's refresh (P3)").
+- No input has a default; every input is required (D35).
 - `{{ inputs.<n> }}` and `{{ run.id }}` are allowed only in `title`, `locks`, `opens`, `closes` and display strings.
-  Anywhere else `{{` is a load error.
-- `file` paths are relative to the definitions tree and read as blobs at the policy ref with the definitions; the
-  script text becomes part of the approved text.
+  Anywhere else `{{` is a load error, except in a step's `script` (D64): scripts legitimately contain `{{` (Go
+  templates, `docker --format`, Jinja), and inline scripts are treated like script files, which are never scanned.
+- `file` paths are relative to the definitions tree, lie under `.ordo/`, and are read as blobs at the policy ref
+  with the definitions (D32); the script text becomes part of the approved text. Without a ref they are read from
+  the working tree. Every blob read is recorded with its id.
+- `pipelines` globs (D32) are matched against the git tree paths of the resolved commit (`ls-tree`),
+  case-sensitively on every OS; without a ref, against the working tree with the OS rule of section 3.
 
 ### 7.2 Gate syntax (one form everywhere)
 
@@ -484,6 +529,10 @@ A block has exactly one run step and no artifacts, parsers referencing artifacts
 no artifact (`ansible-recap`, `terraform-apply`) are allowed in a `parsers` array with the same shape as in
 pipelines.
 
+`::set` in a block (D38) keeps P0's behaviour exactly: blocks have no `sets`; every `::set` line is recorded as a
+var; `${self.vars.<n>}` resolves when exactly one `::set` line named `<n>` exists, and is unresolved (the gate
+fails, reason `unresolved-reference`) when there is none or more than one; a value with CR or NUL fails the step.
+
 ### 7.4 Pipeline start request
 
 ```json
@@ -493,6 +542,19 @@ pipelines.
 
 The human still approves the definition plus inputs (section 11.1).
 
+Inputs in a start request (D35):
+
+- `inputs` may omit inputs. Inputs the agent gives are fixed: shown in the approval document, not editable; the human
+  approves or declines. Missing inputs are filled in the operator client's input form at take time.
+- `ordo submit pipeline` validates what it can at submit (input names, types, string `pattern`, glob choices) and
+  refuses with exit 10 otherwise. A value for a `choices.command` input is validated at take time against the
+  command's output; a value not found ends the run `rejected`, reason `invalid`, exit 10.
+- On the command line, `--input k=v` gives one value; a multi choice repeats it (`--input prune=a --input prune=b`).
+- `ordo submit pipeline --context <text>` (D73) sets the request's `context`; `submitted_by` is not set from the
+  command line.
+- In the input form, an empty answer, Ctrl-C or end of input ends the run `rejected`, reason `declined`, exit 5; the
+  run record exists (D75). `ordo start` behaves the same.
+
 ### 7.5 Inputs
 
 | Type | Value | Rules |
@@ -503,6 +565,24 @@ The human still approves the definition plus inputs (section 11.1).
 | `bool` | `true`/`false` | rendered `true`/`false` |
 | `int` | i64 | decimal |
 
+- `choices.glob` (D32): with a ref, matched against the git tree paths of the resolved commit (`ls-tree` limited to
+  the glob's literal prefix), case-sensitively on every OS; without a ref, against the working tree with the OS rule
+  of section 3. A pattern ending in `/` matches directories (tree entries) only; any other pattern matches files
+  (blobs) only. The values are part of the approval document.
+- Multi values (D37): sorted by byte order; a duplicate is refused (exit 10); the empty set is allowed and renders
+  as the empty string. The preamble, `{{ inputs.<n> }}` and `${inputs.<n>}` use this same space-separated form.
+- `choices.command` (D36), in the operator client's input form only:
+  - the form shows the executor and the script text and asks `run choices command for <input>? [y/N]`; `y` is
+    recorded as approval `choices:<input>`;
+  - preamble: the helpers, `init` and `ORDO_RUN_ID`; no inputs, no gates;
+  - the executor's locks are tried, not waited for; a busy lock refuses the form, naming the lock;
+  - `timeout` is required; rc must be 0; empty lines are skipped; a duplicate value is an error; any error ends
+    the form and the run is `rejected`, reason `invalid`, exit 10;
+  - its output is redacted before it is recorded; its hand-off file is removed on every exit path, crash recovery
+    included;
+  - the run is created when the request is taken, so the command's rc, output and values are recorded in it even
+    when the run is declined; the values go into the approval document.
+
 ## 8. Preamble, quoting, hand-off
 
 ### 8.1 Preamble content and order
@@ -524,6 +604,27 @@ For pipelines, the human approves the definition plus inputs at run start. Pream
 values (artifact paths, `::set` values) and are generated at step start. `::set` values are data, quoted for the
 dialect, never spliced into the script. Each step's final step text is recorded verbatim.
 
+Static and run-time parts (D28):
+
+- The run's approval document carries, per step, the static step text: the assignments known at approval
+  (`ORDO_RUN_ID`, `ORDO_STEP_ID`, `ORDO_ARTIFACTS`, `ORDO_ARTIFACT_<NAME>`, `ORDO_INPUT_<NAME>`), the helpers,
+  `init`, the separator and the script, with one placeholder line per run-time assignment (`ORDO_NONCE` and each
+  declared `ORDO_VAR_<STEP>_<NAME>`) that names the variable and carries no value.
+- At step start ordo fills only those placeholder lines, with values quoted for the dialect, into the in-memory
+  static text. Nothing else of the approved text changes. The final text is recorded verbatim.
+- The nonce is made at step start.
+- A placeholder whose source step never ran (a finally step, or a recovery run after an early stop) is not assigned:
+  its line becomes the comment `# ORDO_VAR_<STEP>_<NAME>: step <id> did not run`, the record says so, and a gate
+  referencing it fails with reason `unresolved-reference`. There is no implicit empty value.
+- A source step that ran but did not set the name exactly once (D67): the comment is
+  `# ORDO_VAR_<STEP>_<NAME>: step <id> did not set it`. Only names a step set exactly once are exported, and never a
+  value containing CR or NUL (that value fails its own step, section 10.1, and is not exported).
+- After either comment the line clears the variable, so no value inherited from the environment can stand in for it:
+  `unset ORDO_VAR_<STEP>_<NAME>` (bash, sh) or `Remove-Item Env:ORDO_VAR_<STEP>_<NAME> -ErrorAction Ignore` (pwsh).
+  Each unassigned slot is recorded as the step warning `var-unassigned`.
+- A fill or quoting error at step start fails that step before anything is spawned (outcome `failed`, reason
+  `preamble-failed`); the run goes on as after any failed step (finally steps included). It never aborts the run.
+
 ### 8.2 Names and quoting
 
 - `<NAME>` is the input or variable name upper-cased with every character outside `[A-Z0-9]` replaced by `_`;
@@ -659,7 +760,8 @@ Cursor addressing across lines is not resolved. The normaliser version is record
   the process group and is not killed; on Windows the job allows no breakaway. Processes a step starts on a remote
   host through its executor are unaffected.
 - Timeout (`timeout`, no default): on expiry kill, outcome `failed` (local) or `unknown_on_target` (remote). A
-  polling script bounds its own loop; the timeout is the backstop above it.
+  polling script bounds its own loop; the timeout is the backstop above it. A timeout that does not parse at run time
+  (the load checks refuse it first) is an internal error, never "no timeout".
 
 ### 9.6 Hardened git module
 
@@ -679,11 +781,14 @@ Every git invocation by ordo goes through one function that builds the argv and
 - config levels: **system and repository (local, worktree) config apply; global config does not**, by
   `GIT_CONFIG_GLOBAL`, not by relying on HOME (on Windows git derives a home from `USERPROFILE`). System config
   matters: Git for Windows sets `core.autocrlf` there;
-- commands: `rev-parse HEAD`, `cat-file blob <ref>:<path>`, `ls-tree -r <ref> .ordo`,
+- commands: `rev-parse HEAD`, `rev-parse --verify --end-of-options <ref>^{commit}`, `cat-file blob <commit>:<path>`,
+  `ls-tree -r -z <commit> -- .ordo` (pipeline files and scripts, D32), `ls-tree -r -t -z <commit> -- <prefix>`
+  (`choices.glob`, limited to the glob's literal prefix; `-t` lists directories, D32),
   `diff --name-only -z --no-ext-diff --no-textconv --ignore-submodules=all HEAD --` on a private copy of the index
   (dirty, tracked; names, so `dirty_ignore` applies), `ls-files --others --exclude-standard -z --full-name` (dirty,
   untracked), `config --show-scope --null --get-regexp '^filter\.'` at every level, and `check-attr -z --stdin filter`
-  over `ls-files -z --full-name` (filter detection). Paths are repo-relative. In an executor namespace
+  over `ls-files -z --full-name` (filter detection), `config --type=bool --get-all core.ignoreStat` and
+  `config --get-all core.checkStat` (D63), and `ls-files -s -z` (gitlinks, mode 160000, for the approval view, D61). Paths are repo-relative. In an executor namespace
   `core.hooksPath` is `/dev/null`, and the index copy is made with `mktemp` and `cp` and removed with `rm`, each a
   fixed argv through `argv_prefix`;
 - the git module never invokes `status`, `update-index` or any command that writes the index or the working tree;
@@ -699,7 +804,8 @@ Dirty-check requirements:
 3. A clean tree reports clean under the repo's line-ending settings (`core.autocrlf` from system or repo config,
    `.gitattributes`).
 4. The check agrees with the user's own `git status --porcelain` on a clean and on a modified tree, given the config
-   levels above (V26).
+   levels above (V26), except for line-ending-only differences, which follow `git diff HEAD` (D60), and for the keys
+   of D62.
 5. Filter detection reads every config level that would apply to the user's own git, not only `--local`. For every
    filter driver referenced through `.gitattributes` by a tracked path:
    - defined at system or repo level and not listed in `policy.git.allowed_filters`: refuse (exit 11), naming it;
@@ -709,8 +815,41 @@ Dirty-check requirements:
    - listed in `allowed_filters`: the check runs it; the record lists the filters that ran;
    - defined at no level: git runs no filter for it; the record lists it in `trees[].filters_undefined` instead of
      skipping it silently.
-6. Which further config keys a dirty check can act on at the git version used is settled by V17; until then the list
-   above is the minimum (I) (V17).
+6. Which further config keys a dirty check can act on at the git version used is settled by V17: settled for
+   Windows (git 2.52.0.windows.1, 2026-12-19); the Linux cases stay open until the CI tests run them. Results:
+   - agree with `git status --porcelain`: `core.autocrlf` false, `core.filemode`, `core.symlinks` false,
+     `core.ignorecase` true, `core.trustctime`, `core.untrackedCache`, `core.excludesFile` (repo, `--worktree`,
+     `include.path`, `includeIf`), `core.attributesFile`, `index.version` 4, `index.skipHash`, sparse checkout (cone,
+     sparse index), non-ASCII names, and the default global ignore and attributes files
+     (`$HOME/.config/git/{ignore,attributes}`), which git reads even with `GIT_CONFIG_GLOBAL` set to an empty file;
+   - line endings (`core.autocrlf` true or input set after checkout, `core.eol` with `text=auto`, `core.safecrlf` with
+     mixed endings): `git diff HEAD` reads clean where status shows ` M`; ordo follows `git diff HEAD` (D60);
+   - submodules (`diff.ignoreSubmodules`): not pinned (D61);
+   - `status.showUntrackedFiles`, and `core.ignorecase` false on a case-insensitive filesystem: ordo's rule applies
+     (D62): untracked non-ignored files count, and a case-only rename reads dirty;
+   - `core.ignoreStat` true and `core.checkStat` minimal hide edits from both sides: refused (D63);
+   - not probed: `core.fsmonitor` (ordo forces it off), `core.precomposeUnicode` (macOS), `safe.directory` (needs a
+     repo owned by another user).
+
+Line endings (D60, amended in the P1a review). ordo has no byte rule: a line-ending-only difference follows
+`git diff HEAD` on the private index copy, which reads it clean. Probe (2026-12-19, git 2.52.0.windows.1, system
+`core.autocrlf=true`, `target/p1-probes/d-a.sh`): option A of the review (a stat-dirty candidate counts as dirty when
+its clean-filtered hash, `hash-object --path`, differs from its index blob) gave the same paths as `git status
+--porcelain` in the two P0 set-ups and differed in all four line-ending cases of V17 (`core.autocrlf` true or input
+set after checkout with a CRLF rewrite, `core.eol=crlf` with `text=auto`, `core.safecrlf` with mixed endings): status
+showed ` M`, option A and `git diff HEAD` read clean. So option C holds: a tree whose only differences are line
+endings reads clean. Known consequence: with `core.autocrlf=input` set after checkout, a CRLF worktree file reads
+clean although checkout would write LF; the step runs the worktree bytes, which differ from the committed ones by
+their line endings.
+
+Keys that hide edits (D63). `core.ignoreStat` true or `core.checkStat` minimal at any applying level is refused like
+`core.splitIndex`: reason `dirty-check-failed`, with a message naming the key. `core.ignoreStat` is read as a boolean
+(`config --type=bool --get-all`), so every spelling git takes as true counts (`yes`, `on`, `1`, `2`); a value git
+cannot read as a boolean is `dirty-check-failed` as well.
+
+Status-only keys (D62). `status.showUntrackedFiles` does not apply: the check counts every untracked non-ignored file
+(section 14.2.4). With `core.ignorecase` false on a case-insensitive filesystem, a case-only rename reads dirty on
+both sides with different path lists; ordo's list is recorded.
 
 Private index copy (D16, V26). `git diff HEAD` refreshes stale stat information and rewrites the index (observed with
 git 2.52.0.windows.1 and git 2.43.0, also with `GIT_OPTIONAL_LOCKS=0`). The tracked-file check therefore runs with
@@ -758,6 +897,26 @@ At step end:
 A step with a failed gate stops the run at that step (waiver offer: section 10.6). `::info` values are recorded and
 shown. `::set` values become available to later steps (section 8.1) and references.
 
+Order at step end (D42), after the step's process ended:
+
+1. rc is compared and recorded.
+2. Only if rc matched: the produced artifacts are hashed (section 11.8). A missing or non-regular file fails the
+   step, reason `artifact-missing`; this is not waivable.
+3. Parsers in declaration order. A scriptless parser (`ansible-recap`, `terraform-apply`) runs whether or not rc
+   matched, on the output already in memory, and its gates are recorded. A parser with a script (`terraform-plan`)
+   runs only if rc matched and step 2 passed. A parser that does not run for either reason fails each of its gates
+   with reason `parser-not-run`, which is not waivable.
+4. Contract gates are always evaluated (rule 5 above), after references are resolved.
+5. The waiver stop (section 10.6), when the only failures are waivable.
+
+`waived` counts as passed for consumers of the step's artifacts and for `opens`/`closes`.
+
+`::set` in pipelines (D38): a step declares the names it sets (`sets`). A declared name that is missing at step end
+fails the step (reason `set-missing`); a declared name set more than once fails it (`set-duplicate`); an
+undeclared `::set` is a warning (`undeclared-set`), is recorded and is not exported. Only declared names are
+exported to later preambles and resolve as `steps.<id>.vars.<n>` and `self.vars.<n>`. Blocks keep P0's behaviour
+(section 7.3).
+
 ### 10.3 Comparators
 
 | Comparator | Value parsed as | Operand forms |
@@ -786,7 +945,7 @@ recorded.
 | Reference | Value |
 |---|---|
 | `inputs.<n>` | the input value (a multi choice as its space-separated form) |
-| `steps.<id>.gates.<n>` | the recorded actual value of a gate of an earlier step |
+| `steps.<id>.gates.<n>` | the actual value of a gate of an earlier step (the record holds it redacted) |
 | `steps.<id>.parsed.<n>` | any value a parser of an earlier step exposed (gated or not) |
 | `steps.<id>.vars.<n>` | a `::set` value of an earlier step |
 | `steps.<id>.rc` | an earlier step's rc |
@@ -796,7 +955,9 @@ recorded.
 - An unresolved reference fails the gate; it is never empty.
 - A referenced gate that was waived yields its recorded actual value, and the referencing gate's record carries
   `input_waived: true`. A run never continues past an unwaived failure, so no reference resolves to a failing value.
-- The record keeps the declared and the resolved operand.
+- The record keeps the declared and the resolved operand. The resolved operand goes through the redaction rules like
+  the actual value; references resolve from the actual values the operator client keeps in memory, never from the
+  redacted record.
 - Clock rule: `run.started_at` is the console's clock. A step comparing with a remote timestamp stamps its own start
   on the target clock (`ordo_set start ...`).
 
@@ -808,6 +969,9 @@ approval and recorded. Load and submit refuse a step with neither (exit 10).
 ### 10.6 Waivers
 
 - Only gates declared `waivable = true`.
+- Only failures where a value was present (D41): reasons `mismatch`, `not-an-int`, `not-a-time`. Failures with reason
+  `missing`, `duplicate`, `unresolved-reference`, `parser-error` or `parser-not-run` are never offered for a waiver,
+  so a waived gate always has an actual value for later references (section 10.4).
 - Offered only at the stop the failure causes. Waiving and continuing is one human action in the operator client,
   with a mandatory note.
 - Recorded: note, approver, time, actual value; the step outcome becomes `waived`.
@@ -827,6 +991,12 @@ Contract: bytes (or a command's stdout held in memory) in; named values or a par
   `ansible.changed_tasks` (set of task names from `TASK [<name>]` headers followed by `changed: [...]` lines), computed
   only when a gate names it.
 - A gate on `ansible.<host>.*` for a host absent from the recap fails.
+- Gate names (D40): `ansible.<host>.<counter>`, where `<host>` is the recap's host token (`[A-Za-z0-9_.-]+`) and
+  `<counter>`, the last segment, is one of the seven counters; contract gate names keep the grammar of section 10.1.
+  A recap host named `total` is a parser error (it would collide with `ansible.total.*`).
+- `changed_tasks` header forms (D58, (I) until the V9 fixtures confirm or correct it): a `RUNNING HANDLER [<name>]`
+  header counts like a `TASK [<name>]` header, under its own name; loop lines (`changed: [<host>] => (item=...)`)
+  count once per task; `--diff` text between a header and its status lines is skipped.
 - The stdout callback is the project's business; the parser reads the default callback's format at the pinned
   version (I) (V9).
 
@@ -838,11 +1008,19 @@ recorded, and a non-zero rc is a parser error. The parser script text is part of
 Artifacts named by the parser (`artifact = "<name>"`) appear in its preamble as `ORDO_ARTIFACT_<NAME>`, the path in
 the executor namespace.
 
+Parser script details (D45): it always runs on pipes, never in a PTY; with file hand-off its file is
+`<n>-parser-<k><ext>` in the run's hand-off directory (`<k>` the parser's 1-based position in the step); its
+optional `timeout` has no default, like a step's; its stderr is stored, redacted, in `steps/<n>/parser-<k>.err.raw`,
+whose sha256 is in record.json.
+
 `terraform-plan` (input: the stdout of its parser script, e.g. `terraform show -json "$ORDO_ARTIFACT_PLAN"`, held in
 memory only):
 
-- The JSON can carry sensitive values in plain text (Terraform's documentation on sensitive data in plan files and
-  `show -json`: cite in docs/decisions.md) (I) (V21); hence memory only.
+- The JSON can carry sensitive values in plain text (V21, settled; cited in docs/decisions.md D11):
+  https://developer.hashicorp.com/terraform/cli/commands/show (retrieved 2026-12-18, docs v1.17.x): with `-json`,
+  "any sensitive values in Terraform state will be displayed in plain text";
+  https://developer.hashicorp.com/terraform/language/manage-sensitive-data (retrieved 2026-12-18): "Terraform
+  stores values with the `sensitive` argument in both state and plan files". Hence memory only.
 - `format_version` major must be one the parser knows; otherwise a parser error.
 - Counts over `resource_changes[].change.actions`: `tf.add` (`["create"]`), `tf.change` (`["update"]`), `tf.destroy`
   (`["delete"]`), `tf.replace` (`["delete","create"]` or `["create","delete"]`, not counted under add or destroy),
@@ -850,8 +1028,9 @@ memory only):
   change. Any other action list is a parser error.
 - `tf.outputs_changed`: count of `output_changes` entries whose actions are not `["no-op"]`.
 - `tf.drift`: count of `resource_drift` entries.
-- `tf.no_changes`: `true` only if every resource action is no-op or read, `tf.outputs_changed` = 0 and `tf.drift` =
-  0; else `false`.
+- `tf.no_changes`: `true` only if every resource action is no-op or read, `tf.outputs_changed` = 0, `tf.drift` = 0
+  and `tf.import` = 0 (D44: an import with actions `["no-op"]` is a change); else `false`. Whether other entries
+  (e.g. deferred changes) need the same rule is settled by the V7 fixtures.
 - Sets: `tf.addresses.destroy`, `.replace`, `.change`, `.drift`.
 - Which of `resource_drift`, `output_changes`, `importing` the pinned `format_version` carries is (I) (V7); an absent
   field is a parser error until fixtures settle it.
@@ -861,7 +1040,9 @@ memory only):
 
 - Exactly one line beginning `Apply complete! Resources:`; zero or more is a parser error.
 - The line must match one of the forms present in the fixtures of the pinned Terraform version (no changes;
-  add/change/destroy; with `imported`; with `forgotten`) (I) (V8); any other form is a parser error.
+  add/change/destroy; with `imported`; with `forgotten`) (I) (V8); any other form is a parser error. If
+  `terraform_data` cannot be imported (V34), the `imported` form has no fixture and stays a parser error until one
+  exists.
 - Values: `tf_apply.added`, `.changed`, `.destroyed`, and `.imported`, `.forgotten` when present.
 
 Fixtures: real output at the pinned versions, sanitised before commit (hostnames, IPs, resource addresses, anything
@@ -880,7 +1061,8 @@ Approval document: a canonical JSON object containing:
 
 The approval view shows the full document in readable form: step texts in full, `no_gates` reasons, `rc`
 expectations, waivable gates, `outcomes`, lints (highlighted by severity), forbid results, dirty flags with the
-`dirty_ignore` globs applied, HEAD per execution tree, unverified executors.
+`dirty_ignore` globs applied, HEAD per execution tree, each tree's gitlinks (submodules are not pinned, D61),
+unverified executors.
 
 The human approves by typing the first 8 hex digits of the document's sha256. The run is created with an `approved`
 journal event carrying the full hash. Execution uses the in-memory document; nothing is re-read.
@@ -888,10 +1070,42 @@ journal event carrying the full hash. Execution uses the in-memory document; not
 Before the first step (and for a run that waited: at its actual start), ordo re-checks HEAD and dirty status of
 every execution tree involved; any change from the approval refuses the run (`failed`, reason `tree-changed`).
 
+Pipelines (P1):
+
+- Trees involved: the executors of every step of the pipeline, finally steps and parser scripts included. Their
+  dirty status follows `policy.definitions` (`dirty`, `dirty_ignore`).
+- Re-check (D30): before every run step, not only the first, because a run can wait for hours at an approve step or
+  a blocked step. A change refuses the run: `failed`, reason `tree-changed`. Finally steps: section 11.4.
+- HEAD and the definitions commit (D31): for pipeline runs with `policy.definitions.ref` set, each execution tree's
+  HEAD must equal the commit the ref resolved to, at approval and at every re-check. At approval a difference ends
+  the run `rejected`, reason `policy-head`, exit 11, with both ids shown; at a re-check it is `tree-changed`. Block
+  runs record HEAD only (their text is self-contained and `policy.adhoc` governs them). Without a ref there is no
+  equality check.
+- The executor check (section 6.3, D34) applies to pipelines and blocks alike.
+- Lock names (D69): every pipeline and step lock name is rendered and checked (section 11.7) when the approval
+  document is built, since every input is known then. An invalid name ends the run `rejected`, reason `invalid`,
+  exit 10, before approval; no step fails on a lock name at run time.
+- Lints (D74): the run's approval lists the lints of every step, each message prefixed `<step>: `.
+
+Approve steps (D29):
+
+- The approve-step document is canonical JSON of: the run id, the approve step's id, the run's approval-document
+  sha256, and the items `show` names: for `<step>.gates` each gate's name, resolved operand, actual value and
+  result; for `<step>.infos` the infos; for `<step>.output` the normalised output and the sha256 of the stored
+  stream. Release withholding applies to the agent CLI only; the operator sees everything.
+- The human approves by typing the first 8 hex digits of its sha256; the record lists it as approval `step:<id>`.
+- `<step>.output` is read from the stored `out.raw` and re-hashed first. When the file no longer matches the sha256
+  in the step's record, or cannot be read, the item reads `output changed or unreadable since the step ran`, without
+  text, and the prompt offers only decline (`n`) or cancel (Ctrl-C): there is no hash to type.
+- Declining ends the run `rejected`, reason `declined`, exit 5. Finally handling is as after a cancel (section 11.4):
+  `always` steps run, `offer` steps are offered. Exit 5 after an approve step means earlier steps may have run; the
+  record lists them, and `wait` and `show` say so explicitly.
+
 A block the policy refuses when it is taken, before approval, ends `rejected` with reason `policy-<kind>`:
 `policy-dirty`, `policy-forbid`, `policy-filter` (a filter driver not in `allowed_filters`) or
 `policy-dirty-check-failed`; `approve` and `wait` exit 11 for it. A block that is invalid when taken (the config
-changed since submit) ends `rejected` with reason `invalid`, exit 10.
+changed since submit) ends `rejected` with reason `invalid`, exit 10. A queued block or start request that is not
+valid UTF-8 is `invalid` the same way; it is never decoded lossily.
 
 ### 11.2 Locks and blackout
 
@@ -905,7 +1119,29 @@ changed since submit) ends `rejected` with reason `invalid`, exit 10.
   `blackout`). The human may override with a note (recorded).
 - A run that was `blocked` starts or continues by itself when the lock frees or the window ends; the human already
   started it. The tree re-check happens at that actual start.
-- Time zones come from jiff's tz database; on Windows the bundled database is used (I) (V25).
+- Time zones come from jiff's tz database; on Windows the bundled database is used (V25, settled 2026-12-19: jiff
+  0.2.46 with default features reports `TimeZoneDatabase(Bundled(available))` on Windows; Europe/Amsterdam gives
+  +01:00 before and +02:00 from 2026-03-29T01:00Z, +02:00 before and +01:00 from 2026-10-25T01:00Z).
+
+Locks in detail (D48):
+
+- A step or executor lock the run already holds (for example as a pipeline lock) is not acquired again and not
+  released after the step.
+- In P1 one operator client runs one run at a time per project (`console.lock`), so lock contention comes only from
+  another holder of the lock file; the `blocked` path is tested through the engine and a test that holds a lock.
+- Deadlock between concurrent runs (P2) is open point O15.
+
+Blackout in detail (D49):
+
+- `weekdays` and `days` combine with AND; either alone applies on its own.
+- A window that crosses midnight (`to` < `from`) is matched on the day it starts; `to` = `from` is a load error.
+- `from` and `to` are local times in `tz`, resolved with jiff's `Disambiguation::Compatible` (a time in a DST gap
+  moves forward; an ambiguous time takes the earlier offset).
+- Only run steps (finally steps included) are checked; approve steps are exempt.
+- An override applies to one step's start; each later step is checked again. It is recorded as approval
+  `override:<step>` with its note.
+- ordo builds jiff with `tzdb-bundle-always`, so Windows and Linux (musl, or a distro without tzdata) use the same
+  bundled database; the record states the tz database version used.
 
 ### 11.3 States
 
@@ -926,6 +1162,25 @@ Step outcome: `passed`, `failed`, `waived`, `skipped`, `cancelled`, `interrupted
 - A finally step's failure is recorded; it does not change a failed run's state, and turns a succeeded run into
   `failed` (reason `finally-failed`).
 
+In detail (D46):
+
+- Finally steps run in declared order. Every `always` step runs, even after an earlier finally step failed.
+- There are no waiver stops in finally steps; their failures are recorded.
+- Finally steps run only if at least one run step of the run was spawned; otherwise each is recorded with outcome
+  `skipped`.
+- The tree re-check (section 11.1) runs before each finally step. If a tree changed, that step is not run
+  automatically: it is offered, with the change highlighted.
+- Accepting an offered step is `y` at the prompt, recorded as approval `finally:<id>`; anything else records it as
+  `skipped`.
+- Decline at an approve step is handled as a cancel (D29).
+- Cancel during the finally phase (D66): the running finally step is killed (outcome `cancelled` or
+  `unknown_on_target`); each remaining finally step is then offered `y/N`, `always` steps highlighted, as in crash
+  recovery. A second cancel, or end of input, at such an offer records it and every later finally step as `skipped`.
+  The cancel does not change the result the main phase already had: a run that had already failed stays `failed`
+  (exit 1), and the record shows the killed finally step `cancelled`.
+- Step numbers `n` continue after the main steps (`steps/<n>/`).
+- Sensitive artifacts are deleted after the finally steps (section 11.8).
+
 ### 11.5 Cancel and close
 
 - Cancel: operator action. Kill-tree, step outcome `cancelled` or `unknown_on_target`, finally handling per 11.4.
@@ -943,6 +1198,20 @@ At operator-client start, for each run whose journal has no end event:
 
 No step runs automatically. There is no resume in v1.
 
+Offering finally steps after a crash (D47). Hard rule 3 holds: the executed text is an in-memory approved copy, and
+after a crash none exists. Therefore:
+
+- At approval, ordo stores the run's approval document as history in `runs/<run-id>/approval.json`.
+- The offer creates a new run (kind `pipeline`, `definition.source = "recovery"`, `recovers: <run-id>`). Its
+  document is built from the stored document, whose sha256 must equal the interrupted run's `approved` event (a
+  mismatch refuses the offer, naming the run): the finally steps' static texts (D28), the vars they would receive
+  from the interrupted run's journal, the original definitions commit, and the current tree states. The vars are
+  part of the hashed document, not only shown. A tree whose HEAD differs from the original commit is highlighted.
+- The human approves it by typing its short hash, like any run. The finally steps then run in the new run, with the
+  re-check of section 11.1 between the approval and each step.
+- Disk is history here as everywhere: the stored document is shown and re-approved; the new human approval is the
+  authority.
+
 ### 11.7 Obligations
 
 - Names (obligations and locks) follow one grammar after display templating: `[A-Za-z0-9._:-]+`, at most 128
@@ -955,22 +1224,53 @@ No step runs automatically. There is no resume in v1.
   `obligations/dismissed.jsonl`.
 - Open obligations show in the console header, on the status page, in `ordo status` and `ordo doctor`. They never
   run anything.
+- In detail (D50): "passes" includes `waived` (section 10.2). A `closes` with no such obligation open is a warning
+  (`obligation-not-open`); the step still passes. An `opens` for a name already open rewrites the file with the new
+  opener, keeps the earlier openers in `previous`, and records the warning `obligation-reopened`. The human dismisses
+  an obligation with `ordo dismiss <name>` (section 13.1), which asks for a note.
 
 ### 11.8 Artifacts
 
 - `produces` paths are relative to `<artifacts.root>/<run-id>/`. After the producing step passes, ordo hashes each
-  produced file (through `console_root`, or `hash_command`) (I) (V4). A missing file fails the step.
+  produced file (through `console_root`, or `hash_command`) (V4: reading, hashing and deleting a regular file through
+  `\\wsl.localhost\...` hold; deleting a symlink there fails with os error 3, handled by D59). A missing file fails
+  the step.
 - Before a consuming step, ordo hashes again; a mismatch fails the step without spawning it.
 - `sensitive = true`: deleted after the run ends on every exit path and first in crash recovery; never readable
   through the agent CLI. The files themselves are protected only by Claude Code deny rules, not by ordo.
 
+In detail (D43, D42):
+
+- ordo creates `<console_root>/<run-id>/` after approval, before the first step.
+- Hashing happens at step end only if rc matched, before parsers (section 10.2). A produced path must be a regular
+  file: `symlink_metadata` through `console_root` reports a symlink as a symlink and a file as a file, also through
+  `\\wsl.localhost\...` (V4). A missing file, a symlink or a directory fails the step, reason `artifact-missing`.
+- `hash_command`: its stdout must start with 64 hex digits followed by whitespace or the end of the output;
+  anything else is an error and fails the step.
+- Hashing through `console_root` agrees with `sha256sum` in a WSL distro, at 1 MiB and 100 MiB (V4).
+- Non-sensitive artifacts stay until `ordo prune` removes their run; prune deletes `<console_root>/<run-id>/`.
+- Sensitive artifacts are deleted after the finally steps. A deletion that fails is recorded (`deleted: false`, a
+  warning), and `ordo status` and `ordo doctor` list the leftover files.
+- Symlinks (D59, V4): every path component under `<root>/<run-id>/` is checked with `symlink_metadata`, not only the
+  last one, at hash time and at delete time. A symlinked component anywhere fails hashing (`artifact-missing`) and is
+  never deleted through, because `rm` and `remove_file` follow parent links out of the root. A final-component
+  symlink is removed with the fixed argv `rm -f -- <root>/<run-id>/<path>` through `argv_prefix`, or with
+  `remove_file` when there is no prefix (a UNC `remove_file` on a WSL symlink fails with os error 3, V4). Any failure
+  is recorded as `deleted: false` plus a warning, and `ordo status` and `ordo doctor` list it.
+
 ## 12. Records
 
 ### 12.1 Journal events
 
 `events.jsonl`, one object per line with `t` (UTC RFC 3339 with milliseconds), `mono_ms`, `ev` and fields:
 `created`, `approved`, `blocked`, `lock-acquired`, `lock-released`, `tree-checked`, `step-started`, `step-ended`,
-`gate`, `waived`, `cancelled`, `finally-offered`, `artifact`, `obligation`, `interrupted`, `released`, `ended`.
+`gate`, `waived`, `cancelled`, `finally-offered`, `artifact`, `obligation`, `interrupted`, `released`, `ended`;
+P1 adds `waiting` (`next`: `approve <step>`, `waiver <step>`, `finally <step>`), `step-approved`, `step-declined`,
+`finally-accepted` and `finally-declined`.
+
+- `step-started` is written before the spawn. When it cannot be written nothing is spawned: the step fails with
+  reason `journal-failed` and the run goes on as after any failed step. The same holds for every event crash
+  recovery reads.
 
 ### 12.2 Streams
 
@@ -1026,11 +1326,25 @@ No step runs automatically. There is no resume in v1.
   part of record_schema 1 (D19, D16).
 - `release.sha256` is over `record.json` with `release` set to null; since the record carries every raw file's
   sha256, a changed raw file is detected. It is integrity against accidents, not tampering.
+- P1 additions to record_schema 1 (D55; additive, the schema stays 1): approval `what` values `step:<id>`,
+  `waiver:<step>/<gate>`, `finally:<id>`, `override:<step>`, `choices:<input>`; `recovers` (run) and
+  `definition.source = "recovery"` (D47); `executors.<name>.check` (D34); per step `parsers[]` with each parser's
+  rc and `stderr` `{ bytes, sha256 }` (D45); finally steps numbered after the main steps (D46); the tz database
+  version (D49); block submissions gain `parsers`, and submissions gain the kind `start` (section 7.4);
+  `trees[].gitlinks`, omitted when empty (D68).
+- Steps without a process (D72): the fields that only a process has (`executor`, `handoff`, `io`, `killed`,
+  `normaliser`, `lossy_chars`, `output`) are optional in record_schema 1 and absent for approve steps and for run
+  steps that were never spawned. Steps that ran carry them as before.
 - Release is verified on every read: `show`, `log` and `wait` treat a record as released only when `release` is
   present and the record, serialised exactly as `ordo release` hashes it (`release` null, the same serialiser),
   hashes to `release.sha256`. A journal `released` event alone never releases. On a mismatch the record reads as
   unreleased (withheld), stderr gets `ordo: release hash mismatch for <run>`, and JSON output carries
   `"release_mismatch": true`.
+- Raw files are re-hashed on read (D54): after the record's release hash verifies, every form of `show` and `log`
+  re-hashes every raw file that has a sha256 in the record (`out.raw`, `err.raw`, parser stderr files). A mismatch
+  is handled exactly as a release hash mismatch: the run reads as withheld, stderr gets `ordo: output hash mismatch
+  for <run> step <n> <stream>`, and JSON output carries `"release_mismatch": true`. `ordo release` re-hashes the
+  same files first and refuses on a mismatch (exit 13).
 - Nothing on disk is truncated.
 
 ### 12.4 Rendering
@@ -1039,7 +1353,10 @@ No step runs automatically. There is no resume in v1.
   complete gate table (`name | expected | actual | result`), infos, warnings, waivers. `--output` appends the
   normalised output. `--json` prints `record.json` (while running: a record built from the journal).
 - Before release (when release is required): state, rc and gate pass/fail only; no output, actual values, parsed
-  values, vars or infos. `show` exits 0 with the withheld parts omitted and a line `output withheld until release`;
+  values, vars or infos (main and finally steps). For pipeline runs each step's `text` and each gate's `resolved`
+  operand are withheld as well (D71): a text carries earlier steps' `::set` values (D28) and a resolved operand can
+  carry an earlier gate's actual value (section 10.4). `show` exits 0 with the withheld parts omitted and a line
+  `output withheld until release`;
   `show --json` exits 0 with the withheld fields absent and `"released": false`; `show --output` exits 8.
 - `ordo log <run> [--step N] [--stream out|err|merged] [--text|--raw] [--tail N]`: `--tail` prints a header line
   `-- <M> earlier lines omitted --`. Before release: exit 8.
@@ -1071,11 +1388,25 @@ obligations are kept.
 | `ordo claude hook <hook>`, `ordo claude context`, `ordo claude plugin [--check]` | safe | P4 |
 | `ordo approve [<sub-id>]` | interactive | P0 |
 | `ordo start <pipeline> [--input k=v...]` | interactive | P1 |
+| `ordo dismiss <name>` | interactive | P1 |
 | `ordo release <run>` | interactive | P0 |
 | `ordo cancel <run>` | interactive | P2 (in P0/P1: Ctrl-C in the approve terminal) |
 | `ordo prune` | interactive | P0 |
 | `ordo console` | interactive | P2 |
 
+P1 command details:
+
+- `ordo validate <file|->` (D53): the first non-whitespace character, after a UTF-8 byte order mark if one is
+  present, decides the format: `{` is JSON, a submission (block or start by its `kind`); anything else is TOML, a
+  pipeline when it has a top-level `kind` key, else a project config. `--kind block|start|pipeline|project`
+  overrides the detection.
+- `ordo submit pipeline <id> --input k=v...` queues a start request (section 7.4); `ordo start` takes the same
+  inputs, prompts for missing ones, and shows the approval document like `approve` (D35).
+- `ordo pipelines [--json]`: id, kind, title (untemplated), inputs with types, glob choices discovered, and a marker
+  for a pipeline that needs a definitions ref (D33).
+- `ordo dismiss <name>` (D50): dismisses an open obligation after asking for a note; the dismissal goes to
+  `obligations/dismissed.jsonl`. It refuses in an agent context (exit 14) like every interactive command.
+
 Every command carries `after_help = "Agent: <mode>"` (C4). Interactive commands refuse (exit 14) when stdin or stdout
 is not a TTY or `CLAUDECODE` is set; this is not enforcement (section 14.3). What `isatty` reports under the Claude
 Code Bash tool on Windows: stdin, stdout and stderr all report not a terminal, and `CLAUDECODE=1` (V11).
@@ -1100,13 +1431,13 @@ section 9.2).
 | 2 | usage error |
 | 3 | `wait`/`approve`: run cancelled |
 | 4 | `wait`/`approve`: interrupted, `unknown_on_target`, or the operator client died during the run |
-| 5 | `wait`/`approve`: rejected (the human declined) or withdrawn |
+| 5 | `wait`/`approve`: rejected (the human declined) or withdrawn; after a decline at an approve step, earlier steps may have run and the record lists them (D29) |
 | 6 | `wait`: timeout before the condition held |
 | 8 | output withheld (not released) |
 | 10 | invalid definition, config or submission; `wait`/`approve`: the block was invalid when taken |
-| 11 | policy refusal (ref, dirty, forbid, git filter); `wait`/`approve`: the policy refused the block when it was taken |
+| 11 | policy refusal (ref, dirty, forbid, git filter, HEAD not at the definitions commit (D31), failed executor check (D34), definitions not from a ref (D33)); `wait`/`approve`: the policy refused the run when it was taken |
 | 12 | not found |
-| 13 | project or state error (no project, state dir unreachable, read-only state dir for a write, WSL without `state_dir`, collision, second operator client); `wait`/`approve`: a tty block refused without the operator client's own job (D27) |
+| 13 | project or state error (no project, state dir unreachable, read-only state dir for a write, WSL without `state_dir`, collision, second operator client, `release` refused on a raw-file hash mismatch (D54)); `wait`/`approve`: a tty block refused without the operator client's own job (D27) |
 | 14 | operator command refused in an agent context |
 | 70 | internal error |
 
@@ -1122,7 +1453,10 @@ exit 0 when they printed what was asked, whatever the run's outcome. Documented
 - `--timeout`: duration; exit 6 when it expires. Without it, waits until the condition holds.
 - Polls `events.jsonl` (and the queue entry before a run exists) every 500 ms.
 - JSON: `{ "schema": 1, "id", "run", "state", "outcome", "failed_gates": [names], "released", "next": "start|approve
-  <step>|waiver <step>|release|none", "note" }`.
+  <step>|waiver <step>|finally <step>|release|none", "note" }`; `finally <step>` while the operator client offers a
+  finally step (D70).
+- A run declined at an approve step (D29): exit 5 with `note = "declined at approve step <id>; earlier steps may
+  have run, see the record"`; `show` prints the same line under the header.
 - Run started, journal without end event, `console.lock` free: exit 4 with `note = "operator client not running;
   outcome recorded at next console start"`.
 - Lock state indeterminable (a Linux ordo in WSL with a non-local state dir, section 4.4, D15): `next` unchanged,
@@ -1160,7 +1494,8 @@ for a cooperative but fallible agent.
    execution tree after `dirty_ignore`; the globs are recorded. An ignore glob over anything a step executes or
    sources defeats the pinning. The ref is local and movable by the same user.
 4. Pinning covers tracked and untracked non-ignored files of each workdir only, not ignored files or anything outside
-   the repo.
+   the repo. Submodule contents and gitlink changes are not pinned (D61); the approval view lists each tree's
+   gitlinks. Detecting a moved gitlink is open point O16.
 5. Environment allowlist per executor (section 9.1).
 6. Redaction before disk (section 9.4).
 7. Release (section 12.4); `release = "none"` per pipeline for probes and drift checks.
@@ -1252,6 +1587,12 @@ and a handover.
 | P4 | Claude Code integration: `claude` subcommands, generated plugin files, vendored kit, drift guards, install scripts (C7), evals e1-e8, doctor's Claude Code checks | — | `Invoke-Kit.ps1 audit -Run` passes; evals pass 3 consecutive runs |
 | P5 | release workflow (Windows msvc, Linux musl, `SHA256SUMS`, schemas), mise install test from a pre-release tag (V16), `docs/cli.md` final | — | a pre-release installs through mise at the first consumer's pinned version |
 
+P1 is one phase with this one spec amendment and two generated plans (D57), task numbers continuous (`P1-T<n>`):
+P1a (T1-T19: T1 the docs for P1, then pipeline core, inputs, references, trees, locks, approve steps, waivers,
+finally, commands, the re-hash on read) and P1b (T20-T32: artifacts, parsers, executor check and command choices,
+multi choice, blackout, obligations, crash-recovery offers; the D27 end-to-end test is dropped because V33 found no
+trigger). A short handover follows P1a.
+
 Prerequisite of P5: the GitHub remote `Renseck/ordo` (it exists as of 2026-12-18).
 
 ## 20. First-consumer needs (acceptance map)
@@ -1285,6 +1626,18 @@ O1-O11 as in brainstorm section 11. O11 (phase split) is resolved by section 19.
 O12: a liveness signal for readers that cannot probe locks (section 4.4), e.g. a console heartbeat file read as
 history to report the status, never as authority; it would replace "operator client status unknown". Not in v1.
 
+O13: busy locks name the holder. P0 and P1 show only the lock name; P2 derives the holding run from the journals'
+`lock-acquired` events.
+
+O14: `ordo check` (executor verification): never ran in P0, so every executor showed as unverified; P1 runs it
+with the definitions policy (section 6.3, D33, D34).
+
+O15: deadlock between concurrent runs that hold pipeline locks and wait for step locks (section 11.2, D48). Not
+possible in P1 (one run at a time per operator client); P2's console decides the rule.
+
+O16: detecting a moved gitlink (e.g. `--ignore-submodules=dirty`), once a probe shows that it runs no git inside the
+submodule and writes nothing (D61).
+
 ## 22. VERIFY list
 
 | # | Item | Section |
@@ -1315,9 +1668,24 @@ history to report the status, never as authority; it would replace "operator cli
 | V24 | `wsl.exe -e` argv passing without shell re-parse, and `--cd` | 6.3 |
 | V25 | jiff's bundled tz database on Windows | 11.2 |
 | V26 | dirty check agrees with `git status --porcelain` on Windows (`core.autocrlf` true and false), in WSL, and with an LFS-tracked file; no index write (index mtime and hash unchanged); settled method: the private index copy (D16) | 9.6 |
+| V27 | CR inside a single-quoted value survives the bash and sh dialects on every executor shell | 8.2 |
+| V28 | ConPTY's start-up cursor query | 9.2 |
+| V29 | no descendant of a step starts before the step's process is in its job object | 9.1 |
+| V30 | a non-ASCII contract value written by the pwsh helpers reaches ordo as UTF-8 (PowerShell 7 and 5.1) | 8.3 |
+| V31 | switching the terminal to raw mode reaches a read already waiting on it | 9.2 |
+| V32 | Windows PowerShell 5.1 reads a file hand-off script as UTF-8 | 8.4 |
+| V33 | a way to make the operator client's `contain_self` fail, for an end-to-end test of D27 | 9.1 |
+| V34 | `terraform_data` can be imported (an `import` block) at the pinned Terraform version | 10.7 |
 
 Status and evidence per item are kept in `docs/roadmap.md`. Settled against this list: V3, V22 and V26 contradicted
-the original text and are amended by D15, D14 and D16; V6, V11, V20, V23 and V24 held as written.
+the original text and are amended by D15, D14 and D16; V6, V11, V20, V23, V24 and V30 held as written; V27, V28, V31
+and V32 are resolved by D21, D22, the raw console session and D26; V29 is partly settled (the Windows PTY residual
+stays open); V4 holds for reading, hashing and deleting regular files and contradicted the spec for deleting a
+symlink, resolved by D59; V17 is settled for Windows with D60-D63 (section 9.6), Linux open.
+
+P1 needs these settled: V4, V7, V8, V9, V17, V21 and V25 (V21 and V25 settled 2026-12-19; V33 probed 2026-12-19
+without a trigger, so the D27 note stays open). Fixtures for V7, V8 and V9 come from Rens running generic
+configurations at the pinned versions; there is no network exception (D56 withdrawn).
 
 ## 23. Decisions to seed docs/decisions.md
 
````

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t1-1.patch"
Remove-Item "$env:TEMP\p1-t1-1.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 60 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- '.gitignore' 'CLAUDE.md' 'docs/superpowers/specs/2026-12-19-ordo-design.md'
  git commit -q -m 'P1-T1: docs for P1: spec amendment, reporting to the reviewer'
  "committed P1-T1"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T1
```

### P1-T2: pull the run driver out of approve.rs

**Goal:** The run driver moves out of approve.rs into driver.rs, without a behaviour change.

**Files**

- Modify `crates/ordo-cli/src/approve.rs` (blob `2ba97a070f5f848822c736c914faf42eeb177cc2`)
- Create `crates/ordo-cli/src/driver.rs` (blob `adb8a78fdd2ca7f04e3b408d0f004685b93dd9fa`)
- Modify `crates/ordo-cli/src/main.rs` (blob `4767fc21311c1714e8e758a721796fb4d3ae045f`)

**Step 1 — write the files**

File `crates/ordo-cli/src/approve.rs` (exact diff; save the block as `$env:TEMP\p1-t2-2.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/approve.rs b/crates/ordo-cli/src/approve.rs
index ee54752..2ba97a0 100644
--- a/crates/ordo-cli/src/approve.rs
+++ b/crates/ordo-cli/src/approve.rs
@@ -3,39 +3,23 @@
 //! executes, and only after the human typed the hash (hard rule 3); the executed text is the
 //! in-memory approved copy.
 
-use std::collections::{BTreeMap, VecDeque};
-use std::path::PathBuf;
 use std::time::Instant;
 
-use ordo_config::check::{BlockError, check_block, lints, parse_duration};
-use ordo_engine::{Action, BlockRun, Cause, FailedGate, Input, StepEnd};
-use ordo_exec::dirty::{self, CopyPlace, Policy};
-use ordo_exec::env::{child_env, os_minimum, resolve_program};
-use ordo_exec::git::{Git, Global, Place, native};
-use ordo_exec::process::{Control, End, StepRun, StepSpec, run_step, sha256_hex};
-use ordo_exec::redact::{Rule, Rules};
-use ordo_exec::stream::{StepStreams, Stream};
-use ordo_model::project::{Executor, FileHandoff, Handoff, ReleaseMode, Target};
-use ordo_model::record::{
-    Approval, ApprovalLint, Definition, DefinitionSource, ExecutorRecord, GateRecord, GateResult,
-    Io, NameValue, ObligationsRecord, PolicyOutcome, RunKind, RunRecord, RunState, StepOutcome,
-    StepRecord, StepType, TreeKind, TreeRecord, Waiver, Warning,
-};
-use ordo_model::{ProjectConfig, Submission};
+use ordo_config::check::{BlockError, check_block};
+use ordo_exec::process::sha256_hex;
+use ordo_model::ProjectConfig;
+use ordo_model::record::{PolicyOutcome, RunState, TreeKind};
 use ordo_store::ProjectStore;
-use ordo_store::locks::{ConsoleLock, HeldLocks, LockError, acquire_all};
+use ordo_store::locks::ConsoleLock;
 use serde_json::{Value, json};
 
-use crate::ctx::{self, Project, Source, var};
+use crate::ctx::{self, Project, Source};
+use crate::driver::{
+    Prepared, created_fields, execute, internal, prepare, print_gates, redact_rules, tree_kind,
+};
 use crate::exit::{CmdResult, Exit, Fail};
-use crate::runs::{self, event, exit_for, now};
-use crate::term::{self, Line, Passthrough, Term};
-
-const STEP_ID: &str = "block";
-
-fn internal(what: &str) -> impl Fn(std::io::Error) -> Fail + '_ {
-    move |e| Fail::new(Exit::Internal, format!("{what}: {e}"))
-}
+use crate::runs::{self, event, now};
+use crate::term::{self, Line, Term};
 
 /// `ordo approve [<sub-id>]`.
 pub fn approve(flag: Option<&std::path::Path>, sub: Option<&str>) -> CmdResult {
@@ -127,38 +111,6 @@ fn choose(
     }
 }
 
-/// A tree to check at approval and again at the actual start.
-struct Probe {
-    git: Git,
-    copy: CopyPlace,
-}
-
-/// Everything the approval view shows and the run uses, in memory.
-struct Prepared {
-    block: Submission,
-    name: String,
-    executor: Executor,
-    program: Option<PathBuf>,
-    text: String,
-    nonce: String,
-    run_id: String,
-    lints: Vec<ApprovalLint>,
-    trees: Vec<TreeRecord>,
-    probe: Option<Probe>,
-    snapshot_sha256: String,
-    submission_sha256: String,
-    release_required: bool,
-    doc_sha256: String,
-}
-
-fn created_fields(p: &Prepared, sub: &str) -> Value {
-    json!({
-        "submission": sub, "kind": "block", "title": p.block.title,
-        "submission_sha256": p.submission_sha256, "submitted_by": p.block.submitted_by,
-        "context": p.block.context, "release_required": p.release_required,
-    })
-}
-
 fn refuse(
     store: &ProjectStore,
     config: &ProjectConfig,
@@ -303,198 +255,6 @@ fn take_refusal(e: BlockError) -> (Exit, String, String) {
     }
 }
 
-/// The kind of a tree's policy refusal: `dirty`, `filter` (a filter driver not allowed) or
-/// `dirty-check-failed`; the run's reason is `policy-<kind>`.
-fn tree_kind(tree: &TreeRecord) -> &'static str {
-    match &tree.error {
-        Some(e) if e.contains("filter driver") => "filter",
-        Some(_) => dirty::FAILED,
-        None => "dirty",
-    }
-}
-
-/// The project's redaction rules, compiled. A rule that does not compile is an error naming it
-/// (exit 10), never dropped: redaction must not fail open. The semantic checks at load refuse
-/// such a rule already; this is the second line.
-fn redact_rules(config: &ProjectConfig) -> Result<Rules, Fail> {
-    let mut rules = Vec::with_capacity(config.policy.redact.len());
-    for r in &config.policy.redact {
-        let rule = Rule::new(&r.name, &r.pattern).map_err(|e| {
-            Fail::new(
-                Exit::Invalid,
-                format!("policy.redact.{}: the rule does not compile: {e}", r.name),
-            )
-        })?;
-        rules.push(rule);
-    }
-    Ok(Rules::new(rules))
-}
-
-fn probe_for(name: &str, e: &Executor, store: &ProjectStore) -> Result<Option<Probe>, Fail> {
-    let (Some(workdir), Some(git)) = (&e.workdir, &e.git) else {
-        return Ok(None);
-    };
-    let lookup = |k: &str| var(k);
-    let minimum: Vec<(String, String)> = os_minimum(ordo_exec::env::host_os())
-        .iter()
-        .filter_map(|k| var(k).map(|v| ((*k).to_owned(), v)))
-        .collect();
-    let probe = match &e.argv_prefix {
-        None => {
-            let path = var("PATH");
-            let ext = var("PATHEXT");
-            let program =
-                resolve_program(git, path.as_deref(), ext.as_deref()).ok_or_else(|| {
-                    Fail::new(
-                        Exit::State,
-                        format!("executors.{name}: git {git:?} does not resolve"),
-                    )
-                })?;
-            let place = native(&program, child_env(None, &lookup), &store.tmp().join("git"))
-                .map_err(internal("git"))?;
-            Probe {
-                git: Git {
-                    place,
-                    workdir: workdir.clone(),
-                    global: Global::Excluded,
-                },
-                copy: CopyPlace::Native(store.tmp()),
-            }
-        }
-        Some(prefix) => {
-            let prefix = prefix
-                .iter()
-                .map(|a| a.replace("{workdir}", workdir))
-                .collect();
-            Probe {
-                git: Git {
-                    place: Place::Namespace {
-                        prefix,
-                        git: git.clone(),
-                        env: minimum,
-                        user: Vec::new(),
-                    },
-                    workdir: workdir.clone(),
-                    global: Global::Excluded,
-                },
-                copy: CopyPlace::Namespace,
-            }
-        }
-    };
-    Ok(Some(probe))
-}
-
-fn check_tree(name: &str, e: &Executor, probe: &Probe, config: &ProjectConfig) -> TreeRecord {
-    let policy = Policy {
-        mode: config.policy.adhoc.dirty,
-        ignore: &config.policy.adhoc.dirty_ignore,
-        allowed_filters: &config.policy.git.allowed_filters,
-    };
-    let c = dirty::check(&probe.git, &policy, &probe.copy);
-    TreeRecord {
-        executor: name.into(),
-        tree: TreeKind::Git,
-        workdir: e.workdir.clone(),
-        head: c.head,
-        dirty: c.error.is_none().then_some(!c.dirty.is_empty()),
-        dirty_ignore: config.policy.adhoc.dirty_ignore.clone(),
-        filters_ran: c.filters_ran,
-        filters_undefined: c.filters_undefined,
-        global_config: c.global_config,
-        policy: Some(c.outcome),
-        error: c
-            .error
-            .or_else(|| (!c.dirty.is_empty()).then(|| format!("dirty: {}", c.dirty.join(", ")))),
-    }
-}
-
-fn prepare(
-    project: &Project,
-    store: &ProjectStore,
-    block: Submission,
-    bytes: &[u8],
-) -> Result<Prepared, Fail> {
-    let config = &project.config;
-    let name = block.executor.clone();
-    let executor = config
-        .executors
-        .get(&name)
-        .cloned()
-        .ok_or_else(|| Fail::new(Exit::Invalid, format!("executor {name} is not defined")))?;
-    let program = resolve_program(
-        &executor.program,
-        var("PATH").as_deref(),
-        var("PATHEXT").as_deref(),
-    );
-    let suffix = ordo_store::files::random_hex(2).map_err(internal("random"))?;
-    let run_id = ordo_store::files::new_id('r', jiff::Timestamp::now(), &suffix);
-    let nonce = ordo_store::files::random_hex(16).map_err(internal("random"))?;
-    let values = ordo_exec::preamble::Values {
-        run_id: run_id.clone(),
-        step_id: STEP_ID.into(),
-        nonce: nonce.clone(),
-        artifacts: None,
-        artifact_paths: Vec::new(),
-        inputs: Vec::new(),
-        vars: Vec::new(),
-    };
-    let preamble = ordo_exec::preamble::render(executor.dialect, &values, executor.init.as_deref())
-        .map_err(|e| Fail::new(Exit::Invalid, e.to_string()))?;
-    let text = ordo_exec::preamble::step_text(&preamble, &block.script);
-    let probe = probe_for(&name, &executor, store)?;
-    let trees = match &probe {
-        Some(p) => vec![check_tree(&name, &executor, p, config)],
-        None => vec![TreeRecord {
-            executor: name.clone(),
-            tree: TreeKind::None,
-            workdir: None,
-            head: None,
-            dirty: None,
-            dirty_ignore: Vec::new(),
-            filters_ran: Vec::new(),
-            filters_undefined: Vec::new(),
-            global_config: false,
-            policy: None,
-            error: None,
-        }],
-    };
-    let table =
-        serde_json::to_value(&executor).map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
-    let snapshot_sha256 = sha256_hex(table.to_string().as_bytes());
-    let lints = lints(config, &block.script);
-    let release_required = config.policy.release.default == ReleaseMode::Required;
-    let submission_sha256 = sha256_hex(bytes);
-    let doc = json!({
-        "kind": "block",
-        "run": run_id,
-        "submission": block,
-        "submission_sha256": submission_sha256,
-        "executor": { "name": name, "table": table, "snapshot_sha256": snapshot_sha256,
-                      "verified": false, "program": program },
-        "step_text": text,
-        "lints": lints,
-        "trees": trees,
-        "release_required": release_required,
-    });
-    let doc_sha256 = sha256_hex(doc.to_string().as_bytes());
-    Ok(Prepared {
-        block,
-        name,
-        executor,
-        program,
-        text,
-        nonce,
-        run_id,
-        lints,
-        trees,
-        probe,
-        snapshot_sha256,
-        submission_sha256,
-        release_required,
-        doc_sha256,
-    })
-}
-
 fn show(p: &Prepared, sub: &str, project: &Project) {
     let b = &p.block;
     let rule = "-".repeat(72);
@@ -590,526 +350,6 @@ fn show(p: &Prepared, sub: &str, project: &Project) {
     println!("{rule}\ndocument sha256: {}", p.doc_sha256);
 }
 
-struct StepControl<'a> {
-    term: &'a mut Term,
-    echo: bool,
-}
-
-impl Control for StepControl<'_> {
-    fn cancel_requested(&mut self) -> bool {
-        if !self.term.interrupted() {
-            return false;
-        }
-        self.term.yes("\r\ncancel the run? [y/N] ")
-    }
-
-    fn now(&self) -> String {
-        now()
-    }
-
-    fn output(&mut self, stream: Stream, bytes: &[u8]) {
-        use std::io::Write;
-        if !self.echo {
-            return;
-        }
-        let _ = match stream {
-            Stream::Err => std::io::stderr().write_all(bytes),
-            _ => std::io::stdout().write_all(bytes),
-        };
-    }
-}
-
-struct NoRefs;
-
-impl ordo_gate::compare::Resolve for NoRefs {
-    fn resolve(&self, _path: &str) -> Option<String> {
-        None
-    }
-}
-
-/// The step's record as it ran, gates evaluated.
-struct Ran {
-    record: StepRecord,
-    end: StepEnd,
-}
-
-fn spec_for(p: &Prepared) -> StepSpec {
-    let lookup = |k: &str| var(k);
-    let e = &p.executor;
-    StepSpec {
-        program: p
-            .program
-            .clone()
-            .unwrap_or_else(|| PathBuf::from(&e.program)),
-        args: e.args.clone(),
-        handoff: e.handoff,
-        file: e.file.clone(),
-        run_id: p.run_id.clone(),
-        step_n: 1,
-        env: child_env(e.env.as_ref(), &lookup),
-        cwd: e
-            .workdir
-            .clone()
-            .filter(|_| e.argv_prefix.is_none())
-            .map(PathBuf::from),
-        text: p.text.clone(),
-        timeout: p
-            .block
-            .timeout
-            .as_deref()
-            .and_then(|t| parse_duration(t).ok()),
-    }
-}
-
-fn run_the_step(
-    p: &Prepared,
-    config: &ProjectConfig,
-    store: &ProjectStore,
-    locks: Vec<String>,
-    term: &mut Term,
-) -> Result<Ran, Fail> {
-    let dir = store.run_dir(&p.run_id).join("steps").join("1");
-    let mut streams =
-        StepStreams::create(&dir, redact_rules(config)?).map_err(internal("streams"))?;
-    let spec = spec_for(p);
-    let started = now();
-    let (run, io): (StepRun, Io) = if p.block.tty {
-        let io = if cfg!(windows) {
-            Io::Conpty
-        } else {
-            Io::UnixPty
-        };
-        let mut screen = Passthrough::enter(term);
-        let run =
-            ordo_exec::pty::run_pty_step(&spec, &mut streams, &mut NoCancel, Some(&mut screen));
-        drop(screen);
-        (run, io)
-    } else {
-        let mut control = StepControl { term, echo: true };
-        (run_step(&spec, &mut streams, &mut control), Io::Pipe)
-    };
-    let ended = now();
-    let normalised = ordo_exec::normalise::normalise(streams.stdout());
-    let parsed = ordo_gate::contract::parse(&normalised.lines, &p.nonce);
-    let eval = ordo_gate::eval::evaluate(&p.block.gates, p.block.rc, run.rc, &parsed, &NoRefs);
-    let mut failed = Vec::new();
-    let mut gates = Vec::new();
-    for (o, spec) in eval.gates.iter().zip(&p.block.gates) {
-        let pass = o.passed();
-        if !pass {
-            failed.push(FailedGate {
-                name: spec.name.clone(),
-                waivable: spec.is_waivable(),
-            });
-        }
-        gates.push(GateRecord {
-            name: spec.name.clone(),
-            source: "contract".into(),
-            declared: o.declared.clone(),
-            resolved: o.resolved.clone(),
-            actual: o.actual.as_deref().map(|a| streams.rules_mut().value(a)),
-            result: if pass {
-                GateResult::Pass
-            } else {
-                GateResult::Fail
-            },
-            reason: o.reason.map(|r| r.code().to_owned()),
-            line: o.line,
-            input_waived: false,
-            waiver: None,
-        });
-    }
-    let infos = eval
-        .infos
-        .iter()
-        .map(|(n, v)| NameValue {
-            name: n.clone(),
-            value: streams.rules_mut().value(v),
-        })
-        .collect();
-    let vars = eval
-        .vars
-        .iter()
-        .map(|(n, v)| NameValue {
-            name: n.clone(),
-            value: streams.rules_mut().value(v),
-        })
-        .collect();
-    let cause = match run.end {
-        End::Exited => Cause::Exited,
-        End::Timeout => Cause::Timeout,
-        End::Cancelled => Cause::Cancelled,
-        End::Handoff(_) => Cause::Handoff,
-        End::Spawn(_) => Cause::Spawn,
-    };
-    let mut warnings: Vec<Warning> = eval
-        .warnings
-        .iter()
-        .map(|(c, d)| Warning {
-            code: c.clone(),
-            detail: d.clone(),
-        })
-        .collect();
-    if let End::Handoff(m) | End::Spawn(m) = &run.end {
-        warnings.push(Warning {
-            code: cause_code(cause).into(),
-            detail: m.clone(),
-        });
-        eprintln!("ordo: {m}");
-    }
-    if let Some((code, name)) = &eval.bad_value {
-        warnings.push(Warning {
-            code: (*code).into(),
-            detail: format!("::set {name}"),
-        });
-    }
-    let text = streams.rules_mut().value(&p.text);
-    let record = StepRecord {
-        n: 1,
-        stage: None,
-        id: STEP_ID.into(),
-        step_type: StepType::Run,
-        executor: p.name.clone(),
-        handoff: p.executor.handoff,
-        handoff_sha256: run.handoff_sha256.clone(),
-        handoff_encoding: match p.executor.handoff {
-            Handoff::File => p.executor.file.as_ref().map(FileHandoff::encoding),
-            Handoff::Stdin => None,
-        },
-        io,
-        text,
-        started: Some(started),
-        ended: Some(ended),
-        rc_expected: p.block.rc,
-        rc: run.rc,
-        killed: run.killed,
-        outcome: None,
-        reason: None,
-        locks,
-        normaliser: ordo_exec::normalise::VERSION,
-        no_gates: p.block.no_gates.clone(),
-        gates,
-        parsed: BTreeMap::new(),
-        infos,
-        vars,
-        warnings,
-        redactions: streams.rules_mut().counts().clone(),
-        lossy_chars: normalised.lossy,
-        artifacts: Vec::new(),
-        output: streams.outputs(),
-    };
-    let end = StepEnd {
-        cause,
-        remote: p.executor.target == Target::Remote,
-        rc_ok: eval.rc_ok,
-        failed,
-        bad_value: eval.bad_value.as_ref().map(|(code, _)| *code),
-    };
-    Ok(Ran { record, end })
-}
-
-fn cause_code(c: Cause) -> &'static str {
-    match c {
-        Cause::Handoff => "handoff",
-        Cause::Spawn => "spawn",
-        _ => "step",
-    }
-}
-
-/// tty steps: the program owns Ctrl-C (raw mode sends it to the PTY); the operator cancels with
-/// Ctrl-] through the passthrough (D24); the timeout stays.
-struct NoCancel;
-
-impl Control for NoCancel {
-    fn cancel_requested(&mut self) -> bool {
-        false
-    }
-    fn now(&self) -> String {
-        now()
-    }
-}
-
-fn print_gates(record: &StepRecord) {
-    if record.gates.is_empty() {
-        return;
-    }
-    println!("{:<24} {:<28} {:<24} result", "gate", "expected", "actual");
-    for g in &record.gates {
-        let expected = serde_json::to_value(&g.declared)
-            .ok()
-            .and_then(|mut v| {
-                let o = v.as_object_mut()?;
-                o.remove("name");
-                o.remove("waivable");
-                Some(Value::Object(o.clone()).to_string())
-            })
-            .unwrap_or_default();
-        let result = match g.result {
-            GateResult::Pass => "pass".to_owned(),
-            GateResult::Fail => format!("FAIL ({})", g.reason.as_deref().unwrap_or("?")),
-            GateResult::Waived => "waived".to_owned(),
-        };
-        println!(
-            "{:<24} {:<28} {:<24} {result}",
-            g.name,
-            expected,
-            g.actual.as_deref().unwrap_or("-")
-        );
-    }
-}
-
-fn execute(
-    project: &Project,
-    store: &ProjectStore,
-    sub: &str,
-    p: Prepared,
-    term: &mut Term,
-) -> CmdResult {
-    let config = &project.config;
-    let start = Instant::now();
-    let created_at = now();
-    store.create_run(&p.run_id).map_err(internal("run"))?;
-    let journal =
-        |ev: &str, fields: Value| store.append_event(&p.run_id, &event(ev, start, fields));
-    journal("created", created_fields(&p, sub)).map_err(internal("journal"))?;
-    let by = term::operator();
-    journal("approved", json!({ "sha256": p.doc_sha256, "by": by }))
-        .map_err(internal("journal"))?;
-    let _ = store.finish_take(sub);
-    let mut approvals = vec![Approval {
-        what: "run".into(),
-        by: by.clone(),
-        at: now(),
-        sha256: p.doc_sha256.clone(),
-        lints: p.lints.clone(),
-    }];
-    let mut locks: Vec<String> = p.block.locks.clone();
-    locks.extend(p.executor.locks.iter().cloned());
-    locks.sort();
-    locks.dedup();
-    let mut engine = BlockRun::new();
-    let mut held: Option<HeldLocks> = None;
-    let mut ran: Option<Ran> = None;
-    let mut started_at = None;
-    let mut actions: VecDeque<Action> = engine.input(Input::Approved).map_err(engine_fail)?.into();
-    let mut ended: Option<(RunState, Option<&'static str>)> = None;
-    while let Some(action) = actions.pop_front() {
-        let input = match action {
-            Action::AcquireLocks => match acquire_all(store.dir(), &locks) {
-                Ok(h) => {
-                    held = Some(h);
-                    let _ = journal("lock-acquired", json!({ "locks": locks }));
-                    Some(Input::LocksAcquired)
-                }
-                Err(LockError::Busy(holder)) => Some(Input::LocksBusy { holder }),
-                Err(e) => return Err(Fail::new(Exit::State, e.to_string())),
-            },
-            Action::WaitForLocks { holder } => {
-                let _ = journal("blocked", json!({ "lock": holder }));
-                println!(
-                    "blocked: lock {holder} is held by another run; waiting (Ctrl-C to cancel)"
-                );
-                Some(wait_for_locks(store, &locks, &mut held, term))
-            }
-            Action::CheckTrees => {
-                started_at = Some(now());
-                let changed = trees_changed(&p, config);
-                let _ = journal("tree-checked", json!({ "changed": changed }));
-                Some(Input::TreesChecked { changed })
-            }
-            Action::StartStep => {
-                let _ = journal("step-started", json!({ "n": 1 }));
-                let r = run_the_step(&p, config, store, locks.clone(), term)?;
-                let end = r.end.clone();
-                print_gates(&r.record);
-                ran = Some(r);
-                Some(Input::StepEnded(end))
-            }
-            Action::KillStep => None,
-            Action::AskWaiver { gates } => Some(ask_waivers(
-                &gates,
-                &mut ran,
-                &mut approvals,
-                &by,
-                &journal,
-                term,
-            )),
-            Action::ReleaseLocks => {
-                held = None;
-                let _ = journal("lock-released", json!({ "locks": locks }));
-                None
-            }
-            Action::End { state, reason } => {
-                ended = Some((state, reason));
-                None
-            }
-        };
-        if let Some(input) = input {
-            actions.extend(engine.input(input).map_err(engine_fail)?);
-        }
-    }
-    drop(held);
-    let (state, reason) = ended.unwrap_or((RunState::Failed, Some("engine")));
-    let outcome = engine.step_outcome();
-    let mut steps = Vec::new();
-    if let Some(mut r) = ran {
-        r.record.outcome = outcome;
-        r.record.reason = engine.step_reason().map(str::to_owned);
-        if outcome == Some(StepOutcome::Waived) {
-            for g in &mut r.record.gates {
-                if g.waiver.is_some() {
-                    g.result = GateResult::Waived;
-                }
-            }
-        }
-        let _ = journal(
-            "step-ended",
-            json!({ "n": 1, "outcome": outcome.map(StepOutcome::as_str), "rc": r.record.rc, "reason": r.record.reason }),
-        );
-        steps.push(r.record);
-    }
-    let record = RunRecord {
-        record_schema: runs::RECORD_SCHEMA,
-        ordo_version: env!("CARGO_PKG_VERSION").into(),
-        run: p.run_id.clone(),
-        project: config.id.clone(),
-        kind: RunKind::Block,
-        title: p.block.title.clone(),
-        state,
-        reason: reason.map(str::to_owned),
-        release_required: p.release_required,
-        created: created_at,
-        started: started_at,
-        ended: Some(now()),
-        duration_ms: u64::try_from(start.elapsed().as_millis()).ok(),
-        definition: definition(project, &p),
-        trees: p.trees.clone(),
-        approvals,
-        inputs: BTreeMap::new(),
-        executors: BTreeMap::from([(
-            p.name.clone(),
-            ExecutorRecord {
-                snapshot_sha256: p.snapshot_sha256.clone(),
-                verified: false,
-            },
-        )]),
-        steps,
-        finally: Vec::new(),
-        obligations: ObligationsRecord::default(),
-        release: None,
-    };
-    store.write_record(&record).map_err(internal("record"))?;
-    journal(
-        "ended",
-        json!({ "state": runs::state_name(state), "reason": reason, "outcome": outcome.map(StepOutcome::as_str) }),
-    )
-    .map_err(internal("journal"))?;
-    println!(
-        "{}: {}{}",
-        p.run_id,
-        runs::state_name(state),
-        reason.map(|r| format!(" ({r})")).unwrap_or_default()
-    );
-    if p.release_required {
-        println!("the agent sees output after `ordo release {}`", p.run_id);
-    }
-    Ok(exit_for(state, outcome.map(StepOutcome::as_str), reason))
-}
-
-fn definition(project: &Project, p: &Prepared) -> Definition {
-    let (git_ref, commit, blobs) = match &project.source {
-        Source::Worktree => (None, None, BTreeMap::new()),
-        Source::Ref {
-            name,
-            commit,
-            blobs,
-        } => (Some(name.clone()), Some(commit.clone()), blobs.clone()),
-    };
-    Definition {
-        source: DefinitionSource::Submission,
-        git_ref,
-        commit,
-        blobs,
-        submission_sha256: Some(p.submission_sha256.clone()),
-        submitted_by: p.block.submitted_by.clone(),
-        context: p.block.context.clone(),
-    }
-}
-
-fn engine_fail(e: ordo_engine::Unexpected) -> Fail {
-    Fail::new(Exit::Internal, e.to_string())
-}
-
-fn trees_changed(p: &Prepared, config: &ProjectConfig) -> bool {
-    let Some(probe) = &p.probe else {
-        return false;
-    };
-    let now = check_tree(&p.name, &p.executor, probe, config);
-    let before = &p.trees[0];
-    now.head != before.head || now.dirty != before.dirty || now.error != before.error
-}
-
-fn wait_for_locks(
-    store: &ProjectStore,
-    locks: &[String],
-    held: &mut Option<HeldLocks>,
-    term: &mut Term,
-) -> Input {
-    loop {
-        std::thread::sleep(std::time::Duration::from_millis(500));
-        if term.interrupted() && term.yes("cancel the run? [y/N] ") {
-            return Input::Cancel;
-        }
-        match acquire_all(store.dir(), locks) {
-            Ok(h) => {
-                *held = Some(h);
-                return Input::LocksAcquired;
-            }
-            Err(LockError::Busy(_)) => {}
-            Err(_) => return Input::Cancel,
-        }
-    }
-}
-
-fn ask_waivers(
-    gates: &[String],
-    ran: &mut Option<Ran>,
-    approvals: &mut Vec<Approval>,
-    by: &str,
-    journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
-    term: &mut Term,
-) -> Input {
-    let Some(gate) = gates.first() else {
-        return Input::WaiverDeclined;
-    };
-    let prompt =
-        format!("gate {gate} failed and is waivable; note to waive it (empty: do not waive): ");
-    let note = match term.ask(&prompt) {
-        Line::Text(t) if !t.trim().is_empty() => t.trim().to_owned(),
-        Line::Interrupt => return Input::Cancel,
-        _ => return Input::WaiverDeclined,
-    };
-    let at = now();
-    if let Some(r) = ran.as_mut()
-        && let Some(g) = r.record.gates.iter_mut().find(|g| &g.name == gate)
-    {
-        g.waiver = Some(Waiver {
-            note: note.clone(),
-            by: by.into(),
-            at: at.clone(),
-        });
-    }
-    approvals.push(Approval {
-        what: format!("waiver:{STEP_ID}/{gate}"),
-        by: by.into(),
-        at,
-        sha256: String::new(),
-        lints: Vec::new(),
-    });
-    let _ = journal("waived", json!({ "gate": gate }));
-    Input::Waived { gate: gate.clone() }
-}
-
 /// `ordo release <run>`: the human releases a record to the agent (spec 12.4).
 pub fn release(flag: Option<&std::path::Path>, run: &str) -> CmdResult {
     if term::agent_context() {
@@ -1226,34 +466,7 @@ pub fn prune(flag: Option<&std::path::Path>) -> CmdResult {
 
 #[cfg(test)]
 mod tests {
-    use ordo_model::project::Redact;
-
-    use super::{redact_rules, tty_refusal};
-    use crate::exit::Exit;
-
-    #[test]
-    fn a_redaction_rule_that_does_not_compile_is_an_error_naming_it() {
-        let text = "schema = 1\nid = \"p\"\nname = \"p\"\n[executors]\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n";
-        let mut config = ordo_config::project_from_toml(text).unwrap_or_else(|e| panic!("{e}"));
-        config.policy.redact.push(Redact {
-            name: "token".into(),
-            pattern: "tok-[a-z]+".into(),
-        });
-        assert!(redact_rules(&config).is_ok());
-        config.policy.redact.push(Redact {
-            name: "broken".into(),
-            pattern: "(unclosed".into(),
-        });
-        let Err(fail) = redact_rules(&config) else {
-            panic!("a broken rule compiled");
-        };
-        assert_eq!(fail.exit, Exit::Invalid);
-        assert!(
-            fail.message.contains("policy.redact.broken"),
-            "{}",
-            fail.message
-        );
-    }
+    use super::tty_refusal;
 
     #[test]
     fn without_the_outer_job_only_tty_blocks_are_refused() {
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t2-2.patch"
Remove-Item "$env:TEMP\p1-t2-2.patch"
```

File `crates/ordo-cli/src/driver.rs` (full contents):

```rust
//! The run driver (spec 11): prepares the approval document of a taken block, checks its trees,
//! and drives the engine through the run: locks, the tree re-check, the step, gates, waivers,
//! the record. Only the operator client calls it, after the human approved (hard rule 3); the
//! executed text is the in-memory approved copy.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

use ordo_config::check::{lints, parse_duration};
use ordo_engine::{Action, BlockRun, Cause, FailedGate, Input, StepEnd};
use ordo_exec::dirty::{self, CopyPlace, Policy};
use ordo_exec::env::{child_env, os_minimum, resolve_program};
use ordo_exec::git::{Git, Global, Place, native};
use ordo_exec::process::{Control, End, StepRun, StepSpec, run_step, sha256_hex};
use ordo_exec::redact::{Rule, Rules};
use ordo_exec::stream::{StepStreams, Stream};
use ordo_model::project::{Executor, FileHandoff, Handoff, ReleaseMode, Target};
use ordo_model::record::{
    Approval, ApprovalLint, Definition, DefinitionSource, ExecutorRecord, GateRecord, GateResult,
    Io, NameValue, ObligationsRecord, RunKind, RunRecord, RunState, StepOutcome, StepRecord,
    StepType, TreeKind, TreeRecord, Waiver, Warning,
};
use ordo_model::{ProjectConfig, Submission};
use ordo_store::ProjectStore;
use ordo_store::locks::{HeldLocks, LockError, acquire_all};
use serde_json::{Value, json};

use crate::ctx::{Project, Source, var};
use crate::exit::{CmdResult, Exit, Fail};
use crate::runs::{self, event, exit_for, now};
use crate::term::{self, Line, Passthrough, Term};

/// The step id of a block's single step.
pub const STEP_ID: &str = "block";

/// Maps an I/O error to an internal failure naming `what`.
pub fn internal(what: &str) -> impl Fn(std::io::Error) -> Fail + '_ {
    move |e| Fail::new(Exit::Internal, format!("{what}: {e}"))
}

/// A tree to check at approval and again at the actual start.
struct Probe {
    git: Git,
    copy: CopyPlace,
}

/// Everything the approval view shows and the run uses, in memory.
pub struct Prepared {
    /// The submission.
    pub block: Submission,
    /// The executor's name.
    pub name: String,
    /// The executor table.
    pub executor: Executor,
    /// The executor's program, resolved on PATH.
    pub program: Option<PathBuf>,
    /// The step text: preamble and script.
    pub text: String,
    nonce: String,
    run_id: String,
    /// Lint findings shown at approval.
    pub lints: Vec<ApprovalLint>,
    /// The trees as checked at approval.
    pub trees: Vec<TreeRecord>,
    probe: Option<Probe>,
    snapshot_sha256: String,
    submission_sha256: String,
    /// Whether output needs a release before the agent reads it.
    pub release_required: bool,
    /// The approval document's sha256.
    pub doc_sha256: String,
}

/// The `created` event's fields for a taken block.
pub fn created_fields(p: &Prepared, sub: &str) -> Value {
    json!({
        "submission": sub, "kind": "block", "title": p.block.title,
        "submission_sha256": p.submission_sha256, "submitted_by": p.block.submitted_by,
        "context": p.block.context, "release_required": p.release_required,
    })
}

/// The kind of a tree's policy refusal: `dirty`, `filter` (a filter driver not allowed) or
/// `dirty-check-failed`; the run's reason is `policy-<kind>`.
pub fn tree_kind(tree: &TreeRecord) -> &'static str {
    match &tree.error {
        Some(e) if e.contains("filter driver") => "filter",
        Some(_) => dirty::FAILED,
        None => "dirty",
    }
}

/// The project's redaction rules, compiled. A rule that does not compile is an error naming it
/// (exit 10), never dropped: redaction must not fail open. The semantic checks at load refuse
/// such a rule already; this is the second line.
pub fn redact_rules(config: &ProjectConfig) -> Result<Rules, Fail> {
    let mut rules = Vec::with_capacity(config.policy.redact.len());
    for r in &config.policy.redact {
        let rule = Rule::new(&r.name, &r.pattern).map_err(|e| {
            Fail::new(
                Exit::Invalid,
                format!("policy.redact.{}: the rule does not compile: {e}", r.name),
            )
        })?;
        rules.push(rule);
    }
    Ok(Rules::new(rules))
}

fn probe_for(name: &str, e: &Executor, store: &ProjectStore) -> Result<Option<Probe>, Fail> {
    let (Some(workdir), Some(git)) = (&e.workdir, &e.git) else {
        return Ok(None);
    };
    let lookup = |k: &str| var(k);
    let minimum: Vec<(String, String)> = os_minimum(ordo_exec::env::host_os())
        .iter()
        .filter_map(|k| var(k).map(|v| ((*k).to_owned(), v)))
        .collect();
    let probe = match &e.argv_prefix {
        None => {
            let path = var("PATH");
            let ext = var("PATHEXT");
            let program =
                resolve_program(git, path.as_deref(), ext.as_deref()).ok_or_else(|| {
                    Fail::new(
                        Exit::State,
                        format!("executors.{name}: git {git:?} does not resolve"),
                    )
                })?;
            let place = native(&program, child_env(None, &lookup), &store.tmp().join("git"))
                .map_err(internal("git"))?;
            Probe {
                git: Git {
                    place,
                    workdir: workdir.clone(),
                    global: Global::Excluded,
                },
                copy: CopyPlace::Native(store.tmp()),
            }
        }
        Some(prefix) => {
            let prefix = prefix
                .iter()
                .map(|a| a.replace("{workdir}", workdir))
                .collect();
            Probe {
                git: Git {
                    place: Place::Namespace {
                        prefix,
                        git: git.clone(),
                        env: minimum,
                        user: Vec::new(),
                    },
                    workdir: workdir.clone(),
                    global: Global::Excluded,
                },
                copy: CopyPlace::Namespace,
            }
        }
    };
    Ok(Some(probe))
}

fn check_tree(name: &str, e: &Executor, probe: &Probe, config: &ProjectConfig) -> TreeRecord {
    let policy = Policy {
        mode: config.policy.adhoc.dirty,
        ignore: &config.policy.adhoc.dirty_ignore,
        allowed_filters: &config.policy.git.allowed_filters,
    };
    let c = dirty::check(&probe.git, &policy, &probe.copy);
    TreeRecord {
        executor: name.into(),
        tree: TreeKind::Git,
        workdir: e.workdir.clone(),
        head: c.head,
        dirty: c.error.is_none().then_some(!c.dirty.is_empty()),
        dirty_ignore: config.policy.adhoc.dirty_ignore.clone(),
        filters_ran: c.filters_ran,
        filters_undefined: c.filters_undefined,
        global_config: c.global_config,
        policy: Some(c.outcome),
        error: c
            .error
            .or_else(|| (!c.dirty.is_empty()).then(|| format!("dirty: {}", c.dirty.join(", ")))),
    }
}

/// Builds the approval document of a checked block: the step text with its preamble, the tree checks, the lints and the document hash.
pub fn prepare(
    project: &Project,
    store: &ProjectStore,
    block: Submission,
    bytes: &[u8],
) -> Result<Prepared, Fail> {
    let config = &project.config;
    let name = block.executor.clone();
    let executor = config
        .executors
        .get(&name)
        .cloned()
        .ok_or_else(|| Fail::new(Exit::Invalid, format!("executor {name} is not defined")))?;
    let program = resolve_program(
        &executor.program,
        var("PATH").as_deref(),
        var("PATHEXT").as_deref(),
    );
    let suffix = ordo_store::files::random_hex(2).map_err(internal("random"))?;
    let run_id = ordo_store::files::new_id('r', jiff::Timestamp::now(), &suffix);
    let nonce = ordo_store::files::random_hex(16).map_err(internal("random"))?;
    let values = ordo_exec::preamble::Values {
        run_id: run_id.clone(),
        step_id: STEP_ID.into(),
        nonce: nonce.clone(),
        artifacts: None,
        artifact_paths: Vec::new(),
        inputs: Vec::new(),
        vars: Vec::new(),
    };
    let preamble = ordo_exec::preamble::render(executor.dialect, &values, executor.init.as_deref())
        .map_err(|e| Fail::new(Exit::Invalid, e.to_string()))?;
    let text = ordo_exec::preamble::step_text(&preamble, &block.script);
    let probe = probe_for(&name, &executor, store)?;
    let trees = match &probe {
        Some(p) => vec![check_tree(&name, &executor, p, config)],
        None => vec![TreeRecord {
            executor: name.clone(),
            tree: TreeKind::None,
            workdir: None,
            head: None,
            dirty: None,
            dirty_ignore: Vec::new(),
            filters_ran: Vec::new(),
            filters_undefined: Vec::new(),
            global_config: false,
            policy: None,
            error: None,
        }],
    };
    let table =
        serde_json::to_value(&executor).map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    let snapshot_sha256 = sha256_hex(table.to_string().as_bytes());
    let lints = lints(config, &block.script);
    let release_required = config.policy.release.default == ReleaseMode::Required;
    let submission_sha256 = sha256_hex(bytes);
    let doc = json!({
        "kind": "block",
        "run": run_id,
        "submission": block,
        "submission_sha256": submission_sha256,
        "executor": { "name": name, "table": table, "snapshot_sha256": snapshot_sha256,
                      "verified": false, "program": program },
        "step_text": text,
        "lints": lints,
        "trees": trees,
        "release_required": release_required,
    });
    let doc_sha256 = sha256_hex(doc.to_string().as_bytes());
    Ok(Prepared {
        block,
        name,
        executor,
        program,
        text,
        nonce,
        run_id,
        lints,
        trees,
        probe,
        snapshot_sha256,
        submission_sha256,
        release_required,
        doc_sha256,
    })
}

struct StepControl<'a> {
    term: &'a mut Term,
    echo: bool,
}

impl Control for StepControl<'_> {
    fn cancel_requested(&mut self) -> bool {
        if !self.term.interrupted() {
            return false;
        }
        self.term.yes("\r\ncancel the run? [y/N] ")
    }

    fn now(&self) -> String {
        now()
    }

    fn output(&mut self, stream: Stream, bytes: &[u8]) {
        use std::io::Write;
        if !self.echo {
            return;
        }
        let _ = match stream {
            Stream::Err => std::io::stderr().write_all(bytes),
            _ => std::io::stdout().write_all(bytes),
        };
    }
}

struct NoRefs;

impl ordo_gate::compare::Resolve for NoRefs {
    fn resolve(&self, _path: &str) -> Option<String> {
        None
    }
}

/// The step's record as it ran, gates evaluated.
struct Ran {
    record: StepRecord,
    end: StepEnd,
}

fn spec_for(p: &Prepared) -> StepSpec {
    let lookup = |k: &str| var(k);
    let e = &p.executor;
    StepSpec {
        program: p
            .program
            .clone()
            .unwrap_or_else(|| PathBuf::from(&e.program)),
        args: e.args.clone(),
        handoff: e.handoff,
        file: e.file.clone(),
        run_id: p.run_id.clone(),
        step_n: 1,
        env: child_env(e.env.as_ref(), &lookup),
        cwd: e
            .workdir
            .clone()
            .filter(|_| e.argv_prefix.is_none())
            .map(PathBuf::from),
        text: p.text.clone(),
        timeout: p
            .block
            .timeout
            .as_deref()
            .and_then(|t| parse_duration(t).ok()),
    }
}

fn run_the_step(
    p: &Prepared,
    config: &ProjectConfig,
    store: &ProjectStore,
    locks: Vec<String>,
    term: &mut Term,
) -> Result<Ran, Fail> {
    let dir = store.run_dir(&p.run_id).join("steps").join("1");
    let mut streams =
        StepStreams::create(&dir, redact_rules(config)?).map_err(internal("streams"))?;
    let spec = spec_for(p);
    let started = now();
    let (run, io): (StepRun, Io) = if p.block.tty {
        let io = if cfg!(windows) {
            Io::Conpty
        } else {
            Io::UnixPty
        };
        let mut screen = Passthrough::enter(term);
        let run =
            ordo_exec::pty::run_pty_step(&spec, &mut streams, &mut NoCancel, Some(&mut screen));
        drop(screen);
        (run, io)
    } else {
        let mut control = StepControl { term, echo: true };
        (run_step(&spec, &mut streams, &mut control), Io::Pipe)
    };
    let ended = now();
    let normalised = ordo_exec::normalise::normalise(streams.stdout());
    let parsed = ordo_gate::contract::parse(&normalised.lines, &p.nonce);
    let eval = ordo_gate::eval::evaluate(&p.block.gates, p.block.rc, run.rc, &parsed, &NoRefs);
    let mut failed = Vec::new();
    let mut gates = Vec::new();
    for (o, spec) in eval.gates.iter().zip(&p.block.gates) {
        let pass = o.passed();
        if !pass {
            failed.push(FailedGate {
                name: spec.name.clone(),
                waivable: spec.is_waivable(),
            });
        }
        gates.push(GateRecord {
            name: spec.name.clone(),
            source: "contract".into(),
            declared: o.declared.clone(),
            resolved: o.resolved.clone(),
            actual: o.actual.as_deref().map(|a| streams.rules_mut().value(a)),
            result: if pass {
                GateResult::Pass
            } else {
                GateResult::Fail
            },
            reason: o.reason.map(|r| r.code().to_owned()),
            line: o.line,
            input_waived: false,
            waiver: None,
        });
    }
    let infos = eval
        .infos
        .iter()
        .map(|(n, v)| NameValue {
            name: n.clone(),
            value: streams.rules_mut().value(v),
        })
        .collect();
    let vars = eval
        .vars
        .iter()
        .map(|(n, v)| NameValue {
            name: n.clone(),
            value: streams.rules_mut().value(v),
        })
        .collect();
    let cause = match run.end {
        End::Exited => Cause::Exited,
        End::Timeout => Cause::Timeout,
        End::Cancelled => Cause::Cancelled,
        End::Handoff(_) => Cause::Handoff,
        End::Spawn(_) => Cause::Spawn,
    };
    let mut warnings: Vec<Warning> = eval
        .warnings
        .iter()
        .map(|(c, d)| Warning {
            code: c.clone(),
            detail: d.clone(),
        })
        .collect();
    if let End::Handoff(m) | End::Spawn(m) = &run.end {
        warnings.push(Warning {
            code: cause_code(cause).into(),
            detail: m.clone(),
        });
        eprintln!("ordo: {m}");
    }
    if let Some((code, name)) = &eval.bad_value {
        warnings.push(Warning {
            code: (*code).into(),
            detail: format!("::set {name}"),
        });
    }
    let text = streams.rules_mut().value(&p.text);
    let record = StepRecord {
        n: 1,
        stage: None,
        id: STEP_ID.into(),
        step_type: StepType::Run,
        executor: p.name.clone(),
        handoff: p.executor.handoff,
        handoff_sha256: run.handoff_sha256.clone(),
        handoff_encoding: match p.executor.handoff {
            Handoff::File => p.executor.file.as_ref().map(FileHandoff::encoding),
            Handoff::Stdin => None,
        },
        io,
        text,
        started: Some(started),
        ended: Some(ended),
        rc_expected: p.block.rc,
        rc: run.rc,
        killed: run.killed,
        outcome: None,
        reason: None,
        locks,
        normaliser: ordo_exec::normalise::VERSION,
        no_gates: p.block.no_gates.clone(),
        gates,
        parsed: BTreeMap::new(),
        infos,
        vars,
        warnings,
        redactions: streams.rules_mut().counts().clone(),
        lossy_chars: normalised.lossy,
        artifacts: Vec::new(),
        output: streams.outputs(),
    };
    let end = StepEnd {
        cause,
        remote: p.executor.target == Target::Remote,
        rc_ok: eval.rc_ok,
        failed,
        bad_value: eval.bad_value.as_ref().map(|(code, _)| *code),
    };
    Ok(Ran { record, end })
}

fn cause_code(c: Cause) -> &'static str {
    match c {
        Cause::Handoff => "handoff",
        Cause::Spawn => "spawn",
        _ => "step",
    }
}

/// tty steps: the program owns Ctrl-C (raw mode sends it to the PTY); the operator cancels with
/// Ctrl-] through the passthrough (D24); the timeout stays.
struct NoCancel;

impl Control for NoCancel {
    fn cancel_requested(&mut self) -> bool {
        false
    }
    fn now(&self) -> String {
        now()
    }
}

/// Prints a step's gate table.
pub fn print_gates(record: &StepRecord) {
    if record.gates.is_empty() {
        return;
    }
    println!("{:<24} {:<28} {:<24} result", "gate", "expected", "actual");
    for g in &record.gates {
        let expected = serde_json::to_value(&g.declared)
            .ok()
            .and_then(|mut v| {
                let o = v.as_object_mut()?;
                o.remove("name");
                o.remove("waivable");
                Some(Value::Object(o.clone()).to_string())
            })
            .unwrap_or_default();
        let result = match g.result {
            GateResult::Pass => "pass".to_owned(),
            GateResult::Fail => format!("FAIL ({})", g.reason.as_deref().unwrap_or("?")),
            GateResult::Waived => "waived".to_owned(),
        };
        println!(
            "{:<24} {:<28} {:<24} {result}",
            g.name,
            expected,
            g.actual.as_deref().unwrap_or("-")
        );
    }
}

/// Runs an approved block: journal, locks, tree re-check, the step, gates and waivers, then the record.
pub fn execute(
    project: &Project,
    store: &ProjectStore,
    sub: &str,
    p: Prepared,
    term: &mut Term,
) -> CmdResult {
    let config = &project.config;
    let start = Instant::now();
    let created_at = now();
    store.create_run(&p.run_id).map_err(internal("run"))?;
    let journal =
        |ev: &str, fields: Value| store.append_event(&p.run_id, &event(ev, start, fields));
    journal("created", created_fields(&p, sub)).map_err(internal("journal"))?;
    let by = term::operator();
    journal("approved", json!({ "sha256": p.doc_sha256, "by": by }))
        .map_err(internal("journal"))?;
    let _ = store.finish_take(sub);
    let mut approvals = vec![Approval {
        what: "run".into(),
        by: by.clone(),
        at: now(),
        sha256: p.doc_sha256.clone(),
        lints: p.lints.clone(),
    }];
    let mut locks: Vec<String> = p.block.locks.clone();
    locks.extend(p.executor.locks.iter().cloned());
    locks.sort();
    locks.dedup();
    let mut engine = BlockRun::new();
    let mut held: Option<HeldLocks> = None;
    let mut ran: Option<Ran> = None;
    let mut started_at = None;
    let mut actions: VecDeque<Action> = engine.input(Input::Approved).map_err(engine_fail)?.into();
    let mut ended: Option<(RunState, Option<&'static str>)> = None;
    while let Some(action) = actions.pop_front() {
        let input = match action {
            Action::AcquireLocks => match acquire_all(store.dir(), &locks) {
                Ok(h) => {
                    held = Some(h);
                    let _ = journal("lock-acquired", json!({ "locks": locks }));
                    Some(Input::LocksAcquired)
                }
                Err(LockError::Busy(holder)) => Some(Input::LocksBusy { holder }),
                Err(e) => return Err(Fail::new(Exit::State, e.to_string())),
            },
            Action::WaitForLocks { holder } => {
                let _ = journal("blocked", json!({ "lock": holder }));
                println!(
                    "blocked: lock {holder} is held by another run; waiting (Ctrl-C to cancel)"
                );
                Some(wait_for_locks(store, &locks, &mut held, term))
            }
            Action::CheckTrees => {
                started_at = Some(now());
                let changed = trees_changed(&p, config);
                let _ = journal("tree-checked", json!({ "changed": changed }));
                Some(Input::TreesChecked { changed })
            }
            Action::StartStep => {
                let _ = journal("step-started", json!({ "n": 1 }));
                let r = run_the_step(&p, config, store, locks.clone(), term)?;
                let end = r.end.clone();
                print_gates(&r.record);
                ran = Some(r);
                Some(Input::StepEnded(end))
            }
            Action::KillStep => None,
            Action::AskWaiver { gates } => Some(ask_waivers(
                &gates,
                &mut ran,
                &mut approvals,
                &by,
                &journal,
                term,
            )),
            Action::ReleaseLocks => {
                held = None;
                let _ = journal("lock-released", json!({ "locks": locks }));
                None
            }
            Action::End { state, reason } => {
                ended = Some((state, reason));
                None
            }
        };
        if let Some(input) = input {
            actions.extend(engine.input(input).map_err(engine_fail)?);
        }
    }
    drop(held);
    let (state, reason) = ended.unwrap_or((RunState::Failed, Some("engine")));
    let outcome = engine.step_outcome();
    let mut steps = Vec::new();
    if let Some(mut r) = ran {
        r.record.outcome = outcome;
        r.record.reason = engine.step_reason().map(str::to_owned);
        if outcome == Some(StepOutcome::Waived) {
            for g in &mut r.record.gates {
                if g.waiver.is_some() {
                    g.result = GateResult::Waived;
                }
            }
        }
        let _ = journal(
            "step-ended",
            json!({ "n": 1, "outcome": outcome.map(StepOutcome::as_str), "rc": r.record.rc, "reason": r.record.reason }),
        );
        steps.push(r.record);
    }
    let record = RunRecord {
        record_schema: runs::RECORD_SCHEMA,
        ordo_version: env!("CARGO_PKG_VERSION").into(),
        run: p.run_id.clone(),
        project: config.id.clone(),
        kind: RunKind::Block,
        title: p.block.title.clone(),
        state,
        reason: reason.map(str::to_owned),
        release_required: p.release_required,
        created: created_at,
        started: started_at,
        ended: Some(now()),
        duration_ms: u64::try_from(start.elapsed().as_millis()).ok(),
        definition: definition(project, &p),
        trees: p.trees.clone(),
        approvals,
        inputs: BTreeMap::new(),
        executors: BTreeMap::from([(
            p.name.clone(),
            ExecutorRecord {
                snapshot_sha256: p.snapshot_sha256.clone(),
                verified: false,
            },
        )]),
        steps,
        finally: Vec::new(),
        obligations: ObligationsRecord::default(),
        release: None,
    };
    store.write_record(&record).map_err(internal("record"))?;
    journal(
        "ended",
        json!({ "state": runs::state_name(state), "reason": reason, "outcome": outcome.map(StepOutcome::as_str) }),
    )
    .map_err(internal("journal"))?;
    println!(
        "{}: {}{}",
        p.run_id,
        runs::state_name(state),
        reason.map(|r| format!(" ({r})")).unwrap_or_default()
    );
    if p.release_required {
        println!("the agent sees output after `ordo release {}`", p.run_id);
    }
    Ok(exit_for(state, outcome.map(StepOutcome::as_str), reason))
}

fn definition(project: &Project, p: &Prepared) -> Definition {
    let (git_ref, commit, blobs) = match &project.source {
        Source::Worktree => (None, None, BTreeMap::new()),
        Source::Ref {
            name,
            commit,
            blobs,
        } => (Some(name.clone()), Some(commit.clone()), blobs.clone()),
    };
    Definition {
        source: DefinitionSource::Submission,
        git_ref,
        commit,
        blobs,
        submission_sha256: Some(p.submission_sha256.clone()),
        submitted_by: p.block.submitted_by.clone(),
        context: p.block.context.clone(),
    }
}

fn engine_fail(e: ordo_engine::Unexpected) -> Fail {
    Fail::new(Exit::Internal, e.to_string())
}

fn trees_changed(p: &Prepared, config: &ProjectConfig) -> bool {
    let Some(probe) = &p.probe else {
        return false;
    };
    let now = check_tree(&p.name, &p.executor, probe, config);
    let before = &p.trees[0];
    now.head != before.head || now.dirty != before.dirty || now.error != before.error
}

fn wait_for_locks(
    store: &ProjectStore,
    locks: &[String],
    held: &mut Option<HeldLocks>,
    term: &mut Term,
) -> Input {
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if term.interrupted() && term.yes("cancel the run? [y/N] ") {
            return Input::Cancel;
        }
        match acquire_all(store.dir(), locks) {
            Ok(h) => {
                *held = Some(h);
                return Input::LocksAcquired;
            }
            Err(LockError::Busy(_)) => {}
            Err(_) => return Input::Cancel,
        }
    }
}

fn ask_waivers(
    gates: &[String],
    ran: &mut Option<Ran>,
    approvals: &mut Vec<Approval>,
    by: &str,
    journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
    term: &mut Term,
) -> Input {
    let Some(gate) = gates.first() else {
        return Input::WaiverDeclined;
    };
    let prompt =
        format!("gate {gate} failed and is waivable; note to waive it (empty: do not waive): ");
    let note = match term.ask(&prompt) {
        Line::Text(t) if !t.trim().is_empty() => t.trim().to_owned(),
        Line::Interrupt => return Input::Cancel,
        _ => return Input::WaiverDeclined,
    };
    let at = now();
    if let Some(r) = ran.as_mut()
        && let Some(g) = r.record.gates.iter_mut().find(|g| &g.name == gate)
    {
        g.waiver = Some(Waiver {
            note: note.clone(),
            by: by.into(),
            at: at.clone(),
        });
    }
    approvals.push(Approval {
        what: format!("waiver:{STEP_ID}/{gate}"),
        by: by.into(),
        at,
        sha256: String::new(),
        lints: Vec::new(),
    });
    let _ = journal("waived", json!({ "gate": gate }));
    Input::Waived { gate: gate.clone() }
}

#[cfg(test)]
mod tests {
    use ordo_model::project::Redact;

    use super::redact_rules;
    use crate::exit::Exit;

    #[test]
    fn a_redaction_rule_that_does_not_compile_is_an_error_naming_it() {
        let text = "schema = 1\nid = \"p\"\nname = \"p\"\n[executors]\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n";
        let mut config = ordo_config::project_from_toml(text).unwrap_or_else(|e| panic!("{e}"));
        config.policy.redact.push(Redact {
            name: "token".into(),
            pattern: "tok-[a-z]+".into(),
        });
        assert!(redact_rules(&config).is_ok());
        config.policy.redact.push(Redact {
            name: "broken".into(),
            pattern: "(unclosed".into(),
        });
        let Err(fail) = redact_rules(&config) else {
            panic!("a broken rule compiled");
        };
        assert_eq!(fail.exit, Exit::Invalid);
        assert!(
            fail.message.contains("policy.redact.broken"),
            "{}",
            fail.message
        );
    }
}
```

File `crates/ordo-cli/src/main.rs` (exact diff; save the block as `$env:TEMP\p1-t2-3.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/main.rs b/crates/ordo-cli/src/main.rs
index c19b2a6..4767fc2 100644
--- a/crates/ordo-cli/src/main.rs
+++ b/crates/ordo-cli/src/main.rs
@@ -4,6 +4,7 @@
 mod agent;
 mod approve;
 mod ctx;
+mod driver;
 mod exit;
 mod read;
 mod runs;
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t2-3.patch"
Remove-Item "$env:TEMP\p1-t2-3.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 60 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/approve.rs' 'crates/ordo-cli/src/driver.rs' 'crates/ordo-cli/src/main.rs'
  git commit -q -m 'P1-T2: pull the run driver out of approve.rs'
  "committed P1-T2"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T2
```

### P1-T3: pipeline model, start requests and schema/v1/pipeline.json

**Goal:** The pipeline model, start requests and `schema/v1/pipeline.json`.

**Files**

- Modify `crates/ordo-cli/src/main.rs` (blob `9d4d1b3b32040b15de1391e86709ad43993ce809`)
- Modify `crates/ordo-config/src/lib.rs` (blob `d2c35134b3451fbfbd6daab3d0c2716496e2ae3c`)
- Modify `crates/ordo-model/src/lib.rs` (blob `5952aa8416eb2d5accdf508dd52be54d8a7de9e1`)
- Create `crates/ordo-model/src/pipeline.rs` (blob `d33631423c60f039f28d1ca3ca030ce8c3e3b9ad`)
- Modify `crates/ordo-model/src/submission.rs` (blob `fba610b338078ed13d108c0eee0aa622db3dd9c0`)
- Create `schema/v1/pipeline.json` (blob `93711f8ec07ca63672dfbeae678796dbe70f87a3`)
- Modify `schema/v1/submission.json` (blob `0f9c163f435359d69865e25f55b171e08585d9dd`)

`schema/v1/*.json` is generated from the types with `cargo run -p ordo-cli -- schema --write` (hard rule 12).

**Step 1 — write the files**

File `crates/ordo-cli/src/main.rs` (exact diff; save the block as `$env:TEMP\p1-t3-4.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/main.rs b/crates/ordo-cli/src/main.rs
index 4767fc2..9d4d1b3 100644
--- a/crates/ordo-cli/src/main.rs
+++ b/crates/ordo-cli/src/main.rs
@@ -255,7 +255,7 @@ fn schema(name: Option<&str>, write: bool) -> CmdResult {
         None => {
             return Err(Fail::new(
                 Exit::Usage,
-                "name a schema (project, record, submission) or pass --write",
+                "name a schema (pipeline, project, record, submission) or pass --write",
             ));
         }
     };
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t3-4.patch"
Remove-Item "$env:TEMP\p1-t3-4.patch"
```

File `crates/ordo-config/src/lib.rs` (exact diff; save the block as `$env:TEMP\p1-t3-5.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-config/src/lib.rs b/crates/ordo-config/src/lib.rs
index dc94bbb..d2c3513 100644
--- a/crates/ordo-config/src/lib.rs
+++ b/crates/ordo-config/src/lib.rs
@@ -9,7 +9,7 @@ pub mod check;
 
 use std::path::{Path, PathBuf};
 
-use ordo_model::{ProjectConfig, SCHEMA_MAJORS, Submission, UserConfig};
+use ordo_model::{Pipeline, ProjectConfig, SCHEMA_MAJORS, StartRequest, Submission, UserConfig};
 use serde::de::DeserializeOwned;
 
 /// The version of this binary, compared with `min_ordo`.
@@ -173,6 +173,24 @@ pub fn submission_from_json(text: &str) -> Result<Submission, LoadError> {
     from_json("submission", text)
 }
 
+/// Loads a pipeline file; `what` names it (its path) in errors.
+pub fn pipeline_from_toml(what: &str, text: &str) -> Result<Pipeline, LoadError> {
+    from_toml(what, text)
+}
+
+/// Loads a pipeline start request.
+pub fn start_from_json(text: &str) -> Result<StartRequest, LoadError> {
+    from_json("start request", text)
+}
+
+/// A queued submission's kind, read leniently from its JSON: `Some("block")`, `Some("start")`,
+/// or whatever string `kind` holds; `None` when the text is not a JSON object with a string
+/// `kind`.
+pub fn submission_kind(text: &str) -> Option<String> {
+    let value: serde_json::Value = serde_json::from_str(text).ok()?;
+    value.get("kind")?.as_str().map(str::to_owned)
+}
+
 /// The `dirty_ignore` (and later `choices.glob`, `pipelines`) globs: globset syntax, `/` as the
 /// separator on every OS, case-insensitive on Windows and case-sensitive on Linux (spec 3).
 pub fn globs(patterns: &[String]) -> Result<globset::GlobSet, String> {
@@ -275,6 +293,87 @@ default = "required"
         assert_eq!(code(submission_from_json("{")), Some("syntax"));
     }
 
+    const PIPELINE: &str = r#"
+schema = 1
+id = "tf-apply"
+kind = "pipeline"
+title = "plan, approve, apply ({{ inputs.stack }})"
+locks = ["tfstate:{{ inputs.stack }}"]
+
+[inputs.stack]
+type = "choice"
+choices.glob = "terraform/*/"
+
+[inputs.tags]
+type = "string"
+pattern = '^[a-z_,]*$'
+
+[[stages]]
+id = "plan"
+  [[stages.steps]]
+  id = "plan"
+  type = "run"
+  executor = "sh"
+  file = ".ordo/scripts/plan.sh"
+  timeout = "30m"
+  produces = [{ name = "plan", path = "plan.bin", sensitive = true }]
+  sets = ["count"]
+  gates = [{ name = "plan_written", eq = "1" }]
+    [[stages.steps.parsers]]
+    parser = "terraform-plan"
+    artifact = "plan"
+    script = 'terraform show -json "$ORDO_ARTIFACT_PLAN"'
+    gates = [{ name = "tf.destroy", int = { eq = 0 } }]
+
+[[stages]]
+id = "approve"
+  [[stages.steps]]
+  id = "approve"
+  type = "approve"
+  show = ["plan.gates", "plan.output"]
+
+[[finally]]
+id = "cleanup"
+when = "always"
+type = "run"
+executor = "sh"
+script = 'true'
+no_gates = "cleanup"
+"#;
+
+    #[test]
+    fn a_pipeline_loads_with_tagged_steps_and_unknown_step_fields_are_invalid() {
+        let p = pipeline_from_toml("x.toml", PIPELINE).unwrap_or_else(|e| panic!("{e}"));
+        assert_eq!(p.stages.len(), 2);
+        assert_eq!(p.stages[0].steps[0].id(), "plan");
+        assert!(p.stages[1].steps[0].as_run().is_none());
+        assert_eq!(p.finally[0].as_run().map(|r| r.when.is_some()), Some(true));
+        let approve_with_script = PIPELINE.replace(
+            "show = [\"plan.gates\", \"plan.output\"]",
+            "show = []\n  script = 'true'",
+        );
+        assert_eq!(
+            code(pipeline_from_toml("x.toml", &approve_with_script)),
+            Some("invalid")
+        );
+        let bad_type = PIPELINE.replace("type = \"approve\"", "type = \"wait\"");
+        assert_eq!(
+            code(pipeline_from_toml("x.toml", &bad_type)),
+            Some("invalid")
+        );
+    }
+
+    #[test]
+    fn a_start_request_loads_and_the_kind_is_read_leniently() {
+        let text = r#"{"schema":1,"kind":"start","pipeline":"tf-apply","inputs":{"stack":"network","n":3,"on":true,"many":["a","b"]}}"#;
+        let s = start_from_json(text).unwrap_or_else(|e| panic!("{e}"));
+        assert_eq!(s.inputs.len(), 4);
+        assert_eq!(submission_kind(text).as_deref(), Some("start"));
+        assert_eq!(submission_kind("[1]"), None);
+        let block = text.replace("\"start\"", "\"block\"");
+        assert_eq!(code(start_from_json(&block)), Some("invalid"));
+    }
+
     #[test]
     fn discovery_walks_up_to_the_first_project_file() {
         let root = std::env::temp_dir().join(format!("ordo-discover-{}", std::process::id()));
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t3-5.patch"
Remove-Item "$env:TEMP\p1-t3-5.patch"
```

File `crates/ordo-model/src/lib.rs` (full contents):

```rust
//! ordo-model: serde types for the user config, project config, pipelines, submissions and
//! records, and the JSON Schemas generated from them (spec sections 5, 6, 7, 12.3; decision D6).
//!
//! Every type that is read from a file denies unknown fields. The schema files under
//! `schema/v1/` are generated from these types by [`schema_json`] and checked by a drift test.

pub mod gate;
pub mod pipeline;
pub mod project;
pub mod record;
pub mod submission;
pub mod user;

pub use gate::{GateSpec, IntBounds, IntOperand, Rotation, SetOperand, SetSpec, TimeBounds};
pub use pipeline::{Pipeline, StartRequest, Step};
pub use project::{Dialect, DirtyMode, Executor, Handoff, Os, ProjectConfig, ReleaseMode, Target};
pub use record::{RunRecord, RunState, StepOutcome, StepRecord};
pub use submission::{AnySubmission, Submission, SubmissionKind};
pub use user::UserConfig;

/// The file-format majors this binary reads (`schema = <major>`).
pub const SCHEMA_MAJORS: &[u32] = &[1];

/// The record format version this binary writes.
pub const RECORD_SCHEMA: u32 = 1;

/// The schemas ordo generates, by name: the file is `schema/v1/<name>.json`.
pub const SCHEMA_NAMES: &[&str] = &["pipeline", "project", "record", "submission"];

/// The JSON Schema for `name` (one of [`SCHEMA_NAMES`]), pretty-printed with a trailing newline;
/// `None` for an unknown name.
pub fn schema_json(name: &str) -> Option<String> {
    let schema = match name {
        "pipeline" => schemars::schema_for!(Pipeline),
        "project" => schemars::schema_for!(ProjectConfig),
        "record" => schemars::schema_for!(RunRecord),
        "submission" => schemars::schema_for!(AnySubmission),
        _ => return None,
    };
    let mut text = serde_json::to_string_pretty(&schema).ok()?;
    text.push('\n');
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_schema_is_generated_and_unknown_names_are_none() {
        for name in SCHEMA_NAMES {
            let text = schema_json(name).unwrap_or_default();
            assert!(text.starts_with('{'), "{name}");
        }
        assert!(schema_json("nope").is_none());
    }
}
```

File `crates/ordo-model/src/pipeline.rs` (full contents):

```rust
//! Pipeline files, `.ordo/pipelines/*.toml` (spec section 7.1), and pipeline start requests
//! (section 7.4).
//!
//! Steps are tagged by `type`: a `run` step executes a script, an `approve` step waits for the
//! human. Rules that serde cannot express (exactly one of `file` and `script`, `when` only on
//! finally steps, references, names) are semantic checks in `ordo-config`.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::gate::GateSpec;
use crate::project::ReleaseMode;

/// A pipeline definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pipeline {
    /// The file-format major.
    pub schema: u32,
    /// The pipeline id, `[a-z][a-z0-9-]*`, unique in the project.
    pub id: String,
    /// A pipeline or a probe.
    pub kind: PipelineKind,
    /// The title; display templating (`{{ inputs.<n> }}`, `{{ run.id }}`) allowed.
    pub title: String,
    /// Overrides `policy.release.default` for this pipeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<ReleaseMode>,
    /// Pipeline-level locks, held from run start to the end; display templating allowed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<String>,
    /// Probes only: run once per discovered value of this choice input (P3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_each: Option<String>,
    /// Probes only, required there: the age after which a probe result is stale (P3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_after: Option<String>,
    /// The inputs, by name; every input is required (D35).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, InputSpec>,
    /// The stages, run in order.
    pub stages: Vec<Stage>,
    /// Finally steps, run after the main steps (section 11.4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub finally: Vec<Step>,
}

/// The kind of a pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PipelineKind {
    /// Started by the human, from a start request or `ordo start`.
    Pipeline,
    /// Started by the console's refresh (P3).
    Probe,
}

/// One input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InputSpec {
    /// The value's type.
    #[serde(rename = "type")]
    pub input_type: InputType,
    /// Where a choice's values come from; required for `choice`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Choices>,
    /// A choice that takes a set of values (D37).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multi: bool,
    /// The regex a string must fully match; required for `string`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

/// The type of an input (section 7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum InputType {
    /// One of the discovered values (or a set of them with `multi`).
    Choice,
    /// Text that fully matches `pattern`.
    String,
    /// `true` or `false`.
    Bool,
    /// An i64.
    Int,
}

/// Where a choice's values come from: exactly one of `glob` and `command`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Choices {
    /// A glob relative to the definitions tree; the value is the basename (D32).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glob: Option<String>,
    /// A script on an executor, one value per output line (D36).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<ChoicesCommand>,
}

/// A choices command (D36): run only from the operator client's input form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChoicesCommand {
    /// The executor that runs it.
    pub executor: String,
    /// The script file under `.ordo/`; exactly one of `file` and `script`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The script text; exactly one of `file` and `script`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// The timeout, `<int>(s|m|h)`; required.
    pub timeout: String,
}

/// One stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    /// The stage id, unique in the pipeline.
    pub id: String,
    /// The steps, run in order.
    pub steps: Vec<Step>,
}

/// A step: `type = "run"` or `type = "approve"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Step {
    /// Executes a script.
    Run(Box<RunStep>),
    /// Waits for the human (D29).
    Approve(ApproveStep),
}

impl Step {
    /// The step's id.
    pub fn id(&self) -> &str {
        match self {
            Step::Run(r) => &r.id,
            Step::Approve(a) => &a.id,
        }
    }

    /// The run step, if it is one.
    pub fn as_run(&self) -> Option<&RunStep> {
        match self {
            Step::Run(r) => Some(r),
            Step::Approve(_) => None,
        }
    }
}

/// A run step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunStep {
    /// The step id, unique in the pipeline (finally steps included).
    pub id: String,
    /// Finally steps only, required there: `always` or `offer` (section 11.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<FinallyWhen>,
    /// The executor's name.
    pub executor: String,
    /// The script file under `.ordo/`, read with the definitions; exactly one of `file` and
    /// `script`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The script text; exactly one of `file` and `script`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// Whether the step needs a terminal (file hand-off executors only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tty: bool,
    /// A timeout, `<int>(s|m|h)`; none when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
    /// The expected duration, used by the blackout margin check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_duration: Option<String>,
    /// The expected rc (default 0, shown at approval).
    #[serde(default)]
    pub rc: i32,
    /// Step-level locks; display templating allowed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<String>,
    /// Artifacts this step produces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub produces: Vec<Produce>,
    /// Artifacts this step consumes, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consumes: Vec<String>,
    /// The obligation this step opens when it passes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<String>,
    /// The obligation this step closes when it passes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closes: Option<String>,
    /// The reason the step has no gates and no parsers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_gates: Option<String>,
    /// The `::set` names this step declares (D38); exported to later steps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<String>,
    /// Contract gates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<GateSpec>,
    /// Parsers, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parsers: Vec<ParserSpec>,
}

/// When a finally step runs (section 11.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FinallyWhen {
    /// After success, failure and cancel.
    Always,
    /// After success; offered to the human after failure or cancel.
    Offer,
}

/// An approve step (D29).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApproveStep {
    /// The step id, unique in the pipeline.
    pub id: String,
    /// What the approve-step view shows: `<step>.gates`, `<step>.output` or `<step>.infos` of
    /// an earlier run step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub show: Vec<String>,
}

/// A produced artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Produce {
    /// The artifact's name, unique in the pipeline.
    pub name: String,
    /// Its path relative to `<artifacts.root>/<run-id>/`.
    pub path: String,
    /// Deleted after the run on every exit path; never readable through the agent CLI.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sensitive: bool,
}

/// The closed parser set (section 10.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ParserKind {
    /// The `PLAY RECAP` block of the step's output.
    AnsibleRecap,
    /// `terraform show -json` of a plan, from the parser's script.
    TerraformPlan,
    /// The `Apply complete!` line of the step's output.
    TerraformApply,
}

impl ParserKind {
    /// The parser's name as written in definitions.
    pub fn as_str(self) -> &'static str {
        match self {
            ParserKind::AnsibleRecap => "ansible-recap",
            ParserKind::TerraformPlan => "terraform-plan",
            ParserKind::TerraformApply => "terraform-apply",
        }
    }
}

/// A parser of a step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParserSpec {
    /// Which parser.
    pub parser: ParserKind,
    /// The artifact the parser's script reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact: Option<String>,
    /// The parser's script file under `.ordo/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The parser's script text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// The parser script's timeout; none when absent (D45).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
    /// Parser gates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<GateSpec>,
}

/// The kind of a start request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum StartKind {
    /// A pipeline start request.
    Start,
}

/// An input value as an agent or the command line gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum InputValue {
    /// A bool input.
    Bool(bool),
    /// An int input.
    Int(i64),
    /// A string or single choice (or any value given as text).
    Text(String),
    /// A multi choice.
    List(Vec<String>),
}

/// A pipeline start request (section 7.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartRequest {
    /// The file-format major.
    pub schema: u32,
    /// `start`.
    pub kind: StartKind,
    /// The pipeline id.
    pub pipeline: String,
    /// The inputs the agent fixes; missing ones are asked for at take time (D35).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, InputValue>,
    /// Where the request comes from; shown and recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Who submitted it, as claimed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted_by: Option<String>,
}
```

File `crates/ordo-model/src/submission.rs` (full contents):

```rust
//! Submissions in the queue: blocks (spec section 7.3) and pipeline start requests (section 7.4,
//! [`crate::pipeline::StartRequest`]).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::gate::GateSpec;
use crate::pipeline::{ParserSpec, StartRequest};

/// The submission kinds this binary reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SubmissionKind {
    /// An ad-hoc block: one run step.
    Block,
}

/// One row of the decision table shown to the human; never acted on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    /// The condition.
    pub when: String,
    /// What the human does.
    pub action: String,
}

/// A block submission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    /// The file-format major.
    pub schema: u32,
    /// The submission kind.
    pub kind: SubmissionKind,
    /// A one-line title.
    pub title: String,
    /// Where the block comes from (e.g. a plan step); shown and recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Who submitted it, as claimed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted_by: Option<String>,
    /// The executor's name.
    pub executor: String,
    /// Whether the step needs a terminal.
    #[serde(default)]
    pub tty: bool,
    /// The script, without the preamble.
    pub script: String,
    /// The expected rc (default 0, shown at approval).
    #[serde(default)]
    pub rc: i32,
    /// A timeout, `<int>(s|m|h)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
    /// Step-level locks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<String>,
    /// Contract gates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<GateSpec>,
    /// The reason the step has no gates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_gates: Option<String>,
    /// Parsers that need no artifact (`ansible-recap`, `terraform-apply`), in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parsers: Vec<ParserSpec>,
    /// The decision table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outcomes: Vec<Outcome>,
}

/// Any queued submission, by its `kind`: the schema `submission.json` describes this type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum AnySubmission {
    /// `kind = "block"`.
    Block(Submission),
    /// `kind = "start"`.
    Start(StartRequest),
}
```

File `schema/v1/pipeline.json` (full contents):

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Pipeline",
  "description": "A pipeline definition.",
  "type": "object",
  "properties": {
    "finally": {
      "description": "Finally steps, run after the main steps (section 11.4).",
      "type": "array",
      "items": {
        "$ref": "#/$defs/Step"
      }
    },
    "for_each": {
      "description": "Probes only: run once per discovered value of this choice input (P3).",
      "type": [
        "string",
        "null"
      ]
    },
    "id": {
      "description": "The pipeline id, `[a-z][a-z0-9-]*`, unique in the project.",
      "type": "string"
    },
    "inputs": {
      "description": "The inputs, by name; every input is required (D35).",
      "type": "object",
      "additionalProperties": {
        "$ref": "#/$defs/InputSpec"
      }
    },
    "kind": {
      "description": "A pipeline or a probe.",
      "$ref": "#/$defs/PipelineKind"
    },
    "locks": {
      "description": "Pipeline-level locks, held from run start to the end; display templating allowed.",
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "release": {
      "description": "Overrides `policy.release.default` for this pipeline.",
      "anyOf": [
        {
          "$ref": "#/$defs/ReleaseMode"
        },
        {
          "type": "null"
        }
      ]
    },
    "schema": {
      "description": "The file-format major.",
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    },
    "stages": {
      "description": "The stages, run in order.",
      "type": "array",
      "items": {
        "$ref": "#/$defs/Stage"
      }
    },
    "stale_after": {
      "description": "Probes only, required there: the age after which a probe result is stale (P3).",
      "type": [
        "string",
        "null"
      ]
    },
    "title": {
      "description": "The title; display templating (`{{ inputs.<n> }}`, `{{ run.id }}`) allowed.",
      "type": "string"
    }
  },
  "additionalProperties": false,
  "required": [
    "schema",
    "id",
    "kind",
    "title",
    "stages"
  ],
  "$defs": {
    "Choices": {
      "description": "Where a choice's values come from: exactly one of `glob` and `command`.",
      "type": "object",
      "properties": {
        "command": {
          "description": "A script on an executor, one value per output line (D36).",
          "anyOf": [
            {
              "$ref": "#/$defs/ChoicesCommand"
            },
            {
              "type": "null"
            }
          ]
        },
        "glob": {
          "description": "A glob relative to the definitions tree; the value is the basename (D32).",
          "type": [
            "string",
            "null"
          ]
        }
      },
      "additionalProperties": false
    },
    "ChoicesCommand": {
      "description": "A choices command (D36): run only from the operator client's input form.",
      "type": "object",
      "properties": {
        "executor": {
          "description": "The executor that runs it.",
          "type": "string"
        },
        "file": {
          "description": "The script file under `.ordo/`; exactly one of `file` and `script`.",
          "type": [
            "string",
            "null"
          ]
        },
        "script": {
          "description": "The script text; exactly one of `file` and `script`.",
          "type": [
            "string",
            "null"
          ]
        },
        "timeout": {
          "description": "The timeout, `<int>(s|m|h)`; required.",
          "type": "string"
        }
      },
      "additionalProperties": false,
      "required": [
        "executor",
        "timeout"
      ]
    },
    "FinallyWhen": {
      "description": "When a finally step runs (section 11.4).",
      "oneOf": [
        {
          "description": "After success, failure and cancel.",
          "type": "string",
          "const": "always"
        },
        {
          "description": "After success; offered to the human after failure or cancel.",
          "type": "string",
          "const": "offer"
        }
      ]
    },
    "GateSpec": {
      "description": "One gate as declared.",
      "type": "object",
      "properties": {
        "eq": {
          "description": "Exact string equality.",
          "type": [
            "string",
            "null"
          ]
        },
        "int": {
          "description": "The value as an i64, with one or two bounds.",
          "anyOf": [
            {
              "$ref": "#/$defs/IntBounds"
            },
            {
              "type": "null"
            }
          ]
        },
        "match": {
          "description": "A regex the whole value must match.",
          "type": [
            "string",
            "null"
          ]
        },
        "name": {
          "description": "The value's name, `[a-z][a-z0-9_.]*`.",
          "type": "string"
        },
        "ne": {
          "description": "Exact string inequality.",
          "type": [
            "string",
            "null"
          ]
        },
        "set": {
          "description": "The value as a set of whitespace-separated tokens.",
          "anyOf": [
            {
              "$ref": "#/$defs/SetSpec"
            },
            {
              "type": "null"
            }
          ]
        },
        "time": {
          "description": "The value as an RFC 3339 timestamp with offset.",
          "anyOf": [
            {
              "$ref": "#/$defs/TimeBounds"
            },
            {
              "type": "null"
            }
          ]
        },
        "waivable": {
          "description": "Whether the human may waive a failure of this gate (spec section 10.6).",
          "type": [
            "boolean",
            "null"
          ]
        }
      },
      "additionalProperties": false,
      "required": [
        "name"
      ]
    },
    "InputSpec": {
      "description": "One input.",
      "type": "object",
      "properties": {
        "choices": {
          "description": "Where a choice's values come from; required for `choice`.",
          "anyOf": [
            {
              "$ref": "#/$defs/Choices"
            },
            {
              "type": "null"
            }
          ]
        },
        "multi": {
          "description": "A choice that takes a set of values (D37).",
          "type": "boolean"
        },
        "pattern": {
          "description": "The regex a string must fully match; required for `string`.",
          "type": [
            "string",
            "null"
          ]
        },
        "type": {
          "description": "The value's type.",
          "$ref": "#/$defs/InputType"
        }
      },
      "additionalProperties": false,
      "required": [
        "type"
      ]
    },
    "InputType": {
      "description": "The type of an input (section 7.5).",
      "oneOf": [
        {
          "description": "One of the discovered values (or a set of them with `multi`).",
          "type": "string",
          "const": "choice"
        },
        {
          "description": "Text that fully matches `pattern`.",
          "type": "string",
          "const": "string"
        },
        {
          "description": "`true` or `false`.",
          "type": "string",
          "const": "bool"
        },
        {
          "description": "An i64.",
          "type": "string",
          "const": "int"
        }
      ]
    },
    "IntBounds": {
      "description": "Integer bounds; one or two of them.",
      "type": "object",
      "properties": {
        "eq": {
          "description": "Equal to.",
          "anyOf": [
            {
              "$ref": "#/$defs/IntOperand"
            },
            {
              "type": "null"
            }
          ]
        },
        "ge": {
          "description": "Greater than or equal to.",
          "anyOf": [
            {
              "$ref": "#/$defs/IntOperand"
            },
            {
              "type": "null"
            }
          ]
        },
        "gt": {
          "description": "Greater than.",
          "anyOf": [
            {
              "$ref": "#/$defs/IntOperand"
            },
            {
              "type": "null"
            }
          ]
        },
        "le": {
          "description": "Less than or equal to.",
          "anyOf": [
            {
              "$ref": "#/$defs/IntOperand"
            },
            {
              "type": "null"
            }
          ]
        },
        "lt": {
          "description": "Less than.",
          "anyOf": [
            {
              "$ref": "#/$defs/IntOperand"
            },
            {
              "type": "null"
            }
          ]
        },
        "ne": {
          "description": "Not equal to.",
          "anyOf": [
            {
              "$ref": "#/$defs/IntOperand"
            },
            {
              "type": "null"
            }
          ]
        }
      },
      "additionalProperties": false
    },
    "IntOperand": {
      "description": "An integer operand: a literal or a `${...}` reference.",
      "anyOf": [
        {
          "description": "A literal.",
          "type": "integer",
          "format": "int64"
        },
        {
          "description": "A string holding a `${...}` reference.",
          "type": "string"
        }
      ]
    },
    "ParserKind": {
      "description": "The closed parser set (section 10.7).",
      "oneOf": [
        {
          "description": "The `PLAY RECAP` block of the step's output.",
          "type": "string",
          "const": "ansible-recap"
        },
        {
          "description": "`terraform show -json` of a plan, from the parser's script.",
          "type": "string",
          "const": "terraform-plan"
        },
        {
          "description": "The `Apply complete!` line of the step's output.",
          "type": "string",
          "const": "terraform-apply"
        }
      ]
    },
    "ParserSpec": {
      "description": "A parser of a step.",
      "type": "object",
      "properties": {
        "artifact": {
          "description": "The artifact the parser's script reads.",
          "type": [
            "string",
            "null"
          ]
        },
        "file": {
          "description": "The parser's script file under `.ordo/`.",
          "type": [
            "string",
            "null"
          ]
        },
        "gates": {
          "description": "Parser gates.",
          "type": "array",
          "items": {
            "$ref": "#/$defs/GateSpec"
          }
        },
        "parser": {
          "description": "Which parser.",
          "$ref": "#/$defs/ParserKind"
        },
        "script": {
          "description": "The parser's script text.",
          "type": [
            "string",
            "null"
          ]
        },
        "timeout": {
          "description": "The parser script's timeout; none when absent (D45).",
          "type": [
            "string",
            "null"
          ]
        }
      },
      "additionalProperties": false,
      "required": [
        "parser"
      ]
    },
    "PipelineKind": {
      "description": "The kind of a pipeline.",
      "oneOf": [
        {
          "description": "Started by the human, from a start request or `ordo start`.",
          "type": "string",
          "const": "pipeline"
        },
        {
          "description": "Started by the console's refresh (P3).",
          "type": "string",
          "const": "probe"
        }
      ]
    },
    "Produce": {
      "description": "A produced artifact.",
      "type": "object",
      "properties": {
        "name": {
          "description": "The artifact's name, unique in the pipeline.",
          "type": "string"
        },
        "path": {
          "description": "Its path relative to `<artifacts.root>/<run-id>/`.",
          "type": "string"
        },
        "sensitive": {
          "description": "Deleted after the run on every exit path; never readable through the agent CLI.",
          "type": "boolean"
        }
      },
      "additionalProperties": false,
      "required": [
        "name",
        "path"
      ]
    },
    "ReleaseMode": {
      "description": "Whether records need a release.",
      "oneOf": [
        {
          "description": "A human releases each record before the agent reads its output.",
          "type": "string",
          "const": "required"
        },
        {
          "description": "Records are readable at once.",
          "type": "string",
          "const": "none"
        }
      ]
    },
    "Rotation": {
      "description": "`after = (base − removed) ∪ A`, `|A| = added`, A disjoint from base, every element of A\nfully matching `added_match`; `removed ⊆ base`.",
      "type": "object",
      "properties": {
        "added": {
          "description": "How many elements were added.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "added_match": {
          "description": "A regex every added element must fully match.",
          "type": "string"
        },
        "base": {
          "description": "The set before.",
          "$ref": "#/$defs/SetOperand"
        },
        "removed": {
          "description": "The elements removed.",
          "$ref": "#/$defs/SetOperand"
        }
      },
      "additionalProperties": false,
      "required": [
        "base",
        "removed",
        "added",
        "added_match"
      ]
    },
    "SetOperand": {
      "description": "A set operand: a list of tokens, or a string (tokens split on ASCII whitespace, or a\n`${...}` reference).",
      "anyOf": [
        {
          "description": "Explicit tokens.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        {
          "description": "Whitespace-separated tokens or a reference.",
          "type": "string"
        }
      ]
    },
    "SetSpec": {
      "description": "Set comparisons; exactly one key.",
      "type": "object",
      "properties": {
        "empty": {
          "description": "`true`: the value is the empty set.",
          "type": [
            "boolean",
            "null"
          ]
        },
        "eq": {
          "description": "The same set.",
          "anyOf": [
            {
              "$ref": "#/$defs/SetOperand"
            },
            {
              "type": "null"
            }
          ]
        },
        "rotation": {
          "description": "The rotation relation (spec section 10.3).",
          "anyOf": [
            {
              "$ref": "#/$defs/Rotation"
            },
            {
              "type": "null"
            }
          ]
        },
        "subset": {
          "description": "The value is a subset of the operand.",
          "anyOf": [
            {
              "$ref": "#/$defs/SetOperand"
            },
            {
              "type": "null"
            }
          ]
        },
        "superset": {
          "description": "The value is a superset of the operand.",
          "anyOf": [
            {
              "$ref": "#/$defs/SetOperand"
            },
            {
              "type": "null"
            }
          ]
        }
      },
      "additionalProperties": false
    },
    "Stage": {
      "description": "One stage.",
      "type": "object",
      "properties": {
        "id": {
          "description": "The stage id, unique in the pipeline.",
          "type": "string"
        },
        "steps": {
          "description": "The steps, run in order.",
          "type": "array",
          "items": {
            "$ref": "#/$defs/Step"
          }
        }
      },
      "additionalProperties": false,
      "required": [
        "id",
        "steps"
      ]
    },
    "Step": {
      "description": "A step: `type = \"run\"` or `type = \"approve\"`.",
      "oneOf": [
        {
          "description": "Executes a script.",
          "type": "object",
          "properties": {
            "closes": {
              "description": "The obligation this step closes when it passes.",
              "type": [
                "string",
                "null"
              ]
            },
            "consumes": {
              "description": "Artifacts this step consumes, by name.",
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "executor": {
              "description": "The executor's name.",
              "type": "string"
            },
            "expected_duration": {
              "description": "The expected duration, used by the blackout margin check.",
              "type": [
                "string",
                "null"
              ]
            },
            "file": {
              "description": "The script file under `.ordo/`, read with the definitions; exactly one of `file` and\n`script`.",
              "type": [
                "string",
                "null"
              ]
            },
            "gates": {
              "description": "Contract gates.",
              "type": "array",
              "items": {
                "$ref": "#/$defs/GateSpec"
              }
            },
            "id": {
              "description": "The step id, unique in the pipeline (finally steps included).",
              "type": "string"
            },
            "locks": {
              "description": "Step-level locks; display templating allowed.",
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "no_gates": {
              "description": "The reason the step has no gates and no parsers.",
              "type": [
                "string",
                "null"
              ]
            },
            "opens": {
              "description": "The obligation this step opens when it passes.",
              "type": [
                "string",
                "null"
              ]
            },
            "parsers": {
              "description": "Parsers, in declaration order.",
              "type": "array",
              "items": {
                "$ref": "#/$defs/ParserSpec"
              }
            },
            "produces": {
              "description": "Artifacts this step produces.",
              "type": "array",
              "items": {
                "$ref": "#/$defs/Produce"
              }
            },
            "rc": {
              "description": "The expected rc (default 0, shown at approval).",
              "type": "integer",
              "format": "int32",
              "default": 0
            },
            "script": {
              "description": "The script text; exactly one of `file` and `script`.",
              "type": [
                "string",
                "null"
              ]
            },
            "sets": {
              "description": "The `::set` names this step declares (D38); exported to later steps.",
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "timeout": {
              "description": "A timeout, `<int>(s|m|h)`; none when absent.",
              "type": [
                "string",
                "null"
              ]
            },
            "tty": {
              "description": "Whether the step needs a terminal (file hand-off executors only).",
              "type": "boolean"
            },
            "type": {
              "type": "string",
              "const": "run"
            },
            "when": {
              "description": "Finally steps only, required there: `always` or `offer` (section 11.4).",
              "anyOf": [
                {
                  "$ref": "#/$defs/FinallyWhen"
                },
                {
                  "type": "null"
                }
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "type",
            "id",
            "executor"
          ]
        },
        {
          "description": "Waits for the human (D29).",
          "type": "object",
          "properties": {
            "id": {
              "description": "The step id, unique in the pipeline.",
              "type": "string"
            },
            "show": {
              "description": "What the approve-step view shows: `<step>.gates`, `<step>.output` or `<step>.infos` of\nan earlier run step.",
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "type": {
              "type": "string",
              "const": "approve"
            }
          },
          "additionalProperties": false,
          "required": [
            "type",
            "id"
          ]
        }
      ]
    },
    "TimeBounds": {
      "description": "Timestamp bounds (RFC 3339 with offset, or a reference); one or two of them.",
      "type": "object",
      "properties": {
        "eq": {
          "description": "Equal to.",
          "type": [
            "string",
            "null"
          ]
        },
        "ge": {
          "description": "Not earlier than.",
          "type": [
            "string",
            "null"
          ]
        },
        "gt": {
          "description": "Later than.",
          "type": [
            "string",
            "null"
          ]
        },
        "le": {
          "description": "Not later than.",
          "type": [
            "string",
            "null"
          ]
        },
        "lt": {
          "description": "Earlier than.",
          "type": [
            "string",
            "null"
          ]
        }
      },
      "additionalProperties": false
    }
  }
}
```

File `schema/v1/submission.json` (exact diff; save the block as `$env:TEMP\p1-t3-6.patch`, outside the repository, then apply it):

```diff
diff --git a/schema/v1/submission.json b/schema/v1/submission.json
index c23cdbe..0f9c163 100644
--- a/schema/v1/submission.json
+++ b/schema/v1/submission.json
@@ -1,99 +1,16 @@
 {
   "$schema": "https://json-schema.org/draft/2020-12/schema",
-  "title": "Submission",
-  "description": "A block submission.",
-  "type": "object",
-  "properties": {
-    "context": {
-      "description": "Where the block comes from (e.g. a plan step); shown and recorded.",
-      "type": [
-        "string",
-        "null"
-      ]
-    },
-    "executor": {
-      "description": "The executor's name.",
-      "type": "string"
-    },
-    "gates": {
-      "description": "Contract gates.",
-      "type": "array",
-      "items": {
-        "$ref": "#/$defs/GateSpec"
-      }
-    },
-    "kind": {
-      "description": "The submission kind.",
-      "$ref": "#/$defs/SubmissionKind"
-    },
-    "locks": {
-      "description": "Step-level locks.",
-      "type": "array",
-      "items": {
-        "type": "string"
-      }
-    },
-    "no_gates": {
-      "description": "The reason the step has no gates.",
-      "type": [
-        "string",
-        "null"
-      ]
-    },
-    "outcomes": {
-      "description": "The decision table.",
-      "type": "array",
-      "items": {
-        "$ref": "#/$defs/Outcome"
-      }
-    },
-    "rc": {
-      "description": "The expected rc (default 0, shown at approval).",
-      "type": "integer",
-      "format": "int32",
-      "default": 0
-    },
-    "schema": {
-      "description": "The file-format major.",
-      "type": "integer",
-      "format": "uint32",
-      "minimum": 0
-    },
-    "script": {
-      "description": "The script, without the preamble.",
-      "type": "string"
+  "title": "AnySubmission",
+  "description": "Any queued submission, by its `kind`: the schema `submission.json` describes this type.",
+  "anyOf": [
+    {
+      "description": "`kind = \"block\"`.",
+      "$ref": "#/$defs/Submission"
     },
-    "submitted_by": {
-      "description": "Who submitted it, as claimed.",
-      "type": [
-        "string",
-        "null"
-      ]
-    },
-    "timeout": {
-      "description": "A timeout, `<int>(s|m|h)`.",
-      "type": [
-        "string",
-        "null"
-      ]
-    },
-    "title": {
-      "description": "A one-line title.",
-      "type": "string"
-    },
-    "tty": {
-      "description": "Whether the step needs a terminal.",
-      "type": "boolean",
-      "default": false
+    {
+      "description": "`kind = \"start\"`.",
+      "$ref": "#/$defs/StartRequest"
     }
-  },
-  "additionalProperties": false,
-  "required": [
-    "schema",
-    "kind",
-    "title",
-    "executor",
-    "script"
   ],
   "$defs": {
     "GateSpec": {
@@ -171,6 +88,31 @@
         "name"
       ]
     },
+    "InputValue": {
+      "description": "An input value as an agent or the command line gives it.",
+      "anyOf": [
+        {
+          "description": "A bool input.",
+          "type": "boolean"
+        },
+        {
+          "description": "An int input.",
+          "type": "integer",
+          "format": "int64"
+        },
+        {
+          "description": "A string or single choice (or any value given as text).",
+          "type": "string"
+        },
+        {
+          "description": "A multi choice.",
+          "type": "array",
+          "items": {
+            "type": "string"
+          }
+        }
+      ]
+    },
     "IntBounds": {
       "description": "Integer bounds; one or two of them.",
       "type": "object",
@@ -277,6 +219,75 @@
         "action"
       ]
     },
+    "ParserKind": {
+      "description": "The closed parser set (section 10.7).",
+      "oneOf": [
+        {
+          "description": "The `PLAY RECAP` block of the step's output.",
+          "type": "string",
+          "const": "ansible-recap"
+        },
+        {
+          "description": "`terraform show -json` of a plan, from the parser's script.",
+          "type": "string",
+          "const": "terraform-plan"
+        },
+        {
+          "description": "The `Apply complete!` line of the step's output.",
+          "type": "string",
+          "const": "terraform-apply"
+        }
+      ]
+    },
+    "ParserSpec": {
+      "description": "A parser of a step.",
+      "type": "object",
+      "properties": {
+        "artifact": {
+          "description": "The artifact the parser's script reads.",
+          "type": [
+            "string",
+            "null"
+          ]
+        },
+        "file": {
+          "description": "The parser's script file under `.ordo/`.",
+          "type": [
+            "string",
+            "null"
+          ]
+        },
+        "gates": {
+          "description": "Parser gates.",
+          "type": "array",
+          "items": {
+            "$ref": "#/$defs/GateSpec"
+          }
+        },
+        "parser": {
+          "description": "Which parser.",
+          "$ref": "#/$defs/ParserKind"
+        },
+        "script": {
+          "description": "The parser's script text.",
+          "type": [
+            "string",
+            "null"
+          ]
+        },
+        "timeout": {
+          "description": "The parser script's timeout; none when absent (D45).",
+          "type": [
+            "string",
+            "null"
+          ]
+        }
+      },
+      "additionalProperties": false,
+      "required": [
+        "parser"
+      ]
+    },
     "Rotation": {
       "description": "`after = (base − removed) ∪ A`, `|A| = added`, A disjoint from base, every element of A\nfully matching `added_match`; `removed ⊆ base`.",
       "type": "object",
@@ -382,6 +393,166 @@
       },
       "additionalProperties": false
     },
+    "StartKind": {
+      "description": "The kind of a start request.",
+      "oneOf": [
+        {
+          "description": "A pipeline start request.",
+          "type": "string",
+          "const": "start"
+        }
+      ]
+    },
+    "StartRequest": {
+      "description": "A pipeline start request (section 7.4).",
+      "type": "object",
+      "properties": {
+        "context": {
+          "description": "Where the request comes from; shown and recorded.",
+          "type": [
+            "string",
+            "null"
+          ]
+        },
+        "inputs": {
+          "description": "The inputs the agent fixes; missing ones are asked for at take time (D35).",
+          "type": "object",
+          "additionalProperties": {
+            "$ref": "#/$defs/InputValue"
+          }
+        },
+        "kind": {
+          "description": "`start`.",
+          "$ref": "#/$defs/StartKind"
+        },
+        "pipeline": {
+          "description": "The pipeline id.",
+          "type": "string"
+        },
+        "schema": {
+          "description": "The file-format major.",
+          "type": "integer",
+          "format": "uint32",
+          "minimum": 0
+        },
+        "submitted_by": {
+          "description": "Who submitted it, as claimed.",
+          "type": [
+            "string",
+            "null"
+          ]
+        }
+      },
+      "additionalProperties": false,
+      "required": [
+        "schema",
+        "kind",
+        "pipeline"
+      ]
+    },
+    "Submission": {
+      "description": "A block submission.",
+      "type": "object",
+      "properties": {
+        "context": {
+          "description": "Where the block comes from (e.g. a plan step); shown and recorded.",
+          "type": [
+            "string",
+            "null"
+          ]
+        },
+        "executor": {
+          "description": "The executor's name.",
+          "type": "string"
+        },
+        "gates": {
+          "description": "Contract gates.",
+          "type": "array",
+          "items": {
+            "$ref": "#/$defs/GateSpec"
+          }
+        },
+        "kind": {
+          "description": "The submission kind.",
+          "$ref": "#/$defs/SubmissionKind"
+        },
+        "locks": {
+          "description": "Step-level locks.",
+          "type": "array",
+          "items": {
+            "type": "string"
+          }
+        },
+        "no_gates": {
+          "description": "The reason the step has no gates.",
+          "type": [
+            "string",
+            "null"
+          ]
+        },
+        "outcomes": {
+          "description": "The decision table.",
+          "type": "array",
+          "items": {
+            "$ref": "#/$defs/Outcome"
+          }
+        },
+        "parsers": {
+          "description": "Parsers that need no artifact (`ansible-recap`, `terraform-apply`), in declaration order.",
+          "type": "array",
+          "items": {
+            "$ref": "#/$defs/ParserSpec"
+          }
+        },
+        "rc": {
+          "description": "The expected rc (default 0, shown at approval).",
+          "type": "integer",
+          "format": "int32",
+          "default": 0
+        },
+        "schema": {
+          "description": "The file-format major.",
+          "type": "integer",
+          "format": "uint32",
+          "minimum": 0
+        },
+        "script": {
+          "description": "The script, without the preamble.",
+          "type": "string"
+        },
+        "submitted_by": {
+          "description": "Who submitted it, as claimed.",
+          "type": [
+            "string",
+            "null"
+          ]
+        },
+        "timeout": {
+          "description": "A timeout, `<int>(s|m|h)`.",
+          "type": [
+            "string",
+            "null"
+          ]
+        },
+        "title": {
+          "description": "A one-line title.",
+          "type": "string"
+        },
+        "tty": {
+          "description": "Whether the step needs a terminal.",
+          "type": "boolean",
+          "default": false
+        }
+      },
+      "additionalProperties": false,
+      "required": [
+        "schema",
+        "kind",
+        "title",
+        "executor",
+        "script"
+      ]
+    },
     "SubmissionKind": {
       "description": "The submission kinds this binary reads.",
       "oneOf": [
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t3-6.patch"
Remove-Item "$env:TEMP\p1-t3-6.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 60 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/main.rs' 'crates/ordo-config/src/lib.rs' 'crates/ordo-model/src/lib.rs' 'crates/ordo-model/src/pipeline.rs' 'crates/ordo-model/src/submission.rs' 'schema/v1/pipeline.json' 'schema/v1/submission.json'
  git commit -q -m 'P1-T3: pipeline model, start requests and schema/v1/pipeline.json'
  "committed P1-T3"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T3
```

### P1-T4: definitions at the ref: pipelines, scripts and blob ids

**Goal:** Definitions read at the policy ref: pipelines, script files and their blob ids.

**Files**

- Modify `crates/ordo-cli/src/ctx.rs` (blob `948e72770d08f2280bfd446f4571f53e01ae44e6`)
- Modify `crates/ordo-cli/tests/common/mod.rs` (blob `1d5638a55fd6f5723d6b805b92f12f59492296df`)
- Create `crates/ordo-cli/tests/defs.rs` (blob `362a2906fa9ce43e8dab34eb489c7ffc421194c7`)
- Create `crates/ordo-config/src/defs.rs` (blob `8d658f5779066d2e121dca74402092ba6baf03e1`)
- Modify `crates/ordo-config/src/lib.rs` (blob `72a8879521c389bbe47e2d4c29a883cd17dc6a5e`)
- Modify `crates/ordo-exec/src/git.rs` (blob `70f20ec6c39dd908f62764e5bf0271213cacf3ed`)

**Step 1 — write the files**

File `crates/ordo-cli/src/ctx.rs` (exact diff; save the block as `$env:TEMP\p1-t4-7.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/ctx.rs b/crates/ordo-cli/src/ctx.rs
index ce0e280..948e727 100644
--- a/crates/ordo-cli/src/ctx.rs
+++ b/crates/ordo-cli/src/ctx.rs
@@ -4,6 +4,7 @@
 use std::collections::BTreeMap;
 use std::path::{Path, PathBuf};
 
+use ordo_config::defs::{Definitions, Entry, EntryKind, Tree};
 use ordo_exec::env::{child_env, resolve_program};
 use ordo_exec::git::{Git, Global, native};
 use ordo_model::ProjectConfig;
@@ -36,6 +37,12 @@ pub struct Project {
     pub config: ProjectConfig,
     /// Where it came from.
     pub source: Source,
+    /// The pipelines and the scripts they name, read from the same source (D32).
+    #[expect(
+        dead_code,
+        reason = "read by the pipeline commands, which follow in P1a"
+    )]
+    pub defs: Definitions,
 }
 
 /// A process environment lookup.
@@ -104,10 +111,12 @@ pub fn load_project(flag: Option<&Path>) -> Result<Project, Fail> {
         .map_err(|e| Fail::new(Exit::State, format!("{}: {e}", path.display())))?;
     let worktree = parse(&text)?;
     let Some(name) = worktree.policy.definitions.git_ref.clone() else {
+        let defs = definitions(&worktree, &WorktreeTree { root: root.clone() })?;
         return Ok(Project {
             root,
             config: worktree,
             source: Source::Worktree,
+            defs,
         });
     };
     let git = console_git(&root)?;
@@ -124,17 +133,156 @@ pub fn load_project(flag: Option<&Path>) -> Result<Project, Fail> {
     let text = String::from_utf8(bytes)
         .map_err(|_| Fail::new(Exit::Invalid, format!("{CONFIG} at {name}: not UTF-8")))?;
     let config = parse(&text)?;
+    let tree = GitTree {
+        git,
+        commit: commit.clone(),
+    };
+    let defs = definitions(&config, &tree)?;
+    let mut blobs = BTreeMap::from([(CONFIG.to_owned(), blob_id)]);
+    blobs.extend(defs.blobs.clone());
     Ok(Project {
         root,
         config,
         source: Source::Ref {
             name,
             commit,
-            blobs: BTreeMap::from([(CONFIG.to_owned(), blob_id)]),
+            blobs,
         },
+        defs,
     })
 }
 
+fn definitions(config: &ProjectConfig, tree: &dyn Tree) -> Result<Definitions, Fail> {
+    ordo_config::defs::load(config, tree)
+        .map_err(|errors| Fail::new(Exit::Invalid, errors.join("; ")))
+}
+
+/// The definitions in the working tree (no ref). Symlinks are neither listed nor read.
+pub struct WorktreeTree {
+    /// The definitions tree.
+    pub root: PathBuf,
+}
+
+impl WorktreeTree {
+    fn walk(&self, rel: &str, out: &mut Vec<Entry>) -> Result<(), String> {
+        let dir = self.root.join(rel);
+        let Ok(read) = std::fs::read_dir(&dir) else {
+            return Ok(());
+        };
+        for item in read {
+            let item = item.map_err(|e| format!("{}: {e}", dir.display()))?;
+            let Some(name) = item.file_name().to_str().map(str::to_owned) else {
+                continue;
+            };
+            let meta = std::fs::symlink_metadata(item.path())
+                .map_err(|e| format!("{}: {e}", item.path().display()))?;
+            let path = format!("{rel}{name}");
+            if meta.is_file() {
+                out.push(Entry {
+                    path,
+                    kind: EntryKind::File,
+                });
+            } else if meta.is_dir() {
+                out.push(Entry {
+                    path: path.clone(),
+                    kind: EntryKind::Dir,
+                });
+                self.walk(&format!("{path}/"), out)?;
+            }
+        }
+        Ok(())
+    }
+}
+
+impl Tree for WorktreeTree {
+    fn list(&self, prefix: &str) -> Result<Vec<Entry>, String> {
+        let mut out = Vec::new();
+        self.walk(prefix, &mut out)?;
+        Ok(out)
+    }
+
+    fn read(&self, path: &str) -> Result<(Vec<u8>, Option<String>), String> {
+        let mut at = self.root.clone();
+        for part in path.split('/') {
+            at.push(part);
+            let meta = std::fs::symlink_metadata(&at).map_err(|e| e.to_string())?;
+            if meta.file_type().is_symlink() {
+                return Err(format!(
+                    "{} is a symlink; ordo does not follow it",
+                    at.display()
+                ));
+            }
+        }
+        if !std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_file()) {
+            return Err("not a regular file".into());
+        }
+        let bytes = std::fs::read(&at).map_err(|e| e.to_string())?;
+        Ok((bytes, None))
+    }
+
+    fn case_insensitive(&self) -> bool {
+        cfg!(windows)
+    }
+}
+
+/// The definitions as blobs of one commit (D32): paths from `ls-tree --full-tree`, matched
+/// case-sensitively; only regular blobs (mode 100644 or 100755) are files.
+pub struct GitTree {
+    /// Hardened git at the definitions tree.
+    pub git: Git,
+    /// The commit the ref resolved to.
+    pub commit: String,
+}
+
+fn regular(mode: &str) -> bool {
+    mode == "100644" || mode == "100755"
+}
+
+impl Tree for GitTree {
+    fn list(&self, prefix: &str) -> Result<Vec<Entry>, String> {
+        let path = (!prefix.is_empty()).then_some(prefix);
+        let entries = self
+            .git
+            .ls_tree_full(&self.commit, path, true)
+            .map_err(|e| e.to_string())?;
+        let found = entries
+            .into_iter()
+            .filter(|e| e.path.starts_with(prefix))
+            .filter_map(|e| {
+                let kind = match e.kind.as_str() {
+                    "tree" => EntryKind::Dir,
+                    "blob" if regular(&e.mode) => EntryKind::File,
+                    _ => return None,
+                };
+                Some(Entry { path: e.path, kind })
+            })
+            .collect();
+        Ok(found)
+    }
+
+    fn read(&self, path: &str) -> Result<(Vec<u8>, Option<String>), String> {
+        let entries = self
+            .git
+            .ls_tree_full(&self.commit, Some(path), false)
+            .map_err(|e| e.to_string())?;
+        let Some(entry) = entries.into_iter().find(|e| e.path == path) else {
+            return Err(format!("not in commit {}", self.commit));
+        };
+        if entry.kind != "blob" || !regular(&entry.mode) {
+            return Err(format!(
+                "not a regular file in commit {} (mode {})",
+                self.commit, entry.mode
+            ));
+        }
+        let bytes = self.git.blob_by_id(&entry.id).map_err(|e| e.to_string())?;
+        Ok((bytes, Some(entry.id)))
+    }
+
+    fn case_insensitive(&self) -> bool {
+        false
+    }
+}
+
 /// The resolution facts of this process (spec 4.1).
 pub fn facts() -> Result<Facts, Fail> {
     let lookup = |k: &str| var(k);
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t4-7.patch"
Remove-Item "$env:TEMP\p1-t4-7.patch"
```

File `crates/ordo-cli/tests/common/mod.rs` (exact diff; save the block as `$env:TEMP\p1-t4-8.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/tests/common/mod.rs b/crates/ordo-cli/tests/common/mod.rs
index 5b8fb73..1d5638a 100644
--- a/crates/ordo-cli/tests/common/mod.rs
+++ b/crates/ordo-cli/tests/common/mod.rs
@@ -131,6 +131,62 @@ impl Drop for Fixture {
     }
 }
 
+impl Fixture {
+    /// Runs hardened git in the repo for setup (global config excluded, identity given on the
+    /// command line); the user's git config is never read or written.
+    pub fn git(&self, args: &[&str]) -> Vec<u8> {
+        use ordo_exec::env::{child_env, resolve_program};
+        use ordo_exec::git::{Git, Global, native};
+        let lookup = |k: &str| std::env::var(k).ok();
+        let path = std::env::var("PATH").ok();
+        let ext = std::env::var("PATHEXT").ok();
+        let program = resolve_program("git", path.as_deref(), ext.as_deref())
+            .unwrap_or_else(|| panic!("git not on PATH"));
+        let place = native(
+            &program,
+            child_env(None, &lookup),
+            &self.root.join("git-own"),
+        )
+        .unwrap_or_else(|e| panic!("{e}"));
+        let git = Git {
+            place,
+            workdir: self.repo().to_string_lossy().into_owned(),
+            global: Global::Excluded,
+        };
+        let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
+        all.extend_from_slice(args);
+        git.run(&all, None, None, &[])
+            .unwrap_or_else(|e| panic!("{e}"))
+            .stdout
+    }
+
+    /// Writes `text` at `rel` under the repo, creating directories.
+    pub fn put(&self, rel: &str, text: &str) {
+        let p = self.repo().join(rel);
+        if let Some(dir) = p.parent() {
+            std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
+        }
+        std::fs::write(&p, text).unwrap_or_else(|e| panic!("{e}"));
+    }
+
+    /// Edits the project config: `from` must occur.
+    pub fn edit_project(&self, from: &str, to: &str) {
+        let path = self.repo().join(".ordo").join("project.toml");
+        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
+        assert!(text.contains(from), "{from}");
+        std::fs::write(&path, text.replacen(from, to, 1)).unwrap_or_else(|e| panic!("{e}"));
+    }
+
+    /// Makes the repo a git repository with everything committed on `main`.
+    pub fn commit_all(&self) {
+        if !self.repo().join(".git").exists() {
+            self.git(&["init", "-q", "-b", "main"]);
+        }
+        self.git(&["add", "-A"]);
+        self.git(&["commit", "-q", "-m", "c"]);
+    }
+}
+
 /// The exit code.
 pub fn code(o: &Output) -> i32 {
     o.status.code().unwrap_or(-1)
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t4-8.patch"
Remove-Item "$env:TEMP\p1-t4-8.patch"
```

File `crates/ordo-cli/tests/defs.rs` (full contents):

```rust
//! Definitions (spec 7.1, 14.2, D32, D51): pipelines and their scripts come from the policy ref
//! when it is set, from the working tree otherwise; one invalid pipeline refuses every command.

mod common;

use common::{Fixture, code, err};

const PIPELINE: &str = r#"schema = 1
id = "hello"
kind = "pipeline"
title = "hello"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "say"
  type = "run"
  executor = "sh"
  file = ".ordo/scripts/say.sh"
  no_gates = "demo"
"#;

const BLOCK: &str =
    r#"{"schema":1,"kind":"block","title":"t","executor":"sh","script":"true","no_gates":"demo"}"#;

fn with_pipelines(f: &Fixture) {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(".ordo/pipelines/hello.toml", PIPELINE);
    f.put(".ordo/scripts/say.sh", "echo hello\n");
}

#[test]
fn without_a_ref_an_invalid_pipeline_refuses_even_submit_block() {
    let f = Fixture::new("defs-worktree");
    with_pipelines(&f);
    let ok = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&ok), 0, "{}", err(&ok));
    f.put(
        ".ordo/pipelines/hello.toml",
        &PIPELINE.replace("kind", "knd"),
    );
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
    assert!(
        err(&o).contains(".ordo/pipelines/hello.toml"),
        "{}",
        err(&o)
    );
}

#[test]
fn without_a_ref_a_missing_script_or_a_path_outside_ordo_is_invalid() {
    let f = Fixture::new("defs-paths");
    with_pipelines(&f);
    std::fs::remove_file(f.repo().join(".ordo/scripts/say.sh")).unwrap_or_else(|e| panic!("{e}"));
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
    assert!(err(&o).contains(".ordo/scripts/say.sh"), "{}", err(&o));
    f.put(
        ".ordo/pipelines/hello.toml",
        &PIPELINE.replace(".ordo/scripts/say.sh", "../say.sh"),
    );
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
}

#[test]
fn with_a_ref_the_committed_definitions_are_used_and_the_worktree_is_not() {
    let f = Fixture::new("defs-ref");
    with_pipelines(&f);
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    let script = f.repo().join(".ordo/scripts/say.sh");
    std::fs::remove_file(&script).unwrap_or_else(|e| panic!("{e}"));
    f.commit_all();
    f.put(".ordo/scripts/say.sh", "echo hello\n");
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "the script is not in the commit: {}", err(&o));
    assert!(err(&o).contains(".ordo/scripts/say.sh"), "{}", err(&o));
    f.commit_all();
    f.put(".ordo/pipelines/hello.toml", "not toml [");
    std::fs::remove_file(&script).unwrap_or_else(|e| panic!("{e}"));
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 0, "{}", err(&o));
    f.commit_all();
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
    assert!(
        err(&o).contains(".ordo/pipelines/hello.toml"),
        "{}",
        err(&o)
    );
}
```

File `crates/ordo-config/src/defs.rs` (full contents):

```rust
//! Definitions (spec 7.1, 14.2, D32): pipeline files found by the `pipelines` globs and the
//! script files they name, read through a [`Tree`]: blobs of the commit the policy ref resolved
//! to, or the working tree without a ref. Every file read is recorded with its blob id (ref) so
//! the record can name it.

use std::collections::BTreeMap;

use ordo_model::pipeline::{Pipeline, Step};
use ordo_model::project::ProjectConfig;

use crate::LoadError;

/// What a listed path is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file (a blob with mode 100644 or 100755).
    File,
    /// A directory (a tree).
    Dir,
}

/// One listed path, relative to the definitions tree, `/`-separated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The path.
    pub path: String,
    /// File or directory.
    pub kind: EntryKind,
}

/// A read-only view of the definitions: a commit's tree or the working tree. Implementations
/// never follow symlinks: a symlink is neither listed nor read.
pub trait Tree {
    /// Every file and directory under `prefix` (a directory path ending in `/`, or empty for
    /// the whole tree), recursively.
    fn list(&self, prefix: &str) -> Result<Vec<Entry>, String>;
    /// A regular file's bytes and, from a commit, its blob id.
    fn read(&self, path: &str) -> Result<(Vec<u8>, Option<String>), String>;
    /// Whether globs match case-insensitively: never for a commit (D32); on Windows for the
    /// working tree (spec 3).
    fn case_insensitive(&self) -> bool;
}

/// Checks a path written in a definition (D32): relative, `/`-separated, no empty, `.` or `..`
/// segment, no `\`; with `under_ordo`, it must lie under `.ordo/`.
pub fn check_path(path: &str, under_ordo: bool) -> Result<(), String> {
    if path.is_empty() {
        return Err("the path is empty".into());
    }
    if path.contains('\\') {
        return Err(format!("{path:?}: use / as the separator, never \\"));
    }
    if path.starts_with('/') || path.as_bytes().get(1) == Some(&b':') {
        return Err(format!("{path:?}: the path must be relative"));
    }
    let trimmed = path.strip_suffix('/').unwrap_or(path);
    if trimmed
        .split('/')
        .any(|s| s.is_empty() || s == "." || s == "..")
    {
        return Err(format!("{path:?}: no empty, . or .. segments"));
    }
    if under_ordo && !path.starts_with(".ordo/") {
        return Err(format!("{path:?}: the path must lie under .ordo/"));
    }
    Ok(())
}

/// The literal directory prefix of a glob: everything up to the last `/` before the first
/// glob metacharacter (`*`, `?`, `[`, `{`); empty when the first segment has one.
pub fn literal_prefix(glob: &str) -> &str {
    let meta = glob.find(['*', '?', '[', '{']).unwrap_or(glob.len());
    match glob[..meta].rfind('/') {
        Some(at) => &glob[..=at],
        None => "",
    }
}

/// Paths under `tree` matched by `glob`: a glob ending in `/` matches directories only (the
/// value is the path without the slash), any other glob files only (D32). Sorted by byte order.
pub fn glob_paths(tree: &dyn Tree, glob: &str) -> Result<Vec<String>, String> {
    let dirs = glob.ends_with('/');
    let pattern = glob.strip_suffix('/').unwrap_or(glob);
    let set = crate::globs_with(&[pattern.to_owned()], tree.case_insensitive())?;
    let want = if dirs {
        EntryKind::Dir
    } else {
        EntryKind::File
    };
    let mut found: Vec<String> = tree
        .list(literal_prefix(glob))?
        .into_iter()
        .filter(|e| e.kind == want && set.is_match(&e.path))
        .map(|e| e.path)
        .collect();
    found.sort();
    found.dedup();
    Ok(found)
}

/// A loaded pipeline and the file it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    /// Its path, relative to the definitions tree.
    pub path: String,
    /// The pipeline.
    pub pipeline: Pipeline,
}

/// The pipelines of a project and every script file they name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Definitions {
    /// The pipelines by id.
    pub pipelines: BTreeMap<String, Loaded>,
    /// Script texts by path, as read.
    pub scripts: BTreeMap<String, String>,
    /// Blob ids by path of every file read from a commit (pipelines and scripts).
    pub blobs: BTreeMap<String, String>,
}

fn read_text(tree: &dyn Tree, path: &str, defs: &mut Definitions) -> Result<String, String> {
    let (bytes, blob) = tree.read(path).map_err(|e| format!("{path}: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{path}: not UTF-8"))?;
    if let Some(id) = blob {
        defs.blobs.insert(path.to_owned(), id);
    }
    Ok(text)
}

/// Every `file =` a pipeline names: run steps, parser scripts and choices commands.
pub fn script_files(p: &Pipeline) -> Vec<&str> {
    let mut files = Vec::new();
    let steps = p
        .stages
        .iter()
        .flat_map(|s| s.steps.iter())
        .chain(p.finally.iter());
    for step in steps {
        let Step::Run(run) = step else {
            continue;
        };
        files.extend(run.file.as_deref());
        files.extend(run.parsers.iter().filter_map(|x| x.file.as_deref()));
    }
    for input in p.inputs.values() {
        let command = input.choices.as_ref().and_then(|c| c.command.as_ref());
        files.extend(command.and_then(|c| c.file.as_deref()));
    }
    files
}

fn load_one(
    tree: &dyn Tree,
    path: &str,
    defs: &mut Definitions,
    errors: &mut Vec<String>,
) -> Option<Pipeline> {
    let text = match read_text(tree, path, defs) {
        Ok(t) => t,
        Err(e) => {
            errors.push(e);
            return None;
        }
    };
    let pipeline = match crate::pipeline_from_toml(path, &text) {
        Ok(p) => p,
        Err(e) => {
            errors.push(e.to_string());
            return None;
        }
    };
    for file in script_files(&pipeline) {
        if let Err(e) = check_path(file, true) {
            errors.push(format!("{path}: file {e}"));
            continue;
        }
        if defs.scripts.contains_key(file) {
            continue;
        }
        match read_text(tree, file, defs) {
            Ok(text) => {
                defs.scripts.insert(file.to_owned(), text);
            }
            Err(e) => errors.push(format!("{path}: {e}")),
        }
    }
    Some(pipeline)
}

/// Loads every pipeline the project's `pipelines` globs match, and the scripts they name.
/// Errors are collected; any error refuses the whole config (D51).
pub fn load(config: &ProjectConfig, tree: &dyn Tree) -> Result<Definitions, Vec<String>> {
    let mut defs = Definitions::default();
    let mut errors = Vec::new();
    let mut paths = Vec::new();
    for glob in &config.pipelines {
        if let Err(e) = check_path(glob, true) {
            errors.push(format!("pipelines: {e}"));
            continue;
        }
        match glob_paths(tree, glob) {
            Ok(found) => paths.extend(found),
            Err(e) => errors.push(format!("pipelines: {glob:?}: {e}")),
        }
    }
    paths.sort();
    paths.dedup();
    for path in &paths {
        let Some(pipeline) = load_one(tree, path, &mut defs, &mut errors) else {
            continue;
        };
        if let Some(other) = defs.pipelines.get(&pipeline.id) {
            errors.push(format!(
                "{path}: pipeline id {:?} is also used by {}",
                pipeline.id, other.path
            ));
            continue;
        }
        defs.pipelines.insert(
            pipeline.id.clone(),
            Loaded {
                path: path.clone(),
                pipeline,
            },
        );
    }
    if errors.is_empty() {
        Ok(defs)
    } else {
        Err(errors)
    }
}

/// A [`LoadError`] for a definitions failure, naming the files.
pub fn load_error(errors: &[String]) -> LoadError {
    LoadError::Invalid {
        what: "definitions".into(),
        detail: errors.join("; "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An in-memory tree.
    struct Mem {
        files: Vec<(&'static str, &'static str)>,
        insensitive: bool,
    }

    impl Tree for Mem {
        fn list(&self, prefix: &str) -> Result<Vec<Entry>, String> {
            let mut out = Vec::new();
            for (path, _) in &self.files {
                let head = path.get(..prefix.len()).unwrap_or_default();
                let under = if self.insensitive {
                    head.eq_ignore_ascii_case(prefix)
                } else {
                    head == prefix
                };
                if !under {
                    continue;
                }
                out.push(Entry {
                    path: (*path).to_owned(),
                    kind: EntryKind::File,
                });
                let mut at = 0;
                while let Some(i) = path[at..].find('/') {
                    at += i + 1;
                    let dir = &path[..at - 1];
                    if dir.len() >= prefix.len() {
                        out.push(Entry {
                            path: dir.to_owned(),
                            kind: EntryKind::Dir,
                        });
                    }
                }
            }
            Ok(out)
        }

        fn read(&self, path: &str) -> Result<(Vec<u8>, Option<String>), String> {
            self.files
                .iter()
                .find(|(p, _)| *p == path)
                .map(|(p, t)| (t.as_bytes().to_vec(), Some(format!("blob-of-{p}"))))
                .ok_or_else(|| "not found".to_owned())
        }

        fn case_insensitive(&self) -> bool {
            self.insensitive
        }
    }

    const PIPE: &str = "schema = 1\nid = \"one\"\nkind = \"pipeline\"\ntitle = \"t\"\n[[stages]]\nid = \"s\"\n[[stages.steps]]\nid = \"a\"\ntype = \"run\"\nexecutor = \"sh\"\nfile = \".ordo/scripts/a.sh\"\nno_gates = \"demo\"\n";

    fn config(globs: &[&str]) -> ProjectConfig {
        let text = "schema = 1\nid = \"p\"\nname = \"p\"\n[executors]\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n";
        let mut c = crate::project_from_toml(text).unwrap_or_else(|e| panic!("{e}"));
        c.pipelines = globs.iter().map(|g| (*g).to_owned()).collect();
        c
    }

    #[test]
    fn paths_must_be_relative_slashed_and_under_ordo() {
        assert!(check_path(".ordo/scripts/a.sh", true).is_ok());
        assert!(check_path(".ordo/pipelines/*.toml", true).is_ok());
        for bad in [
            "",
            "/etc/x",
            "C:/x",
            ".ordo\\x",
            ".ordo/../x",
            ".ordo/./x",
            ".ordo//x",
            "scripts/a.sh",
        ] {
            assert!(check_path(bad, true).is_err(), "{bad}");
        }
        assert!(check_path("terraform/*/", false).is_ok());
    }

    #[test]
    fn the_literal_prefix_stops_at_the_first_metacharacter() {
        assert_eq!(literal_prefix(".ordo/pipelines/*.toml"), ".ordo/pipelines/");
        assert_eq!(literal_prefix("terraform/*/"), "terraform/");
        assert_eq!(literal_prefix("*.toml"), "");
        assert_eq!(literal_prefix("a/b/c"), "a/b/");
    }

    #[test]
    fn pipelines_and_their_scripts_load_with_blob_ids() {
        let tree = Mem {
            files: vec![
                (".ordo/pipelines/one.toml", PIPE),
                (".ordo/scripts/a.sh", "echo a\n"),
            ],
            insensitive: false,
        };
        let defs =
            load(&config(&[".ordo/pipelines/*.toml"]), &tree).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(defs.pipelines["one"].path, ".ordo/pipelines/one.toml");
        assert_eq!(defs.scripts[".ordo/scripts/a.sh"], "echo a\n");
        assert_eq!(defs.blobs.len(), 2);
    }

    #[test]
    fn a_missing_script_a_bad_path_or_a_duplicate_id_refuses_everything() {
        let missing = Mem {
            files: vec![(".ordo/pipelines/one.toml", PIPE)],
            insensitive: false,
        };
        let errors = load(&config(&[".ordo/pipelines/*.toml"]), &missing).err();
        assert!(
            format!("{errors:?}").contains(".ordo/scripts/a.sh"),
            "{errors:?}"
        );
        let outside = PIPE.replace(".ordo/scripts/a.sh", "scripts/a.sh");
        let leaked: &'static str = Box::leak(outside.into_boxed_str());
        let bad = Mem {
            files: vec![(".ordo/pipelines/one.toml", leaked)],
            insensitive: false,
        };
        assert!(load(&config(&[".ordo/pipelines/*.toml"]), &bad).is_err());
        let twice = Mem {
            files: vec![
                (".ordo/pipelines/one.toml", PIPE),
                (".ordo/pipelines/two.toml", PIPE),
                (".ordo/scripts/a.sh", "echo a\n"),
            ],
            insensitive: false,
        };
        let errors = load(&config(&[".ordo/pipelines/*.toml"]), &twice).err();
        assert!(format!("{errors:?}").contains("also used by"), "{errors:?}");
        assert!(load(&config(&["pipelines/*.toml"]), &twice).is_err());
    }

    #[test]
    fn a_directory_glob_matches_trees_only_and_case_follows_the_tree() {
        let tree = Mem {
            files: vec![
                ("terraform/net/main.tf", ""),
                ("terraform/App/main.tf", ""),
                ("terraform/readme.md", ""),
            ],
            insensitive: false,
        };
        assert_eq!(
            glob_paths(&tree, "terraform/*/").unwrap_or_default(),
            vec!["terraform/App", "terraform/net"]
        );
        assert_eq!(
            glob_paths(&tree, "terraform/*.md").unwrap_or_default(),
            vec!["terraform/readme.md"]
        );
        assert!(
            glob_paths(&tree, "terraform/app/*.tf")
                .unwrap_or_default()
                .is_empty()
        );
        let insensitive = Mem {
            insensitive: true,
            ..tree
        };
        assert_eq!(
            glob_paths(&insensitive, "terraform/app/*.tf").unwrap_or_default(),
            vec!["terraform/App/main.tf"]
        );
    }
}
```

File `crates/ordo-config/src/lib.rs` (exact diff; save the block as `$env:TEMP\p1-t4-9.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-config/src/lib.rs b/crates/ordo-config/src/lib.rs
index d2c3513..72a8879 100644
--- a/crates/ordo-config/src/lib.rs
+++ b/crates/ordo-config/src/lib.rs
@@ -6,6 +6,7 @@
 //! into the typed model, which denies unknown fields.
 
 pub mod check;
+pub mod defs;
 
 use std::path::{Path, PathBuf};
 
@@ -194,11 +195,17 @@ pub fn submission_kind(text: &str) -> Option<String> {
 /// The `dirty_ignore` (and later `choices.glob`, `pipelines`) globs: globset syntax, `/` as the
 /// separator on every OS, case-insensitive on Windows and case-sensitive on Linux (spec 3).
 pub fn globs(patterns: &[String]) -> Result<globset::GlobSet, String> {
+    globs_with(patterns, cfg!(windows))
+}
+
+/// Globs with an explicit case rule: git tree paths at the policy ref match case-sensitively on
+/// every OS (D32).
+pub fn globs_with(patterns: &[String], case_insensitive: bool) -> Result<globset::GlobSet, String> {
     let mut set = globset::GlobSetBuilder::new();
     for p in patterns {
         let glob = globset::GlobBuilder::new(p)
             .literal_separator(true)
-            .case_insensitive(cfg!(windows))
+            .case_insensitive(case_insensitive)
             .build()
             .map_err(|e| format!("{p:?}: {e}"))?;
         set.add(glob);
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t4-9.patch"
Remove-Item "$env:TEMP\p1-t4-9.patch"
```

File `crates/ordo-exec/src/git.rs` (exact diff; save the block as `$env:TEMP\p1-t4-10.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-exec/src/git.rs b/crates/ordo-exec/src/git.rs
index 2c72102..70f20ec 100644
--- a/crates/ordo-exec/src/git.rs
+++ b/crates/ordo-exec/src/git.rs
@@ -223,26 +223,62 @@ impl Git {
     /// `ls-tree -r -z <rev> <path>`: (mode, type, object id, path) per entry.
     pub fn ls_tree(&self, rev: &str, path: &str) -> Result<Vec<TreeEntry>, GitError> {
         let out = self.run(&["ls-tree", "-r", "-z", rev, "--", path], None, None, &[])?;
-        let mut entries = Vec::new();
-        for item in split_z(&out.stdout) {
-            let text = String::from_utf8_lossy(item);
-            let Some((meta, path)) = text.split_once('\t') else {
-                continue;
-            };
-            let mut parts = meta.split(' ');
-            let (Some(mode), Some(kind), Some(id)) = (parts.next(), parts.next(), parts.next())
-            else {
-                continue;
-            };
-            entries.push(TreeEntry {
-                mode: mode.to_owned(),
-                kind: kind.to_owned(),
-                id: id.to_owned(),
-                path: path.to_owned(),
-            });
+        Ok(parse_tree(&out.stdout))
+    }
+
+    /// `ls-tree --full-tree -z [-r -t] <rev> [-- <path>]`: paths relative to the repository's
+    /// top level whatever the working directory; with `recursive`, tree entries are listed
+    /// too (`-t`), so directories can be matched (D32).
+    pub fn ls_tree_full(
+        &self,
+        rev: &str,
+        path: Option<&str>,
+        recursive: bool,
+    ) -> Result<Vec<TreeEntry>, GitError> {
+        let mut args = vec!["ls-tree", "--full-tree", "-z"];
+        if recursive {
+            args.extend(["-r", "-t"]);
         }
-        Ok(entries)
+        args.extend(["--end-of-options", rev]);
+        if let Some(p) = path {
+            args.extend(["--", p]);
+        }
+        let out = self.run(&args, None, None, &[])?;
+        Ok(parse_tree(&out.stdout))
+    }
+
+    /// `cat-file blob <id>`: the bytes of the blob with this object id.
+    pub fn blob_by_id(&self, id: &str) -> Result<Vec<u8>, GitError> {
+        Ok(self
+            .run(
+                &["cat-file", "blob", "--end-of-options", id],
+                None,
+                None,
+                &[],
+            )?
+            .stdout)
+    }
+}
+
+fn parse_tree(stdout: &[u8]) -> Vec<TreeEntry> {
+    let mut entries = Vec::new();
+    for item in split_z(stdout) {
+        let text = String::from_utf8_lossy(item);
+        let Some((meta, path)) = text.split_once('\t') else {
+            continue;
+        };
+        let mut parts = meta.split(' ');
+        let (Some(mode), Some(kind), Some(id)) = (parts.next(), parts.next(), parts.next()) else {
+            continue;
+        };
+        entries.push(TreeEntry {
+            mode: mode.to_owned(),
+            kind: kind.to_owned(),
+            id: id.to_owned(),
+            path: path.to_owned(),
+        });
     }
+    entries
 }
 
 /// One `ls-tree` entry.
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t4-10.patch"
Remove-Item "$env:TEMP\p1-t4-10.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 60 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/ctx.rs' 'crates/ordo-cli/tests/common/mod.rs' 'crates/ordo-cli/tests/defs.rs' 'crates/ordo-config/src/defs.rs' 'crates/ordo-config/src/lib.rs' 'crates/ordo-exec/src/git.rs'
  git commit -q -m 'P1-T4: definitions at the ref: pipelines, scripts and blob ids'
  "committed P1-T4"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T4
```

### P1-T5: pipeline semantic checks

**Goal:** Pipeline semantic checks, with `{{` allowed in scripts (D64) and a forbid match refused with exit 11 (D65).

**Files**

- Modify `crates/ordo-cli/src/ctx.rs` (blob `95fdf437abf99ab02e570bd0fab841571ea7769b`)
- Modify `crates/ordo-cli/tests/defs.rs` (blob `2dc18c4a07d0aa4500b826e0f5fac4ba37688c71`)
- Modify `crates/ordo-config/src/lib.rs` (blob `2d7300dae05ea1bdf2f9028a49d576c939c4747b`)
- Create `crates/ordo-config/src/pipeline.rs` (blob `166b1444a7555cb6bb35abb4598f2f0ea0f2bec5`)
- Modify `crates/ordo-exec/src/preamble.rs` (blob `4b40ca17b53563fdb52a4c536e28f601c5db9526`)
- Modify `crates/ordo-model/src/lib.rs` (blob `37bc94c7e46c2b4e4aa3cfadc71a3d8e3578c74b`)
- Create `crates/ordo-model/src/names.rs` (blob `d973c8d03fd12cf95bb15502ce4c991fab4e0cde`)

**Step 1 — write the files**

File `crates/ordo-cli/src/ctx.rs` (exact diff; save the block as `$env:TEMP\p1-t5-11.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/ctx.rs b/crates/ordo-cli/src/ctx.rs
index 948e727..95fdf43 100644
--- a/crates/ordo-cli/src/ctx.rs
+++ b/crates/ordo-cli/src/ctx.rs
@@ -153,8 +153,16 @@ pub fn load_project(flag: Option<&Path>) -> Result<Project, Fail> {
 }
 
 fn definitions(config: &ProjectConfig, tree: &dyn Tree) -> Result<Definitions, Fail> {
-    ordo_config::defs::load(config, tree)
-        .map_err(|errors| Fail::new(Exit::Invalid, errors.join("; ")))
+    use ordo_config::pipeline::PipelineError;
+    let defs = ordo_config::defs::load(config, tree)
+        .map_err(|errors| Fail::new(Exit::Invalid, errors.join("; ")))?;
+    match ordo_config::pipeline::check_definitions(config, &defs) {
+        Ok(()) => Ok(defs),
+        Err(PipelineError::Invalid(e)) => Err(Fail::new(Exit::Invalid, e.join("; "))),
+        Err(PipelineError::Forbidden(h)) => {
+            Err(Fail::new(Exit::Policy, format!("forbid: {}", h.join("; "))))
+        }
+    }
 }
 
 /// The definitions in the working tree (no ref). Symlinks are neither listed nor read.
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t5-11.patch"
Remove-Item "$env:TEMP\p1-t5-11.patch"
```

File `crates/ordo-cli/tests/defs.rs` (full contents):

```rust
//! Definitions (spec 7.1, 14.2, D32, D51): pipelines and their scripts come from the policy ref
//! when it is set, from the working tree otherwise; one invalid pipeline refuses every command.

mod common;

use common::{Fixture, code, err};

const PIPELINE: &str = r#"schema = 1
id = "hello"
kind = "pipeline"
title = "hello"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "say"
  type = "run"
  executor = "sh"
  file = ".ordo/scripts/say.sh"
  no_gates = "demo"
"#;

const BLOCK: &str =
    r#"{"schema":1,"kind":"block","title":"t","executor":"sh","script":"true","no_gates":"demo"}"#;

fn with_pipelines(f: &Fixture) {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(".ordo/pipelines/hello.toml", PIPELINE);
    f.put(".ordo/scripts/say.sh", "echo hello\n");
}

#[test]
fn without_a_ref_an_invalid_pipeline_refuses_even_submit_block() {
    let f = Fixture::new("defs-worktree");
    with_pipelines(&f);
    let ok = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&ok), 0, "{}", err(&ok));
    f.put(
        ".ordo/pipelines/hello.toml",
        &PIPELINE.replace("kind", "knd"),
    );
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
    assert!(
        err(&o).contains(".ordo/pipelines/hello.toml"),
        "{}",
        err(&o)
    );
}

#[test]
fn without_a_ref_a_missing_script_or_a_path_outside_ordo_is_invalid() {
    let f = Fixture::new("defs-paths");
    with_pipelines(&f);
    std::fs::remove_file(f.repo().join(".ordo/scripts/say.sh")).unwrap_or_else(|e| panic!("{e}"));
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
    assert!(err(&o).contains(".ordo/scripts/say.sh"), "{}", err(&o));
    f.put(
        ".ordo/pipelines/hello.toml",
        &PIPELINE.replace(".ordo/scripts/say.sh", "../say.sh"),
    );
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
}

#[test]
fn with_a_ref_the_committed_definitions_are_used_and_the_worktree_is_not() {
    let f = Fixture::new("defs-ref");
    with_pipelines(&f);
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    let script = f.repo().join(".ordo/scripts/say.sh");
    std::fs::remove_file(&script).unwrap_or_else(|e| panic!("{e}"));
    f.commit_all();
    f.put(".ordo/scripts/say.sh", "echo hello\n");
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "the script is not in the commit: {}", err(&o));
    assert!(err(&o).contains(".ordo/scripts/say.sh"), "{}", err(&o));
    f.commit_all();
    f.put(".ordo/pipelines/hello.toml", "not toml [");
    std::fs::remove_file(&script).unwrap_or_else(|e| panic!("{e}"));
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 0, "{}", err(&o));
    f.commit_all();
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
    assert!(
        err(&o).contains(".ordo/pipelines/hello.toml"),
        "{}",
        err(&o)
    );
}

#[test]
fn a_semantic_error_is_exit_10_and_a_forbidden_script_exit_11_for_every_command() {
    let f = Fixture::new("defs-checks");
    with_pipelines(&f);
    f.put(
        ".ordo/pipelines/hello.toml",
        &PIPELINE.replace("no_gates = \"demo\"", "no_gates = \"\""),
    );
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
    assert!(err(&o).contains("step say"), "{}", err(&o));
    f.put(".ordo/pipelines/hello.toml", PIPELINE);
    f.put(".ordo/scripts/say.sh", "sops -d secrets.yaml\n");
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 11, "{}", err(&o));
}
```

File `crates/ordo-config/src/lib.rs` (exact diff; save the block as `$env:TEMP\p1-t5-12.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-config/src/lib.rs b/crates/ordo-config/src/lib.rs
index 72a8879..2d7300d 100644
--- a/crates/ordo-config/src/lib.rs
+++ b/crates/ordo-config/src/lib.rs
@@ -7,6 +7,7 @@
 
 pub mod check;
 pub mod defs;
+pub mod pipeline;
 
 use std::path::{Path, PathBuf};
 
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t5-12.patch"
Remove-Item "$env:TEMP\p1-t5-12.patch"
```

File `crates/ordo-config/src/pipeline.rs` (full contents):

```rust
//! Semantic checks of pipelines (spec 6.8 "Pipeline checks", 7.1, 7.5, 10.4; D29, D38, D39).
//! Any error refuses the whole config (D51): exit 10; a forbid match in a pipeline's script is a
//! policy refusal, exit 11.
//!
//! P1a runs pipelines without artifacts, parsers, obligations, multi choices and choices
//! commands; a pipeline using one of them is refused at load, naming the feature, until P1b.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use ordo_model::names::{ident, input_name, value_name, var_name};
use ordo_model::pipeline::{InputType, Pipeline, PipelineKind, RunStep, Step};
use ordo_model::project::{Handoff, ProjectConfig};
use regex::Regex;

use crate::check::{forbid_hits, parse_duration};
use crate::defs::{Definitions, check_path};

/// Why the definitions were refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PipelineError {
    /// Semantic errors (exit 10).
    #[error("{}", .0.join("; "))]
    Invalid(Vec<String>),
    /// Forbid patterns matched a pipeline's script (exit 11).
    #[error("forbid: {}", .0.join("; "))]
    Forbidden(Vec<String>),
}

/// The text of a run step's script: inline, or the file as read with the definitions.
pub fn script_text<'a>(step: &'a RunStep, scripts: &'a BTreeMap<String, String>) -> &'a str {
    match (&step.script, &step.file) {
        (Some(s), _) => s,
        (None, Some(f)) => scripts.get(f).map_or("", String::as_str),
        (None, None) => "",
    }
}

/// Every main step in order with its stage id.
pub fn main_steps(p: &Pipeline) -> impl Iterator<Item = (&str, &Step)> {
    p.stages
        .iter()
        .flat_map(|s| s.steps.iter().map(move |step| (s.id.as_str(), step)))
}

/// Collects every `${...}` path of a gate's operands; unterminated ones are reported as `None`.
struct Recorder(RefCell<Vec<String>>);

impl ordo_gate::compare::Resolve for Recorder {
    fn resolve(&self, path: &str) -> Option<String> {
        self.0.borrow_mut().push(path.to_owned());
        Some(String::new())
    }
}

/// What a reference may name from where it stands.
struct Scope<'a> {
    inputs: &'a BTreeSet<&'a str>,
    /// Run steps visible as `steps.<id>`: earlier main steps (finally: every main step).
    visible: &'a BTreeMap<&'a str, &'a RunStep>,
    own: &'a RunStep,
}

fn reference_error(path: &str, scope: &Scope) -> Option<String> {
    if matches!(path, "run.started_at" | "step.started_at") {
        return None;
    }
    if let Some(n) = path.strip_prefix("inputs.") {
        return (!scope.inputs.contains(n)).then(|| format!("${{{path}}}: no input {n:?}"));
    }
    if let Some(rest) = path.strip_prefix("self.") {
        return member_error(path, rest, scope.own);
    }
    let Some(rest) = path.strip_prefix("steps.") else {
        return Some(format!("${{{path}}}: not a reference ordo knows (D39)"));
    };
    let Some((id, member)) = rest.split_once('.') else {
        return Some(format!("${{{path}}}: incomplete"));
    };
    let Some(step) = scope.visible.get(id) else {
        return Some(format!(
            "${{{path}}}: {id:?} is not an earlier run step of this pipeline"
        ));
    };
    if member == "rc" {
        return None;
    }
    member_error(path, member, step)
}

fn member_error(path: &str, member: &str, step: &RunStep) -> Option<String> {
    if let Some(n) = member.strip_prefix("gates.") {
        let declared = step.gates.iter().any(|g| g.name == n);
        return (!declared).then(|| format!("${{{path}}}: step {} declares no gate {n}", step.id));
    }
    if let Some(n) = member.strip_prefix("vars.") {
        let declared = step.sets.iter().any(|s| s == n);
        return (!declared).then(|| format!("${{{path}}}: {n} is not in step {}'s sets", step.id));
    }
    if member.starts_with("parsed.") {
        return Some(format!(
            "${{{path}}}: step {} declares no parser (parsers arrive in P1b)",
            step.id
        ));
    }
    Some(format!("${{{path}}}: not a reference ordo knows (D39)"))
}

fn not_yet(what: &str, feature: &str, errors: &mut Vec<String>) {
    errors.push(format!(
        "{what}: {feature} arrive in P1b; not yet supported"
    ));
}

fn p1b_errors(what: &str, r: &RunStep, errors: &mut Vec<String>) {
    if !r.produces.is_empty() || !r.consumes.is_empty() {
        not_yet(what, "artifacts", errors);
    }
    if !r.parsers.is_empty() {
        not_yet(what, "parsers", errors);
    }
    if r.opens.is_some() || r.closes.is_some() {
        not_yet(what, "obligations", errors);
    }
}

struct Ctx<'a> {
    config: &'a ProjectConfig,
    scripts: &'a BTreeMap<String, String>,
    inputs: BTreeSet<&'a str>,
    vars: BTreeMap<String, String>,
    errors: Vec<String>,
}

fn duration(what: &str, field: &str, value: Option<&str>, errors: &mut Vec<String>) {
    if let Some(v) = value
        && let Err(e) = parse_duration(v)
    {
        errors.push(format!("{what}: {field}: {e}"));
    }
}

fn lock_names(what: &str, locks: &[String], config: &ProjectConfig, errors: &mut Vec<String>) {
    let allowed: Vec<String> = config
        .resources
        .as_ref()
        .map(|r| r.allowed.clone())
        .unwrap_or_default();
    for lock in locks {
        if lock.contains("{{") {
            continue;
        }
        if !ordo_store::locks::valid_name(lock) {
            errors.push(format!("{what}: lock {lock:?} is not a valid name"));
            continue;
        }
        if !allowed
            .iter()
            .any(|p| ordo_store::locks::pattern_matches(p, lock))
        {
            errors.push(format!(
                "{what}: lock {lock:?} matches no pattern in resources.allowed"
            ));
        }
    }
}

fn run_step_errors(ctx: &mut Ctx, what: &str, r: &RunStep, scope: &Scope) {
    let errors = &mut ctx.errors;
    p1b_errors(what, r, errors);
    match ctx.config.executors.get(&r.executor) {
        None => errors.push(format!("{what}: executor {:?} is not defined", r.executor)),
        Some(e) if r.tty && e.handoff != Handoff::File => errors.push(format!(
            "{what}: tty steps need a file hand-off executor; {} uses stdin",
            r.executor
        )),
        Some(_) => {}
    }
    match (&r.file, &r.script) {
        (Some(_), Some(_)) | (None, None) => {
            errors.push(format!("{what}: exactly one of file and script"));
        }
        _ => {}
    }
    let text = script_text(r, ctx.scripts);
    if text.trim().is_empty() {
        errors.push(format!("{what}: the script is empty"));
    }
    if text.contains('\0') {
        errors.push(format!("{what}: the script contains NUL"));
    }
    duration(what, "timeout", r.timeout.as_deref(), errors);
    duration(
        what,
        "expected_duration",
        r.expected_duration.as_deref(),
        errors,
    );
    lock_names(what, &r.locks, ctx.config, errors);
    let mut names = BTreeSet::new();
    for g in &r.gates {
        if let Err(e) = ordo_gate::check_contract_gate(g) {
            errors.push(format!("{what}: {e}"));
        }
        if !names.insert(g.name.as_str()) {
            errors.push(format!("{what}: gate {} is declared twice", g.name));
        }
        let recorder = Recorder(RefCell::new(Vec::new()));
        if ordo_gate::compare::resolve_gate(g, &recorder).is_none() {
            errors.push(format!("{what}: gate {}: an unterminated ${{", g.name));
        }
        for path in recorder.0.into_inner() {
            if let Some(e) = reference_error(&path, scope) {
                errors.push(format!("{what}: gate {}: {e}", g.name));
            }
        }
    }
    let reason = r.no_gates.as_deref().map(str::trim).unwrap_or_default();
    if r.gates.is_empty() && r.parsers.is_empty() && reason.is_empty() {
        errors.push(format!(
            "{what}: a run step needs at least one gate or a no_gates reason"
        ));
    }
    let mut sets = BTreeSet::new();
    for name in &r.sets {
        if !value_name(name) {
            errors.push(format!(
                "{what}: sets: {name:?} must match [a-z][a-z0-9_.]*"
            ));
        }
        if !sets.insert(name.as_str()) {
            errors.push(format!("{what}: sets: {name} is declared twice"));
        }
        let var = var_name(&r.id, name);
        let at = format!("step {} var {name}", r.id);
        if let Some(other) = ctx.vars.insert(var.clone(), at.clone()) {
            errors.push(format!("{what}: {at} and {other} both become {var} (D38)"));
        }
    }
}

fn template_errors(pipe: &Pipeline, errors: &mut Vec<String>) {
    let Ok(mut value) = serde_json::to_value(pipe) else {
        return;
    };
    let blank = |v: &mut serde_json::Value, key: &str| {
        if let Some(o) = v.as_object_mut() {
            o.remove(key);
        }
    };
    for key in ["title", "locks"] {
        blank(&mut value, key);
    }
    let step_lists = ["stages", "finally"];
    for list in step_lists {
        let Some(items) = value.get_mut(list).and_then(|v| v.as_array_mut()) else {
            continue;
        };
        for item in items {
            let steps: Vec<&mut serde_json::Value> = match item.get_mut("steps") {
                Some(serde_json::Value::Array(steps)) => steps.iter_mut().collect(),
                _ => vec![item],
            };
            for step in steps {
                // D64: scripts are never scanned, inline or from a file.
                for key in ["locks", "opens", "closes", "no_gates", "script"] {
                    blank(step, key);
                }
            }
        }
    }
    let text = value.to_string();
    if text.contains("{{") {
        errors.push(
            "{{ is allowed only in title, locks, opens, closes, no_gates and scripts (spec 7.1, D64)"
                .into(),
        );
    }
}

fn input_errors(pipe: &Pipeline, errors: &mut Vec<String>) {
    let mut mangled = BTreeMap::new();
    for (name, spec) in &pipe.inputs {
        let what = format!("inputs.{name}");
        if !value_name(name) {
            errors.push(format!("{what}: names match [a-z][a-z0-9_.]*"));
        }
        if let Some(other) = mangled.insert(input_name(name), name) {
            errors.push(format!(
                "{what}: {name} and {other} both become {}",
                input_name(name)
            ));
        }
        let choice = spec.input_type == InputType::Choice;
        if choice != spec.choices.is_some() {
            errors.push(format!(
                "{what}: choices go with type = \"choice\", and only there"
            ));
        }
        if spec.multi && !choice {
            errors.push(format!("{what}: multi is only for choices"));
        } else if spec.multi {
            not_yet(&what, "multi choices", errors);
        }
        let string = spec.input_type == InputType::String;
        if string != spec.pattern.is_some() {
            errors.push(format!(
                "{what}: pattern is required for type = \"string\", and only there"
            ));
        }
        if let Some(p) = &spec.pattern
            && let Err(e) = Regex::new(p)
        {
            errors.push(format!("{what}: pattern: {e}"));
        }
        let Some(choices) = &spec.choices else {
            continue;
        };
        match (&choices.glob, &choices.command) {
            (Some(g), None) => {
                if let Err(e) = check_path(g, false) {
                    errors.push(format!("{what}: choices.glob: {e}"));
                }
            }
            (None, Some(_)) => not_yet(&what, "choices commands", errors),
            _ => errors.push(format!(
                "{what}: exactly one of choices.glob and choices.command"
            )),
        }
    }
}

fn approve_errors(
    what: &str,
    show: &[String],
    visible: &BTreeMap<&str, &RunStep>,
    errors: &mut Vec<String>,
) {
    for item in show {
        let parts = item.rsplit_once('.');
        let ok = parts.is_some_and(|(step, kind)| {
            visible.contains_key(step) && matches!(kind, "gates" | "output" | "infos")
        });
        if !ok {
            errors.push(format!(
                "{what}: show {item:?}: expected <earlier run step>.gates|output|infos (D29)"
            ));
        }
    }
}

fn kind_errors(pipe: &Pipeline, errors: &mut Vec<String>) {
    match pipe.kind {
        PipelineKind::Pipeline => {
            if pipe.for_each.is_some() || pipe.stale_after.is_some() {
                errors.push("for_each and stale_after are only for probes".into());
            }
        }
        PipelineKind::Probe => {
            if main_steps(pipe).any(|(_, s)| matches!(s, Step::Approve(_))) {
                errors.push("a probe has no approve steps".into());
            }
            match &pipe.stale_after {
                None => errors.push("a probe needs stale_after".into()),
                Some(d) => duration("probe", "stale_after", Some(d), errors),
            }
            let choice = |n: &String| {
                pipe.inputs
                    .get(n)
                    .is_some_and(|i| i.input_type == InputType::Choice)
            };
            if pipe.for_each.as_ref().is_some_and(|n| !choice(n)) {
                errors.push("for_each must name a choice input".into());
            }
        }
    }
}

/// The semantic errors of one pipeline; forbid matches separately.
pub fn check_pipeline(
    config: &ProjectConfig,
    pipe: &Pipeline,
    scripts: &BTreeMap<String, String>,
) -> (Vec<String>, Vec<String>) {
    let mut ctx = Ctx {
        config,
        scripts,
        inputs: pipe.inputs.keys().map(String::as_str).collect(),
        vars: BTreeMap::new(),
        errors: Vec::new(),
    };
    if !ident(&pipe.id) {
        ctx.errors
            .push(format!("id {:?}: ids match [a-z][a-z0-9-]*", pipe.id));
    }
    if pipe.title.trim().is_empty() {
        ctx.errors.push("title is empty".into());
    }
    kind_errors(pipe, &mut ctx.errors);
    input_errors(pipe, &mut ctx.errors);
    template_errors(pipe, &mut ctx.errors);
    lock_names("locks", &pipe.locks, config, &mut ctx.errors);
    if pipe.stages.is_empty() {
        ctx.errors
            .push("a pipeline needs at least one stage".into());
    }
    let mut ids = BTreeSet::new();
    let mut stage_ids = BTreeSet::new();
    let mut visible: BTreeMap<&str, &RunStep> = BTreeMap::new();
    let inputs = ctx.inputs.clone();
    for stage in &pipe.stages {
        if !ident(&stage.id) || !stage_ids.insert(stage.id.as_str()) {
            ctx.errors
                .push(format!("stage {:?}: invalid or repeated id", stage.id));
        }
        if stage.steps.is_empty() {
            ctx.errors.push(format!("stage {}: no steps", stage.id));
        }
        for step in &stage.steps {
            let what = format!("step {}", step.id());
            if !ident(step.id()) || !ids.insert(step.id()) {
                ctx.errors.push(format!("{what}: invalid or repeated id"));
            }
            match step {
                Step::Approve(a) => approve_errors(&what, &a.show, &visible, &mut ctx.errors),
                Step::Run(r) => {
                    if r.when.is_some() {
                        ctx.errors
                            .push(format!("{what}: when is only for finally steps"));
                    }
                    let scope = Scope {
                        inputs: &inputs,
                        visible: &visible,
                        own: r,
                    };
                    run_step_errors(&mut ctx, &what, r, &scope);
                }
            }
            if let Step::Run(r) = step {
                visible.insert(r.id.as_str(), r);
            }
        }
    }
    for step in &pipe.finally {
        let what = format!("finally step {}", step.id());
        if !ident(step.id()) || !ids.insert(step.id()) {
            ctx.errors.push(format!("{what}: invalid or repeated id"));
        }
        let Step::Run(r) = step else {
            ctx.errors
                .push(format!("{what}: finally steps are run steps"));
            continue;
        };
        if r.when.is_none() {
            ctx.errors.push(format!(
                "{what}: when = \"always\" or \"offer\" is required"
            ));
        }
        let scope = Scope {
            inputs: &inputs,
            visible: &visible,
            own: r,
        };
        run_step_errors(&mut ctx, &what, r, &scope);
    }
    let mut hits = Vec::new();
    let runs = main_steps(pipe)
        .map(|(_, s)| s)
        .chain(pipe.finally.iter())
        .filter_map(Step::as_run);
    for r in runs {
        for hit in forbid_hits(config, script_text(r, scripts)) {
            hits.push(format!("step {}: {hit}", r.id));
        }
    }
    (ctx.errors, hits)
}

/// Checks every pipeline of the definitions; errors name the pipeline's file.
pub fn check_definitions(config: &ProjectConfig, defs: &Definitions) -> Result<(), PipelineError> {
    let mut errors = Vec::new();
    let mut hits = Vec::new();
    for loaded in defs.pipelines.values() {
        let (e, h) = check_pipeline(config, &loaded.pipeline, &defs.scripts);
        errors.extend(e.into_iter().map(|e| format!("{}: {e}", loaded.path)));
        hits.extend(h.into_iter().map(|h| format!("{}: {h}", loaded.path)));
    }
    if !errors.is_empty() {
        return Err(PipelineError::Invalid(errors));
    }
    if !hits.is_empty() {
        return Err(PipelineError::Forbidden(hits));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = "schema = 1\nid = \"p\"\nname = \"p\"\n[executors.sh]\nprogram = \"sh\"\nargs = [\"-s\"]\nhandoff = \"stdin\"\ndialect = \"sh\"\nos = \"linux\"\ntarget = \"local\"\n[resources]\nallowed = [\"host:*\"]\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[[policy.forbid]]\npattern = 'sops\\s+-d'\nreason = \"no decryption\"\n[policy.release]\ndefault = \"required\"\n";

    const BASE: &str = r#"schema = 1
id = "demo"
kind = "pipeline"
title = "demo {{ inputs.stack }}"
locks = ["host:{{ inputs.stack }}"]
[inputs.stack]
type = "string"
pattern = '^[a-z]+$'
[[stages]]
id = "pre"
  [[stages.steps]]
  id = "check"
  type = "run"
  executor = "sh"
  script = "ordo_set before x"
  sets = ["before"]
  gates = [{ name = "n", eq = "${inputs.stack}" }]
[[stages]]
id = "gate"
  [[stages.steps]]
  id = "look"
  type = "approve"
  show = ["check.gates", "check.output"]
[[stages]]
id = "real"
  [[stages.steps]]
  id = "apply"
  type = "run"
  executor = "sh"
  script = "true"
  gates = [{ name = "same", eq = "${steps.check.vars.before}" }, { name = "rc", int = { eq = "${steps.check.rc}" } }]
[[finally]]
id = "cleanup"
when = "always"
type = "run"
executor = "sh"
script = "true"
no_gates = "cleanup"
"#;

    fn check(text: &str) -> (Vec<String>, Vec<String>) {
        let config = crate::project_from_toml(PROJECT).unwrap_or_else(|e| panic!("{e}"));
        let pipe = crate::pipeline_from_toml("x.toml", text).unwrap_or_else(|e| panic!("{e}"));
        check_pipeline(&config, &pipe, &BTreeMap::new())
    }

    fn errors(text: &str) -> String {
        check(text).0.join("\n")
    }

    #[test]
    fn a_valid_pipeline_has_no_errors() {
        assert_eq!(check(BASE), (Vec::new(), Vec::new()));
    }

    #[test]
    fn references_follow_d39() {
        let later = BASE.replace("${inputs.stack}", "${steps.apply.gates.same}");
        assert!(
            errors(&later).contains("not an earlier run step"),
            "{}",
            errors(&later)
        );
        let undeclared = BASE.replace("${steps.check.vars.before}", "${steps.check.vars.after}");
        assert!(errors(&undeclared).contains("not in step check's sets"));
        let gate = BASE.replace("${steps.check.rc}", "${steps.check.gates.nope}");
        assert!(errors(&gate).contains("declares no gate nope"));
        let input = BASE.replace("${inputs.stack}", "${inputs.other}");
        assert!(errors(&input).contains("no input"));
        let unknown = BASE.replace("${inputs.stack}", "${env.HOME}");
        assert!(errors(&unknown).contains("D39"));
        let parsed = BASE.replace("${inputs.stack}", "${self.parsed.tf.add}");
        assert!(errors(&parsed).contains("P1b"));
        let open = BASE.replace("${inputs.stack}", "${inputs.stack");
        assert!(errors(&open).contains("unterminated"));
        let own = BASE.replace("${inputs.stack}", "${self.vars.before}");
        assert_eq!(errors(&own), "");
    }

    #[test]
    fn finally_steps_may_name_any_main_step_and_need_when() {
        let refs = BASE.replace(
            "no_gates = \"cleanup\"",
            "gates = [{ name = \"x\", eq = \"${steps.apply.gates.same}\" }]",
        );
        assert_eq!(errors(&refs), "");
        let without = BASE.replace("when = \"always\"\n", "");
        assert!(errors(&without).contains("when = \"always\" or \"offer\" is required"));
        let main = BASE.replace(
            "  id = \"apply\"\n",
            "  id = \"apply\"\n  when = \"offer\"\n",
        );
        assert!(errors(&main).contains("only for finally steps"));
    }

    #[test]
    fn declared_vars_must_not_collide_after_mangling() {
        let two = BASE
            .replace("id = \"check\"", "id = \"a-b\"")
            .replace("steps.check.", "steps.a-b.")
            .replace("show = [\"check.gates\", \"check.output\"]", "show = []")
            .replace(
                "  id = \"apply\"\n  type = \"run\"\n",
                "  id = \"apply\"\n  type = \"run\"\n  sets = [\"x\"]\n",
            )
            .replace("sets = [\"before\"]", "sets = [\"c\"]")
            .replace("vars.before", "vars.c")
            .replace("id = \"apply\"", "id = \"a\"")
            .replace("sets = [\"x\"]", "sets = [\"b.c\"]");
        assert!(
            errors(&two).contains("both become ORDO_VAR_A_B_C"),
            "{}",
            errors(&two)
        );
    }

    #[test]
    fn approve_steps_show_earlier_run_steps_only() {
        let later = BASE.replace("\"check.output\"", "\"apply.output\"");
        assert!(errors(&later).contains("D29"));
        let kind = BASE.replace("\"check.output\"", "\"check.stderr\"");
        assert!(errors(&kind).contains("D29"));
    }

    #[test]
    fn templating_outside_display_fields_and_p1b_features_are_refused() {
        let script = BASE.replace(
            "script = \"true\"\n  gates",
            "script = \"echo '{{ run.id }}'\"\n  gates",
        );
        assert!(
            !errors(&script).contains("{{ is allowed only"),
            "D64: an inline script may contain {{{{"
        );
        let executor = BASE.replacen("executor = \"sh\"", "executor = \"{{ inputs.stack }}\"", 1);
        assert!(errors(&executor).contains("{{ is allowed only"));
        let artifacts = BASE.replace(
            "  script = \"true\"\n  gates",
            "  script = \"true\"\n  produces = [{ name = \"p\", path = \"p.bin\" }]\n  gates",
        );
        assert!(errors(&artifacts).contains("artifacts arrive in P1b"));
        let multi = BASE.replace(
            "type = \"string\"\npattern = '^[a-z]+$'",
            "type = \"choice\"\nchoices.glob = \"x/*/\"\nmulti = true",
        );
        assert!(errors(&multi).contains("multi choices arrive in P1b"));
    }

    #[test]
    fn inputs_rules_and_probes_are_checked() {
        let no_pattern = BASE.replace("pattern = '^[a-z]+$'\n", "");
        assert!(errors(&no_pattern).contains("pattern is required"));
        let probe = BASE.replace("kind = \"pipeline\"", "kind = \"probe\"");
        let e = errors(&probe);
        assert!(
            e.contains("no approve steps") && e.contains("stale_after"),
            "{e}"
        );
    }

    #[test]
    fn a_forbidden_script_is_a_policy_hit_not_an_error() {
        let bad = BASE.replace(
            "script = \"true\"\n  gates",
            "script = \"sops -d x\"\n  gates",
        );
        let (e, hits) = check(&bad);
        assert!(e.is_empty(), "{e:?}");
        assert_eq!(hits.len(), 1, "{hits:?}");
    }
}
```

File `crates/ordo-exec/src/preamble.rs` (exact diff; save the block as `$env:TEMP\p1-t5-13.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-exec/src/preamble.rs b/crates/ordo-exec/src/preamble.rs
index 5f628a4..4b40ca1 100644
--- a/crates/ordo-exec/src/preamble.rs
+++ b/crates/ordo-exec/src/preamble.rs
@@ -21,19 +21,7 @@ pub enum PreambleError {
     Collision(String, String, String),
 }
 
-/// `name` upper-cased, every character outside `[A-Z0-9]` replaced by `_` (spec section 8.2).
-pub fn mangle(name: &str) -> String {
-    name.chars()
-        .map(|c| {
-            let u = c.to_ascii_uppercase();
-            if u.is_ascii_uppercase() || u.is_ascii_digit() {
-                u
-            } else {
-                '_'
-            }
-        })
-        .collect()
-}
+pub use ordo_model::names::mangle;
 
 /// Why a value cannot be quoted.
 #[derive(Debug, Clone, Copy, PartialEq, Eq)]
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t5-13.patch"
Remove-Item "$env:TEMP\p1-t5-13.patch"
```

File `crates/ordo-model/src/lib.rs` (full contents):

```rust
//! ordo-model: serde types for the user config, project config, pipelines, submissions and
//! records, and the JSON Schemas generated from them (spec sections 5, 6, 7, 12.3; decision D6).
//!
//! Every type that is read from a file denies unknown fields. The schema files under
//! `schema/v1/` are generated from these types by [`schema_json`] and checked by a drift test.

pub mod gate;
pub mod names;
pub mod pipeline;
pub mod project;
pub mod record;
pub mod submission;
pub mod user;

pub use gate::{GateSpec, IntBounds, IntOperand, Rotation, SetOperand, SetSpec, TimeBounds};
pub use pipeline::{Pipeline, StartRequest, Step};
pub use project::{Dialect, DirtyMode, Executor, Handoff, Os, ProjectConfig, ReleaseMode, Target};
pub use record::{RunRecord, RunState, StepOutcome, StepRecord};
pub use submission::{AnySubmission, Submission, SubmissionKind};
pub use user::UserConfig;

/// The file-format majors this binary reads (`schema = <major>`).
pub const SCHEMA_MAJORS: &[u32] = &[1];

/// The record format version this binary writes.
pub const RECORD_SCHEMA: u32 = 1;

/// The schemas ordo generates, by name: the file is `schema/v1/<name>.json`.
pub const SCHEMA_NAMES: &[&str] = &["pipeline", "project", "record", "submission"];

/// The JSON Schema for `name` (one of [`SCHEMA_NAMES`]), pretty-printed with a trailing newline;
/// `None` for an unknown name.
pub fn schema_json(name: &str) -> Option<String> {
    let schema = match name {
        "pipeline" => schemars::schema_for!(Pipeline),
        "project" => schemars::schema_for!(ProjectConfig),
        "record" => schemars::schema_for!(RunRecord),
        "submission" => schemars::schema_for!(AnySubmission),
        _ => return None,
    };
    let mut text = serde_json::to_string_pretty(&schema).ok()?;
    text.push('\n');
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_schema_is_generated_and_unknown_names_are_none() {
        for name in SCHEMA_NAMES {
            let text = schema_json(name).unwrap_or_default();
            assert!(text.starts_with('{'), "{name}");
        }
        assert!(schema_json("nope").is_none());
    }
}
```

File `crates/ordo-model/src/names.rs` (full contents):

```rust
//! Name rules shared by the loader and the preamble (spec section 8.2).

/// `name` upper-cased, every character outside `[A-Z0-9]` replaced by `_` (spec section 8.2).
pub fn mangle(name: &str) -> String {
    name.chars()
        .map(|c| {
            let u = c.to_ascii_uppercase();
            if u.is_ascii_uppercase() || u.is_ascii_digit() {
                u
            } else {
                '_'
            }
        })
        .collect()
}

/// The preamble variable of a `::set` name of a step: `ORDO_VAR_<STEP>_<NAME>` (D38).
pub fn var_name(step: &str, name: &str) -> String {
    format!("ORDO_VAR_{}_{}", mangle(step), mangle(name))
}

/// The preamble variable of an input: `ORDO_INPUT_<NAME>`.
pub fn input_name(name: &str) -> String {
    format!("ORDO_INPUT_{}", mangle(name))
}

/// An id (project, executor, pipeline, stage, step): `[a-z][a-z0-9-]*`.
pub fn ident(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A value name (gates, infos, `::set` and `sets`, inputs): `[a-z][a-z0-9_.]*` (spec 10.1). In
/// a reference the name is everything after its kind (`vars.`, `gates.`, `inputs.`), dots
/// included.
pub fn value_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mangled_names_collide_as_d38_says() {
        assert_eq!(var_name("a-b", "c"), "ORDO_VAR_A_B_C");
        assert_eq!(var_name("a", "b.c"), "ORDO_VAR_A_B_C");
        assert_eq!(input_name("stack-1"), "ORDO_INPUT_STACK_1");
        assert!(ident("tf-apply") && !ident("Tf") && !ident("1a") && !ident("a_b"));
        assert!(value_name("a.b_c") && !value_name("A") && !value_name("a-b"));
    }
}
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 60 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/ctx.rs' 'crates/ordo-cli/tests/defs.rs' 'crates/ordo-config/src/lib.rs' 'crates/ordo-config/src/pipeline.rs' 'crates/ordo-exec/src/preamble.rs' 'crates/ordo-model/src/lib.rs' 'crates/ordo-model/src/names.rs'
  git commit -q -m 'P1-T5: pipeline semantic checks'
  "committed P1-T5"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T5
```

### P1-T6: input values and glob choices

**Goal:** Input values and glob choices.

**Files**

- Create `crates/ordo-config/src/inputs.rs` (blob `688b0b04beb20ab8b35ae87f813eff303e6becc6`)
- Modify `crates/ordo-config/src/lib.rs` (blob `6291d950c73e7ed7356be95df121879bf0d09ad1`)

**Step 1 — write the files**

File `crates/ordo-config/src/inputs.rs` (full contents):

```rust
//! Input values (spec 7.4, 7.5; D35): every input is required and has no default; values an
//! agent gives are fixed; the rest are asked for in the operator client. A value is validated
//! against its type and rendered to the text the preamble (`ORDO_INPUT_<NAME>`), display
//! templating and references use.

use std::collections::BTreeMap;

use ordo_model::pipeline::{InputSpec, InputType, InputValue, Pipeline};
use regex::Regex;

use crate::defs::{Tree, glob_paths};

/// The values of a glob choice: the basenames of the matched paths, sorted by byte order,
/// without duplicates (D32).
pub fn glob_choices(glob: &str, tree: &dyn Tree) -> Result<Vec<String>, String> {
    let mut values: Vec<String> = glob_paths(tree, glob)?
        .into_iter()
        .map(|p| p.rsplit('/').next().unwrap_or_default().to_owned())
        .collect();
    values.sort();
    values.dedup();
    Ok(values)
}

/// The discovered values of every glob choice input, by input name. Choices commands are not
/// run here (D36: only the operator client's input form runs them).
pub fn discover(p: &Pipeline, tree: &dyn Tree) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut found = BTreeMap::new();
    for (name, spec) in &p.inputs {
        let Some(glob) = spec.choices.as_ref().and_then(|c| c.glob.as_deref()) else {
            continue;
        };
        let values = glob_choices(glob, tree).map_err(|e| format!("inputs.{name}: {e}"))?;
        found.insert(name.clone(), values);
    }
    Ok(found)
}

/// Splits a command-line `k=v` at the first `=`.
pub fn parse_pair(arg: &str) -> Result<(String, String), String> {
    let Some((k, v)) = arg.split_once('=') else {
        return Err(format!("--input {arg:?}: expected <name>=<value>"));
    };
    if k.is_empty() {
        return Err(format!("--input {arg:?}: the name is empty"));
    }
    Ok((k.to_owned(), v.to_owned()))
}

fn text(value: &InputValue) -> Option<String> {
    match value {
        InputValue::Text(t) => Some(t.clone()),
        InputValue::Bool(b) => Some(b.to_string()),
        InputValue::Int(i) => Some(i.to_string()),
        InputValue::List(_) => None,
    }
}

/// Validates one value of input `name` and returns its rendered text. `choices` are the
/// discovered values of a choice input.
pub fn validate(
    name: &str,
    spec: &InputSpec,
    value: &InputValue,
    choices: Option<&[String]>,
) -> Result<String, String> {
    let what = format!("inputs.{name}");
    let Some(rendered) = text(value) else {
        return Err(format!("{what}: a list is only for multi choices"));
    };
    if rendered.contains('\0') || rendered.contains('\r') {
        return Err(format!("{what}: the value contains NUL or CR (D21)"));
    }
    match spec.input_type {
        InputType::Bool if matches!(rendered.as_str(), "true" | "false") => Ok(rendered),
        InputType::Bool => Err(format!("{what}: expected true or false")),
        InputType::Int if ordo_gate::compare::parse_int(&rendered).is_some() => Ok(rendered),
        InputType::Int => Err(format!("{what}: expected a decimal i64")),
        InputType::String => {
            let pattern = spec.pattern.as_deref().unwrap_or_default();
            let re = Regex::new(&format!("^(?:{pattern})$"))
                .map_err(|e| format!("{what}: pattern: {e}"))?;
            if re.is_match(&rendered) {
                Ok(rendered)
            } else {
                Err(format!("{what}: {rendered:?} does not match {pattern:?}"))
            }
        }
        InputType::Choice => {
            let known = choices.unwrap_or_default();
            if known.iter().any(|c| c == &rendered) {
                Ok(rendered)
            } else {
                Err(format!(
                    "{what}: {rendered:?} is not one of: {}",
                    known.join(", ")
                ))
            }
        }
    }
}

/// Validates the values given (by an agent's start request or `--input`): every name must be
/// an input, every value valid. Missing inputs are not an error here: the operator client asks
/// for them (D35). Returns the rendered values by name.
pub fn check_given(
    p: &Pipeline,
    given: &BTreeMap<String, InputValue>,
    choices: &BTreeMap<String, Vec<String>>,
) -> Result<BTreeMap<String, String>, Vec<String>> {
    let mut out = BTreeMap::new();
    let mut errors = Vec::new();
    for (name, value) in given {
        let Some(spec) = p.inputs.get(name) else {
            errors.push(format!(
                "inputs.{name}: pipeline {} has no such input",
                p.id
            ));
            continue;
        };
        let known = choices.get(name).map(Vec::as_slice);
        match validate(name, spec, value, known) {
            Ok(v) => {
                out.insert(name.clone(), v);
            }
            Err(e) => errors.push(e),
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

/// The inputs of `p` that `given` lacks, in name order.
pub fn missing<'a>(p: &'a Pipeline, given: &BTreeMap<String, String>) -> Vec<&'a str> {
    p.inputs
        .keys()
        .filter(|n| !given.contains_key(*n))
        .map(String::as_str)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defs::{Entry, EntryKind};

    struct Dirs;

    impl Tree for Dirs {
        fn list(&self, _prefix: &str) -> Result<Vec<Entry>, String> {
            Ok(["stacks/net", "stacks/app", "stacks/readme.md"]
                .iter()
                .map(|p| Entry {
                    path: (*p).to_owned(),
                    kind: if p.ends_with(".md") {
                        EntryKind::File
                    } else {
                        EntryKind::Dir
                    },
                })
                .collect())
        }
        fn read(&self, _path: &str) -> Result<(Vec<u8>, Option<String>), String> {
            Err("no".into())
        }
        fn case_insensitive(&self) -> bool {
            false
        }
    }

    const PIPE: &str = "schema = 1\nid = \"x\"\nkind = \"pipeline\"\ntitle = \"t\"\n[inputs.stack]\ntype = \"choice\"\nchoices.glob = \"stacks/*/\"\n[inputs.tag]\ntype = \"string\"\npattern = '[a-z]+'\n[inputs.on]\ntype = \"bool\"\n[inputs.n]\ntype = \"int\"\n[[stages]]\nid = \"s\"\n[[stages.steps]]\nid = \"a\"\ntype = \"approve\"\n";

    fn pipe() -> Pipeline {
        crate::pipeline_from_toml("x.toml", PIPE).unwrap_or_else(|e| panic!("{e}"))
    }

    fn given(pairs: &[(&str, InputValue)]) -> BTreeMap<String, InputValue> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    #[test]
    fn glob_choices_are_basenames_of_directories_sorted() {
        let found = discover(&pipe(), &Dirs).unwrap_or_default();
        assert_eq!(found["stack"], vec!["app", "net"]);
    }

    #[test]
    fn values_are_validated_by_type_and_rendered() {
        let p = pipe();
        let found = discover(&p, &Dirs).unwrap_or_default();
        let ok = given(&[
            ("stack", InputValue::Text("net".into())),
            ("tag", InputValue::Text("abc".into())),
            ("on", InputValue::Bool(true)),
            ("n", InputValue::Int(-3)),
        ]);
        let rendered = check_given(&p, &ok, &found).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(rendered["on"], "true");
        assert_eq!(rendered["n"], "-3");
        assert!(missing(&p, &rendered).is_empty());
        for (k, v) in [
            ("stack", InputValue::Text("db".into())),
            ("tag", InputValue::Text("abc1".into())),
            ("on", InputValue::Text("yes".into())),
            ("n", InputValue::Text("1.5".into())),
            ("tag", InputValue::Text("a\rb".into())),
            ("tag", InputValue::List(vec!["a".into()])),
            ("nope", InputValue::Text("x".into())),
        ] {
            assert!(
                check_given(&p, &given(&[(k, v.clone())]), &found).is_err(),
                "{k} {v:?}"
            );
        }
        let partial = check_given(&p, &given(&[("n", InputValue::Text("7".into()))]), &found)
            .unwrap_or_default();
        assert_eq!(missing(&p, &partial), vec!["on", "stack", "tag"]);
    }

    #[test]
    fn a_pair_splits_at_the_first_equals_sign() {
        assert_eq!(
            parse_pair("a=b=c").ok(),
            Some(("a".to_owned(), "b=c".to_owned()))
        );
        assert!(parse_pair("ab").is_err() && parse_pair("=x").is_err());
    }
}
```

File `crates/ordo-config/src/lib.rs` (exact diff; save the block as `$env:TEMP\p1-t6-14.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-config/src/lib.rs b/crates/ordo-config/src/lib.rs
index 2d7300d..6291d95 100644
--- a/crates/ordo-config/src/lib.rs
+++ b/crates/ordo-config/src/lib.rs
@@ -7,6 +7,7 @@
 
 pub mod check;
 pub mod defs;
+pub mod inputs;
 pub mod pipeline;
 
 use std::path::{Path, PathBuf};
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t6-14.patch"
Remove-Item "$env:TEMP\p1-t6-14.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 28 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 60 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-config/src/inputs.rs' 'crates/ordo-config/src/lib.rs'
  git commit -q -m 'P1-T6: input values and glob choices'
  "committed P1-T6"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T6
```

### P1-T7: display templating

**Goal:** Display templating in title, locks, opens, closes and no_gates; never in executable text.

**Files**

- Create `crates/ordo-config/src/display.rs` (blob `0ec5509c1a520364b967ca069b43a74e10f8ad45`)
- Modify `crates/ordo-config/src/lib.rs` (blob `fe5b85fab1bf75b9a1f41fea2e6d741cc331f2aa`)
- Modify `crates/ordo-config/src/pipeline.rs` (blob `9208a8aefa6d3db61a5079a75389660df7a41d21`)

**Step 1 — write the files**

File `crates/ordo-config/src/display.rs` (full contents):

```rust
//! Display templating (spec 7.1): `{{ inputs.<n> }}` and `{{ run.id }}` in `title`, `locks`,
//! `opens`, `closes` and `no_gates`, never in executable text (hard rule 5). Lock and
//! obligation names are checked after templating (section 11.7).

use std::collections::{BTreeMap, BTreeSet};

/// The template paths in `text`, in order; an error for an unterminated `{{` or an empty path.
pub fn paths(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(format!("{text:?}: an unterminated {{{{"));
        };
        let path = after[..end].trim();
        if path.is_empty() {
            return Err(format!("{text:?}: an empty {{{{ }}}}"));
        }
        out.push(path.to_owned());
        rest = &after[end + 2..];
    }
    Ok(out)
}

/// Checks a template at load: every path is `run.id` or `inputs.<n>` of a declared input.
pub fn check(text: &str, inputs: &BTreeSet<&str>) -> Result<(), String> {
    for path in paths(text)? {
        if path == "run.id" {
            continue;
        }
        let known = path
            .strip_prefix("inputs.")
            .is_some_and(|n| inputs.contains(n));
        if !known {
            return Err(format!(
                "{text:?}: {{{{ {path} }}}} is not run.id or a declared input"
            ));
        }
    }
    Ok(())
}

/// Renders a template with the run's inputs (their rendered text) and id.
pub fn render(
    text: &str,
    inputs: &BTreeMap<String, String>,
    run_id: &str,
) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(format!("{text:?}: an unterminated {{{{"));
        };
        let path = after[..end].trim();
        let value = match path.strip_prefix("inputs.") {
            _ if path == "run.id" => run_id,
            Some(n) => inputs
                .get(n)
                .map(String::as_str)
                .ok_or_else(|| format!("{text:?}: no value for input {n}"))?,
            None => return Err(format!("{text:?}: {{{{ {path} }}}} is not known")),
        };
        out.push_str(value);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_render_inputs_and_the_run_id() {
        let inputs = BTreeMap::from([("stack".to_owned(), "net".to_owned())]);
        assert_eq!(
            render("tfstate:{{ inputs.stack }}", &inputs, "r-1").as_deref(),
            Ok("tfstate:net")
        );
        assert_eq!(
            render("{{run.id}} / {{ inputs.stack }}!", &inputs, "r-1").as_deref(),
            Ok("r-1 / net!")
        );
        assert!(render("{{ inputs.other }}", &inputs, "r").is_err());
        assert!(render("{{ env.HOME }}", &inputs, "r").is_err());
        assert!(render("{{ inputs.stack", &inputs, "r").is_err());
        assert_eq!(
            render("no templates", &inputs, "r").as_deref(),
            Ok("no templates")
        );
    }

    #[test]
    fn checks_at_load_name_declared_inputs_only() {
        let inputs = BTreeSet::from(["stack"]);
        assert!(check("a {{ inputs.stack }} {{ run.id }}", &inputs).is_ok());
        assert!(check("{{ inputs.x }}", &inputs).is_err());
        assert!(check("{{ }}", &inputs).is_err());
        assert!(check("{{ run.id", &inputs).is_err());
    }
}
```

File `crates/ordo-config/src/lib.rs` (exact diff; save the block as `$env:TEMP\p1-t7-15.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-config/src/lib.rs b/crates/ordo-config/src/lib.rs
index 6291d95..fe5b85f 100644
--- a/crates/ordo-config/src/lib.rs
+++ b/crates/ordo-config/src/lib.rs
@@ -7,6 +7,7 @@
 
 pub mod check;
 pub mod defs;
+pub mod display;
 pub mod inputs;
 pub mod pipeline;
 
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t7-15.patch"
Remove-Item "$env:TEMP\p1-t7-15.patch"
```

File `crates/ordo-config/src/pipeline.rs` (exact diff; save the block as `$env:TEMP\p1-t7-16.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-config/src/pipeline.rs b/crates/ordo-config/src/pipeline.rs
index 166b144..9208a8a 100644
--- a/crates/ordo-config/src/pipeline.rs
+++ b/crates/ordo-config/src/pipeline.rs
@@ -140,6 +140,14 @@ fn duration(what: &str, field: &str, value: Option<&str>, errors: &mut Vec<Strin
     }
 }
 
+fn templates(what: &str, texts: &[&str], inputs: &BTreeSet<&str>, errors: &mut Vec<String>) {
+    for text in texts {
+        if let Err(e) = crate::display::check(text, inputs) {
+            errors.push(format!("{what}: {e}"));
+        }
+    }
+}
+
 fn lock_names(what: &str, locks: &[String], config: &ProjectConfig, errors: &mut Vec<String>) {
     let allowed: Vec<String> = config
         .resources
@@ -168,6 +176,11 @@ fn lock_names(what: &str, locks: &[String], config: &ProjectConfig, errors: &mut
 fn run_step_errors(ctx: &mut Ctx, what: &str, r: &RunStep, scope: &Scope) {
     let errors = &mut ctx.errors;
     p1b_errors(what, r, errors);
+    let mut display: Vec<&str> = r.locks.iter().map(String::as_str).collect();
+    display.extend(r.no_gates.as_deref());
+    display.extend(r.opens.as_deref());
+    display.extend(r.closes.as_deref());
+    templates(what, &display, scope.inputs, errors);
     match ctx.config.executors.get(&r.executor) {
         None => errors.push(format!("{what}: executor {:?} is not defined", r.executor)),
         Some(e) if r.tty && e.handoff != Handoff::File => errors.push(format!(
@@ -400,6 +413,9 @@ pub fn check_pipeline(
     input_errors(pipe, &mut ctx.errors);
     template_errors(pipe, &mut ctx.errors);
     lock_names("locks", &pipe.locks, config, &mut ctx.errors);
+    let mut display: Vec<&str> = pipe.locks.iter().map(String::as_str).collect();
+    display.push(&pipe.title);
+    templates("pipeline", &display, &ctx.inputs, &mut ctx.errors);
     if pipe.stages.is_empty() {
         ctx.errors
             .push("a pipeline needs at least one stage".into());
@@ -573,6 +589,8 @@ no_gates = "cleanup"
         assert!(errors(&unknown).contains("D39"));
         let parsed = BASE.replace("${inputs.stack}", "${self.parsed.tf.add}");
         assert!(errors(&parsed).contains("P1b"));
+        let title = BASE.replace("demo {{ inputs.stack }}", "demo {{ inputs.nope }}");
+        assert!(errors(&title).contains("not run.id or a declared input"));
         let open = BASE.replace("${inputs.stack}", "${inputs.stack");
         assert!(errors(&open).contains("unterminated"));
         let own = BASE.replace("${inputs.stack}", "${self.vars.before}");
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t7-16.patch"
Remove-Item "$env:TEMP\p1-t7-16.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 30 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 60 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-config/src/display.rs' 'crates/ordo-config/src/lib.rs' 'crates/ordo-config/src/pipeline.rs'
  git commit -q -m 'P1-T7: display templating'
  "committed P1-T7"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T7
```

### P1-T8: general engine: stages, approve steps, waivers, finally, decline, blocked

**Goal:** The general engine: stages, approve steps, waivers, finally steps (D46, D66), decline, blocked steps, and steps that fail before they are spawned.

**Files**

- Modify `crates/ordo-cli/src/driver.rs` (blob `300c07c1f6b50ac609400a375f6b8ff021a00118`)
- Modify `crates/ordo-cli/tests/approve.rs` (blob `0c2033e1772dae8491910223ca37b1cc8ad557a0`)
- Modify `crates/ordo-engine/src/lib.rs` (blob `d4cfaac301579ac3202c084ca2d626e66f8f82de`)
- Create `crates/ordo-engine/src/run.rs` (blob `afd2ad5cddcd489d91e6bf15424dbef4c8f8ff94`)

**Step 1 — write the files**

File `crates/ordo-cli/src/driver.rs` (exact diff; save the block as `$env:TEMP\p1-t8-17.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/driver.rs b/crates/ordo-cli/src/driver.rs
index adb8a78..300c07c 100644
--- a/crates/ordo-cli/src/driver.rs
+++ b/crates/ordo-cli/src/driver.rs
@@ -496,6 +496,8 @@ fn cause_code(c: Cause) -> &'static str {
     match c {
         Cause::Handoff => "handoff",
         Cause::Spawn => "spawn",
+        Cause::Preamble => "preamble-failed",
+        Cause::Journal => "journal-failed",
         _ => "step",
     }
 }
@@ -612,14 +614,24 @@ pub fn execute(
                 Some(Input::StepEnded(end))
             }
             Action::KillStep => None,
-            Action::AskWaiver { gates } => Some(ask_waivers(
-                &gates,
-                &mut ran,
-                &mut approvals,
-                &by,
-                &journal,
-                term,
-            )),
+            Action::AskWaiver { gates } => {
+                let mut answers =
+                    ask_waivers(&gates, &mut ran, &mut approvals, &by, &journal, term);
+                let last = answers.pop();
+                for answer in answers {
+                    actions.extend(engine.input(answer).map_err(engine_fail)?);
+                }
+                last
+            }
+            Action::AcquireStepLocks
+            | Action::ReleaseStepLocks
+            | Action::AskApproval
+            | Action::AskFinally { .. } => {
+                return Err(Fail::new(
+                    Exit::Internal,
+                    format!("engine-unexpected: {action:?} in a block run"),
+                ));
+            }
             Action::ReleaseLocks => {
                 held = None;
                 let _ = journal("lock-released", json!({ "locks": locks }));
@@ -757,6 +769,8 @@ fn wait_for_locks(
     }
 }
 
+/// Asks for a note per failed waivable gate, in order, until one is not waived: the answers
+/// are `Waived` for each gate waived, then `WaiverDeclined` or `Cancel` when the human stops.
 fn ask_waivers(
     gates: &[String],
     ran: &mut Option<Ran>,
@@ -764,36 +778,46 @@ fn ask_waivers(
     by: &str,
     journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
     term: &mut Term,
-) -> Input {
-    let Some(gate) = gates.first() else {
-        return Input::WaiverDeclined;
-    };
-    let prompt =
-        format!("gate {gate} failed and is waivable; note to waive it (empty: do not waive): ");
-    let note = match term.ask(&prompt) {
-        Line::Text(t) if !t.trim().is_empty() => t.trim().to_owned(),
-        Line::Interrupt => return Input::Cancel,
-        _ => return Input::WaiverDeclined,
-    };
-    let at = now();
-    if let Some(r) = ran.as_mut()
-        && let Some(g) = r.record.gates.iter_mut().find(|g| &g.name == gate)
-    {
-        g.waiver = Some(Waiver {
-            note: note.clone(),
+) -> Vec<Input> {
+    let mut answers = Vec::new();
+    for gate in gates {
+        let prompt =
+            format!("gate {gate} failed and is waivable; note to waive it (empty: do not waive): ");
+        let note = match term.ask(&prompt) {
+            Line::Text(t) if !t.trim().is_empty() => t.trim().to_owned(),
+            Line::Interrupt => {
+                answers.push(Input::Cancel);
+                return answers;
+            }
+            _ => {
+                answers.push(Input::WaiverDeclined);
+                return answers;
+            }
+        };
+        let at = now();
+        if let Some(r) = ran.as_mut()
+            && let Some(g) = r.record.gates.iter_mut().find(|g| &g.name == gate)
+        {
+            g.waiver = Some(Waiver {
+                note: note.clone(),
+                by: by.into(),
+                at: at.clone(),
+            });
+        }
+        approvals.push(Approval {
+            what: format!("waiver:{STEP_ID}/{gate}"),
             by: by.into(),
-            at: at.clone(),
+            at,
+            sha256: String::new(),
+            lints: Vec::new(),
         });
+        let _ = journal("waived", json!({ "gate": gate }));
+        answers.push(Input::Waived { gate: gate.clone() });
     }
-    approvals.push(Approval {
-        what: format!("waiver:{STEP_ID}/{gate}"),
-        by: by.into(),
-        at,
-        sha256: String::new(),
-        lints: Vec::new(),
-    });
-    let _ = journal("waived", json!({ "gate": gate }));
-    Input::Waived { gate: gate.clone() }
+    if answers.is_empty() {
+        answers.push(Input::WaiverDeclined);
+    }
+    answers
 }
 
 #[cfg(test)]
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t8-17.patch"
Remove-Item "$env:TEMP\p1-t8-17.patch"
```

File `crates/ordo-cli/tests/approve.rs` (full contents):

```rust
//! `ordo approve` end to end in a pseudo-terminal: the approval view, the short hash, the run,
//! waivers, declining, and the refusal in an agent context.

mod common;

use common::{Fixture, code, document_hash, err, record, submit};

/// A tty block (the markers `st1>` .. `st3>` appear only when it runs, not in the approval
/// view): Ctrl-C at the first read, a key after the cancel prompt at the second, then a
/// long read that Ctrl-] and `y` cancel. Runs on bash in POSIX mode: there a trapped SIGINT
/// ends a waiting `read` (outside POSIX mode bash restarts it).
const TTY: &str = r#"{"schema":1,"kind":"block","title":"keys","executor":"box","tty":true,"no_gates":"keystroke test",
  "script":"set -o posix\ntrap 'echo got-int' INT\nprintf '%s> ' st1\nIFS= read -rsn1 a\nprintf 'a=%d\\n' \"'$a\"\nprintf '%s> ' st2\nIFS= read -rsn1 b\nprintf 'b=%d\\n' \"'$b\"\nprintf '%s> ' st3\nread -r -t 60 z\n"}"#;

const PASSING: &str = r#"{"schema":1,"kind":"block","title":"pass","executor":"sh",
  "script":"echo hello\nordo_gate n 7","gates":[{"name":"n","eq":"7"}]}"#;

const WAIVABLE: &str = r#"{"schema":1,"kind":"block","title":"soft","executor":"sh",
  "script":"ordo_gate n 8","gates":[{"name":"n","eq":"7","waivable":true}]}"#;

#[test]
fn approve_refuses_in_an_agent_context() {
    let f = Fixture::new("agentctx");
    let o = f.run(&["approve"], "");
    assert_eq!(code(&o), 14);
    let mut claude = f.ordo(&["approve"]);
    claude.env("CLAUDECODE", "1");
    let out = claude.output().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(out.status.code(), Some(14));
}

#[test]
fn the_human_approves_by_hash_and_the_block_runs() {
    let f = Fixture::new("approve");
    let id = submit(&f, PASSING);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(text.contains("# --- step script ---"), "{text}");
    let hash = document_hash(&text);
    pty.type_line("deadbeef");
    pty.expect("that is not the document's hash");
    pty.type_line(&hash[..8]);
    pty.expect("succeeded");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "succeeded");
    assert_eq!(r["approvals"][0]["sha256"], hash.as_str());
    assert_eq!(r["steps"][0]["gates"][0]["result"], "pass");
    assert_eq!(r["steps"][0]["gates"][0]["actual"], "7");
    assert!(
        f.project_state()
            .join("queue")
            .read_dir()
            .map(|d| d.count())
            .unwrap_or(0)
            == 0
    );
}

#[test]
fn declining_rejects_the_run() {
    let f = Fixture::new("decline");
    let id = submit(&f, PASSING);
    let mut pty = f.pty(&["approve", &id]);
    pty.expect("approve: type the first 8 hex digits");
    pty.type_line("n");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    assert_eq!(record(&f)["state"], "rejected");
}

#[test]
fn a_failed_waivable_gate_is_waived_with_a_note() {
    let f = Fixture::new("waive");
    let id = submit(&f, WAIVABLE);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("note to waive it");
    pty.type_line("eight is fine here");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["steps"][0]["outcome"], "waived");
    assert_eq!(r["steps"][0]["gates"][0]["result"], "waived");
    assert_eq!(
        r["steps"][0]["gates"][0]["waiver"]["note"],
        "eight is fine here"
    );
}

/// Points the `box` executor at bash: the keys script needs `read -s`, `-n` and `-t`, which
/// dash (`/bin/sh` on Debian and Ubuntu) refuses.
fn box_on_bash(f: &Fixture) {
    let path =
        |shell| ordo_exec::shells::for_test(shell).map(|p| p.to_string_lossy().replace('\\', "/"));
    let sh = path(ordo_exec::shells::Shell::Sh).unwrap_or_else(|| "sh".to_owned());
    let bash = path(ordo_exec::shells::Shell::Bash).unwrap_or_else(|| "bash".to_owned());
    let tail = "args = [\"{script}\"]\nhandoff = \"file\"\ndialect = ";
    reconfigure(
        f,
        &format!("program = '{sh}'\n{tail}\"sh\""),
        &format!("program = '{bash}'\n{tail}\"bash\""),
    );
}

#[test]
fn ctrl_c_goes_to_the_program_and_ctrl_bracket_asks_to_cancel() {
    let f = Fixture::new("keys");
    box_on_bash(&f);
    let id = submit(&f, TTY);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("st1>");
    pty.type_bytes(b"\x03");
    let text = pty.expect("st2>");
    assert!(
        text.contains("a=3") || text.contains("got-int"),
        "Ctrl-C did not reach the program:\n{text}"
    );
    assert!(!text.contains("cancel the run?"), "{text}");
    pty.type_bytes(b"\x1d");
    pty.expect("cancel the run? [y/N]");
    pty.type_bytes(b"n");
    pty.expect("ordo: resumed");
    pty.type_bytes(b"x");
    let text = pty.expect("st3>");
    assert!(
        text.contains("b=120"),
        "Ctrl-] reached the program:\n{text}"
    );
    pty.type_bytes(b"\x1d");
    std::thread::sleep(std::time::Duration::from_millis(300));
    pty.type_bytes(b"y");
    pty.expect("ordo: cancelling the run");
    assert_eq!(pty.wait(), 3, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "cancelled");
    assert_eq!(r["steps"][0]["outcome"], "cancelled");
}

/// Rewrites the fixture's project config between submit and take.
fn reconfigure(f: &Fixture, from: &str, to: &str) {
    let path = f.repo().join(".ordo").join("project.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
    assert!(text.contains(from), "{from}");
    std::fs::write(&path, text.replace(from, to)).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_block_forbidden_when_taken_is_rejected_by_policy_and_exits_11() {
    let f = Fixture::new("forbidtake");
    let id = submit(&f, PASSING);
    reconfigure(&f, r"pattern = 'sops\s+-d'", "pattern = 'echo hello'");
    let mut pty = f.pty(&["approve", &id]);
    assert_eq!(pty.wait(), 11, "{}", pty.text());
    let r = record(&f);
    assert_eq!(
        (&r["state"], &r["reason"]),
        (&"rejected".into(), &"policy-forbid".into())
    );
    let waited = f.run(&["wait", &id], "");
    assert_eq!(code(&waited), 11, "{}", err(&waited));
}

#[test]
fn a_block_invalid_when_taken_is_rejected_as_invalid_and_exits_10() {
    let f = Fixture::new("invalidtake");
    let id = submit(&f, PASSING);
    reconfigure(&f, "[executors.sh]", "[executors.other]");
    let mut pty = f.pty(&["approve", &id]);
    assert_eq!(pty.wait(), 10, "{}", pty.text());
    let r = record(&f);
    assert_eq!(
        (&r["state"], &r["reason"]),
        (&"rejected".into(), &"invalid".into())
    );
    assert_eq!(code(&f.run(&["wait", &id], "")), 10);
}

const TWO_WAIVABLE: &str = r#"{"schema":1,"kind":"block","title":"two soft","executor":"sh",
  "script":"ordo_gate a 1\nordo_gate b 2","gates":[{"name":"a","eq":"7","waivable":true},{"name":"b","eq":"7","waivable":true}]}"#;

#[test]
fn two_failed_waivable_gates_are_asked_one_after_the_other() {
    let f = Fixture::new("waive2");
    let id = submit(&f, TWO_WAIVABLE);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("gate a failed and is waivable");
    pty.type_line("a is fine");
    pty.expect("gate b failed and is waivable");
    pty.type_line("b is fine");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "succeeded");
    assert_eq!(r["steps"][0]["outcome"], "waived");
    assert_eq!(r["approvals"].as_array().map(Vec::len), Some(3));
}
```

File `crates/ordo-engine/src/lib.rs` (exact diff; save the block as `$env:TEMP\p1-t8-18.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-engine/src/lib.rs b/crates/ordo-engine/src/lib.rs
index ba57d43..d4cfaac 100644
--- a/crates/ordo-engine/src/lib.rs
+++ b/crates/ordo-engine/src/lib.rs
@@ -1,10 +1,16 @@
 //! ordo-engine: the run state machine (spec section 11). Events in, actions out; no I/O, no
-//! clock. P0 drives block runs: one run step, its gates and waivers, locks and the tree re-check.
+//! clock. [`Run`] drives pipelines: stages of run and approve steps, waivers, finally steps,
+//! locks and the tree re-check before every run step. A block is a run of one run step
+//! ([`BlockRun`]).
 //!
 //! Order for a block (spec 11.1, 11.2): approved, then locks (all or nothing; `blocked` while
 //! busy), then the tree re-check at the actual start, then the step. A failed gate that is
 //! waivable asks the human; any other failure ends the run.
 
+mod run;
+
+pub use run::{FinallyPlan, Plan, Planned, Run};
+
 use ordo_model::record::{RunState, StepOutcome};
 
 /// What happened.
@@ -37,6 +43,14 @@ pub enum Input {
     WaiverDeclined,
     /// The human confirmed a cancel.
     Cancel,
+    /// The human approved an approve step's document (D29).
+    StepApproved,
+    /// The human declined at an approve step (D29): handled as a cancel, the run is rejected.
+    StepDeclined,
+    /// The human accepted an offered finally step (D46).
+    FinallyAccepted,
+    /// The human did not accept an offered finally step: it is skipped.
+    FinallyDeclined,
 }
 
 /// How a step ended, as the executor and the gate evaluation report it.
@@ -67,6 +81,10 @@ pub enum Cause {
     Handoff,
     /// The spawn failed; nothing ran.
     Spawn,
+    /// The step text could not be filled or quoted at step start; nothing ran (D28).
+    Preamble,
+    /// The `step-started` journal event could not be written; nothing ran (section 12.1).
+    Journal,
 }
 
 /// A failed gate.
@@ -101,6 +119,18 @@ pub enum Action {
     },
     /// Release the run's locks.
     ReleaseLocks,
+    /// Acquire the current step's own locks (step and executor locks the run does not hold
+    /// yet), all or nothing (D48).
+    AcquireStepLocks,
+    /// Release the current step's own locks.
+    ReleaseStepLocks,
+    /// Show the current approve step's document and ask the human (D29).
+    AskApproval,
+    /// Offer the current finally step to the human (D46).
+    AskFinally {
+        /// Whether the tree re-check before it found a change (highlighted).
+        tree_changed: bool,
+    },
     /// The run is over.
     End {
         /// The terminal state.
@@ -120,16 +150,9 @@ pub struct Unexpected {
     pub input: Input,
 }
 
-/// A block run.
+/// A block run: a [`Run`] of one run step whose locks are all run-level.
 #[derive(Debug, Clone, PartialEq, Eq)]
-pub struct BlockRun {
-    state: RunState,
-    locked: bool,
-    step: Option<StepOutcome>,
-    step_reason: Option<&'static str>,
-    pending: Vec<String>,
-    cancelling: bool,
-}
+pub struct BlockRun(Run);
 
 impl Default for BlockRun {
     fn default() -> Self {
@@ -140,139 +163,27 @@ impl Default for BlockRun {
 impl BlockRun {
     /// A run whose document is shown to the human.
     pub fn new() -> BlockRun {
-        BlockRun {
-            state: RunState::AwaitingStart,
-            locked: false,
-            step: None,
-            step_reason: None,
-            pending: Vec::new(),
-            cancelling: false,
-        }
+        BlockRun(Run::new(Plan::block()))
     }
 
     /// The run's state.
     pub fn state(&self) -> RunState {
-        self.state
+        self.0.state()
     }
 
     /// The step's outcome, once known.
     pub fn step_outcome(&self) -> Option<StepOutcome> {
-        self.step
+        self.0.outcome(0)
     }
 
     /// The step's reason code, once known.
     pub fn step_reason(&self) -> Option<&'static str> {
-        self.step_reason
-    }
-
-    fn end(&mut self, state: RunState, reason: Option<&'static str>) -> Vec<Action> {
-        self.state = state;
-        let mut actions = Vec::new();
-        if self.locked {
-            self.locked = false;
-            actions.push(Action::ReleaseLocks);
-        }
-        actions.push(Action::End { state, reason });
-        actions
-    }
-
-    fn step_ended(&mut self, end: StepEnd) -> Vec<Action> {
-        let unknown = |o| {
-            if end.remote {
-                StepOutcome::UnknownOnTarget
-            } else {
-                o
-            }
-        };
-        let (outcome, reason) = match end.cause {
-            Cause::Cancelled => (unknown(StepOutcome::Cancelled), "cancelled"),
-            Cause::Timeout => (unknown(StepOutcome::Failed), "timeout"),
-            Cause::Handoff => (StepOutcome::Failed, "handoff"),
-            Cause::Spawn => (StepOutcome::Failed, "spawn"),
-            Cause::Exited if end.bad_value.is_some() => {
-                (StepOutcome::Failed, end.bad_value.unwrap_or("value"))
-            }
-            Cause::Exited if !end.rc_ok => (StepOutcome::Failed, "rc"),
-            Cause::Exited if end.failed.iter().any(|g| !g.waivable) => {
-                (StepOutcome::Failed, "gate")
-            }
-            Cause::Exited if !end.failed.is_empty() => {
-                self.state = RunState::WaitingHuman;
-                self.pending = end.failed.into_iter().map(|g| g.name).collect();
-                return vec![Action::AskWaiver {
-                    gates: self.pending.clone(),
-                }];
-            }
-            Cause::Exited => {
-                self.step = Some(StepOutcome::Passed);
-                return self.end(RunState::Succeeded, None);
-            }
-        };
-        self.step = Some(outcome);
-        self.step_reason = Some(reason);
-        let state = if end.cause == Cause::Cancelled {
-            RunState::Cancelled
-        } else {
-            RunState::Failed
-        };
-        self.end(state, Some(reason))
+        self.0.reason(0)
     }
 
     /// Takes one input; returns the actions to perform in order.
     pub fn input(&mut self, input: Input) -> Result<Vec<Action>, Unexpected> {
-        use RunState as S;
-        let actions = match (self.state, &input) {
-            (S::AwaitingStart, Input::Approved) => vec![Action::AcquireLocks],
-            (S::AwaitingStart, Input::Declined) => self.end(S::Rejected, Some("declined")),
-            (S::AwaitingStart | S::Blocked, Input::LocksBusy { holder }) => {
-                self.state = S::Blocked;
-                vec![Action::WaitForLocks {
-                    holder: holder.clone(),
-                }]
-            }
-            (S::AwaitingStart | S::Blocked, Input::LocksAcquired) => {
-                self.locked = true;
-                self.state = S::Running;
-                vec![Action::CheckTrees]
-            }
-            (S::Blocked, Input::Cancel) => self.end(S::Cancelled, Some("cancelled")),
-            (S::Running, Input::TreesChecked { changed: true }) if self.step.is_none() => {
-                self.end(S::Failed, Some("tree-changed"))
-            }
-            (S::Running, Input::TreesChecked { changed: false }) if self.step.is_none() => {
-                vec![Action::StartStep]
-            }
-            (S::Running, Input::Cancel) if !self.cancelling => {
-                self.cancelling = true;
-                vec![Action::KillStep]
-            }
-            (S::Running, Input::StepEnded(end)) => self.step_ended(end.clone()),
-            (S::WaitingHuman, Input::Waived { gate }) if self.pending.contains(gate) => {
-                self.pending.retain(|g| g != gate);
-                if !self.pending.is_empty() {
-                    return Ok(Vec::new());
-                }
-                self.step = Some(StepOutcome::Waived);
-                self.end(S::Succeeded, None)
-            }
-            (S::WaitingHuman, Input::WaiverDeclined) => {
-                self.step = Some(StepOutcome::Failed);
-                self.step_reason = Some("gate");
-                self.end(S::Failed, Some("gate"))
-            }
-            (S::WaitingHuman, Input::Cancel) => {
-                self.step = Some(StepOutcome::Failed);
-                self.step_reason = Some("gate");
-                self.end(S::Cancelled, Some("cancelled"))
-            }
-            _ => {
-                return Err(Unexpected {
-                    state: self.state,
-                    input,
-                });
-            }
-        };
-        Ok(actions)
+        self.0.input(input)
     }
 }
 
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t8-18.patch"
Remove-Item "$env:TEMP\p1-t8-18.patch"
```

File `crates/ordo-engine/src/run.rs` (full contents):

```rust
//! The general run (spec 11.1-11.5; D29, D30, D46, D48): main steps in order, then finally
//! steps. Step indexes are global: main steps first (0-based), then finally steps; the record's
//! `n` is the index plus one.

use ordo_model::record::{RunState, StepOutcome};

use crate::{Action, Cause, Input, StepEnd, Unexpected};

/// A main step as the engine needs to know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Planned {
    /// A run step; `step_locks` when it has locks of its own the run does not hold (D48).
    Run {
        /// Whether to acquire and release step locks around it.
        step_locks: bool,
    },
    /// An approve step.
    Approve,
}

/// A finally step as the engine needs to know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinallyPlan {
    /// `when = "always"`; otherwise `offer`.
    pub always: bool,
    /// Whether to acquire and release step locks around it.
    pub step_locks: bool,
}

/// The shape of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Main steps in order (stages flattened).
    pub main: Vec<Planned>,
    /// Finally steps in declared order.
    pub finally: Vec<FinallyPlan>,
}

impl Plan {
    /// A block: one run step, its locks taken at run level.
    pub fn block() -> Plan {
        Plan {
            main: vec![Planned::Run { step_locks: false }],
            finally: Vec::new(),
        }
    }
}

/// Where a step is in its sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sub {
    /// Run-level locks are being acquired.
    RunLocks,
    /// The step's own locks are being acquired.
    StepLocks,
    /// The trees are being re-checked.
    Trees,
    /// The step's process runs.
    Process,
    /// Waiting for waivers.
    Waiver,
    /// Waiting at an approve step.
    Approval,
    /// A finally step is offered.
    Offer,
    /// Nothing more.
    Done,
}

/// A run's state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    plan: Plan,
    state: RunState,
    sub: Sub,
    current: usize,
    run_locked: bool,
    step_locked: bool,
    outcomes: Vec<Option<StepOutcome>>,
    reasons: Vec<Option<&'static str>>,
    pending: Vec<String>,
    cancelling: bool,
    /// A cancel ended a finally step: every later finally step is offered (D66).
    cancelled_finally: bool,
    spawned: bool,
    result: Option<(RunState, &'static str)>,
}

impl Run {
    /// A run whose document is shown to the human.
    pub fn new(plan: Plan) -> Run {
        let n = plan.main.len() + plan.finally.len();
        Run {
            plan,
            state: RunState::AwaitingStart,
            sub: Sub::RunLocks,
            current: 0,
            run_locked: false,
            step_locked: false,
            outcomes: vec![None; n],
            reasons: vec![None; n],
            pending: Vec::new(),
            cancelling: false,
            cancelled_finally: false,
            spawned: false,
            result: None,
        }
    }

    /// The run's state.
    pub fn state(&self) -> RunState {
        self.state
    }

    /// The global index of the step in progress (main steps first, then finally steps).
    pub fn current(&self) -> usize {
        self.current
    }

    /// Whether the current step is a finally step.
    pub fn in_finally(&self) -> bool {
        self.current >= self.plan.main.len()
    }

    /// A step's outcome, once known.
    pub fn outcome(&self, index: usize) -> Option<StepOutcome> {
        self.outcomes.get(index).copied().flatten()
    }

    /// A step's reason code, once known.
    pub fn reason(&self, index: usize) -> Option<&'static str> {
        self.reasons.get(index).copied().flatten()
    }

    /// Whether a run step's process was spawned (finally steps run only then, D46).
    pub fn spawned(&self) -> bool {
        self.spawned
    }

    fn set(&mut self, outcome: StepOutcome, reason: Option<&'static str>) {
        if let Some(o) = self.outcomes.get_mut(self.current) {
            *o = Some(outcome);
        }
        if let Some(r) = self.reasons.get_mut(self.current) {
            *r = reason;
        }
    }

    fn release_step(&mut self, actions: &mut Vec<Action>) {
        if self.step_locked {
            self.step_locked = false;
            actions.push(Action::ReleaseStepLocks);
        }
    }

    fn step_locks_at(&self, index: usize) -> bool {
        match self.plan.main.get(index) {
            Some(Planned::Run { step_locks }) => *step_locks,
            Some(Planned::Approve) => false,
            None => self
                .plan
                .finally
                .get(index - self.plan.main.len())
                .is_some_and(|f| f.step_locks),
        }
    }

    /// Starts the step at `index`, or the finally phase, or the end.
    fn begin(&mut self, index: usize) -> Vec<Action> {
        self.current = index;
        self.cancelling = false;
        let main = self.plan.main.len();
        if index == main && !self.spawned {
            for k in main..self.outcomes.len() {
                self.outcomes[k] = Some(StepOutcome::Skipped);
            }
            return self.finish();
        }
        if index >= self.outcomes.len() {
            return self.finish();
        }
        self.state = RunState::Running;
        if self.plan.main.get(index) == Some(&Planned::Approve) {
            self.state = RunState::WaitingHuman;
            self.sub = Sub::Approval;
            return vec![Action::AskApproval];
        }
        if self.step_locks_at(index) {
            self.sub = Sub::StepLocks;
            return vec![Action::AcquireStepLocks];
        }
        self.sub = Sub::Trees;
        vec![Action::CheckTrees]
    }

    /// The main phase ended with `result`: the finally phase follows.
    fn stop_main(&mut self, state: RunState, reason: &'static str) -> Vec<Action> {
        self.result = Some((state, reason));
        let mut actions = Vec::new();
        self.release_step(&mut actions);
        actions.extend(self.begin(self.plan.main.len()));
        actions
    }

    /// Ends the finally phase early: every finally step without an outcome is skipped.
    fn skip_rest(&mut self) -> Vec<Action> {
        for k in self.plan.main.len()..self.outcomes.len() {
            if self.outcomes[k].is_none() {
                self.outcomes[k] = Some(StepOutcome::Skipped);
            }
        }
        let mut actions = Vec::new();
        self.release_step(&mut actions);
        actions.extend(self.finish());
        actions
    }

    fn finish(&mut self) -> Vec<Action> {
        let finally_failed = self.outcomes[self.plan.main.len()..]
            .iter()
            .any(|o| matches!(o, Some(StepOutcome::Failed)));
        let (state, reason) = match self.result {
            Some((s, r)) => (s, Some(r)),
            None if finally_failed => (RunState::Failed, Some("finally-failed")),
            None => (RunState::Succeeded, None),
        };
        self.state = state;
        self.sub = Sub::Done;
        let mut actions = Vec::new();
        if self.run_locked {
            self.run_locked = false;
            actions.push(Action::ReleaseLocks);
        }
        actions.push(Action::End { state, reason });
        actions
    }

    fn trees_checked(&mut self, changed: bool) -> Vec<Action> {
        if !self.in_finally() {
            if changed {
                return self.stop_main(RunState::Failed, "tree-changed");
            }
            self.sub = Sub::Process;
            return vec![Action::StartStep];
        }
        let k = self.current - self.plan.main.len();
        let always = self.plan.finally.get(k).is_some_and(|f| f.always);
        let auto = (always || self.result.is_none()) && !self.cancelled_finally;
        if auto && !changed {
            self.sub = Sub::Process;
            return vec![Action::StartStep];
        }
        self.state = RunState::WaitingHuman;
        self.sub = Sub::Offer;
        vec![Action::AskFinally {
            tree_changed: changed,
        }]
    }

    fn step_ended(&mut self, end: StepEnd) -> Vec<Action> {
        if !matches!(
            end.cause,
            Cause::Handoff | Cause::Spawn | Cause::Preamble | Cause::Journal
        ) {
            self.spawned = true;
        }
        let unknown = |o| {
            if end.remote {
                StepOutcome::UnknownOnTarget
            } else {
                o
            }
        };
        let (outcome, reason) = match end.cause {
            Cause::Cancelled => (unknown(StepOutcome::Cancelled), "cancelled"),
            Cause::Timeout => (unknown(StepOutcome::Failed), "timeout"),
            Cause::Handoff => (StepOutcome::Failed, "handoff"),
            Cause::Spawn => (StepOutcome::Failed, "spawn"),
            Cause::Preamble => (StepOutcome::Failed, "preamble-failed"),
            Cause::Journal => (StepOutcome::Failed, "journal-failed"),
            Cause::Exited if end.bad_value.is_some() => {
                (StepOutcome::Failed, end.bad_value.unwrap_or("value"))
            }
            Cause::Exited if !end.rc_ok => (StepOutcome::Failed, "rc"),
            Cause::Exited if end.failed.iter().any(|g| !g.waivable) => {
                (StepOutcome::Failed, "gate")
            }
            Cause::Exited if !end.failed.is_empty() && self.in_finally() => {
                (StepOutcome::Failed, "gate")
            }
            Cause::Exited if !end.failed.is_empty() => {
                self.state = RunState::WaitingHuman;
                self.sub = Sub::Waiver;
                self.pending = end.failed.into_iter().map(|g| g.name).collect();
                return vec![Action::AskWaiver {
                    gates: self.pending.clone(),
                }];
            }
            Cause::Exited => return self.passed(StepOutcome::Passed),
        };
        self.set(outcome, Some(reason));
        if self.in_finally() {
            // D66: after a cancel kills a finally step, every later one is offered.
            if end.cause == Cause::Cancelled {
                self.cancelled_finally = true;
            }
            let mut actions = Vec::new();
            self.release_step(&mut actions);
            actions.extend(self.begin(self.current + 1));
            return actions;
        }
        let state = if end.cause == Cause::Cancelled {
            RunState::Cancelled
        } else {
            RunState::Failed
        };
        self.stop_main(state, reason)
    }

    fn passed(&mut self, outcome: StepOutcome) -> Vec<Action> {
        self.set(outcome, None);
        let mut actions = Vec::new();
        self.release_step(&mut actions);
        actions.extend(self.begin(self.current + 1));
        actions
    }

    fn cancel(&mut self) -> Option<Vec<Action>> {
        let finally = self.in_finally();
        let actions = match (self.state, self.sub) {
            (RunState::Blocked, Sub::RunLocks) => {
                self.result = Some((RunState::Cancelled, "cancelled"));
                self.finish()
            }
            (RunState::Blocked, Sub::StepLocks) if finally => self.skip_rest(),
            (RunState::Blocked, Sub::StepLocks) => self.stop_main(RunState::Cancelled, "cancelled"),
            (RunState::Running, Sub::Process) if !self.cancelling => {
                self.cancelling = true;
                vec![Action::KillStep]
            }
            (RunState::WaitingHuman, Sub::Waiver) => {
                self.set(StepOutcome::Failed, Some("gate"));
                self.stop_main(RunState::Cancelled, "cancelled")
            }
            (RunState::WaitingHuman, Sub::Approval) => {
                self.stop_main(RunState::Cancelled, "cancelled")
            }
            (RunState::WaitingHuman, Sub::Offer) => self.skip_rest(),
            _ => return None,
        };
        Some(actions)
    }

    fn locks_acquired(&mut self) -> Vec<Action> {
        self.state = RunState::Running;
        if self.sub == Sub::RunLocks {
            self.run_locked = true;
            return self.begin(0);
        }
        self.step_locked = true;
        self.sub = Sub::Trees;
        vec![Action::CheckTrees]
    }

    /// Takes one input; returns the actions to perform in order.
    pub fn input(&mut self, input: Input) -> Result<Vec<Action>, Unexpected> {
        use RunState as S;
        let locking = matches!(self.sub, Sub::RunLocks | Sub::StepLocks);
        let actions = match (self.state, &input) {
            (S::AwaitingStart, Input::Approved) => vec![Action::AcquireLocks],
            (S::AwaitingStart, Input::Declined) => {
                self.result = Some((S::Rejected, "declined"));
                self.finish()
            }
            (S::AwaitingStart | S::Blocked | S::Running, Input::LocksBusy { holder })
                if locking =>
            {
                self.state = S::Blocked;
                vec![Action::WaitForLocks {
                    holder: holder.clone(),
                }]
            }
            (S::AwaitingStart | S::Blocked | S::Running, Input::LocksAcquired) if locking => {
                self.locks_acquired()
            }
            (S::Running, Input::TreesChecked { changed }) if self.sub == Sub::Trees => {
                self.trees_checked(*changed)
            }
            (S::Running, Input::StepEnded(end)) if self.sub == Sub::Process => {
                self.step_ended(end.clone())
            }
            (S::WaitingHuman, Input::Waived { gate })
                if self.sub == Sub::Waiver && self.pending.contains(gate) =>
            {
                self.pending.retain(|g| g != gate);
                if !self.pending.is_empty() {
                    return Ok(Vec::new());
                }
                self.passed(StepOutcome::Waived)
            }
            (S::WaitingHuman, Input::WaiverDeclined) if self.sub == Sub::Waiver => {
                self.set(StepOutcome::Failed, Some("gate"));
                self.stop_main(S::Failed, "gate")
            }
            (S::WaitingHuman, Input::StepApproved) if self.sub == Sub::Approval => {
                self.passed(StepOutcome::Passed)
            }
            (S::WaitingHuman, Input::StepDeclined) if self.sub == Sub::Approval => {
                self.set(StepOutcome::Failed, Some("declined"));
                self.stop_main(S::Rejected, "declined")
            }
            (S::WaitingHuman, Input::FinallyAccepted) if self.sub == Sub::Offer => {
                self.state = S::Running;
                self.sub = Sub::Process;
                vec![Action::StartStep]
            }
            (S::WaitingHuman, Input::FinallyDeclined) if self.sub == Sub::Offer => {
                self.set(StepOutcome::Skipped, None);
                let mut actions = Vec::new();
                self.release_step(&mut actions);
                actions.extend(self.begin(self.current + 1));
                actions
            }
            (_, Input::Cancel) => match self.cancel() {
                Some(a) => a,
                None => {
                    return Err(Unexpected {
                        state: self.state,
                        input,
                    });
                }
            },
            _ => {
                return Err(Unexpected {
                    state: self.state,
                    input,
                });
            }
        };
        Ok(actions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FailedGate;
    use RunState as S;

    fn exited(rc_ok: bool, failed: &[(&str, bool)]) -> Input {
        Input::StepEnded(StepEnd {
            cause: Cause::Exited,
            remote: false,
            rc_ok,
            failed: failed
                .iter()
                .map(|(n, w)| FailedGate {
                    name: (*n).into(),
                    waivable: *w,
                })
                .collect(),
            bad_value: None,
        })
    }

    fn ended(cause: Cause) -> Input {
        Input::StepEnded(StepEnd {
            cause,
            remote: false,
            rc_ok: false,
            failed: Vec::new(),
            bad_value: None,
        })
    }

    fn feed(r: &mut Run, inputs: Vec<Input>) -> Vec<Action> {
        let mut all = Vec::new();
        for i in inputs {
            all.extend(r.input(i).unwrap_or_else(|e| panic!("{e}")));
        }
        all
    }

    fn plan(main: &[Planned], finally: &[(bool, bool)]) -> Plan {
        Plan {
            main: main.to_vec(),
            finally: finally
                .iter()
                .map(|(always, step_locks)| FinallyPlan {
                    always: *always,
                    step_locks: *step_locks,
                })
                .collect(),
        }
    }

    const RUN: Planned = Planned::Run { step_locks: false };
    const LOCKED: Planned = Planned::Run { step_locks: true };

    fn checked() -> Input {
        Input::TreesChecked { changed: false }
    }

    #[test]
    fn check_approve_real_post_check_runs_in_order_with_a_tree_check_before_each_run_step() {
        let mut r = Run::new(plan(&[RUN, Planned::Approve, LOCKED, RUN], &[]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
            ],
        );
        assert_eq!(
            a,
            [
                Action::AcquireLocks,
                Action::CheckTrees,
                Action::StartStep,
                Action::AskApproval
            ]
        );
        assert_eq!((r.state(), r.current()), (S::WaitingHuman, 1));
        let a = feed(
            &mut r,
            vec![
                Input::StepApproved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
                checked(),
                exited(true, &[]),
            ],
        );
        assert_eq!(
            a,
            [
                Action::AcquireStepLocks,
                Action::CheckTrees,
                Action::StartStep,
                Action::ReleaseStepLocks,
                Action::CheckTrees,
                Action::StartStep,
                Action::ReleaseLocks,
                Action::End {
                    state: S::Succeeded,
                    reason: None
                },
            ]
        );
        assert_eq!(r.outcome(1), Some(StepOutcome::Passed));
    }

    #[test]
    fn declining_an_approve_step_rejects_runs_always_and_offers_offer() {
        let mut r = Run::new(plan(
            &[RUN, Planned::Approve, RUN],
            &[(true, false), (false, false)],
        ));
        feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
            ],
        );
        let a = feed(
            &mut r,
            vec![Input::StepDeclined, checked(), exited(true, &[]), checked()],
        );
        assert_eq!(
            a,
            [
                Action::CheckTrees,
                Action::StartStep,
                Action::CheckTrees,
                Action::AskFinally {
                    tree_changed: false
                },
            ]
        );
        let a = feed(&mut r, vec![Input::FinallyDeclined]);
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Rejected,
                reason: Some("declined")
            })
        );
        assert_eq!(r.outcome(1), Some(StepOutcome::Failed));
        assert_eq!(r.outcome(2), None);
        assert_eq!(r.outcome(3), Some(StepOutcome::Passed));
        assert_eq!(r.outcome(4), Some(StepOutcome::Skipped));
    }

    #[test]
    fn after_success_offer_steps_run_automatically_and_a_finally_failure_fails_the_run() {
        let mut r = Run::new(plan(&[RUN], &[(false, false), (true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
                checked(),
                exited(false, &[]),
                checked(),
                exited(true, &[("w", true)]),
            ],
        );
        assert!(
            !a.iter()
                .any(|x| matches!(x, Action::AskFinally { .. } | Action::AskWaiver { .. }))
        );
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Failed,
                reason: Some("finally-failed")
            })
        );
        assert_eq!(r.reason(2), Some("gate"));
    }

    #[test]
    fn every_always_step_runs_after_a_failure_and_a_changed_tree_offers_instead() {
        let mut r = Run::new(plan(&[RUN, RUN], &[(true, false), (true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(false, &[]),
                checked(),
                exited(false, &[]),
                Input::TreesChecked { changed: true },
                Input::FinallyAccepted,
                exited(true, &[]),
            ],
        );
        assert!(a.contains(&Action::AskFinally { tree_changed: true }));
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Failed,
                reason: Some("rc")
            })
        );
        assert_eq!(r.outcome(1), None);
        assert_eq!(r.outcome(2), Some(StepOutcome::Failed));
        assert_eq!(r.outcome(3), Some(StepOutcome::Passed));
    }

    #[test]
    fn finally_steps_are_skipped_when_no_run_step_was_spawned() {
        let mut r = Run::new(plan(&[RUN], &[(true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                ended(Cause::Spawn),
            ],
        );
        assert_eq!(a.iter().filter(|x| **x == Action::CheckTrees).count(), 1);
        assert_eq!(r.outcome(1), Some(StepOutcome::Skipped));
        let mut changed = Run::new(plan(&[RUN], &[(true, false)]));
        feed(
            &mut changed,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                Input::TreesChecked { changed: true },
            ],
        );
        assert_eq!(changed.outcome(1), Some(StepOutcome::Skipped));
        assert_eq!(changed.state(), S::Failed);
    }

    #[test]
    fn cancel_while_blocked_on_step_locks_and_during_finally() {
        let mut r = Run::new(plan(&[RUN, LOCKED], &[(true, false), (true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
                Input::LocksBusy { holder: "x".into() },
                Input::Cancel,
                checked(),
                Input::Cancel,
                ended(Cause::Cancelled),
                checked(),
            ],
        );
        assert!(a.contains(&Action::WaitForLocks { holder: "x".into() }));
        assert!(a.contains(&Action::KillStep));
        assert_eq!(
            a.last(),
            Some(&Action::AskFinally {
                tree_changed: false
            }),
            "D66: an always step after a cancelled finally step is offered"
        );
        assert_eq!(r.outcome(2), Some(StepOutcome::Cancelled));
        let a = feed(&mut r, vec![Input::Cancel]);
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Cancelled,
                reason: Some("cancelled")
            })
        );
        assert_eq!(r.outcome(3), Some(StepOutcome::Skipped));
    }

    #[test]
    fn an_offer_after_a_cancelled_finally_step_can_be_accepted_d66() {
        let mut r = Run::new(plan(&[RUN], &[(true, false), (true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
                checked(),
                ended(Cause::Cancelled),
                checked(),
                Input::FinallyAccepted,
                exited(true, &[]),
            ],
        );
        assert_eq!(r.outcome(1), Some(StepOutcome::Cancelled));
        assert_eq!(r.outcome(2), Some(StepOutcome::Passed));
        assert!(matches!(a.last(), Some(Action::End { .. })), "{a:?}");
    }

    #[test]
    fn a_step_that_fails_before_spawn_is_not_spawned_and_finally_follows() {
        for (cause, reason) in [
            (Cause::Preamble, "preamble-failed"),
            (Cause::Journal, "journal-failed"),
        ] {
            let mut r = Run::new(plan(&[RUN, RUN], &[(true, false)]));
            let a = feed(
                &mut r,
                vec![
                    Input::Approved,
                    Input::LocksAcquired,
                    checked(),
                    exited(true, &[]),
                    checked(),
                    ended(cause),
                    checked(),
                ],
            );
            assert_eq!(r.outcome(1), Some(StepOutcome::Failed));
            assert_eq!(r.reason(1), Some(reason));
            assert_eq!(
                a.last(),
                Some(&Action::StartStep),
                "{reason}: the always step runs"
            );
        }
        let mut first = Run::new(plan(&[RUN], &[(true, false)]));
        let a = feed(
            &mut first,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                ended(Cause::Preamble),
            ],
        );
        assert_eq!(
            first.outcome(1),
            Some(StepOutcome::Skipped),
            "nothing was spawned"
        );
        assert!(matches!(a.last(), Some(Action::End { .. })));
    }

    #[test]
    fn waivers_in_a_main_step_continue_the_run() {
        let mut r = Run::new(plan(&[RUN, RUN], &[]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[("a", true)]),
                Input::Waived { gate: "a".into() },
                checked(),
                exited(true, &[]),
            ],
        );
        assert_eq!(r.outcome(0), Some(StepOutcome::Waived));
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Succeeded,
                reason: None
            })
        );
        let mut no = Run::new(plan(&[RUN, RUN], &[]));
        feed(
            &mut no,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[("a", true)]),
                Input::WaiverDeclined,
            ],
        );
        assert_eq!((no.state(), no.reason(0)), (S::Failed, Some("gate")));
        assert!(no.input(Input::StepApproved).is_err());
    }
}
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 30 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 60 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/driver.rs' 'crates/ordo-cli/tests/approve.rs' 'crates/ordo-engine/src/lib.rs' 'crates/ordo-engine/src/run.rs'
  git commit -q -m 'P1-T8: general engine: stages, approve steps, waivers, finally, decline, blocked'
  "committed P1-T8"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T8
```

### P1-T9: per-step preamble with D28 placeholders

**Goal:** The per-step preamble with D28 placeholders; an unassigned slot clears its variable.

**Files**

- Modify `crates/ordo-exec/src/lib.rs` (blob `cc3e35eb50938c09878103ab5c321d398e03eefb`)
- Modify `crates/ordo-exec/src/preamble.rs` (blob `78c59f9cc93050c03a8c7fa27362f848eade3350`)
- Create `crates/ordo-exec/src/template.rs` (blob `20e49ea14078fcb504a63dd218b81949be9ac618`)

**Step 1 — write the files**

File `crates/ordo-exec/src/lib.rs` (full contents):

```rust
//! ordo-exec: executors, the preamble and quoting, spawning, streaming, the normaliser and
//! redaction, the kill-tree and the hardened git module (spec sections 6.3, 8, 9).

pub mod dirty;
pub mod env;
pub mod git;
mod kill;
pub mod normalise;
pub mod preamble;
pub mod process;
pub mod pty;
pub mod redact;
pub mod shells;
pub mod stream;
pub mod template;

/// Installs the interrupt handling of the operator client: call once, from the main thread.
pub fn install_interrupts() {
    kill::install_interrupts();
}

/// Puts the operator client in a kill-on-close job of its own on Windows, so every process it
/// starts, the PTY child included, dies with it (V29, spec 9.1). Nothing to do on Unix.
pub fn contain_self() -> std::io::Result<()> {
    kill::contain_self()
}

/// While `on`, Ctrl-C does not end ordo; it is recorded for [`take_interrupt`].
pub fn ignore_interrupts(on: bool) {
    kill::ignore_interrupts(on);
}

/// Whether a Ctrl-C arrived while interrupts were ignored (and clears it).
pub fn take_interrupt() -> bool {
    kill::take_interrupt()
}

/// Ends ordo with `code` the way an interrupt does: every step's tree is killed first.
pub fn end_now(code: i32) -> ! {
    kill::end_now(code)
}

/// A suffix unique within this process, for private temporary files.
pub(crate) fn random_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    format!("{}-{n}", std::process::id())
}

#[cfg(test)]
mod process_tests;
```

File `crates/ordo-exec/src/preamble.rs` (exact diff; save the block as `$env:TEMP\p1-t9-19.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-exec/src/preamble.rs b/crates/ordo-exec/src/preamble.rs
index 4b40ca1..78c59f9 100644
--- a/crates/ordo-exec/src/preamble.rs
+++ b/crates/ordo-exec/src/preamble.rs
@@ -65,7 +65,7 @@ pub fn quote(dialect: Dialect, value: &str) -> Result<String, Refused> {
 }
 
 /// One assignment: `export NAME='v'` or `$env:NAME = 'v'`.
-fn assign(dialect: Dialect, var: &str, value: &str) -> Result<String, Refused> {
+pub(crate) fn assign(dialect: Dialect, var: &str, value: &str) -> Result<String, Refused> {
     let q = quote(dialect, value)?;
     Ok(match dialect {
         Dialect::Bash | Dialect::Sh => format!("export {var}={q}"),
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t9-19.patch"
Remove-Item "$env:TEMP\p1-t9-19.patch"
```

File `crates/ordo-exec/src/template.rs` (full contents):

```rust
//! A pipeline step's text in two parts (D28): the static text the human approves at run start,
//! with one placeholder line per run-time assignment (`ORDO_NONCE` and each declared
//! `ORDO_VAR_<STEP>_<NAME>`), and the final text made at step start by filling only those lines.
//! The template is kept as parts in memory, so filling cannot change anything else of the
//! approved text.

use ordo_model::Dialect;
use ordo_model::names::var_name;

use crate::preamble::{PreambleError, Refused, SEPARATOR, Values, assign, helpers, mangle};

/// A run-time assignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot {
    /// `ORDO_NONCE`, made at step start.
    Nonce,
    /// `ORDO_VAR_<STEP>_<NAME>`, a declared `::set` value of an earlier step.
    Var {
        /// The source step's id.
        step: String,
        /// The declared name.
        name: String,
    },
}

impl Slot {
    /// The variable the slot assigns.
    pub fn var(&self) -> String {
        match self {
            Slot::Nonce => "ORDO_NONCE".into(),
            Slot::Var { step, name } => var_name(step, name),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Slot(Slot),
}

/// What a var slot receives at step start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fill {
    /// The value, quoted for the dialect.
    Value(String),
    /// The source step never ran: the line becomes a comment saying so (D28).
    NotRun,
    /// The source step ran but did not set the name (it failed): the line becomes a comment
    /// saying so.
    NotSet,
}

/// A step text with placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    dialect: Dialect,
    parts: Vec<Part>,
}

/// A slot that was not assigned at fill time, for the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unassigned {
    /// The variable.
    pub var: String,
    /// The comment line written instead.
    pub line: String,
}

fn label_error(label: &str, r: Refused) -> PreambleError {
    match r {
        Refused::Nul => PreambleError::Nul(label.to_owned()),
        Refused::Cr => PreambleError::Cr(label.to_owned()),
    }
}

/// The line that clears an unassigned variable.
fn clear(dialect: Dialect, var: &str) -> String {
    match dialect {
        Dialect::Bash | Dialect::Sh => format!("unset {var}"),
        Dialect::Pwsh => format!("Remove-Item Env:{var} -ErrorAction Ignore"),
    }
}

impl Template {
    /// The template of a step. `values` carries the static assignments (`nonce` and `vars`
    /// are ignored); `slots` names the declared vars this step receives, as (step, name).
    pub fn new(
        dialect: Dialect,
        values: &Values,
        slots: &[(String, String)],
        init: Option<&str>,
        script: &str,
    ) -> Result<Template, PreambleError> {
        let mut entries: Vec<(String, String, Option<String>)> = vec![
            (
                "run id".into(),
                "ORDO_RUN_ID".into(),
                Some(values.run_id.clone()),
            ),
            (
                "step id".into(),
                "ORDO_STEP_ID".into(),
                Some(values.step_id.clone()),
            ),
            ("nonce".into(), "ORDO_NONCE".into(), None),
        ];
        if let Some(a) = &values.artifacts {
            entries.push(("artifacts".into(), "ORDO_ARTIFACTS".into(), Some(a.clone())));
        }
        for (name, path) in &values.artifact_paths {
            let var = format!("ORDO_ARTIFACT_{}", mangle(name));
            entries.push((format!("artifact {name}"), var, Some(path.clone())));
        }
        for (name, value) in &values.inputs {
            let var = format!("ORDO_INPUT_{}", mangle(name));
            entries.push((format!("input {name}"), var, Some(value.clone())));
        }
        for (step, name) in slots {
            entries.push((
                format!("variable {step}.{name}"),
                var_name(step, name),
                None,
            ));
        }
        for (i, (label, var, _)) in entries.iter().enumerate() {
            if let Some((other, _, _)) = entries[..i].iter().find(|(_, v, _)| v == var) {
                return Err(PreambleError::Collision(
                    other.clone(),
                    label.clone(),
                    var.clone(),
                ));
            }
        }
        let mut parts = Vec::new();
        let mut slot_vars = slots.iter();
        for (label, var, value) in &entries {
            let part = match value {
                Some(v) => {
                    let line = assign(dialect, var, v).map_err(|r| label_error(label, r))?;
                    Part::Text(format!("{line}\n"))
                }
                None if var == "ORDO_NONCE" => Part::Slot(Slot::Nonce),
                None => match slot_vars.next() {
                    Some((step, name)) => Part::Slot(Slot::Var {
                        step: step.clone(),
                        name: name.clone(),
                    }),
                    None => continue,
                },
            };
            parts.push(part);
        }
        let mut tail = String::new();
        tail.push_str(helpers(dialect));
        tail.push('\n');
        if let Some(init) = init {
            tail.push_str(init);
            if !init.ends_with('\n') {
                tail.push('\n');
            }
        }
        tail.push_str(SEPARATOR);
        tail.push('\n');
        tail.push_str(script);
        if !script.ends_with('\n') {
            tail.push('\n');
        }
        parts.push(Part::Text(tail));
        Ok(Template { dialect, parts })
    }

    /// The slots, in order.
    pub fn slots(&self) -> Vec<&Slot> {
        self.parts
            .iter()
            .filter_map(|p| match p {
                Part::Slot(s) => Some(s),
                Part::Text(_) => None,
            })
            .collect()
    }

    /// The static text the human approves: each slot is a placeholder line naming the
    /// variable, without a value.
    pub fn static_text(&self) -> String {
        let mut text = String::new();
        for part in &self.parts {
            match part {
                Part::Text(t) => text.push_str(t),
                Part::Slot(Slot::Nonce) => text.push_str("# ORDO_NONCE: assigned at step start\n"),
                Part::Slot(s @ Slot::Var { step, .. }) => {
                    text.push_str(&format!(
                        "# {}: assigned at step start from step {step}\n",
                        s.var()
                    ));
                }
            }
        }
        text
    }

    /// The final text: the nonce, and each var slot filled by `fill(step, name)`. Only the
    /// placeholder lines change. Returns the text and the slots left unassigned.
    pub fn fill(
        &self,
        nonce: &str,
        fill: &dyn Fn(&str, &str) -> Fill,
    ) -> Result<(String, Vec<Unassigned>), PreambleError> {
        let mut text = String::new();
        let mut unassigned = Vec::new();
        for part in &self.parts {
            let line = match part {
                Part::Text(t) => {
                    text.push_str(t);
                    continue;
                }
                Part::Slot(Slot::Nonce) => assign(self.dialect, "ORDO_NONCE", nonce)
                    .map_err(|r| label_error("nonce", r))?,
                Part::Slot(s @ Slot::Var { step, name }) => {
                    let var = s.var();
                    let comment = match fill(step, name) {
                        Fill::Value(v) => {
                            let label = format!("variable {step}.{name}");
                            text.push_str(
                                &assign(self.dialect, &var, &v)
                                    .map_err(|r| label_error(&label, r))?,
                            );
                            text.push('\n');
                            continue;
                        }
                        Fill::NotRun => format!("# {var}: step {step} did not run"),
                        Fill::NotSet => format!("# {var}: step {step} did not set it"),
                    };
                    unassigned.push(Unassigned {
                        var: var.clone(),
                        line: comment.clone(),
                    });
                    // The comment, then a line that clears the variable, so nothing inherited
                    // from the environment stands in for it (D28).
                    format!("{comment}\n{}", clear(self.dialect, &var))
                }
            };
            text.push_str(&line);
            text.push('\n');
        }
        Ok((text, unassigned))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preamble::{render, step_text};

    fn values() -> Values {
        Values {
            run_id: "r-1".into(),
            step_id: "apply".into(),
            nonce: String::new(),
            artifacts: None,
            artifact_paths: Vec::new(),
            inputs: vec![("stack".into(), "net".into())],
            vars: Vec::new(),
        }
    }

    fn slots() -> Vec<(String, String)> {
        vec![
            ("check".into(), "before".into()),
            ("check".into(), "n".into()),
        ]
    }

    #[test]
    fn filled_with_every_value_it_equals_the_block_rendering() {
        for dialect in [Dialect::Bash, Dialect::Sh, Dialect::Pwsh] {
            let t = Template::new(dialect, &values(), &slots(), Some("init x"), "echo hi")
                .unwrap_or_else(|e| panic!("{e}"));
            let (filled, unassigned) = t
                .fill("abc123", &|_, name| Fill::Value(format!("v-{name}'q")))
                .unwrap_or_else(|e| panic!("{e}"));
            assert!(unassigned.is_empty());
            let mut v = values();
            v.nonce = "abc123".into();
            v.vars = slots()
                .into_iter()
                .map(|(s, n)| (s, n.clone(), format!("v-{n}'q")))
                .collect();
            let block = render(dialect, &v, Some("init x")).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(filled, step_text(&block, "echo hi"), "{dialect:?}");
        }
    }

    #[test]
    fn the_static_text_has_placeholders_and_filling_changes_only_them() {
        let t = Template::new(Dialect::Bash, &values(), &slots(), None, "echo hi")
            .unwrap_or_else(|e| panic!("{e}"));
        let fixed = t.static_text();
        assert!(fixed.contains("# ORDO_NONCE: assigned at step start\n"));
        assert!(
            fixed.contains("# ORDO_VAR_CHECK_BEFORE: assigned at step start from step check\n")
        );
        assert!(!fixed.contains("export ORDO_NONCE"));
        let (filled, unassigned) = t
            .fill("n0", &|_, name| {
                if name == "n" {
                    Fill::NotRun
                } else {
                    Fill::Value("x".into())
                }
            })
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            filled.contains("# ORDO_VAR_CHECK_N: step check did not run\nunset ORDO_VAR_CHECK_N\n")
        );
        assert_eq!(unassigned.len(), 1);
        let static_lines: Vec<&str> = fixed.lines().collect();
        let filled_lines: Vec<&str> = filled
            .lines()
            .filter(|l| *l != "unset ORDO_VAR_CHECK_N")
            .collect();
        assert_eq!(static_lines.len(), filled_lines.len());
        let changed: Vec<usize> = static_lines
            .iter()
            .zip(&filled_lines)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(changed.len(), 3, "only the three placeholder lines change");
    }

    #[test]
    fn an_unassigned_slot_clears_its_variable_in_every_dialect() {
        for (dialect, line) in [
            (Dialect::Sh, "unset ORDO_VAR_CHECK_N"),
            (Dialect::Bash, "unset ORDO_VAR_CHECK_N"),
            (
                Dialect::Pwsh,
                "Remove-Item Env:ORDO_VAR_CHECK_N -ErrorAction Ignore",
            ),
        ] {
            let t = Template::new(dialect, &values(), &slots(), None, "true")
                .unwrap_or_else(|e| panic!("{e}"));
            let (filled, _) = t
                .fill("n0", &|_, name| {
                    if name == "n" {
                        Fill::NotSet
                    } else {
                        Fill::Value("x".into())
                    }
                })
                .unwrap_or_else(|e| panic!("{e}"));
            let want = format!("# ORDO_VAR_CHECK_N: step check did not set it\n{line}\n");
            assert!(filled.contains(&want), "{dialect:?}:\n{filled}");
        }
    }

    #[test]
    fn a_value_with_cr_is_refused_and_collisions_are_errors() {
        let t = Template::new(Dialect::Sh, &values(), &slots(), None, "true")
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(t.fill("n", &|_, _| Fill::Value("a\rb".into())).is_err());
        let clash = vec![("a-b".into(), "c".into()), ("a".into(), "b.c".into())];
        assert!(Template::new(Dialect::Sh, &values(), &clash, None, "true").is_err());
    }
}
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 30 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 64 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-exec/src/lib.rs' 'crates/ordo-exec/src/preamble.rs' 'crates/ordo-exec/src/template.rs'
  git commit -q -m 'P1-T9: per-step preamble with D28 placeholders'
  "committed P1-T9"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T9
```

### P1-T10: ::set in pipelines and references over run state

**Goal:** `::set` in pipelines (values with CR or NUL never exported) and references over the run state.

**Files**

- Modify `crates/ordo-gate/src/eval.rs` (blob `3561b01a78a2d409362daa6ad062c5acd132eb2c`)
- Modify `crates/ordo-gate/src/lib.rs` (blob `67c578ebf10ce550619e6657474efdd5899b9155`)
- Create `crates/ordo-gate/src/refs.rs` (blob `d0c7053055488c0c82c40e63e1f2e96829642b17`)

**Step 1 — write the files**

File `crates/ordo-gate/src/eval.rs` (exact diff; save the block as `$env:TEMP\p1-t10-20.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-gate/src/eval.rs b/crates/ordo-gate/src/eval.rs
index 0d64eb5..3561b01 100644
--- a/crates/ordo-gate/src/eval.rs
+++ b/crates/ordo-gate/src/eval.rs
@@ -44,12 +44,21 @@ pub struct StepEval {
     /// A `::set` value that cannot be passed on: `value-has-cr` (D21) or `value-has-nul`, with
     /// the variable's name. It fails the step.
     pub bad_value: Option<(&'static str, String)>,
+    /// Pipelines (D38): a declared name missing (`set-missing`) or set more than once
+    /// (`set-duplicate`), with the name. It fails the step.
+    pub set_failure: Option<(&'static str, String)>,
+    /// The values exported to later steps: blocks, every `::set` value (P0); pipelines, the
+    /// declared names set exactly once (D38).
+    pub exported: Vec<(String, String)>,
 }
 
 impl StepEval {
     /// Whether the step passed: rc matched and every gate passed.
     pub fn passed(&self) -> bool {
-        self.rc_ok && self.bad_value.is_none() && self.gates.iter().all(GateOutcome::passed)
+        self.rc_ok
+            && self.bad_value.is_none()
+            && self.set_failure.is_none()
+            && self.gates.iter().all(GateOutcome::passed)
     }
 }
 
@@ -78,13 +87,27 @@ impl Resolve for SelfScope<'_> {
     }
 }
 
-/// Evaluates a step: `rc` is `None` when the process was killed or never ran.
+/// Evaluates a block's step: `rc` is `None` when the process was killed or never ran. Every
+/// `::set` line is a var (P0, spec 7.3).
 pub fn evaluate(
     gates: &[GateSpec],
     rc_expected: i32,
     rc: Option<i32>,
     parsed: &Parsed,
     outer: &dyn Resolve,
+) -> StepEval {
+    evaluate_step(gates, rc_expected, rc, parsed, outer, None)
+}
+
+/// Evaluates a step. `sets` is a pipeline step's declared names (D38): each must be set exactly
+/// once; an undeclared `::set` is a warning, recorded but not exported. `None` is a block.
+pub fn evaluate_step(
+    gates: &[GateSpec],
+    rc_expected: i32,
+    rc: Option<i32>,
+    parsed: &Parsed,
+    outer: &dyn Resolve,
+    sets: Option<&[String]>,
 ) -> StepEval {
     let scope = SelfScope { parsed, outer };
     let outcomes = gates
@@ -111,6 +134,37 @@ pub fn evaluate(
         };
         Some((code, name.clone()))
     });
+    let mut set_failure = None;
+    let exported = match sets {
+        None => vars.clone(),
+        Some(declared) => {
+            for (name, _) in &vars {
+                if !declared.iter().any(|d| d == name) {
+                    warnings.push(("undeclared-set".into(), format!("::set {name}")));
+                }
+            }
+            let mut exported = Vec::new();
+            for name in declared {
+                match parsed.values(Kind::Set, name).as_slice() {
+                    [(v, _)] => exported.push((name.clone(), (*v).to_owned())),
+                    [] => {
+                        set_failure.get_or_insert(("set-missing", name.clone()));
+                    }
+                    _ => {
+                        set_failure.get_or_insert(("set-duplicate", name.clone()));
+                    }
+                }
+            }
+            exported
+        }
+    };
+    // A value with CR or NUL fails its own step and is never exported (D28, D67).
+    let (exported, refused): (Vec<_>, Vec<_>) = exported
+        .into_iter()
+        .partition(|(_, v)| !v.contains('\r') && !v.contains('\0'));
+    for (name, _) in refused {
+        warnings.push(("var-not-exported".into(), format!("::set {name}")));
+    }
     StepEval {
         rc_ok: rc == Some(rc_expected),
         gates: outcomes,
@@ -118,6 +172,8 @@ pub fn evaluate(
         vars,
         warnings,
         bad_value,
+        set_failure,
+        exported,
     }
 }
 
@@ -154,6 +210,36 @@ mod tests {
     use super::*;
     use crate::contract::parse;
 
+    #[test]
+    fn declared_sets_must_occur_once_and_undeclared_ones_are_not_exported() {
+        let lines: Vec<String> = ["::set n a=1", "::set n b=2", "::set n b=3", "::set n x=9"]
+            .iter()
+            .map(|s| (*s).to_owned())
+            .collect();
+        let parsed = parse(&lines, "n");
+        let declared = vec!["a".to_owned()];
+        let e = evaluate_step(&[], 0, Some(0), &parsed, &Outer, Some(&declared));
+        assert_eq!(e.exported, [("a".to_owned(), "1".to_owned())]);
+        assert!(e.set_failure.is_none());
+        let undeclared: Vec<&str> = e
+            .warnings
+            .iter()
+            .filter(|w| w.0 == "undeclared-set")
+            .map(|w| w.1.as_str())
+            .collect();
+        assert_eq!(undeclared, ["::set b", "::set b", "::set x"]);
+        let two = vec!["b".to_owned()];
+        let e = evaluate_step(&[], 0, Some(0), &parsed, &Outer, Some(&two));
+        assert_eq!(e.set_failure, Some(("set-duplicate", "b".to_owned())));
+        assert!(!e.passed());
+        let none = vec!["c".to_owned()];
+        let e = evaluate_step(&[], 0, Some(0), &parsed, &Outer, Some(&none));
+        assert_eq!(e.set_failure, Some(("set-missing", "c".to_owned())));
+        let block = evaluate(&[], 0, Some(0), &parsed, &Outer);
+        assert_eq!(block.exported.len(), 4);
+        assert!(block.set_failure.is_none());
+    }
+
     struct Outer;
 
     impl Resolve for Outer {
@@ -186,6 +272,24 @@ mod tests {
         assert!(fine.bad_value.is_none() && fine.passed());
     }
 
+    #[test]
+    fn a_set_value_with_cr_or_nul_is_never_exported() {
+        let lines: Vec<String> = ["::set n v=a\rb", "::set n w=ok"]
+            .iter()
+            .map(|s| (*s).to_owned())
+            .collect();
+        let parsed = parse(&lines, "n");
+        let declared = vec!["v".to_owned(), "w".to_owned()];
+        let e = evaluate_step(&[], 0, Some(0), &parsed, &Outer, Some(&declared));
+        assert_eq!(e.exported, [("w".to_owned(), "ok".to_owned())]);
+        assert!(
+            e.warnings
+                .iter()
+                .any(|w| w == &("var-not-exported".to_owned(), "::set v".to_owned()))
+        );
+        assert!(!e.passed());
+    }
+
     #[test]
     fn rc_and_every_gate_must_pass_and_gates_are_evaluated_on_a_failed_rc() {
         let gates = [gate(r#"{"name":"avail","int":{"ge":10}}"#)];
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t10-20.patch"
Remove-Item "$env:TEMP\p1-t10-20.patch"
```

File `crates/ordo-gate/src/lib.rs` (full contents):

```rust
//! ordo-gate: contract-line parsing, comparators, references and step evaluation (spec section
//! 10, decision D8). Parsers arrive in P1.

pub mod compare;
pub mod contract;
pub mod eval;
pub mod refs;

use ordo_model::GateSpec;

/// Name prefixes reserved for parsers; contract gates may not use them.
pub const RESERVED_PREFIXES: &[&str] = &["ansible.", "tf.", "tf_apply."];

/// Checks a contract gate's declaration (spec sections 6.8 and 7.2): name grammar, no reserved
/// prefix, exactly one comparator, one or two bounds, one set key, regexes that compile.
pub fn check_contract_gate(gate: &GateSpec) -> Result<(), String> {
    let name = &gate.name;
    if !contract::valid_name(name) {
        return Err(format!("gate {name:?}: names match [a-z][a-z0-9_.]*"));
    }
    if let Some(p) = RESERVED_PREFIXES.iter().find(|p| name.starts_with(**p)) {
        return Err(format!(
            "gate {name}: the prefix {p} is reserved for parsers"
        ));
    }
    let comparators = gate.comparators();
    if comparators.len() != 1 {
        return Err(format!(
            "gate {name}: exactly one comparator (eq, ne, int, time, set, match); found {}",
            if comparators.is_empty() {
                "none".to_owned()
            } else {
                comparators.join(", ")
            }
        ));
    }
    if let Some(b) = &gate.int {
        let n = [&b.eq, &b.ne, &b.lt, &b.le, &b.gt, &b.ge]
            .iter()
            .filter(|x| x.is_some())
            .count();
        if !(1..=2).contains(&n) {
            return Err(format!("gate {name}: int takes one or two bounds"));
        }
    }
    if let Some(b) = &gate.time {
        let n = [&b.eq, &b.lt, &b.le, &b.gt, &b.ge]
            .iter()
            .filter(|x| x.is_some())
            .count();
        if !(1..=2).contains(&n) {
            return Err(format!("gate {name}: time takes one or two bounds"));
        }
    }
    if let Some(s) = &gate.set {
        let n = [
            s.eq.is_some(),
            s.subset.is_some(),
            s.superset.is_some(),
            s.empty.is_some(),
            s.rotation.is_some(),
        ]
        .iter()
        .filter(|k| **k)
        .count();
        if n != 1 {
            return Err(format!(
                "gate {name}: set takes one of eq, subset, superset, empty, rotation"
            ));
        }
        if let Some(r) = &s.rotation {
            regex::Regex::new(&r.added_match)
                .map_err(|e| format!("gate {name}: added_match: {e}"))?;
        }
    }
    if let Some(p) = &gate.matches {
        regex::Regex::new(p).map_err(|e| format!("gate {name}: match: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(json: &str) -> Result<(), String> {
        let g: GateSpec = serde_json::from_str(json).unwrap_or_else(|e| panic!("{e}"));
        check_contract_gate(&g)
    }

    #[test]
    fn declarations_are_checked() {
        assert!(check(r#"{"name":"avail_b","int":{"ge":1}}"#).is_ok());
        for bad in [
            r#"{"name":"Avail","eq":"1"}"#,
            r#"{"name":"tf.add","eq":"1"}"#,
            r#"{"name":"a"}"#,
            r#"{"name":"a","eq":"1","ne":"2"}"#,
            r#"{"name":"a","int":{}}"#,
            r#"{"name":"a","time":{"lt":"x","le":"y","gt":"z"}}"#,
            r#"{"name":"a","set":{}}"#,
            r#"{"name":"a","match":"("}"#,
        ] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }
}
```

File `crates/ordo-gate/src/refs.rs` (full contents):

```rust
//! References over a run's state (spec 10.4, D39): inputs, earlier steps' recorded gate values,
//! exported vars and rc, and the console clock. Only passed or waived gates resolve, so no
//! reference resolves to a failing value; parser values arrive in P1b.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use ordo_model::GateSpec;

use crate::compare::{Resolve, resolve_gate};

/// What a finished step exposes to later references.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepValues {
    /// Actual values of the gates that passed or were waived.
    pub gates: BTreeMap<String, String>,
    /// The gates among them that were waived.
    pub waived: BTreeSet<String>,
    /// Exported `::set` values (declared names set exactly once, D38).
    pub vars: BTreeMap<String, String>,
    /// The step's rc, when its process exited.
    pub rc: Option<i32>,
}

/// A run's reference scope for one step.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunRefs {
    /// Inputs, rendered.
    pub inputs: BTreeMap<String, String>,
    /// Earlier steps by id.
    pub steps: BTreeMap<String, StepValues>,
    /// `run.started_at`: the console clock, RFC 3339 UTC.
    pub run_started_at: Option<String>,
    /// `step.started_at`: the console clock at this step's start.
    pub step_started_at: Option<String>,
}

impl Resolve for RunRefs {
    fn resolve(&self, path: &str) -> Option<String> {
        match path {
            "run.started_at" => return self.run_started_at.clone(),
            "step.started_at" => return self.step_started_at.clone(),
            _ => {}
        }
        if let Some(n) = path.strip_prefix("inputs.") {
            return self.inputs.get(n).cloned();
        }
        let rest = path.strip_prefix("steps.")?;
        let (id, member) = rest.split_once('.')?;
        let step = self.steps.get(id)?;
        if member == "rc" {
            return step.rc.map(|rc| rc.to_string());
        }
        if let Some(n) = member.strip_prefix("gates.") {
            return step.gates.get(n).cloned();
        }
        if let Some(n) = member.strip_prefix("vars.") {
            return step.vars.get(n).cloned();
        }
        None
    }
}

struct Paths(RefCell<Vec<String>>);

impl Resolve for Paths {
    fn resolve(&self, path: &str) -> Option<String> {
        self.0.borrow_mut().push(path.to_owned());
        Some(String::new())
    }
}

/// The `${...}` paths of a gate's operands.
pub fn paths(gate: &GateSpec) -> Vec<String> {
    let found = Paths(RefCell::new(Vec::new()));
    let _ = resolve_gate(gate, &found);
    found.0.into_inner()
}

impl RunRefs {
    /// Whether a gate's operands reference a gate that was waived (record `input_waived`).
    pub fn input_waived(&self, gate: &GateSpec) -> bool {
        paths(gate).iter().any(|p| {
            let Some(rest) = p.strip_prefix("steps.") else {
                return false;
            };
            let Some((id, member)) = rest.split_once('.') else {
                return false;
            };
            let Some(n) = member.strip_prefix("gates.") else {
                return false;
            };
            self.steps.get(id).is_some_and(|s| s.waived.contains(n))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::substitute;

    fn refs() -> RunRefs {
        let mut check = StepValues {
            rc: Some(0),
            ..StepValues::default()
        };
        check.gates.insert("before".into(), "a b".into());
        check.waived.insert("before".into());
        check
            .vars
            .insert("start".into(), "2026-12-19T10:00:00Z".into());
        RunRefs {
            inputs: BTreeMap::from([("prune".to_owned(), "a".to_owned())]),
            steps: BTreeMap::from([("check".to_owned(), check)]),
            run_started_at: Some("2026-12-19T09:00:00Z".into()),
            step_started_at: None,
        }
    }

    #[test]
    fn references_resolve_over_the_run_and_unknown_ones_do_not() {
        let r = refs();
        assert_eq!(
            substitute("${steps.check.gates.before}|${steps.check.vars.start}|${steps.check.rc}|${inputs.prune}|${run.started_at}", &r).as_deref(),
            Some("a b|2026-12-19T10:00:00Z|0|a|2026-12-19T09:00:00Z")
        );
        for missing in [
            "${steps.check.gates.after}",
            "${steps.other.rc}",
            "${step.started_at}",
            "${steps.check.parsed.tf.add}",
            "${inputs.x}",
        ] {
            assert_eq!(substitute(missing, &r), None, "{missing}");
        }
    }

    #[test]
    fn a_reference_to_a_waived_gate_is_marked() {
        let g: GateSpec = serde_json::from_str(
            r#"{"name":"after","set":{"superset":"${steps.check.gates.before}"}}"#,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(refs().input_waived(&g));
        let plain: GateSpec = serde_json::from_str(r#"{"name":"x","eq":"${inputs.prune}"}"#)
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(!refs().input_waived(&plain));
    }
}
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 30 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 64 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-gate/src/eval.rs' 'crates/ordo-gate/src/lib.rs' 'crates/ordo-gate/src/refs.rs'
  git commit -q -m 'P1-T10: ::set in pipelines and references over run state'
  "committed P1-T10"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T10
```

### P1-T11: execution trees: involved executors, HEAD equality, re-check, D61 and D63

**Goal:** Execution trees: involved executors, HEAD equality, the re-check, gitlinks (D61) and the keys that hide edits (D63, read as booleans).

**Files**

- Modify `crates/ordo-cli/src/approve.rs` (blob `88a32a0c979c9589dd80c9513b11f9623f73c535`)
- Modify `crates/ordo-cli/src/driver.rs` (blob `8668b4b305c3157aff853d2980a262aa2585782d`)
- Modify `crates/ordo-cli/src/main.rs` (blob `d349287df72cee0fe37d3e163b43b0e46fcd49fe`)
- Create `crates/ordo-cli/src/trees.rs` (blob `5b512a6fe189e84d3cb9dae439e22892fb77f5e4`)
- Modify `crates/ordo-exec/src/dirty.rs` (blob `357f356a8c56f00ae8bc221dc0425466f8157383`)
- Modify `crates/ordo-exec/src/dirty_tests.rs` (blob `26ee31763f58cedbcc27107c06c27c57251efd12`)
- Modify `crates/ordo-model/src/record.rs` (blob `9f3051e24ea0e1bce36c9324c7ff31c167f5acd3`)
- Modify `schema/v1/record.json` (blob `5114187fbc15c278f8c49bf9e54923f63198f9cf`)

There is no D60 byte rule: line-ending-only differences follow `git diff HEAD` (D60 as amended).

**Step 1 — write the files**

File `crates/ordo-cli/src/approve.rs` (exact diff; save the block as `$env:TEMP\p1-t11-21.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/approve.rs b/crates/ordo-cli/src/approve.rs
index 2ba97a0..88a32a0 100644
--- a/crates/ordo-cli/src/approve.rs
+++ b/crates/ordo-cli/src/approve.rs
@@ -15,11 +15,12 @@ use serde_json::{Value, json};
 
 use crate::ctx::{self, Project, Source};
 use crate::driver::{
-    Prepared, created_fields, execute, internal, prepare, print_gates, redact_rules, tree_kind,
+    Prepared, created_fields, execute, internal, prepare, print_gates, redact_rules,
 };
 use crate::exit::{CmdResult, Exit, Fail};
 use crate::runs::{self, event, now};
 use crate::term::{self, Line, Term};
+use crate::trees::tree_kind;
 
 /// `ordo approve [<sub-id>]`.
 pub fn approve(flag: Option<&std::path::Path>, sub: Option<&str>) -> CmdResult {
@@ -302,6 +303,13 @@ fn show(p: &Prepared, sub: &str, project: &Project) {
             ),
         }
     }
+    for t in p.trees.iter().filter(|t| !t.gitlinks.is_empty()) {
+        println!(
+            "gitlinks of {} (submodules are not pinned, D61): {}",
+            t.executor,
+            t.gitlinks.join(", ")
+        );
+    }
     let mut locks = b.locks.clone();
     locks.extend(e.locks.iter().cloned());
     println!(
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t11-21.patch"
Remove-Item "$env:TEMP\p1-t11-21.patch"
```

File `crates/ordo-cli/src/driver.rs` (exact diff; save the block as `$env:TEMP\p1-t11-22.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/driver.rs b/crates/ordo-cli/src/driver.rs
index 300c07c..8668b4b 100644
--- a/crates/ordo-cli/src/driver.rs
+++ b/crates/ordo-cli/src/driver.rs
@@ -9,9 +9,7 @@ use std::time::Instant;
 
 use ordo_config::check::{lints, parse_duration};
 use ordo_engine::{Action, BlockRun, Cause, FailedGate, Input, StepEnd};
-use ordo_exec::dirty::{self, CopyPlace, Policy};
-use ordo_exec::env::{child_env, os_minimum, resolve_program};
-use ordo_exec::git::{Git, Global, Place, native};
+use ordo_exec::env::{child_env, resolve_program};
 use ordo_exec::process::{Control, End, StepRun, StepSpec, run_step, sha256_hex};
 use ordo_exec::redact::{Rule, Rules};
 use ordo_exec::stream::{StepStreams, Stream};
@@ -19,7 +17,7 @@ use ordo_model::project::{Executor, FileHandoff, Handoff, ReleaseMode, Target};
 use ordo_model::record::{
     Approval, ApprovalLint, Definition, DefinitionSource, ExecutorRecord, GateRecord, GateResult,
     Io, NameValue, ObligationsRecord, RunKind, RunRecord, RunState, StepOutcome, StepRecord,
-    StepType, TreeKind, TreeRecord, Waiver, Warning,
+    StepType, TreeRecord, Waiver, Warning,
 };
 use ordo_model::{ProjectConfig, Submission};
 use ordo_store::ProjectStore;
@@ -30,6 +28,7 @@ use crate::ctx::{Project, Source, var};
 use crate::exit::{CmdResult, Exit, Fail};
 use crate::runs::{self, event, exit_for, now};
 use crate::term::{self, Line, Passthrough, Term};
+use crate::trees::Trees;
 
 /// The step id of a block's single step.
 pub const STEP_ID: &str = "block";
@@ -39,12 +38,6 @@ pub fn internal(what: &str) -> impl Fn(std::io::Error) -> Fail + '_ {
     move |e| Fail::new(Exit::Internal, format!("{what}: {e}"))
 }
 
-/// A tree to check at approval and again at the actual start.
-struct Probe {
-    git: Git,
-    copy: CopyPlace,
-}
-
 /// Everything the approval view shows and the run uses, in memory.
 pub struct Prepared {
     /// The submission.
@@ -63,7 +56,7 @@ pub struct Prepared {
     pub lints: Vec<ApprovalLint>,
     /// The trees as checked at approval.
     pub trees: Vec<TreeRecord>,
-    probe: Option<Probe>,
+    checked: Trees,
     snapshot_sha256: String,
     submission_sha256: String,
     /// Whether output needs a release before the agent reads it.
@@ -81,16 +74,6 @@ pub fn created_fields(p: &Prepared, sub: &str) -> Value {
     })
 }
 
-/// The kind of a tree's policy refusal: `dirty`, `filter` (a filter driver not allowed) or
-/// `dirty-check-failed`; the run's reason is `policy-<kind>`.
-pub fn tree_kind(tree: &TreeRecord) -> &'static str {
-    match &tree.error {
-        Some(e) if e.contains("filter driver") => "filter",
-        Some(_) => dirty::FAILED,
-        None => "dirty",
-    }
-}
-
 /// The project's redaction rules, compiled. A rule that does not compile is an error naming it
 /// (exit 10), never dropped: redaction must not fail open. The semantic checks at load refuse
 /// such a rule already; this is the second line.
@@ -108,84 +91,6 @@ pub fn redact_rules(config: &ProjectConfig) -> Result<Rules, Fail> {
     Ok(Rules::new(rules))
 }
 
-fn probe_for(name: &str, e: &Executor, store: &ProjectStore) -> Result<Option<Probe>, Fail> {
-    let (Some(workdir), Some(git)) = (&e.workdir, &e.git) else {
-        return Ok(None);
-    };
-    let lookup = |k: &str| var(k);
-    let minimum: Vec<(String, String)> = os_minimum(ordo_exec::env::host_os())
-        .iter()
-        .filter_map(|k| var(k).map(|v| ((*k).to_owned(), v)))
-        .collect();
-    let probe = match &e.argv_prefix {
-        None => {
-            let path = var("PATH");
-            let ext = var("PATHEXT");
-            let program =
-                resolve_program(git, path.as_deref(), ext.as_deref()).ok_or_else(|| {
-                    Fail::new(
-                        Exit::State,
-                        format!("executors.{name}: git {git:?} does not resolve"),
-                    )
-                })?;
-            let place = native(&program, child_env(None, &lookup), &store.tmp().join("git"))
-                .map_err(internal("git"))?;
-            Probe {
-                git: Git {
-                    place,
-                    workdir: workdir.clone(),
-                    global: Global::Excluded,
-                },
-                copy: CopyPlace::Native(store.tmp()),
-            }
-        }
-        Some(prefix) => {
-            let prefix = prefix
-                .iter()
-                .map(|a| a.replace("{workdir}", workdir))
-                .collect();
-            Probe {
-                git: Git {
-                    place: Place::Namespace {
-                        prefix,
-                        git: git.clone(),
-                        env: minimum,
-                        user: Vec::new(),
-                    },
-                    workdir: workdir.clone(),
-                    global: Global::Excluded,
-                },
-                copy: CopyPlace::Namespace,
-            }
-        }
-    };
-    Ok(Some(probe))
-}
-
-fn check_tree(name: &str, e: &Executor, probe: &Probe, config: &ProjectConfig) -> TreeRecord {
-    let policy = Policy {
-        mode: config.policy.adhoc.dirty,
-        ignore: &config.policy.adhoc.dirty_ignore,
-        allowed_filters: &config.policy.git.allowed_filters,
-    };
-    let c = dirty::check(&probe.git, &policy, &probe.copy);
-    TreeRecord {
-        executor: name.into(),
-        tree: TreeKind::Git,
-        workdir: e.workdir.clone(),
-        head: c.head,
-        dirty: c.error.is_none().then_some(!c.dirty.is_empty()),
-        dirty_ignore: config.policy.adhoc.dirty_ignore.clone(),
-        filters_ran: c.filters_ran,
-        filters_undefined: c.filters_undefined,
-        global_config: c.global_config,
-        policy: Some(c.outcome),
-        error: c
-            .error
-            .or_else(|| (!c.dirty.is_empty()).then(|| format!("dirty: {}", c.dirty.join(", ")))),
-    }
-}
-
 /// Builds the approval document of a checked block: the step text with its preamble, the tree checks, the lints and the document hash.
 pub fn prepare(
     project: &Project,
@@ -220,23 +125,13 @@ pub fn prepare(
     let preamble = ordo_exec::preamble::render(executor.dialect, &values, executor.init.as_deref())
         .map_err(|e| Fail::new(Exit::Invalid, e.to_string()))?;
     let text = ordo_exec::preamble::step_text(&preamble, &block.script);
-    let probe = probe_for(&name, &executor, store)?;
-    let trees = match &probe {
-        Some(p) => vec![check_tree(&name, &executor, p, config)],
-        None => vec![TreeRecord {
-            executor: name.clone(),
-            tree: TreeKind::None,
-            workdir: None,
-            head: None,
-            dirty: None,
-            dirty_ignore: Vec::new(),
-            filters_ran: Vec::new(),
-            filters_undefined: Vec::new(),
-            global_config: false,
-            policy: None,
-            error: None,
-        }],
-    };
+    let checked = Trees::check(
+        std::slice::from_ref(&name),
+        config,
+        store,
+        &config.policy.adhoc,
+    )?;
+    let trees = checked.records();
     let table =
         serde_json::to_value(&executor).map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
     let snapshot_sha256 = sha256_hex(table.to_string().as_bytes());
@@ -266,7 +161,7 @@ pub fn prepare(
         run_id,
         lints,
         trees,
-        probe,
+        checked,
         snapshot_sha256,
         submission_sha256,
         release_required,
@@ -601,7 +496,7 @@ pub fn execute(
             }
             Action::CheckTrees => {
                 started_at = Some(now());
-                let changed = trees_changed(&p, config);
+                let changed = p.checked.recheck(config, &config.policy.adhoc, None).0;
                 let _ = journal("tree-checked", json!({ "changed": changed }));
                 Some(Input::TreesChecked { changed })
             }
@@ -738,15 +633,6 @@ fn engine_fail(e: ordo_engine::Unexpected) -> Fail {
     Fail::new(Exit::Internal, e.to_string())
 }
 
-fn trees_changed(p: &Prepared, config: &ProjectConfig) -> bool {
-    let Some(probe) = &p.probe else {
-        return false;
-    };
-    let now = check_tree(&p.name, &p.executor, probe, config);
-    let before = &p.trees[0];
-    now.head != before.head || now.dirty != before.dirty || now.error != before.error
-}
-
 fn wait_for_locks(
     store: &ProjectStore,
     locks: &[String],
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t11-22.patch"
Remove-Item "$env:TEMP\p1-t11-22.patch"
```

File `crates/ordo-cli/src/main.rs` (exact diff; save the block as `$env:TEMP\p1-t11-23.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/main.rs b/crates/ordo-cli/src/main.rs
index 9d4d1b3..d349287 100644
--- a/crates/ordo-cli/src/main.rs
+++ b/crates/ordo-cli/src/main.rs
@@ -9,6 +9,7 @@ mod exit;
 mod read;
 mod runs;
 mod term;
+mod trees;
 
 use std::io::Write;
 use std::path::PathBuf;
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t11-23.patch"
Remove-Item "$env:TEMP\p1-t11-23.patch"
```

File `crates/ordo-cli/src/trees.rs` (full contents):

```rust
//! Execution trees (spec 9.6, 11.1; D30, D31, D61): the git working trees of the executors a
//! run involves, checked at approval and re-checked before every run step. A pipeline run with
//! a definitions ref also requires each tree's HEAD to equal the commit the ref resolved to.

use ordo_exec::dirty::{self, CopyPlace, Policy};
use ordo_exec::env::{child_env, os_minimum, resolve_program};
use ordo_exec::git::{Git, Global, Place, native};
use ordo_model::ProjectConfig;
use ordo_model::project::{Executor, TreePolicy};
use ordo_model::record::{TreeKind, TreeRecord};
use ordo_store::ProjectStore;

use crate::ctx::var;
use crate::driver::internal;
use crate::exit::{Exit, Fail};

/// A tree to check at approval and again at the actual start.
struct Probe {
    git: Git,
    copy: CopyPlace,
}

fn probe_for(name: &str, e: &Executor, store: &ProjectStore) -> Result<Option<Probe>, Fail> {
    let (Some(workdir), Some(git)) = (&e.workdir, &e.git) else {
        return Ok(None);
    };
    let lookup = |k: &str| var(k);
    let minimum: Vec<(String, String)> = os_minimum(ordo_exec::env::host_os())
        .iter()
        .filter_map(|k| var(k).map(|v| ((*k).to_owned(), v)))
        .collect();
    let probe = match &e.argv_prefix {
        None => {
            let path = var("PATH");
            let ext = var("PATHEXT");
            let program =
                resolve_program(git, path.as_deref(), ext.as_deref()).ok_or_else(|| {
                    Fail::new(
                        Exit::State,
                        format!("executors.{name}: git {git:?} does not resolve"),
                    )
                })?;
            let place = native(&program, child_env(None, &lookup), &store.tmp().join("git"))
                .map_err(internal("git"))?;
            Probe {
                git: Git {
                    place,
                    workdir: workdir.clone(),
                    global: Global::Excluded,
                },
                copy: CopyPlace::Native(store.tmp()),
            }
        }
        Some(prefix) => {
            let prefix = prefix
                .iter()
                .map(|a| a.replace("{workdir}", workdir))
                .collect();
            Probe {
                git: Git {
                    place: Place::Namespace {
                        prefix,
                        git: git.clone(),
                        env: minimum,
                        user: Vec::new(),
                    },
                    workdir: workdir.clone(),
                    global: Global::Excluded,
                },
                copy: CopyPlace::Namespace,
            }
        }
    };
    Ok(Some(probe))
}

/// The kind of a tree's policy refusal: `dirty`, `filter` (a filter driver not allowed) or
/// `dirty-check-failed`; the run's reason is `policy-<kind>`.
pub fn tree_kind(tree: &TreeRecord) -> &'static str {
    match &tree.error {
        Some(e) if e.contains("filter driver") => "filter",
        Some(_) => dirty::FAILED,
        None => "dirty",
    }
}

fn no_tree(name: &str) -> TreeRecord {
    TreeRecord {
        executor: name.into(),
        tree: TreeKind::None,
        workdir: None,
        head: None,
        dirty: None,
        dirty_ignore: Vec::new(),
        filters_ran: Vec::new(),
        filters_undefined: Vec::new(),
        global_config: false,
        policy: None,
        error: None,
        gitlinks: Vec::new(),
    }
}

fn check_tree(
    name: &str,
    e: &Executor,
    probe: &Probe,
    config: &ProjectConfig,
    tree: &TreePolicy,
) -> TreeRecord {
    let policy = Policy {
        mode: tree.dirty,
        ignore: &tree.dirty_ignore,
        allowed_filters: &config.policy.git.allowed_filters,
    };
    let c = dirty::check(&probe.git, &policy, &probe.copy);
    TreeRecord {
        executor: name.into(),
        tree: TreeKind::Git,
        workdir: e.workdir.clone(),
        head: c.head,
        dirty: c.error.is_none().then_some(!c.dirty.is_empty()),
        dirty_ignore: tree.dirty_ignore.clone(),
        filters_ran: c.filters_ran,
        filters_undefined: c.filters_undefined,
        global_config: c.global_config,
        policy: Some(c.outcome),
        error: c
            .error
            .or_else(|| (!c.dirty.is_empty()).then(|| format!("dirty: {}", c.dirty.join(", ")))),
        gitlinks: c.gitlinks,
    }
}

/// One involved executor and how to check its tree.
struct Involved {
    name: String,
    executor: Executor,
    probe: Option<Probe>,
}

/// The trees of a run, as checked at approval.
pub struct Trees {
    involved: Vec<Involved>,
    records: Vec<TreeRecord>,
}

impl Trees {
    /// Checks the trees of `names` (each once, in the order given) under `tree`.
    pub fn check(
        names: &[String],
        config: &ProjectConfig,
        store: &ProjectStore,
        tree: &TreePolicy,
    ) -> Result<Trees, Fail> {
        let mut involved = Vec::new();
        let mut records = Vec::new();
        for name in names {
            if involved.iter().any(|i: &Involved| &i.name == name) {
                continue;
            }
            let executor = config.executors.get(name).cloned().ok_or_else(|| {
                Fail::new(Exit::Invalid, format!("executor {name} is not defined"))
            })?;
            let probe = probe_for(name, &executor, store)?;
            let record = match &probe {
                Some(p) => check_tree(name, &executor, p, config, tree),
                None => no_tree(name),
            };
            records.push(record);
            involved.push(Involved {
                name: name.clone(),
                executor,
                probe,
            });
        }
        Ok(Trees { involved, records })
    }

    /// The records as checked at approval.
    pub fn records(&self) -> Vec<TreeRecord> {
        self.records.clone()
    }

    /// D31: the first git tree whose HEAD differs from the definitions commit, as a message
    /// naming both ids.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the pipeline driver uses it; it follows in P1a")
    )]
    pub fn head_mismatch(&self, commit: &str) -> Option<String> {
        self.records
            .iter()
            .filter(|r| r.tree == TreeKind::Git)
            .find(|r| r.head.as_deref() != Some(commit))
            .map(|r| {
                format!(
                    "executor {}: HEAD {} is not the definitions commit {commit}",
                    r.executor,
                    r.head.as_deref().unwrap_or("(unreadable)")
                )
            })
    }

    /// Re-checks every tree (D30): changed when HEAD, dirty status or the check's error differs
    /// from approval, or, with a definitions commit, when a HEAD is not that commit (D31).
    /// Returns whether anything changed and the fresh records.
    pub fn recheck(
        &self,
        config: &ProjectConfig,
        tree: &TreePolicy,
        commit: Option<&str>,
    ) -> (bool, Vec<TreeRecord>) {
        let mut changed = false;
        let mut now = Vec::new();
        for (i, before) in self.involved.iter().zip(&self.records) {
            let Some(probe) = &i.probe else {
                now.push(before.clone());
                continue;
            };
            let fresh = check_tree(&i.name, &i.executor, probe, config, tree);
            changed |= fresh.head != before.head
                || fresh.dirty != before.dirty
                || fresh.error != before.error
                || commit.is_some_and(|c| fresh.head.as_deref() != Some(c));
            now.push(fresh);
        }
        (changed, now)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    struct Fix {
        root: PathBuf,
        git: Git,
    }

    impl Fix {
        fn new(tag: &str) -> Fix {
            let root =
                std::env::temp_dir().join(format!("ordo-trees-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let work = root.join("work");
            std::fs::create_dir_all(&work).unwrap_or_else(|e| panic!("{e}"));
            let lookup = |k: &str| std::env::var(k).ok();
            let path = std::env::var("PATH").ok();
            let ext = std::env::var("PATHEXT").ok();
            let program = resolve_program("git", path.as_deref(), ext.as_deref())
                .unwrap_or_else(|| panic!("git not on PATH"));
            let place = native(&program, child_env(None, &lookup), &root.join("own"))
                .unwrap_or_else(|e| panic!("{e}"));
            let git = Git {
                place,
                workdir: work.to_string_lossy().into_owned(),
                global: Global::Excluded,
            };
            let f = Fix { root, git };
            f.run(&["init", "-q", "-b", "main"]);
            f.commit("a");
            f
        }

        fn run(&self, args: &[&str]) -> String {
            let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
            all.extend_from_slice(args);
            let out = self
                .git
                .run(&all, None, None, &[])
                .unwrap_or_else(|e| panic!("{e}"));
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        }

        fn commit(&self, text: &str) -> String {
            std::fs::write(self.root.join("work").join("a.txt"), text)
                .unwrap_or_else(|e| panic!("{e}"));
            self.run(&["add", "-A"]);
            self.run(&["commit", "-q", "-m", text]);
            self.run(&["rev-parse", "HEAD"])
        }

        fn config(&self) -> ProjectConfig {
            let work = self.root.join("work").to_string_lossy().replace('\\', "/");
            let text = format!(
                "schema = 1\nid = \"p\"\nname = \"p\"\n[executors.sh]\nprogram = \"sh\"\nhandoff = \"stdin\"\ndialect = \"sh\"\nos = \"linux\"\ntarget = \"local\"\nworkdir = '{work}'\ngit = \"git\"\n[executors.far]\nprogram = \"ssh\"\nhandoff = \"stdin\"\ndialect = \"sh\"\nos = \"linux\"\ntarget = \"remote\"\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n"
            );
            ordo_config::project_from_toml(&text).unwrap_or_else(|e| panic!("{e}"))
        }
    }

    impl Drop for Fix {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn head_must_equal_the_definitions_commit_and_a_new_commit_is_a_change() {
        let f = Fix::new("head");
        let config = f.config();
        let store = ProjectStore::new(f.root.join("state"));
        let head = f.run(&["rev-parse", "HEAD"]);
        let names = ["sh".to_owned(), "far".to_owned(), "sh".to_owned()];
        let trees = Trees::check(&names, &config, &store, &config.policy.definitions)
            .unwrap_or_else(|e| panic!("{}", e.message));
        let records = trees.records();
        assert_eq!(records.len(), 2, "each executor once");
        assert_eq!(records[0].head.as_deref(), Some(head.as_str()));
        assert_eq!(records[1].tree, TreeKind::None);
        assert_eq!(trees.head_mismatch(&head), None);
        let other = "0".repeat(40);
        let message = trees.head_mismatch(&other).unwrap_or_default();
        assert!(
            message.contains(&head) && message.contains(&other),
            "{message}"
        );
        let policy = &config.policy.definitions;
        assert!(!trees.recheck(&config, policy, Some(&head)).0);
        assert!(trees.recheck(&config, policy, Some(&other)).0);
        f.commit("b");
        assert!(trees.recheck(&config, policy, None).0);
    }
}
```

File `crates/ordo-exec/src/dirty.rs` (exact diff; save the block as `$env:TEMP\p1-t11-24.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-exec/src/dirty.rs b/crates/ordo-exec/src/dirty.rs
index c0ea66f..357f356 100644
--- a/crates/ordo-exec/src/dirty.rs
+++ b/crates/ordo-exec/src/dirty.rs
@@ -1,7 +1,8 @@
 //! The dirty check of one execution tree (spec section 9.6, D16): tracked changes through
 //! `git diff HEAD` on a private copy of the index, untracked non-ignored files, filter detection
-//! at every config level, `dirty_ignore` globs. A check that fails for any reason never reads as
-//! clean.
+//! at every config level, `dirty_ignore` globs, the refused keys (`core.splitIndex`, and D63:
+//! `core.ignoreStat`, `core.checkStat`), and the tree's gitlinks (D61). A check that fails for
+//! any reason never reads as clean.
 
 use std::collections::{BTreeMap, BTreeSet};
 use std::path::{Path, PathBuf};
@@ -24,6 +25,9 @@ pub struct Check {
     pub head: Option<String>,
     /// Dirty paths after `dirty_ignore`, sorted; meaningful only when `error` is `None`.
     pub dirty: Vec<String>,
+    /// Gitlinks (submodule entries, mode 160000) as `<path> <commit>`: listed, not pinned
+    /// (D61).
+    pub gitlinks: Vec<String>,
     /// Filter drivers the check ran.
     pub filters_ran: Vec<String>,
     /// Filter drivers referenced by tracked paths but defined at no config level.
@@ -63,6 +67,7 @@ fn failed(head: Option<String>, message: String) -> Check {
     Check {
         head,
         dirty: Vec::new(),
+        gitlinks: Vec::new(),
         filters_ran: Vec::new(),
         filters_undefined: Vec::new(),
         global_config: false,
@@ -114,6 +119,12 @@ pub fn check(git: &Git, policy: &Policy<'_>, copy: &CopyPlace) -> Check {
         Ok(paths) => outcome(Some(head), paths, policy),
         Err(message) => failed(Some(head), message),
     };
+    if c.error.is_none() {
+        match gitlinks(&git) {
+            Ok(links) => c.gitlinks = links,
+            Err(e) => c = failed(c.head.take(), e),
+        }
+    }
     c.filters_ran = ran;
     c.filters_undefined = undefined;
     c.global_config = global;
@@ -176,6 +187,7 @@ fn outcome(head: Option<String>, paths: BTreeSet<String>, policy: &Policy<'_>) -
     Check {
         head,
         dirty,
+        gitlinks: Vec::new(),
         filters_ran: Vec::new(),
         filters_undefined: Vec::new(),
         global_config: false,
@@ -297,6 +309,58 @@ fn referenced_drivers(bytes: &[u8]) -> BTreeSet<String> {
         .collect()
 }
 
+/// D63: keys that hide edits from both git and ordo, refused at any applying level.
+fn hiding_keys(git: &Git) -> Result<(), String> {
+    // `--type=bool` makes git read each value as it would (`2` is true); a value git cannot
+    // read as a boolean fails the check.
+    let values = |key: &str, typed: &[&str]| -> Result<Vec<String>, String> {
+        let mut args = vec!["config"];
+        args.extend_from_slice(typed);
+        args.extend_from_slice(&["--get-all", key]);
+        let out = git
+            .run(&args, None, None, &[1])
+            .map_err(|e| format!("{key}: {e} (D63)"))?;
+        Ok(String::from_utf8_lossy(&out.stdout)
+            .lines()
+            .map(|l| l.trim().to_ascii_lowercase())
+            .collect())
+    };
+    if values("core.ignoreStat", &["--type=bool"])?
+        .iter()
+        .any(|v| v == "true")
+    {
+        return Err("core.ignoreStat is true: it hides edits from the dirty check (D63)".into());
+    }
+    if values("core.checkStat", &[])?
+        .iter()
+        .any(|v| v == "minimal")
+    {
+        return Err("core.checkStat is minimal: it hides edits from the dirty check (D63)".into());
+    }
+    Ok(())
+}
+
+/// D61: the gitlinks of the index (`ls-files -s -z`, mode 160000), as `<path> <commit>`.
+fn gitlinks(git: &Git) -> Result<Vec<String>, String> {
+    let out = git
+        .run(&["ls-files", "-s", "-z"], None, None, &[])
+        .map_err(|e| e.to_string())?;
+    let mut links = Vec::new();
+    for item in split_z(&out.stdout) {
+        let text = String::from_utf8_lossy(item);
+        let Some((meta, path)) = text.split_once('\t') else {
+            continue;
+        };
+        let mut parts = meta.split(' ');
+        if parts.next() != Some("160000") {
+            continue;
+        }
+        let id = parts.next().unwrap_or_default();
+        links.push(format!("{path} {id}"));
+    }
+    Ok(links)
+}
+
 /// The changed paths: tracked (on the private index copy) and untracked non-ignored.
 fn changed(git: &Git, copy: &CopyPlace) -> Result<BTreeSet<String>, String> {
     let split = git
@@ -310,6 +374,7 @@ fn changed(git: &Git, copy: &CopyPlace) -> Result<BTreeSet<String>, String> {
     if String::from_utf8_lossy(&split.stdout).trim() == "true" {
         return Err("core.splitIndex is set: split indexes are refused until verified".into());
     }
+    hiding_keys(git)?;
     let format = git
         .run(&["rev-parse", "--show-object-format"], None, None, &[])
         .map_err(|e| e.to_string())?;
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t11-24.patch"
Remove-Item "$env:TEMP\p1-t11-24.patch"
```

File `crates/ordo-exec/src/dirty_tests.rs` (exact diff; save the block as `$env:TEMP\p1-t11-25.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-exec/src/dirty_tests.rs b/crates/ordo-exec/src/dirty_tests.rs
index 77ea380..26ee317 100644
--- a/crates/ordo-exec/src/dirty_tests.rs
+++ b/crates/ordo-exec/src/dirty_tests.rs
@@ -498,3 +498,65 @@ fn a_stub_namespace_check_finds_the_user_s_global_only_filter() {
     namespace_sees_global_only_filters(&ns, &repo);
     let _ = std::fs::remove_dir_all(&home);
 }
+
+#[test]
+fn keys_that_hide_edits_are_refused_d63() {
+    for (key, value) in [
+        ("core.ignoreStat", "true"),
+        ("core.ignoreStat", "2"),
+        ("core.ignoreStat", "On"),
+        ("core.ignoreStat", "maybe"),
+        ("core.checkStat", "minimal"),
+    ] {
+        let repo = Repo::new(&format!("hide-{value}"));
+        repo.write("a.txt", b"x\n");
+        repo.commit_all();
+        repo.git(&["config", key, value]);
+        let c = check(&repo.git, &policy(DirtyMode::Allow, &[], &[]), &repo.tmp());
+        assert_eq!(
+            (c.outcome, c.reason),
+            (PolicyOutcome::Refuse, Some(FAILED)),
+            "{key}"
+        );
+        let error = c.error.unwrap_or_default();
+        // git itself refuses an unreadable boolean in any command, naming the key in lowercase.
+        assert!(
+            error
+                .to_ascii_lowercase()
+                .contains(&key.to_ascii_lowercase()),
+            "{key}={value}: {error}"
+        );
+        assert!(
+            value == "maybe" || error.contains("D63"),
+            "{key}={value}: {error}"
+        );
+        assert_eq!(leftovers(&repo), 0);
+    }
+    let repo = Repo::new("hide-false");
+    repo.write("a.txt", b"x\n");
+    repo.commit_all();
+    repo.git(&["config", "core.ignoreStat", "0"]);
+    let c = check(&repo.git, &policy(DirtyMode::Allow, &[], &[]), &repo.tmp());
+    assert_eq!(c.error, None, "core.ignoreStat=0 hides nothing");
+}
+
+#[test]
+fn gitlinks_are_listed_not_pinned_d61() {
+    let repo = Repo::new("gitlink");
+    repo.write("a.txt", b"x\n");
+    repo.commit_all();
+    let head = String::from_utf8_lossy(&repo.git(&["rev-parse", "HEAD"]))
+        .trim()
+        .to_owned();
+    repo.git(&[
+        "update-index",
+        "--add",
+        "--cacheinfo",
+        &format!("160000,{head},sub"),
+    ]);
+    repo.git(&["commit", "-q", "-m", "link"]);
+    let c = check(&repo.git, &policy(DirtyMode::Refuse, &[], &[]), &repo.tmp());
+    assert_eq!(c.error, None);
+    assert_eq!(c.gitlinks, [format!("sub {head}")]);
+    assert_eq!(c.outcome, PolicyOutcome::Pass);
+}
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t11-25.patch"
Remove-Item "$env:TEMP\p1-t11-25.patch"
```

File `crates/ordo-model/src/record.rs` (exact diff; save the block as `$env:TEMP\p1-t11-26.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-model/src/record.rs b/crates/ordo-model/src/record.rs
index 15f7e46..9f3051e 100644
--- a/crates/ordo-model/src/record.rs
+++ b/crates/ordo-model/src/record.rs
@@ -197,6 +197,9 @@ pub struct TreeRecord {
     pub policy: Option<PolicyOutcome>,
     /// git's message (or ordo's) when the dirty check failed or refused a filter (D16).
     pub error: Option<String>,
+    /// The tree's gitlinks as `<path> <commit>`: listed at approval, not pinned (D61).
+    #[serde(default, skip_serializing_if = "Vec::is_empty")]
+    pub gitlinks: Vec<String>,
 }
 
 /// A lint shown at approval.
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t11-26.patch"
Remove-Item "$env:TEMP\p1-t11-26.patch"
```

File `schema/v1/record.json` (exact diff; save the block as `$env:TEMP\p1-t11-27.patch`, outside the repository, then apply it):

```diff
diff --git a/schema/v1/record.json b/schema/v1/record.json
index cc22f05..5114187 100644
--- a/schema/v1/record.json
+++ b/schema/v1/record.json
@@ -1345,6 +1345,13 @@
             "type": "string"
           }
         },
+        "gitlinks": {
+          "description": "The tree's gitlinks as `<path> <commit>`: listed at approval, not pinned (D61).",
+          "type": "array",
+          "items": {
+            "type": "string"
+          }
+        },
         "global_config": {
           "description": "Whether global git config applied to the check.",
           "type": "boolean"
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t11-27.patch"
Remove-Item "$env:TEMP\p1-t11-27.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 30 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 66 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/approve.rs' 'crates/ordo-cli/src/driver.rs' 'crates/ordo-cli/src/main.rs' 'crates/ordo-cli/src/trees.rs' 'crates/ordo-exec/src/dirty.rs' 'crates/ordo-exec/src/dirty_tests.rs' 'crates/ordo-model/src/record.rs' 'schema/v1/record.json'
  git commit -q -m 'P1-T11: execution trees: involved executors, HEAD equality, re-check, D61 and D63'
  "committed P1-T11"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T11
```

### P1-T12: locks across stages: re-entry and names after templating

**Goal:** Locks across stages: no re-entry, names checked after templating.

**Files**

- Modify `crates/ordo-config/src/display.rs` (blob `65da6f7227050a9f1d91292fd48f9a22329edffe`)
- Modify `crates/ordo-store/src/locks.rs` (blob `de64eac887f7cb93a741d28b319a57ff345150d9`)

**Step 1 — write the files**

File `crates/ordo-config/src/display.rs` (full contents):

```rust
//! Display templating (spec 7.1): `{{ inputs.<n> }}` and `{{ run.id }}` in `title`, `locks`,
//! `opens`, `closes` and `no_gates`, never in executable text (hard rule 5). Lock and
//! obligation names are checked after templating (section 11.7).

use std::collections::{BTreeMap, BTreeSet};

/// The template paths in `text`, in order; an error for an unterminated `{{` or an empty path.
pub fn paths(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(format!("{text:?}: an unterminated {{{{"));
        };
        let path = after[..end].trim();
        if path.is_empty() {
            return Err(format!("{text:?}: an empty {{{{ }}}}"));
        }
        out.push(path.to_owned());
        rest = &after[end + 2..];
    }
    Ok(out)
}

/// Checks a template at load: every path is `run.id` or `inputs.<n>` of a declared input.
pub fn check(text: &str, inputs: &BTreeSet<&str>) -> Result<(), String> {
    for path in paths(text)? {
        if path == "run.id" {
            continue;
        }
        let known = path
            .strip_prefix("inputs.")
            .is_some_and(|n| inputs.contains(n));
        if !known {
            return Err(format!(
                "{text:?}: {{{{ {path} }}}} is not run.id or a declared input"
            ));
        }
    }
    Ok(())
}

/// Renders a template with the run's inputs (their rendered text) and id.
pub fn render(
    text: &str,
    inputs: &BTreeMap<String, String>,
    run_id: &str,
) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(format!("{text:?}: an unterminated {{{{"));
        };
        let path = after[..end].trim();
        let value = match path.strip_prefix("inputs.") {
            _ if path == "run.id" => run_id,
            Some(n) => inputs
                .get(n)
                .map(String::as_str)
                .ok_or_else(|| format!("{text:?}: no value for input {n}"))?,
            None => return Err(format!("{text:?}: {{{{ {path} }}}} is not known")),
        };
        out.push_str(value);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Renders lock (or obligation) names and checks them after templating (section 11.7): the
/// name grammar, and for locks a pattern in `resources.allowed`. An invalid name fails the step
/// that locks it, before anything is spawned.
pub fn lock_names(
    templates: &[String],
    inputs: &BTreeMap<String, String>,
    run_id: &str,
    allowed: &[String],
) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(templates.len());
    for t in templates {
        let name = render(t, inputs, run_id)?;
        if !ordo_store::locks::valid_name(&name) {
            return Err(format!(
                "lock {name:?} (from {t:?}) is not a valid name ([A-Za-z0-9._:-]+, at most 128)"
            ));
        }
        if !allowed
            .iter()
            .any(|p| ordo_store::locks::pattern_matches(p, &name))
        {
            return Err(format!(
                "lock {name:?} (from {t:?}) matches no pattern in resources.allowed"
            ));
        }
        out.push(name);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn lock_names_are_checked_after_templating() {
        let inputs = BTreeMap::from([("stack".to_owned(), "net".to_owned())]);
        let bad = BTreeMap::from([("stack".to_owned(), "a b".to_owned())]);
        let allowed = vec!["tfstate:*".to_owned()];
        let t = vec!["tfstate:{{ inputs.stack }}".to_owned()];
        assert_eq!(
            lock_names(&t, &inputs, "r", &allowed).ok(),
            Some(vec!["tfstate:net".to_owned()])
        );
        assert!(lock_names(&t, &bad, "r", &allowed).is_err());
        let other = vec!["host:{{ inputs.stack }}".to_owned()];
        assert!(lock_names(&other, &inputs, "r", &allowed).is_err());
    }

    use super::*;

    #[test]
    fn templates_render_inputs_and_the_run_id() {
        let inputs = BTreeMap::from([("stack".to_owned(), "net".to_owned())]);
        assert_eq!(
            render("tfstate:{{ inputs.stack }}", &inputs, "r-1").as_deref(),
            Ok("tfstate:net")
        );
        assert_eq!(
            render("{{run.id}} / {{ inputs.stack }}!", &inputs, "r-1").as_deref(),
            Ok("r-1 / net!")
        );
        assert!(render("{{ inputs.other }}", &inputs, "r").is_err());
        assert!(render("{{ env.HOME }}", &inputs, "r").is_err());
        assert!(render("{{ inputs.stack", &inputs, "r").is_err());
        assert_eq!(
            render("no templates", &inputs, "r").as_deref(),
            Ok("no templates")
        );
    }

    #[test]
    fn checks_at_load_name_declared_inputs_only() {
        let inputs = BTreeSet::from(["stack"]);
        assert!(check("a {{ inputs.stack }} {{ run.id }}", &inputs).is_ok());
        assert!(check("{{ inputs.x }}", &inputs).is_err());
        assert!(check("{{ }}", &inputs).is_err());
        assert!(check("{{ run.id", &inputs).is_err());
    }
}
```

File `crates/ordo-store/src/locks.rs` (exact diff; save the block as `$env:TEMP\p1-t12-28.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-store/src/locks.rs b/crates/ordo-store/src/locks.rs
index 123268f..de64eac 100644
--- a/crates/ordo-store/src/locks.rs
+++ b/crates/ordo-store/src/locks.rs
@@ -116,6 +116,21 @@ pub enum LockError {
     },
 }
 
+/// The locks a step acquires itself (D48): its own and its executor's, sorted, without
+/// duplicates, minus the locks the run already holds (pipeline locks). Those are neither
+/// acquired again nor released after the step.
+pub fn own_locks(held: &[String], step: &[String], executor: &[String]) -> Vec<String> {
+    let mut own: Vec<String> = step
+        .iter()
+        .chain(executor)
+        .filter(|l| !held.contains(l))
+        .cloned()
+        .collect();
+    own.sort();
+    own.dedup();
+    own
+}
+
 /// A set of held resource locks; dropping it releases them.
 #[derive(Debug, Default)]
 pub struct HeldLocks {
@@ -202,6 +217,26 @@ mod tests {
         let _ = std::fs::remove_dir_all(&dir);
     }
 
+    #[test]
+    fn a_step_does_not_take_again_what_the_run_holds_d48() {
+        let dir = temp("reentry");
+        let run = vec!["host:main".to_owned()];
+        let held = acquire_all(&dir, &run).unwrap_or_else(|e| panic!("{e}"));
+        let step = vec!["host:main".to_owned(), "tfstate:net".to_owned()];
+        let exec = vec!["host:main".to_owned(), "tfstate:net".to_owned()];
+        let own = own_locks(&run, &step, &exec);
+        assert_eq!(own, ["tfstate:net"]);
+        let step_held = acquire_all(&dir, &own).unwrap_or_else(|e| panic!("{e}"));
+        assert!(
+            matches!(acquire_all(&dir, &run), Err(LockError::Busy(_))),
+            "taking a held lock again in the same process is busy: that is why D48 skips it"
+        );
+        drop(step_held);
+        assert!(acquire_all(&dir, &own).is_ok());
+        drop(held);
+        let _ = std::fs::remove_dir_all(&dir);
+    }
+
     #[test]
     fn resource_locks_are_all_or_nothing() {
         let dir = temp("res");
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t12-28.patch"
Remove-Item "$env:TEMP\p1-t12-28.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 66 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-config/src/display.rs' 'crates/ordo-store/src/locks.rs'
  git commit -q -m 'P1-T12: locks across stages: re-entry and names after templating'
  "committed P1-T12"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T12
```

### P1-T13: approval documents and the line-mode view

**Goal:** Approval documents, the line-mode view and the approve-step document (re-hashed output); the shared job runner redacts resolved operands, writes `step-started` before the spawn and refuses an unparsable timeout.

**Files**

- Modify `crates/ordo-cli/src/approve.rs` (blob `e1104e8acaae84e447eedba2dd42c09f1895b231`)
- Modify `crates/ordo-cli/src/driver.rs` (blob `de6d527f9876a25e8d98eb79fe9aa29db068aed6`)
- Modify `crates/ordo-cli/src/main.rs` (blob `c3d4e4d2af9b185b1f3a7fc9450f566eee32d5cc`)
- Create `crates/ordo-cli/src/pipeline.rs` (blob `8b46b7087026947ae1f6423f6cbeade4005e06cf`)
- Modify `crates/ordo-cli/src/trees.rs` (blob `5919931611713e15a19c7f013bd7c48199d0cb0e`)

**Step 1 — write the files**

File `crates/ordo-cli/src/approve.rs` (exact diff; save the block as `$env:TEMP\p1-t13-29.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/approve.rs b/crates/ordo-cli/src/approve.rs
index 88a32a0..e1104e8 100644
--- a/crates/ordo-cli/src/approve.rs
+++ b/crates/ordo-cli/src/approve.rs
@@ -8,7 +8,7 @@ use std::time::Instant;
 use ordo_config::check::{BlockError, check_block};
 use ordo_exec::process::sha256_hex;
 use ordo_model::ProjectConfig;
-use ordo_model::record::{PolicyOutcome, RunState, TreeKind};
+use ordo_model::record::{PolicyOutcome, RunState};
 use ordo_store::ProjectStore;
 use ordo_store::locks::ConsoleLock;
 use serde_json::{Value, json};
@@ -20,7 +20,7 @@ use crate::driver::{
 use crate::exit::{CmdResult, Exit, Fail};
 use crate::runs::{self, event, now};
 use crate::term::{self, Line, Term};
-use crate::trees::tree_kind;
+use crate::trees::{print_trees, tree_kind};
 
 /// `ordo approve [<sub-id>]`.
 pub fn approve(flag: Option<&std::path::Path>, sub: Option<&str>) -> CmdResult {
@@ -283,33 +283,7 @@ fn show(p: &Prepared, sub: &str, project: &Project) {
     if let Source::Ref { name, commit, .. } = &project.source {
         println!("definitions: {name} at {commit}");
     }
-    for t in &p.trees {
-        match t.tree {
-            TreeKind::None => println!("tree: none; only the step text is pinned"),
-            TreeKind::Git => println!(
-                "tree: {} HEAD {} policy {:?}{}{}",
-                t.workdir.as_deref().unwrap_or("?"),
-                t.head.as_deref().unwrap_or("?"),
-                t.policy.unwrap_or(PolicyOutcome::Refuse),
-                t.error
-                    .as_deref()
-                    .map(|e| format!("; {e}"))
-                    .unwrap_or_default(),
-                if t.dirty_ignore.is_empty() {
-                    String::new()
-                } else {
-                    format!("; ignoring {:?}", t.dirty_ignore)
-                },
-            ),
-        }
-    }
-    for t in p.trees.iter().filter(|t| !t.gitlinks.is_empty()) {
-        println!(
-            "gitlinks of {} (submodules are not pinned, D61): {}",
-            t.executor,
-            t.gitlinks.join(", ")
-        );
-    }
+    print_trees(&p.trees);
     let mut locks = b.locks.clone();
     locks.extend(e.locks.iter().cloned());
     println!(
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t13-29.patch"
Remove-Item "$env:TEMP\p1-t13-29.patch"
```

File `crates/ordo-cli/src/driver.rs` (exact diff; save the block as `$env:TEMP\p1-t13-30.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/driver.rs b/crates/ordo-cli/src/driver.rs
index 8668b4b..de6d527 100644
--- a/crates/ordo-cli/src/driver.rs
+++ b/crates/ordo-cli/src/driver.rs
@@ -13,13 +13,14 @@ use ordo_exec::env::{child_env, resolve_program};
 use ordo_exec::process::{Control, End, StepRun, StepSpec, run_step, sha256_hex};
 use ordo_exec::redact::{Rule, Rules};
 use ordo_exec::stream::{StepStreams, Stream};
+use ordo_gate::compare::Resolve;
 use ordo_model::project::{Executor, FileHandoff, Handoff, ReleaseMode, Target};
 use ordo_model::record::{
     Approval, ApprovalLint, Definition, DefinitionSource, ExecutorRecord, GateRecord, GateResult,
     Io, NameValue, ObligationsRecord, RunKind, RunRecord, RunState, StepOutcome, StepRecord,
     StepType, TreeRecord, Waiver, Warning,
 };
-use ordo_model::{ProjectConfig, Submission};
+use ordo_model::{GateSpec, ProjectConfig, Submission};
 use ordo_store::ProjectStore;
 use ordo_store::locks::{HeldLocks, LockError, acquire_all};
 use serde_json::{Value, json};
@@ -207,52 +208,105 @@ impl ordo_gate::compare::Resolve for NoRefs {
 }
 
 /// The step's record as it ran, gates evaluated.
-struct Ran {
-    record: StepRecord,
-    end: StepEnd,
+pub struct Ran {
+    /// The step's record (outcome and reason are set by the caller from the engine).
+    pub record: StepRecord,
+    /// How it ended, for the engine.
+    pub end: StepEnd,
+    /// The `::set` values exported to later steps.
+    #[expect(
+        dead_code,
+        reason = "read by the pipeline driver, which follows in P1a"
+    )]
+    pub exported: Vec<(String, String)>,
+    /// The gates' actual values as the step reported them, before redaction, by gate name:
+    /// later references resolve from these, never from the redacted record (section 10.4).
+    #[expect(
+        dead_code,
+        reason = "read by the pipeline driver, which follows in P1a"
+    )]
+    pub actuals: BTreeMap<String, String>,
 }
 
-fn spec_for(p: &Prepared) -> StepSpec {
+/// One run step to execute: everything comes from the in-memory approved copy.
+pub struct Job<'a> {
+    /// 1-based step number (`steps/<n>/`).
+    pub n: u32,
+    /// The stage (pipelines).
+    pub stage: Option<String>,
+    /// The step id.
+    pub id: String,
+    /// The executor's name.
+    pub name: &'a str,
+    /// The executor table.
+    pub executor: &'a Executor,
+    /// The executor's program, resolved.
+    pub program: Option<PathBuf>,
+    /// The run id.
+    pub run_id: &'a str,
+    /// The final step text.
+    pub text: String,
+    /// The step's nonce.
+    pub nonce: String,
+    /// Whether it runs in a PTY.
+    pub tty: bool,
+    /// Its timeout.
+    pub timeout: Option<std::time::Duration>,
+    /// The expected rc.
+    pub rc_expected: i32,
+    /// Contract gates.
+    pub gates: &'a [GateSpec],
+    /// Declared `sets` (pipelines); `None` for a block.
+    pub sets: Option<&'a [String]>,
+    /// The no-gates reason.
+    pub no_gates: Option<String>,
+    /// References over the run.
+    pub refs: &'a dyn Resolve,
+    /// The locks it holds.
+    pub locks: Vec<String>,
+}
+
+fn spec_for(job: &Job) -> StepSpec {
     let lookup = |k: &str| var(k);
-    let e = &p.executor;
+    let e = job.executor;
     StepSpec {
-        program: p
+        program: job
             .program
             .clone()
             .unwrap_or_else(|| PathBuf::from(&e.program)),
         args: e.args.clone(),
         handoff: e.handoff,
         file: e.file.clone(),
-        run_id: p.run_id.clone(),
-        step_n: 1,
+        run_id: job.run_id.to_owned(),
+        step_n: job.n,
         env: child_env(e.env.as_ref(), &lookup),
         cwd: e
             .workdir
             .clone()
             .filter(|_| e.argv_prefix.is_none())
             .map(PathBuf::from),
-        text: p.text.clone(),
-        timeout: p
-            .block
-            .timeout
-            .as_deref()
-            .and_then(|t| parse_duration(t).ok()),
+        text: job.text.clone(),
+        timeout: job.timeout,
     }
 }
 
-fn run_the_step(
-    p: &Prepared,
+/// Runs one step and evaluates it (spec 9, 10.2): streams redacted to `steps/<n>/`, gates with
+/// references resolved, `::set` per the step's declared `sets`.
+pub fn run_job(
+    job: &Job,
     config: &ProjectConfig,
     store: &ProjectStore,
-    locks: Vec<String>,
     term: &mut Term,
 ) -> Result<Ran, Fail> {
-    let dir = store.run_dir(&p.run_id).join("steps").join("1");
+    let dir = store
+        .run_dir(job.run_id)
+        .join("steps")
+        .join(job.n.to_string());
     let mut streams =
         StepStreams::create(&dir, redact_rules(config)?).map_err(internal("streams"))?;
-    let spec = spec_for(p);
+    let spec = spec_for(job);
     let started = now();
-    let (run, io): (StepRun, Io) = if p.block.tty {
+    let (run, io): (StepRun, Io) = if job.tty {
         let io = if cfg!(windows) {
             Io::Conpty
         } else {
@@ -269,23 +323,33 @@ fn run_the_step(
     };
     let ended = now();
     let normalised = ordo_exec::normalise::normalise(streams.stdout());
-    let parsed = ordo_gate::contract::parse(&normalised.lines, &p.nonce);
-    let eval = ordo_gate::eval::evaluate(&p.block.gates, p.block.rc, run.rc, &parsed, &NoRefs);
+    let parsed = ordo_gate::contract::parse(&normalised.lines, &job.nonce);
+    let eval = ordo_gate::eval::evaluate_step(
+        job.gates,
+        job.rc_expected,
+        run.rc,
+        &parsed,
+        job.refs,
+        job.sets,
+    );
     let mut failed = Vec::new();
     let mut gates = Vec::new();
-    for (o, spec) in eval.gates.iter().zip(&p.block.gates) {
+    for (o, spec) in eval.gates.iter().zip(job.gates) {
         let pass = o.passed();
         if !pass {
             failed.push(FailedGate {
                 name: spec.name.clone(),
-                waivable: spec.is_waivable(),
+                waivable: spec.is_waivable() && waivable_reason(o.reason),
             });
         }
         gates.push(GateRecord {
             name: spec.name.clone(),
             source: "contract".into(),
             declared: o.declared.clone(),
-            resolved: o.resolved.clone(),
+            resolved: o
+                .resolved
+                .as_ref()
+                .and_then(|r| redact_spec(r, streams.rules_mut())),
             actual: o.actual.as_deref().map(|a| streams.rules_mut().value(a)),
             result: if pass {
                 GateResult::Pass
@@ -336,37 +400,44 @@ fn run_the_step(
         });
         eprintln!("ordo: {m}");
     }
-    if let Some((code, name)) = &eval.bad_value {
+    for (code, name) in eval.bad_value.iter().chain(&eval.set_failure) {
         warnings.push(Warning {
             code: (*code).into(),
             detail: format!("::set {name}"),
         });
     }
-    let text = streams.rules_mut().value(&p.text);
+    let text = streams.rules_mut().value(&job.text);
+    let exported = eval.exported.clone();
+    let actuals = eval
+        .gates
+        .iter()
+        .zip(job.gates)
+        .filter_map(|(o, spec)| Some((spec.name.clone(), o.actual.clone()?)))
+        .collect();
     let record = StepRecord {
-        n: 1,
-        stage: None,
-        id: STEP_ID.into(),
+        n: job.n,
+        stage: job.stage.clone(),
+        id: job.id.clone(),
         step_type: StepType::Run,
-        executor: p.name.clone(),
-        handoff: p.executor.handoff,
+        executor: job.name.to_owned(),
+        handoff: job.executor.handoff,
         handoff_sha256: run.handoff_sha256.clone(),
-        handoff_encoding: match p.executor.handoff {
-            Handoff::File => p.executor.file.as_ref().map(FileHandoff::encoding),
+        handoff_encoding: match job.executor.handoff {
+            Handoff::File => job.executor.file.as_ref().map(FileHandoff::encoding),
             Handoff::Stdin => None,
         },
         io,
         text,
         started: Some(started),
         ended: Some(ended),
-        rc_expected: p.block.rc,
+        rc_expected: job.rc_expected,
         rc: run.rc,
         killed: run.killed,
         outcome: None,
         reason: None,
-        locks,
+        locks: job.locks.clone(),
         normaliser: ordo_exec::normalise::VERSION,
-        no_gates: p.block.no_gates.clone(),
+        no_gates: job.no_gates.clone(),
         gates,
         parsed: BTreeMap::new(),
         infos,
@@ -379,12 +450,149 @@ fn run_the_step(
     };
     let end = StepEnd {
         cause,
-        remote: p.executor.target == Target::Remote,
+        remote: job.executor.target == Target::Remote,
         rc_ok: eval.rc_ok,
         failed,
-        bad_value: eval.bad_value.as_ref().map(|(code, _)| *code),
+        bad_value: eval
+            .bad_value
+            .as_ref()
+            .or(eval.set_failure.as_ref())
+            .map(|(code, _)| *code),
     };
-    Ok(Ran { record, end })
+    Ok(Ran {
+        record,
+        end,
+        exported,
+        actuals,
+    })
+}
+
+/// A resolved operand as the record keeps it: every string operand through the redaction
+/// rules, like the actual value (section 10.4). `None` when it cannot be rebuilt.
+fn redact_spec(spec: &GateSpec, rules: &mut Rules) -> Option<GateSpec> {
+    fn walk(v: &mut Value, rules: &mut Rules) {
+        match v {
+            Value::String(s) => *s = rules.value(s),
+            Value::Array(items) => items.iter_mut().for_each(|i| walk(i, rules)),
+            Value::Object(map) => map.values_mut().for_each(|i| walk(i, rules)),
+            _ => {}
+        }
+    }
+    let mut value = serde_json::to_value(spec).ok()?;
+    if let Some(map) = value.as_object_mut() {
+        for (_, operand) in map.iter_mut().filter(|(k, _)| k.as_str() != "name") {
+            walk(operand, rules);
+        }
+    }
+    serde_json::from_value(value).ok()
+}
+
+/// The record of a step that ended before anything was spawned (`cause`: the step-started
+/// event could not be written, or the text could not be filled): its text redacted, no
+/// process fields filled in.
+pub fn unspawned(
+    job: &Job,
+    config: &ProjectConfig,
+    cause: Cause,
+    detail: &str,
+) -> Result<Ran, Fail> {
+    let mut rules = redact_rules(config)?;
+    let record = StepRecord {
+        n: job.n,
+        stage: job.stage.clone(),
+        id: job.id.clone(),
+        step_type: StepType::Run,
+        executor: job.name.to_owned(),
+        handoff: job.executor.handoff,
+        handoff_sha256: None,
+        handoff_encoding: None,
+        io: Io::Pipe,
+        text: rules.value(&job.text),
+        started: None,
+        ended: None,
+        rc_expected: job.rc_expected,
+        rc: None,
+        killed: false,
+        outcome: None,
+        reason: None,
+        locks: Vec::new(),
+        normaliser: ordo_exec::normalise::VERSION,
+        no_gates: job.no_gates.clone(),
+        gates: Vec::new(),
+        parsed: BTreeMap::new(),
+        infos: Vec::new(),
+        vars: Vec::new(),
+        warnings: vec![Warning {
+            code: cause_code(cause).into(),
+            detail: rules.value(detail),
+        }],
+        redactions: rules.counts().clone(),
+        lossy_chars: 0,
+        artifacts: Vec::new(),
+        output: Default::default(),
+    };
+    eprintln!("ordo: step {}: {}: {detail}", job.id, cause_code(cause));
+    Ok(Ran {
+        record,
+        end: StepEnd {
+            cause,
+            remote: job.executor.target == Target::Remote,
+            rc_ok: false,
+            failed: Vec::new(),
+            bad_value: None,
+        },
+        exported: Vec::new(),
+        actuals: BTreeMap::new(),
+    })
+}
+
+/// D41: only failures where a value was present are offered for a waiver.
+fn waivable_reason(reason: Option<ordo_gate::compare::Reason>) -> bool {
+    use ordo_gate::compare::Reason;
+    matches!(
+        reason,
+        Some(Reason::Mismatch | Reason::NotAnInt | Reason::NotATime)
+    )
+}
+
+fn block_job<'a>(
+    p: &'a Prepared,
+    locks: Vec<String>,
+    refs: &'a dyn Resolve,
+) -> Result<Job<'a>, Fail> {
+    Ok(Job {
+        n: 1,
+        stage: None,
+        id: STEP_ID.into(),
+        name: &p.name,
+        executor: &p.executor,
+        program: p.program.clone(),
+        run_id: &p.run_id,
+        text: p.text.clone(),
+        nonce: p.nonce.clone(),
+        tty: p.block.tty,
+        timeout: step_timeout(p.block.timeout.as_deref())?,
+        rc_expected: p.block.rc,
+        gates: &p.block.gates,
+        sets: None,
+        no_gates: p.block.no_gates.clone(),
+        refs,
+        locks,
+    })
+}
+
+/// A step's timeout. One that does not parse is an internal error, never "no timeout" (the
+/// load checks refuse it first).
+pub fn step_timeout(text: Option<&str>) -> Result<Option<std::time::Duration>, Fail> {
+    text.map(|t| {
+        parse_duration(t).map_err(|e| {
+            Fail::new(
+                Exit::Internal,
+                format!("timeout {t:?} does not parse at run time: {e}"),
+            )
+        })
+    })
+    .transpose()
 }
 
 fn cause_code(c: Cause) -> &'static str {
@@ -501,8 +709,12 @@ pub fn execute(
                 Some(Input::TreesChecked { changed })
             }
             Action::StartStep => {
-                let _ = journal("step-started", json!({ "n": 1 }));
-                let r = run_the_step(&p, config, store, locks.clone(), term)?;
+                let job = block_job(&p, locks.clone(), &NoRefs)?;
+                // The event is written before the spawn; without it nothing is spawned (12.1).
+                let r = match journal("step-started", json!({ "n": 1 })) {
+                    Ok(()) => run_job(&job, config, store, term)?,
+                    Err(e) => unspawned(&job, config, Cause::Journal, &e.to_string())?,
+                };
                 let end = r.end.clone();
                 print_gates(&r.record);
                 ran = Some(r);
@@ -736,4 +948,42 @@ mod tests {
             fail.message
         );
     }
+
+    #[test]
+    fn a_timeout_that_does_not_parse_is_an_internal_error_never_none() {
+        assert_eq!(
+            super::step_timeout(Some("90s")).ok().flatten(),
+            Some(std::time::Duration::from_secs(90))
+        );
+        assert_eq!(super::step_timeout(None).ok().flatten(), None);
+        let Err(fail) = super::step_timeout(Some("soon")) else {
+            panic!("an unparsable timeout became a duration or none");
+        };
+        assert_eq!(fail.exit, Exit::Internal);
+    }
+
+    #[test]
+    fn a_resolved_operand_is_redacted_but_the_gate_name_is_not() {
+        let rule =
+            ordo_exec::redact::Rule::new("tok", "tok-[a-z]+").unwrap_or_else(|e| panic!("{e}"));
+        let mut rules = ordo_exec::redact::Rules::new(vec![rule]);
+        let spec: ordo_model::gate::GateSpec =
+            serde_json::from_str(r#"{"name":"tok-name","eq":"tok-abc","ne":"tok-x"}"#)
+                .unwrap_or_else(|e| panic!("{e}"));
+        let Some(out) = super::redact_spec(&spec, &mut rules) else {
+            panic!("the spec was not rebuilt");
+        };
+        assert_eq!(out.name, "tok-name");
+        assert_eq!(out.eq.as_deref(), Some("[REDACTED:tok]"));
+        assert!(
+            !serde_json::to_string(&out)
+                .unwrap_or_default()
+                .contains("tok-abc")
+        );
+        assert!(
+            !serde_json::to_string(&out)
+                .unwrap_or_default()
+                .contains("tok-x")
+        );
+    }
 }
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t13-30.patch"
Remove-Item "$env:TEMP\p1-t13-30.patch"
```

File `crates/ordo-cli/src/main.rs` (exact diff; save the block as `$env:TEMP\p1-t13-31.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/main.rs b/crates/ordo-cli/src/main.rs
index d349287..c3d4e4d 100644
--- a/crates/ordo-cli/src/main.rs
+++ b/crates/ordo-cli/src/main.rs
@@ -6,6 +6,7 @@ mod approve;
 mod ctx;
 mod driver;
 mod exit;
+mod pipeline;
 mod read;
 mod runs;
 mod term;
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t13-31.patch"
Remove-Item "$env:TEMP\p1-t13-31.patch"
```

File `crates/ordo-cli/src/pipeline.rs` (full contents):

```rust
//! Pipeline runs before execution (spec 11.1; D28, D29, D31): the approval document of a
//! pipeline with its inputs, the line-mode view of it, and the approve-step document. Everything
//! the run executes is prepared here, in memory, before the human approves: the step texts are
//! templates whose only open lines are the nonce and the `::set` values of earlier steps (D28).
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the operator client uses it from P1-T14")
)]
#![cfg_attr(test, allow(dead_code))]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ordo_config::check::lints;
use ordo_config::display::{lock_names, render};
use ordo_config::pipeline::script_text;
use ordo_exec::env::resolve_program;
use ordo_exec::process::sha256_hex;
use ordo_exec::template::Template;
use ordo_model::pipeline::{ApproveStep, FinallyWhen, Pipeline, RunStep, Step};
use ordo_model::project::{Executor, ReleaseMode};
use ordo_model::record::{ApprovalLint, PolicyOutcome, StepRecord, TreeRecord};
use ordo_store::ProjectStore;
use serde_json::{Value, json};

use crate::ctx::{Project, Source, var};
use crate::driver::internal;
use crate::exit::{Exit, Fail};
use crate::runs;
use crate::trees::{Trees, print_trees, tree_kind};

/// Why a pipeline run is refused before approval: the run ends `rejected` with `reason`.
#[derive(Debug)]
pub struct Refused {
    /// The exit code.
    pub exit: Exit,
    /// The run's reason code (`invalid`, `policy-<kind>`).
    pub reason: String,
    /// What to tell the human.
    pub message: String,
}

impl Refused {
    fn invalid(message: impl Into<String>) -> Refused {
        Refused {
            exit: Exit::Invalid,
            reason: runs::INVALID.to_owned(),
            message: message.into(),
        }
    }

    fn policy(kind: &str, message: impl Into<String>) -> Refused {
        Refused {
            exit: Exit::Policy,
            reason: format!("{}{kind}", runs::POLICY_PREFIX),
            message: message.into(),
        }
    }
}

impl From<Fail> for Refused {
    fn from(f: Fail) -> Refused {
        let reason = match f.exit {
            Exit::Policy => format!("{}refused", runs::POLICY_PREFIX),
            _ => runs::INVALID.to_owned(),
        };
        Refused {
            exit: f.exit,
            reason,
            message: f.message,
        }
    }
}

/// Where the run comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// `ordo start` in the operator's terminal.
    Start,
    /// A start request an agent queued (section 7.4).
    Request {
        /// The queue entry.
        sub: String,
        /// The sha256 of the request as queued.
        sha256: String,
        /// Its context.
        context: Option<String>,
        /// Who submitted it, as claimed.
        submitted_by: Option<String>,
    },
}

/// An executor as the run uses it.
pub struct ExecPrep {
    /// The executor table as loaded.
    pub executor: Executor,
    /// Its program, resolved on PATH.
    pub program: Option<PathBuf>,
    /// The sha256 of the table.
    pub snapshot_sha256: String,
    table: Value,
}

/// A run step, prepared.
pub struct RunPrep {
    /// The step as defined.
    pub step: RunStep,
    /// The step text with its open lines (D28).
    pub template: Template,
    /// The step text as approved: the template with its placeholder comments.
    pub text: String,
    /// The step's own lock names, rendered (step locks; executor locks are added at run time).
    pub locks: Vec<String>,
    /// Lint findings on the script.
    pub lints: Vec<ApprovalLint>,
}

/// What a prepared step is.
pub enum Kind {
    /// A run step.
    Run(Box<RunPrep>),
    /// An approve step.
    Approve(ApproveStep),
}

/// A step of the run, in run order: main steps, then finally steps.
pub struct PStep {
    /// `steps/<n>/`, 1-based, continuing into finally steps.
    pub n: u32,
    /// The stage, for main steps.
    pub stage: Option<String>,
    /// The step id.
    pub id: String,
    /// Finally steps: when they run.
    pub finally: Option<FinallyWhen>,
    /// The step.
    pub kind: Kind,
}

impl PStep {
    /// The run step, if it is one.
    pub fn run(&self) -> Option<&RunPrep> {
        match &self.kind {
            Kind::Run(r) => Some(r),
            Kind::Approve(_) => None,
        }
    }
}

/// Everything the approval view shows and the run uses, in memory.
pub struct PPrepared {
    /// The pipeline as loaded.
    pub pipeline: Pipeline,
    /// The pipeline file, relative to the definitions tree.
    pub path: String,
    /// The run id.
    pub run_id: String,
    /// The title, rendered.
    pub title: String,
    /// The input values, rendered, by name.
    pub inputs: BTreeMap<String, String>,
    /// The inputs the agent fixed in its request (D35).
    pub fixed: BTreeSet<String>,
    /// The pipeline-level locks, rendered.
    pub run_locks: Vec<String>,
    /// Main steps, then finally steps.
    pub steps: Vec<PStep>,
    /// How many of `steps` are main steps.
    pub main: usize,
    /// Executors by name.
    pub executors: BTreeMap<String, ExecPrep>,
    /// Lint findings, every step's, prefixed with the step id.
    pub lints: Vec<ApprovalLint>,
    /// The trees as checked at approval.
    pub trees: Vec<TreeRecord>,
    /// The trees, for the re-checks.
    pub checked: Trees,
    /// The definitions commit, with a ref (D31).
    pub commit: Option<String>,
    /// Whether output needs a release before the agent reads it.
    pub release_required: bool,
    /// Where the run comes from.
    pub origin: Origin,
    /// The approval document's sha256.
    pub doc_sha256: String,
}

/// The `(step, name)` pairs a step receives (D28): the declared `sets` of the main run steps
/// before it, in run order; a finally step receives those of every main run step.
pub fn slots_for(main: &[&Step], before: usize) -> Vec<(String, String)> {
    main.iter()
        .take(before)
        .filter_map(|s| s.as_run())
        .flat_map(|r| r.sets.iter().map(|n| (r.id.clone(), n.clone())))
        .collect()
}

fn exec_prep(name: &str, project: &Project) -> Result<ExecPrep, Refused> {
    let executor = project
        .config
        .executors
        .get(name)
        .cloned()
        .ok_or_else(|| Refused::invalid(format!("executor {name} is not defined")))?;
    let program = resolve_program(
        &executor.program,
        var("PATH").as_deref(),
        var("PATHEXT").as_deref(),
    );
    let table = serde_json::to_value(&executor).map_err(|e| Refused {
        exit: Exit::Internal,
        reason: runs::INVALID.to_owned(),
        message: e.to_string(),
    })?;
    let snapshot_sha256 = sha256_hex(table.to_string().as_bytes());
    Ok(ExecPrep {
        executor,
        program,
        snapshot_sha256,
        table,
    })
}

fn allowed_locks(config: &ordo_model::ProjectConfig) -> &[String] {
    config
        .resources
        .as_ref()
        .map(|r| r.allowed.as_slice())
        .unwrap_or_default()
}

struct Ctx<'a> {
    project: &'a Project,
    run_id: &'a str,
    inputs: &'a BTreeMap<String, String>,
}

fn run_prep(
    c: &Ctx,
    step: &RunStep,
    executor: &Executor,
    slots: &[(String, String)],
) -> Result<RunPrep, Refused> {
    let script = script_text(step, &c.project.defs.scripts);
    let values = ordo_exec::preamble::Values {
        run_id: c.run_id.to_owned(),
        step_id: step.id.clone(),
        nonce: String::new(),
        artifacts: None,
        artifact_paths: Vec::new(),
        inputs: c
            .inputs
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        vars: Vec::new(),
    };
    let template = Template::new(
        executor.dialect,
        &values,
        slots,
        executor.init.as_deref(),
        script,
    )
    .map_err(|e| Refused::invalid(format!("step {}: {e}", step.id)))?;
    let text = template.static_text();
    let allowed = allowed_locks(&c.project.config);
    let locks = lock_names(&step.locks, c.inputs, c.run_id, allowed)
        .map_err(|e| Refused::invalid(format!("step {}: {e}", step.id)))?;
    let lints = lints(&c.project.config, script)
        .into_iter()
        .map(|mut l| {
            l.message = format!("{}: {}", step.id, l.message);
            l
        })
        .collect();
    Ok(RunPrep {
        step: step.clone(),
        template,
        text,
        locks,
        lints,
    })
}

/// Builds the approval document of a pipeline run with every input given: the step texts,
/// the tree checks with HEAD equality (D31), the lints and the document hash. A refusal says
/// how the run ends (`invalid`, exit 10; `policy-<kind>`, exit 11).
pub fn prepare(
    project: &Project,
    store: &ProjectStore,
    id: &str,
    inputs: BTreeMap<String, String>,
    fixed: BTreeSet<String>,
    origin: Origin,
) -> Result<PPrepared, Refused> {
    let loaded = project
        .defs
        .pipelines
        .get(id)
        .ok_or_else(|| Refused::invalid(format!("pipeline {id} is not defined")))?;
    let pipeline = loaded.pipeline.clone();
    let missing = ordo_config::inputs::missing(&pipeline, &inputs);
    if !missing.is_empty() {
        return Err(Refused::invalid(format!(
            "no value for input(s): {}",
            missing.join(", ")
        )));
    }
    let suffix =
        ordo_store::files::random_hex(2).map_err(|e| Refused::from(internal("random")(e)))?;
    let run_id = ordo_store::files::new_id('r', jiff::Timestamp::now(), &suffix);
    let c = Ctx {
        project,
        run_id: &run_id,
        inputs: &inputs,
    };
    let title = render(&pipeline.title, &inputs, &run_id).map_err(Refused::invalid)?;
    let allowed = allowed_locks(&project.config);
    let run_locks = lock_names(&pipeline.locks, &inputs, &run_id, allowed)
        .map_err(|e| Refused::invalid(format!("locks: {e}")))?;
    let main: Vec<(&str, &Step)> = pipeline
        .stages
        .iter()
        .flat_map(|s| s.steps.iter().map(move |st| (s.id.as_str(), st)))
        .collect();
    let main_steps: Vec<&Step> = main.iter().map(|(_, s)| *s).collect();
    let main_count = main.len();
    let mut executors = BTreeMap::new();
    let mut order = Vec::new();
    let mut steps = Vec::new();
    let all = main
        .iter()
        .map(|(stage, s)| (Some(*stage), *s))
        .chain(pipeline.finally.iter().map(|s| (None, s)));
    for (i, (stage, step)) in all.enumerate() {
        let n = u32::try_from(i + 1).unwrap_or(u32::MAX);
        let before = if stage.is_some() { i } else { main.len() };
        let (kind, finally) = match step {
            Step::Approve(a) => (Kind::Approve(a.clone()), None),
            Step::Run(r) => {
                if !executors.contains_key(&r.executor) {
                    executors.insert(r.executor.clone(), exec_prep(&r.executor, project)?);
                    order.push(r.executor.clone());
                }
                let e = &executors[&r.executor].executor;
                let prep = run_prep(&c, r, e, &slots_for(&main_steps, before))?;
                (Kind::Run(Box::new(prep)), r.when)
            }
        };
        steps.push(PStep {
            n,
            stage: stage.map(str::to_owned),
            id: step.id().to_owned(),
            finally,
            kind,
        });
    }
    let config = &project.config;
    let checked = Trees::check(&order, config, store, &config.policy.definitions)?;
    let trees = checked.records();
    if let Some(tree) = trees
        .iter()
        .find(|t| t.policy == Some(PolicyOutcome::Refuse))
    {
        let kind = tree_kind(tree);
        return Err(Refused::policy(
            kind,
            format!(
                "executor {}: refused by policy.definitions: {kind}",
                tree.executor
            ),
        ));
    }
    let commit = match &project.source {
        Source::Ref { commit, .. } => Some(commit.clone()),
        Source::Worktree => None,
    };
    if let Some(message) = commit.as_deref().and_then(|c| checked.head_mismatch(c)) {
        return Err(Refused::policy("head", message));
    }
    let lints = steps
        .iter()
        .filter_map(PStep::run)
        .flat_map(|r| r.lints.iter().cloned())
        .collect();
    let release_required =
        pipeline.release.unwrap_or(config.policy.release.default) == ReleaseMode::Required;
    let mut p = PPrepared {
        pipeline,
        path: loaded.path.clone(),
        run_id,
        title,
        inputs,
        fixed,
        run_locks,
        steps,
        main: main_count,
        executors,
        lints,
        trees,
        checked,
        commit,
        release_required,
        origin,
        doc_sha256: String::new(),
    };
    p.doc_sha256 = sha256_hex(document(&p, project).to_string().as_bytes());
    Ok(p)
}

/// The approval document (spec 11.1): canonical JSON; its sha256 is what the human types.
pub fn document(p: &PPrepared, project: &Project) -> Value {
    let definitions = match &project.source {
        Source::Worktree => json!({ "source": "worktree" }),
        Source::Ref {
            name,
            commit,
            blobs,
        } => json!({ "source": "ref", "ref": name, "commit": commit, "blobs": blobs }),
    };
    let request = match &p.origin {
        Origin::Start => Value::Null,
        Origin::Request {
            sub,
            sha256,
            context,
            submitted_by,
        } => json!({ "submission": sub, "sha256": sha256, "context": context,
                     "submitted_by": submitted_by }),
    };
    let executors: BTreeMap<&String, Value> = p
        .executors
        .iter()
        .map(|(name, e)| {
            (
                name,
                json!({ "table": e.table, "snapshot_sha256": e.snapshot_sha256,
                        "verified": false, "program": e.program }),
            )
        })
        .collect();
    let steps: Vec<Value> = p.steps.iter().map(step_json).collect();
    json!({
        "kind": "pipeline",
        "run": p.run_id,
        "pipeline": p.pipeline.id,
        "path": p.path,
        "definitions": definitions,
        "title": p.title,
        "inputs": p.inputs,
        "fixed": p.fixed,
        "request": request,
        "locks": p.run_locks,
        "executors": executors,
        "steps": steps,
        "lints": p.lints,
        "trees": p.trees,
        "release_required": p.release_required,
    })
}

fn step_json(s: &PStep) -> Value {
    match &s.kind {
        Kind::Approve(a) => json!({ "n": s.n, "stage": s.stage, "id": s.id, "type": "approve",
                                    "show": a.show }),
        Kind::Run(r) => json!({ "n": s.n, "stage": s.stage, "id": s.id, "type": "run",
                                "finally": s.finally, "step": r.step, "step_text": r.text,
                                "locks": r.locks }),
    }
}

/// Prints the approval view of a pipeline run (spec 11.1): everything the document holds, in
/// readable form, ending with the document sha256.
pub fn show(p: &PPrepared, project: &Project) {
    let rule = "-".repeat(72);
    println!("{rule}\n{}: {}", p.pipeline.id, p.title);
    println!("pipeline file: {}", p.path);
    match &project.source {
        Source::Ref { name, commit, .. } => println!("definitions: {name} at {commit}"),
        Source::Worktree => println!("definitions: the working tree (no ref)"),
    }
    if let Origin::Request {
        sub,
        context,
        submitted_by,
        ..
    } = &p.origin
    {
        println!("request: {sub}");
        if let Some(c) = context {
            println!("context: {c}");
        }
        if let Some(by) = submitted_by {
            println!("submitted by: {by}");
        }
    }
    for (name, value) in &p.inputs {
        let fixed = if p.fixed.contains(name) {
            "  (fixed by the request)"
        } else {
            ""
        };
        println!("input {name} = {value:?}{fixed}");
    }
    for (name, e) in &p.executors {
        let program = e.program.as_ref().map_or_else(
            || "DOES NOT RESOLVE".to_owned(),
            |x| x.display().to_string(),
        );
        let x = &e.executor;
        println!(
            "executor: {name} ({:?}, {:?}, {:?}, {:?} hand-off) program {program}; unverified (the check arrives in P1b)",
            x.dialect, x.os, x.target, x.handoff
        );
    }
    print_trees(&p.trees);
    println!(
        "run locks: {}",
        if p.run_locks.is_empty() {
            "none".into()
        } else {
            p.run_locks.join(", ")
        }
    );
    for s in &p.steps {
        show_step(s, p, &rule);
    }
    for l in &p.lints {
        let at = l
            .line
            .map(|n| format!(" (script line {n})"))
            .unwrap_or_default();
        println!("LINT {}: {}{at}", l.severity.to_uppercase(), l.message);
    }
    println!(
        "release: {}",
        if p.release_required {
            "required before the agent reads output"
        } else {
            "none"
        }
    );
    println!("{rule}\ndocument sha256: {}", p.doc_sha256);
}

fn show_step(s: &PStep, p: &PPrepared, rule: &str) {
    let place = match (&s.stage, s.finally) {
        (Some(stage), _) => format!("stage {stage}"),
        (None, Some(FinallyWhen::Always)) => "finally, always".to_owned(),
        (None, _) => "finally, offered after a failure or cancel".to_owned(),
    };
    let r = match &s.kind {
        Kind::Approve(a) => {
            println!(
                "{rule}\nstep {} {} ({place}): approve; shows {:?}",
                s.n, s.id, a.show
            );
            return;
        }
        Kind::Run(r) => r,
    };
    let st = &r.step;
    let mut locks = r.locks.clone();
    if let Some(e) = p.executors.get(&st.executor) {
        locks.extend(e.executor.locks.iter().cloned());
    }
    println!(
        "{rule}\nstep {} {} ({place}): run on {}{}; timeout {}; rc expected {}",
        s.n,
        s.id,
        st.executor,
        if st.tty { ", tty" } else { "" },
        st.timeout.as_deref().unwrap_or("none"),
        st.rc
    );
    if !locks.is_empty() {
        println!("step locks: {}", locks.join(", "));
    }
    if !st.sets.is_empty() {
        println!("sets: {}", st.sets.join(", "));
    }
    for g in &st.gates {
        let spec = serde_json::to_string(g).unwrap_or_default();
        let waivable = if g.is_waivable() { "  (waivable)" } else { "" };
        println!("gate: {spec}{waivable}");
    }
    if let Some(n) = &st.no_gates {
        println!("no gates: {n}");
    }
    println!("step text:\n{rule}");
    print!("{}", r.text);
}

/// The approve-step document (D29): canonical JSON of the run id, the step id, the run's
/// approval-document sha256 and the items `show` names, from the records of earlier steps.
/// `output(n)` gives a step's stored `out.raw`; it is re-hashed first, and when it no longer
/// matches the record or cannot be read the item carries `changed` instead of text.
pub fn step_document(
    run_id: &str,
    step: &ApproveStep,
    doc_sha256: &str,
    records: &[StepRecord],
    output: &dyn Fn(u32) -> Option<Vec<u8>>,
) -> Value {
    let mut items = Vec::new();
    for item in &step.show {
        let Some((id, what)) = item.rsplit_once('.') else {
            continue;
        };
        let Some(r) = records.iter().find(|r| r.id == id) else {
            items.push(json!({ "item": item, "missing": "the step did not run" }));
            continue;
        };
        let value = match what {
            "gates" => json!(
                r.gates
                    .iter()
                    .map(|g| json!({ "name": g.name, "resolved": g.resolved,
                                     "actual": g.actual, "result": g.result }))
                    .collect::<Vec<_>>()
            ),
            "infos" => json!(r.infos),
            "output" => {
                let bytes = output(r.n).filter(|b| sha256_hex(b) == r.output.out.sha256);
                let Some(bytes) = bytes else {
                    items.push(json!({ "item": item, "changed": OUTPUT_CHANGED }));
                    continue;
                };
                let normalised = ordo_exec::normalise::normalise(&bytes);
                json!({ "text": normalised.lines.join("\n"), "sha256": r.output.out.sha256 })
            }
            _ => Value::Null,
        };
        items.push(json!({ "item": item, "value": value }));
    }
    json!({ "run": run_id, "step": step.id, "run_sha256": doc_sha256, "show": items })
}

/// What an approve-step document says of an output that no longer matches its record (D29).
pub const OUTPUT_CHANGED: &str = "output changed or unreadable since the step ran";

/// Whether an approve-step document has an item whose stored output changed: then there is no
/// hash to type, only decline or cancel.
pub fn output_changed(doc: &Value) -> bool {
    doc["show"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i.get("changed").is_some())
}

/// Prints an approve-step document for the operator (who sees everything, D29) and returns
/// its sha256.
pub fn show_step_document(doc: &Value) -> String {
    let rule = "-".repeat(72);
    println!(
        "{rule}\napprove step {}",
        doc["step"].as_str().unwrap_or_default()
    );
    for item in doc["show"].as_array().into_iter().flatten() {
        let name = item["item"].as_str().unwrap_or_default();
        if let Some(m) = item["missing"].as_str().or(item["changed"].as_str()) {
            println!("{name}: {m}");
            continue;
        }
        let value = &item["value"];
        if let Some(text) = value["text"].as_str() {
            println!(
                "{name} (sha256 {}):\n{text}",
                value["sha256"].as_str().unwrap_or_default()
            );
            continue;
        }
        println!("{name}: {value}");
    }
    let sha = sha256_hex(doc.to_string().as_bytes());
    println!("{rule}\nstep document sha256: {sha}");
    sha
}

/// The stored `out.raw` of step `n` of `run`.
pub fn stored_output(store: &ProjectStore, run: &str) -> impl Fn(u32) -> Option<Vec<u8>> {
    let dir = store.run_dir(run).join("steps");
    move |n| std::fs::read(dir.join(n.to_string()).join("out.raw")).ok()
}

#[cfg(test)]
mod tests {
    use ordo_model::pipeline::{ApproveStep, Step};
    use ordo_model::record::StepRecord;

    use super::{slots_for, step_document};

    fn run_step(id: &str, sets: &[&str]) -> Step {
        let value = serde_json::json!({
            "id": id, "executor": "x", "script": "true", "no_gates": "n", "sets": sets,
        });
        let step: ordo_model::pipeline::RunStep =
            serde_json::from_value(value).unwrap_or_else(|e| panic!("{e}"));
        Step::Run(Box::new(step))
    }

    #[test]
    fn a_step_receives_the_sets_of_earlier_main_steps_only() {
        let a = run_step("a", &["x", "y"]);
        let gate = Step::Approve(ApproveStep {
            id: "ok".into(),
            show: Vec::new(),
        });
        let b = run_step("b", &["z"]);
        let main = vec![&a, &gate, &b];
        assert!(slots_for(&main, 0).is_empty());
        let pair = |s: &str, n: &str| (s.to_owned(), n.to_owned());
        assert_eq!(slots_for(&main, 2), vec![pair("a", "x"), pair("a", "y")]);
        assert_eq!(
            slots_for(&main, 3),
            vec![pair("a", "x"), pair("a", "y"), pair("b", "z")]
        );
    }

    const OUT: &[u8] = b"one\r\ntwo\n";

    fn record(id: &str, n: u32) -> StepRecord {
        let out = ordo_exec::process::sha256_hex(OUT);
        let text = format!(
            r#"{{"n":{n},"stage":null,"id":"{id}","type":"run","executor":"x","handoff":"stdin","handoff_sha256":null,"handoff_encoding":null,"io":"pipe","text":"","started":null,"ended":null,"rc_expected":0,"rc":0,"killed":false,"outcome":"passed","reason":null,"locks":[],"normaliser":1,"no_gates":null,"gates":[],"parsed":{{}},"infos":[{{"name":"count","value":"3"}}],"vars":[],"warnings":[],"redactions":{{}},"lossy_chars":0,"artifacts":[],"output":{{"out":{{"bytes":9,"lines":2,"sha256":"{out}"}},"err":{{"bytes":0,"lines":0,"sha256":""}}}}}}"#
        );
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn the_approve_step_document_holds_what_show_names_d29() {
        let step = ApproveStep {
            id: "ok".into(),
            show: vec![
                "plan.output".into(),
                "plan.infos".into(),
                "gone.gates".into(),
            ],
        };
        let records = vec![record("plan", 1)];
        let output = |n: u32| {
            assert_eq!(n, 1);
            Some(OUT.to_vec())
        };
        let doc = step_document("r-1", &step, "f00d", &records, &output);
        assert!(!super::output_changed(&doc));
        assert_eq!(doc["run"], "r-1");
        assert_eq!(doc["step"], "ok");
        assert_eq!(doc["run_sha256"], "f00d");
        assert_eq!(doc["show"][0]["value"]["text"], "one\ntwo");
        assert_eq!(
            doc["show"][0]["value"]["sha256"],
            ordo_exec::process::sha256_hex(OUT)
        );
        assert_eq!(doc["show"][1]["value"][0]["value"], "3");
        assert_eq!(doc["show"][2]["missing"], "the step did not run");
        let again = step_document("r-1", &step, "f00d", &records, &output);
        assert_eq!(doc.to_string(), again.to_string());
        for changed in [Some(b"one\n".to_vec()), None] {
            let doc = step_document("r-1", &step, "f00d", &records, &|_| changed.clone());
            assert_eq!(doc["show"][0]["changed"], super::OUTPUT_CHANGED);
            assert!(doc["show"][0].get("value").is_none());
            assert!(super::output_changed(&doc));
        }
    }
}
```

File `crates/ordo-cli/src/trees.rs` (exact diff; save the block as `$env:TEMP\p1-t13-32.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/trees.rs b/crates/ordo-cli/src/trees.rs
index 5b512a6..5919931 100644
--- a/crates/ordo-cli/src/trees.rs
+++ b/crates/ordo-cli/src/trees.rs
@@ -7,7 +7,7 @@ use ordo_exec::env::{child_env, os_minimum, resolve_program};
 use ordo_exec::git::{Git, Global, Place, native};
 use ordo_model::ProjectConfig;
 use ordo_model::project::{Executor, TreePolicy};
-use ordo_model::record::{TreeKind, TreeRecord};
+use ordo_model::record::{PolicyOutcome, TreeKind, TreeRecord};
 use ordo_store::ProjectStore;
 
 use crate::ctx::var;
@@ -139,6 +139,38 @@ struct Involved {
     probe: Option<Probe>,
 }
 
+/// Prints the approval view's lines for checked trees: HEAD, policy, errors, ignored globs and
+/// gitlinks (D61).
+pub fn print_trees(trees: &[TreeRecord]) {
+    for t in trees {
+        match t.tree {
+            TreeKind::None => println!("tree: none; only the step text is pinned"),
+            TreeKind::Git => println!(
+                "tree: {} HEAD {} policy {:?}{}{}",
+                t.workdir.as_deref().unwrap_or("?"),
+                t.head.as_deref().unwrap_or("?"),
+                t.policy.unwrap_or(PolicyOutcome::Refuse),
+                t.error
+                    .as_deref()
+                    .map(|e| format!("; {e}"))
+                    .unwrap_or_default(),
+                if t.dirty_ignore.is_empty() {
+                    String::new()
+                } else {
+                    format!("; ignoring {:?}", t.dirty_ignore)
+                },
+            ),
+        }
+    }
+    for t in trees.iter().filter(|t| !t.gitlinks.is_empty()) {
+        println!(
+            "gitlinks of {} (submodules are not pinned, D61): {}",
+            t.executor,
+            t.gitlinks.join(", ")
+        );
+    }
+}
+
 /// The trees of a run, as checked at approval.
 pub struct Trees {
     involved: Vec<Involved>,
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t13-32.patch"
Remove-Item "$env:TEMP\p1-t13-32.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 66 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/approve.rs' 'crates/ordo-cli/src/driver.rs' 'crates/ordo-cli/src/main.rs' 'crates/ordo-cli/src/pipeline.rs' 'crates/ordo-cli/src/trees.rs'
  git commit -q -m 'P1-T13: approval documents and the line-mode view'
  "committed P1-T13"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T13
```

### P1-T14: the operator client runs pipelines

**Goal:** The operator client runs pipelines: `ordo start`, queued start requests, the pipeline driver, and the review fixes F1-F4, F7, D66 and the changed-output prompt.

**Files**

- Modify `crates/ordo-cli/src/approve.rs` (blob `79fd01a90c3e4285677d0cb570c8b97ea184a353`)
- Modify `crates/ordo-cli/src/ctx.rs` (blob `8e8554e12ad731e3175ae0a6110c632466610e2d`)
- Modify `crates/ordo-cli/src/driver.rs` (blob `bb13f99195f93db62a5ade43da3e154948df9f97`)
- Modify `crates/ordo-cli/src/main.rs` (blob `422d1a50f85a235f33c921bee1bd4aa1f06a1705`)
- Modify `crates/ordo-cli/src/pipeline.rs` (blob `04168f3943e524d111dfc6fcbd1b42957486d406`)
- Create `crates/ordo-cli/src/prun.rs` (blob `f32109ca58ec0ab0ff35576056e2a3041eba5bc8`)
- Modify `crates/ordo-cli/src/runs.rs` (blob `738a872f396c8af645b295cbacf63bdbed85b18f`)
- Modify `crates/ordo-cli/src/trees.rs` (blob `6a47f805504d11cdd1447fc9ddf22bfb65f8ff96`)
- Create `crates/ordo-cli/tests/pipeline.rs` (blob `8ae5619032e5d35b3e557390afa8e2bc2b85f8ac`)

The pipeline tests drive the real binary through a pseudo-terminal, including a redaction rule over a referenced gate
value, a NUL `::set` value reaching a finally step, an output changed before its approve step, a cancel during the
finally phase, and a journal that cannot be written.

**Step 1 — write the files**

File `crates/ordo-cli/src/approve.rs` (exact diff; save the block as `$env:TEMP\p1-t14-33.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/approve.rs b/crates/ordo-cli/src/approve.rs
index e1104e8..79fd01a 100644
--- a/crates/ordo-cli/src/approve.rs
+++ b/crates/ordo-cli/src/approve.rs
@@ -13,21 +13,39 @@ use ordo_store::ProjectStore;
 use ordo_store::locks::ConsoleLock;
 use serde_json::{Value, json};
 
+use std::collections::{BTreeMap, BTreeSet};
+
+use ordo_config::inputs::{check_given, discover, parse_pair, validate};
+use ordo_model::pipeline::{InputType, InputValue, Pipeline};
+
 use crate::ctx::{self, Project, Source};
 use crate::driver::{
     Prepared, created_fields, execute, internal, prepare, print_gates, redact_rules,
 };
 use crate::exit::{CmdResult, Exit, Fail};
+use crate::pipeline::{self, Origin};
+use crate::prun;
 use crate::runs::{self, event, now};
 use crate::term::{self, Line, Term};
 use crate::trees::{print_trees, tree_kind};
 
-/// `ordo approve [<sub-id>]`.
-pub fn approve(flag: Option<&std::path::Path>, sub: Option<&str>) -> CmdResult {
+/// The operator client's session: the project, the store, `console.lock`, the outer job's
+/// result (D27) and the terminal, after crash recovery.
+struct Session {
+    project: Project,
+    store: ProjectStore,
+    _console: ConsoleLock,
+    outer: Result<(), String>,
+    term: Term,
+}
+
+fn session(flag: Option<&std::path::Path>, what: &str) -> Result<Session, Fail> {
     if term::agent_context() {
         return Err(Fail::new(
             Exit::AgentContext,
-            "approve is an operator command: run it in your own terminal (not through an agent)",
+            format!(
+                "{what} is an operator command: run it in your own terminal (not through an agent)"
+            ),
         ));
     }
     let project = ctx::load_project(flag)?;
@@ -39,7 +57,7 @@ pub fn approve(flag: Option<&std::path::Path>, sub: Option<&str>) -> CmdResult {
         ));
     }
     let store = state.store;
-    let Some(_console) = ConsoleLock::try_acquire(store.dir()).map_err(internal("console.lock"))?
+    let Some(console) = ConsoleLock::try_acquire(store.dir()).map_err(internal("console.lock"))?
     else {
         return Err(Fail::new(
             Exit::State,
@@ -47,28 +65,340 @@ pub fn approve(flag: Option<&std::path::Path>, sub: Option<&str>) -> CmdResult {
         ));
     };
     ordo_exec::install_interrupts();
-    // D27: without the outer job, tty blocks are refused when taken; pipe steps are safe
+    // D27: without the outer job, tty steps are refused when taken; pipe steps are safe
     // through the suspended spawn.
     let outer = ordo_exec::contain_self().map_err(|e| e.to_string());
     for line in runs::recover(&store, &project.config).map_err(internal("crash recovery"))? {
         eprintln!("ordo: {line}");
     }
-    let mut term = Term::start();
-    let Some(id) = choose(&store, sub, &mut term)? else {
+    Ok(Session {
+        project,
+        store,
+        _console: console,
+        outer,
+        term: Term::start(),
+    })
+}
+
+/// `ordo approve [<sub-id>]`.
+pub fn approve(flag: Option<&std::path::Path>, sub: Option<&str>) -> CmdResult {
+    let mut s = session(flag, "approve")?;
+    let Some(id) = choose(&s.store, sub, &mut s.term)? else {
         return Ok(Exit::Ok);
     };
     ordo_exec::ignore_interrupts(true);
-    let bytes = store.take(&id).map_err(|_| {
+    let bytes = s.store.take(&id).map_err(|_| {
         Fail::new(
             Exit::NotFound,
             format!("{id} was withdrawn or taken meanwhile"),
         )
     })?;
-    let result = take_and_run(&project, &store, &id, &bytes, &outer, &mut term);
+    // A queued entry that is not UTF-8 is invalid; it is never decoded lossily.
+    let Ok(text) = std::str::from_utf8(&bytes) else {
+        let created = json!({ "submission": id, "submission_sha256": sha256_hex(&bytes) });
+        let config = &s.project.config;
+        let run = refuse(
+            &s.store,
+            config,
+            Some(&id),
+            created,
+            RunState::Rejected,
+            runs::INVALID,
+        )?;
+        ordo_exec::ignore_interrupts(false);
+        return Err(Fail::new(
+            Exit::Invalid,
+            format!(
+                "{id} ({run}): {}: the submission is not valid UTF-8",
+                runs::INVALID
+            ),
+        ));
+    };
+    let result = if ordo_config::submission_kind(text).as_deref() == Some("start") {
+        take_start(&mut s.op(), &id, &bytes)
+    } else {
+        take_and_run(&s.project, &s.store, &id, &bytes, &s.outer, &mut s.term)
+    };
     ordo_exec::ignore_interrupts(false);
     result
 }
 
+/// `ordo start <pipeline> [--input k=v...]` (D35): the operator starts a pipeline; missing
+/// inputs are asked for, then the approval document is shown like `approve`.
+pub fn start(flag: Option<&std::path::Path>, id: &str, pairs: &[String]) -> CmdResult {
+    let mut s = session(flag, "start")?;
+    let invalid = |m: String| Fail::new(Exit::Invalid, m);
+    let loaded = s
+        .project
+        .defs
+        .pipelines
+        .get(id)
+        .ok_or_else(|| Fail::new(Exit::NotFound, format!("pipeline {id} is not defined")))?;
+    let mut given = BTreeMap::new();
+    for pair in pairs {
+        let (k, v) = parse_pair(pair).map_err(invalid)?;
+        if given.insert(k.clone(), InputValue::Text(v)).is_some() {
+            return Err(invalid(format!("--input {k} is given twice")));
+        }
+    }
+    let tree = ctx::definitions_tree(&s.project)?;
+    let choices = discover(&loaded.pipeline, tree.as_ref()).map_err(invalid)?;
+    let given =
+        check_given(&loaded.pipeline, &given, &choices).map_err(|e| invalid(e.join("; ")))?;
+    ordo_exec::ignore_interrupts(true);
+    let result = start_with(
+        &mut s.op(),
+        id,
+        given,
+        BTreeSet::new(),
+        &choices,
+        Origin::Start,
+    );
+    ordo_exec::ignore_interrupts(false);
+    result
+}
+
+/// What a taken run needs of the session.
+struct Op<'a> {
+    project: &'a Project,
+    store: &'a ProjectStore,
+    outer: &'a Result<(), String>,
+    term: &'a mut Term,
+}
+
+impl Session {
+    fn op(&mut self) -> Op<'_> {
+        Op {
+            project: &self.project,
+            store: &self.store,
+            outer: &self.outer,
+            term: &mut self.term,
+        }
+    }
+}
+
+fn start_with(
+    s: &mut Op,
+    id: &str,
+    given: BTreeMap<String, String>,
+    fixed: BTreeSet<String>,
+    choices: &BTreeMap<String, Vec<String>>,
+    origin: Origin,
+) -> CmdResult {
+    let (project, store) = (s.project, s.store);
+    let term = &mut *s.term;
+    let config = &project.config;
+    let sub = match &origin {
+        Origin::Request { sub, .. } => Some(sub.clone()),
+        Origin::Start => None,
+    };
+    let created = json!({ "submission": sub, "kind": "pipeline", "pipeline": id });
+    let pipeline = &project.defs.pipelines[id].pipeline;
+    let Some(inputs) = ask_inputs(pipeline, given, choices, term) else {
+        let run = refuse(
+            store,
+            config,
+            sub.as_deref(),
+            created,
+            RunState::Rejected,
+            "declined",
+        )?;
+        println!("declined: {run}");
+        return Ok(Exit::Rejected);
+    };
+    let tty = pipeline
+        .stages
+        .iter()
+        .flat_map(|st| &st.steps)
+        .chain(&pipeline.finally)
+        .filter_map(|st| st.as_run())
+        .any(|r| r.tty);
+    if let Some(message) = tty_refusal(tty, s.outer) {
+        let run = refuse(
+            store,
+            config,
+            sub.as_deref(),
+            created,
+            RunState::Rejected,
+            runs::NO_OUTER_JOB,
+        )?;
+        return Err(Fail::new(
+            Exit::State,
+            format!("{id} ({run}): {}: {message}", runs::NO_OUTER_JOB),
+        ));
+    }
+    if let Err(fail) = redact_rules(config) {
+        let run = refuse(
+            store,
+            config,
+            sub.as_deref(),
+            created,
+            RunState::Rejected,
+            runs::INVALID,
+        )?;
+        return Err(Fail::new(
+            fail.exit,
+            format!("{id} ({run}): {}", fail.message),
+        ));
+    }
+    let prepared = match pipeline::prepare(project, store, id, inputs, fixed, origin) {
+        Ok(p) => p,
+        Err(r) => {
+            let run = refuse(
+                store,
+                config,
+                sub.as_deref(),
+                created,
+                RunState::Rejected,
+                &r.reason,
+            )?;
+            return Err(Fail::new(
+                r.exit,
+                format!("{id} ({run}): {}: {}", r.reason, r.message),
+            ));
+        }
+    };
+    pipeline::show(&prepared, project);
+    if !ask_hash(term, &prepared.doc_sha256) {
+        let created = prun::created_fields(&prepared);
+        let run = refuse(
+            store,
+            config,
+            sub.as_deref(),
+            created,
+            RunState::Rejected,
+            "declined",
+        )?;
+        println!("declined: {run}");
+        return Ok(Exit::Rejected);
+    }
+    prun::execute(project, store, &prepared, term)
+}
+
+/// Asks for the first 8 hex digits of `sha`; `false` when the human declines.
+fn ask_hash(term: &mut Term, sha: &str) -> bool {
+    let prompt = "approve: type the first 8 hex digits of the document sha256, or n to decline: ";
+    loop {
+        match term.ask(prompt) {
+            Line::Text(t) if t.trim() == &sha[..8] => return true,
+            Line::Text(t) if !matches!(t.trim(), "n" | "N" | "no") => {
+                println!("that is not the document's hash");
+            }
+            _ => return false,
+        }
+    }
+}
+
+/// The input form (D35): asks for each input not given, in name order, until the value is
+/// valid; `None` when the human quits (empty line at a choice, Ctrl-C or end of input).
+fn ask_inputs(
+    pipeline: &Pipeline,
+    mut values: BTreeMap<String, String>,
+    choices: &BTreeMap<String, Vec<String>>,
+    term: &mut Term,
+) -> Option<BTreeMap<String, String>> {
+    let missing: Vec<String> = ordo_config::inputs::missing(pipeline, &values)
+        .into_iter()
+        .map(str::to_owned)
+        .collect();
+    for name in missing {
+        let spec = pipeline.inputs.get(&name)?;
+        let known = choices.get(&name).map(Vec::as_slice);
+        let value = ask_input(&name, spec, known, term)?;
+        values.insert(name, value);
+    }
+    Some(values)
+}
+
+fn ask_input(
+    name: &str,
+    spec: &ordo_model::pipeline::InputSpec,
+    known: Option<&[String]>,
+    term: &mut Term,
+) -> Option<String> {
+    for (i, c) in known.unwrap_or_default().iter().enumerate() {
+        println!("{:>3}  {c}", i + 1);
+    }
+    let hint = match spec.input_type {
+        InputType::Choice => "number".to_owned(),
+        InputType::Bool => "true or false".to_owned(),
+        InputType::Int => "an integer".to_owned(),
+        InputType::String => format!("matching {}", spec.pattern.as_deref().unwrap_or_default()),
+    };
+    loop {
+        let Line::Text(t) = term.ask(&format!("input {name} ({hint}; empty to quit): ")) else {
+            return None;
+        };
+        let t = t.trim();
+        if t.is_empty() {
+            return None;
+        }
+        let picked = match (spec.input_type, known) {
+            (InputType::Choice, Some(k)) => t
+                .parse::<usize>()
+                .ok()
+                .and_then(|n| k.get(n.wrapping_sub(1)))
+                .cloned()
+                .unwrap_or_else(|| t.to_owned()),
+            _ => t.to_owned(),
+        };
+        match validate(name, spec, &InputValue::Text(picked), known) {
+            Ok(v) => return Some(v),
+            Err(e) => println!("{e}"),
+        }
+    }
+}
+
+/// A queued start request, taken (section 7.4): checked again against the definitions as they
+/// are now; a request that no longer fits ends `rejected`, reason `invalid`, exit 10.
+fn take_start(s: &mut Op, sub: &str, bytes: &[u8]) -> CmdResult {
+    let (project, store) = (s.project, s.store);
+    let config = &project.config;
+    let sha256 = sha256_hex(bytes);
+    let checked = std::str::from_utf8(bytes)
+        .map_err(|_| "the request is not valid UTF-8".to_owned())
+        .and_then(|t| ordo_config::start_from_json(t).map_err(|e| e.to_string()))
+        .and_then(|r| {
+            let loaded = project
+                .defs
+                .pipelines
+                .get(&r.pipeline)
+                .ok_or_else(|| format!("pipeline {} is not defined", r.pipeline))?;
+            let tree = ctx::definitions_tree(project).map_err(|f| f.message)?;
+            let choices = discover(&loaded.pipeline, tree.as_ref())?;
+            let given =
+                check_given(&loaded.pipeline, &r.inputs, &choices).map_err(|e| e.join("; "))?;
+            Ok((r, choices, given))
+        });
+    let (request, choices, given) = match checked {
+        Ok(c) => c,
+        Err(message) => {
+            let created =
+                json!({ "submission": sub, "kind": "pipeline", "submission_sha256": sha256 });
+            let run = refuse(
+                store,
+                config,
+                Some(sub),
+                created,
+                RunState::Rejected,
+                runs::INVALID,
+            )?;
+            return Err(Fail::new(
+                Exit::Invalid,
+                format!("{sub} ({run}): {}: {message}", runs::INVALID),
+            ));
+        }
+    };
+    let fixed = given.keys().cloned().collect();
+    let origin = Origin::Request {
+        sub: sub.to_owned(),
+        sha256,
+        context: request.context.clone(),
+        submitted_by: request.submitted_by.clone(),
+    };
+    start_with(s, &request.pipeline, given, fixed, &choices, origin)
+}
+
 fn choose(
     store: &ProjectStore,
     sub: Option<&str>,
@@ -115,7 +445,7 @@ fn choose(
 fn refuse(
     store: &ProjectStore,
     config: &ProjectConfig,
-    sub: &str,
+    sub: Option<&str>,
     created: Value,
     state: RunState,
     reason: &str,
@@ -128,7 +458,9 @@ fn refuse(
     store
         .append_event(&run, &created)
         .map_err(internal("journal"))?;
-    let _ = store.finish_take(sub);
+    if let Some(sub) = sub {
+        let _ = store.finish_take(sub);
+    }
     let ended = json!({ "state": runs::state_name(state), "reason": reason });
     store
         .append_event(&run, &event("ended", start, ended))
@@ -147,15 +479,23 @@ fn take_and_run(
     term: &mut Term,
 ) -> CmdResult {
     let config = &project.config;
-    let text = String::from_utf8_lossy(bytes).into_owned();
-    let checked = ordo_config::submission_from_json(&text)
-        .map_err(|e| (Exit::Invalid, runs::INVALID.to_owned(), e.to_string()))
+    let checked = std::str::from_utf8(bytes)
+        .map_err(|_| "the submission is not valid UTF-8".to_owned())
+        .and_then(|t| ordo_config::submission_from_json(t).map_err(|e| e.to_string()))
+        .map_err(|e| (Exit::Invalid, runs::INVALID.to_owned(), e))
         .and_then(|b| check_block(config, &b).map(|()| b).map_err(take_refusal));
     let block = match checked {
         Ok(b) => b,
         Err((exit, reason, message)) => {
             let created = json!({ "submission": sub, "kind": "block", "submission_sha256": sha256_hex(bytes) });
-            let run = refuse(store, config, sub, created, RunState::Rejected, &reason)?;
+            let run = refuse(
+                store,
+                config,
+                Some(sub),
+                created,
+                RunState::Rejected,
+                &reason,
+            )?;
             return Err(Fail::new(
                 exit,
                 format!("{sub} ({run}): {reason}: {message}"),
@@ -168,7 +508,7 @@ fn take_and_run(
         let run = refuse(
             store,
             config,
-            sub,
+            Some(sub),
             created,
             RunState::Rejected,
             runs::INVALID,
@@ -184,7 +524,7 @@ fn take_and_run(
         let run = refuse(
             store,
             config,
-            sub,
+            Some(sub),
             created,
             RunState::Rejected,
             runs::NO_OUTER_JOB,
@@ -205,7 +545,7 @@ fn take_and_run(
         let run = refuse(
             store,
             config,
-            sub,
+            Some(sub),
             created_fields(&prepared, sub),
             RunState::Rejected,
             &reason,
@@ -224,7 +564,14 @@ fn take_and_run(
             }
             _ => {
                 let created = created_fields(&prepared, sub);
-                let run = refuse(store, config, sub, created, RunState::Rejected, "declined")?;
+                let run = refuse(
+                    store,
+                    config,
+                    Some(sub),
+                    created,
+                    RunState::Rejected,
+                    "declined",
+                )?;
                 println!("declined: {run}");
                 return Ok(Exit::Rejected);
             }
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t14-33.patch"
Remove-Item "$env:TEMP\p1-t14-33.patch"
```

File `crates/ordo-cli/src/ctx.rs` (exact diff; save the block as `$env:TEMP\p1-t14-34.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/ctx.rs b/crates/ordo-cli/src/ctx.rs
index 95fdf43..8e8554e 100644
--- a/crates/ordo-cli/src/ctx.rs
+++ b/crates/ordo-cli/src/ctx.rs
@@ -38,10 +38,6 @@ pub struct Project {
     /// Where it came from.
     pub source: Source,
     /// The pipelines and the scripts they name, read from the same source (D32).
-    #[expect(
-        dead_code,
-        reason = "read by the pipeline commands, which follow in P1a"
-    )]
     pub defs: Definitions,
 }
 
@@ -152,6 +148,19 @@ pub fn load_project(flag: Option<&Path>) -> Result<Project, Fail> {
     })
 }
 
+/// The definitions tree the project was read from: the commit at the ref, or the working tree.
+pub fn definitions_tree(project: &Project) -> Result<Box<dyn Tree>, Fail> {
+    match &project.source {
+        Source::Worktree => Ok(Box::new(WorktreeTree {
+            root: project.root.clone(),
+        })),
+        Source::Ref { commit, .. } => Ok(Box::new(GitTree {
+            git: console_git(&project.root)?,
+            commit: commit.clone(),
+        })),
+    }
+}
+
 fn definitions(config: &ProjectConfig, tree: &dyn Tree) -> Result<Definitions, Fail> {
     use ordo_config::pipeline::PipelineError;
     let defs = ordo_config::defs::load(config, tree)
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t14-34.patch"
Remove-Item "$env:TEMP\p1-t14-34.patch"
```

File `crates/ordo-cli/src/driver.rs` (exact diff; save the block as `$env:TEMP\p1-t14-35.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/driver.rs b/crates/ordo-cli/src/driver.rs
index de6d527..bb13f99 100644
--- a/crates/ordo-cli/src/driver.rs
+++ b/crates/ordo-cli/src/driver.rs
@@ -199,7 +199,8 @@ impl Control for StepControl<'_> {
     }
 }
 
-struct NoRefs;
+/// No references (blocks).
+pub struct NoRefs;
 
 impl ordo_gate::compare::Resolve for NoRefs {
     fn resolve(&self, _path: &str) -> Option<String> {
@@ -214,17 +215,9 @@ pub struct Ran {
     /// How it ended, for the engine.
     pub end: StepEnd,
     /// The `::set` values exported to later steps.
-    #[expect(
-        dead_code,
-        reason = "read by the pipeline driver, which follows in P1a"
-    )]
     pub exported: Vec<(String, String)>,
     /// The gates' actual values as the step reported them, before redaction, by gate name:
     /// later references resolve from these, never from the redacted record (section 10.4).
-    #[expect(
-        dead_code,
-        reason = "read by the pipeline driver, which follows in P1a"
-    )]
     pub actuals: BTreeMap<String, String>,
 }
 
@@ -722,8 +715,15 @@ pub fn execute(
             }
             Action::KillStep => None,
             Action::AskWaiver { gates } => {
-                let mut answers =
-                    ask_waivers(&gates, &mut ran, &mut approvals, &by, &journal, term);
+                let mut answers = ask_waivers(
+                    &gates,
+                    STEP_ID,
+                    ran.as_mut(),
+                    &mut approvals,
+                    &by,
+                    &journal,
+                    term,
+                );
                 let last = answers.pop();
                 for answer in answers {
                     actions.extend(engine.input(answer).map_err(engine_fail)?);
@@ -841,11 +841,11 @@ fn definition(project: &Project, p: &Prepared) -> Definition {
     }
 }
 
-fn engine_fail(e: ordo_engine::Unexpected) -> Fail {
+pub fn engine_fail(e: ordo_engine::Unexpected) -> Fail {
     Fail::new(Exit::Internal, e.to_string())
 }
 
-fn wait_for_locks(
+pub fn wait_for_locks(
     store: &ProjectStore,
     locks: &[String],
     held: &mut Option<HeldLocks>,
@@ -869,9 +869,10 @@ fn wait_for_locks(
 
 /// Asks for a note per failed waivable gate, in order, until one is not waived: the answers
 /// are `Waived` for each gate waived, then `WaiverDeclined` or `Cancel` when the human stops.
-fn ask_waivers(
+pub fn ask_waivers(
     gates: &[String],
-    ran: &mut Option<Ran>,
+    step: &str,
+    mut ran: Option<&mut Ran>,
     approvals: &mut Vec<Approval>,
     by: &str,
     journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
@@ -879,8 +880,14 @@ fn ask_waivers(
 ) -> Vec<Input> {
     let mut answers = Vec::new();
     for gate in gates {
-        let prompt =
-            format!("gate {gate} failed and is waivable; note to waive it (empty: do not waive): ");
+        let at_step = if step == STEP_ID {
+            String::new()
+        } else {
+            format!("{step}: ")
+        };
+        let prompt = format!(
+            "{at_step}gate {gate} failed and is waivable; note to waive it (empty: do not waive): "
+        );
         let note = match term.ask(&prompt) {
             Line::Text(t) if !t.trim().is_empty() => t.trim().to_owned(),
             Line::Interrupt => {
@@ -893,7 +900,7 @@ fn ask_waivers(
             }
         };
         let at = now();
-        if let Some(r) = ran.as_mut()
+        if let Some(r) = ran.as_deref_mut()
             && let Some(g) = r.record.gates.iter_mut().find(|g| &g.name == gate)
         {
             g.waiver = Some(Waiver {
@@ -903,13 +910,13 @@ fn ask_waivers(
             });
         }
         approvals.push(Approval {
-            what: format!("waiver:{STEP_ID}/{gate}"),
+            what: format!("waiver:{step}/{gate}"),
             by: by.into(),
             at,
             sha256: String::new(),
             lints: Vec::new(),
         });
-        let _ = journal("waived", json!({ "gate": gate }));
+        let _ = journal("waived", json!({ "step": step, "gate": gate }));
         answers.push(Input::Waived { gate: gate.clone() });
     }
     if answers.is_empty() {
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t14-35.patch"
Remove-Item "$env:TEMP\p1-t14-35.patch"
```

File `crates/ordo-cli/src/main.rs` (exact diff; save the block as `$env:TEMP\p1-t14-36.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/main.rs b/crates/ordo-cli/src/main.rs
index c3d4e4d..422d1a5 100644
--- a/crates/ordo-cli/src/main.rs
+++ b/crates/ordo-cli/src/main.rs
@@ -7,6 +7,7 @@ mod ctx;
 mod driver;
 mod exit;
 mod pipeline;
+mod prun;
 mod read;
 mod runs;
 mod term;
@@ -168,6 +169,16 @@ enum Command {
         /// The submission id; without it, choose from the queue.
         id: Option<String>,
     },
+    /// Start a pipeline here: asks for missing inputs, shows the approval document, runs it once
+    /// the human types its hash.
+    #[command(after_help = "Agent: interactive")]
+    Start {
+        /// The pipeline id.
+        pipeline: String,
+        /// An input value, <name>=<value>; repeat for more.
+        #[arg(long = "input")]
+        inputs: Vec<String>,
+    },
     /// Release a run's full record to the agent.
     #[command(after_help = "Agent: interactive")]
     Release {
@@ -215,6 +226,7 @@ fn main() -> ExitCode {
         Command::Doctor { json } => read::doctor(project, json),
         Command::Help { topic } => help(topic.as_deref()),
         Command::Approve { id } => approve::approve(project, id.as_deref()),
+        Command::Start { pipeline, inputs } => approve::start(project, &pipeline, &inputs),
         Command::Release { run } => approve::release(project, &run),
         Command::Prune => approve::prune(project),
     };
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t14-36.patch"
Remove-Item "$env:TEMP\p1-t14-36.patch"
```

File `crates/ordo-cli/src/pipeline.rs` (exact diff; save the block as `$env:TEMP\p1-t14-37.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/pipeline.rs b/crates/ordo-cli/src/pipeline.rs
index 8b46b70..04168f3 100644
--- a/crates/ordo-cli/src/pipeline.rs
+++ b/crates/ordo-cli/src/pipeline.rs
@@ -2,11 +2,6 @@
 //! pipeline with its inputs, the line-mode view of it, and the approve-step document. Everything
 //! the run executes is prepared here, in memory, before the human approves: the step texts are
 //! templates whose only open lines are the nonce and the `::set` values of earlier steps (D28).
-#![cfg_attr(
-    not(test),
-    expect(dead_code, reason = "the operator client uses it from P1-T14")
-)]
-#![cfg_attr(test, allow(dead_code))]
 
 use std::collections::{BTreeMap, BTreeSet};
 use std::path::PathBuf;
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t14-37.patch"
Remove-Item "$env:TEMP\p1-t14-37.patch"
```

File `crates/ordo-cli/src/prun.rs` (full contents):

```rust
//! The pipeline run driver (spec 11; D28-D31, D38, D46, D48): drives the general engine through
//! a pipeline run the human approved. Pipeline locks for the whole run, step and executor locks
//! per step; the tree re-check with HEAD equality before every run step; each step's text is its
//! approved template with the nonce and earlier steps' `::set` values filled in; approve steps,
//! waivers and finally offers ask the human in this terminal. Only the operator client calls it,
//! after the human approved (hard rule 3).

use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

use ordo_engine::{Action, Cause, FinallyPlan, Input, Plan, Planned, Run};
use ordo_exec::template::Fill;
use ordo_gate::refs::{RunRefs, StepValues};
use ordo_model::record::{
    Approval, Definition, DefinitionSource, ExecutorRecord, GateResult, Io, ObligationsRecord,
    RunKind, RunRecord, RunState, StepOutcome, StepRecord, StepType, Warning,
};
use ordo_store::ProjectStore;
use ordo_store::locks::{HeldLocks, LockError, acquire_all, own_locks};
use serde_json::{Value, json};

use crate::ctx::{Project, Source};
use crate::driver::{
    Job, Ran, ask_waivers, engine_fail, internal, print_gates, run_job, step_timeout, unspawned,
    wait_for_locks,
};
use crate::exit::{CmdResult, Exit, Fail};
use crate::pipeline::{
    Kind, OUTPUT_CHANGED, Origin, PPrepared, PStep, output_changed, show_step_document,
    step_document, stored_output,
};
use crate::runs::{self, event, exit_for, now};
use crate::term::{self, Line, Term};

/// The `created` event's fields of a pipeline run.
pub fn created_fields(p: &PPrepared) -> Value {
    let (sub, sha, by, context) = match &p.origin {
        Origin::Start => (None, None, None, None),
        Origin::Request {
            sub,
            sha256,
            submitted_by,
            context,
        } => (
            Some(sub),
            Some(sha256),
            submitted_by.as_ref(),
            context.as_ref(),
        ),
    };
    json!({
        "submission": sub, "kind": "pipeline", "pipeline": p.pipeline.id, "title": p.title,
        "submission_sha256": sha, "submitted_by": by, "context": context,
        "release_required": p.release_required,
    })
}

/// The locks a step takes for itself: its own and its executor's, minus what the run holds (D48).
fn step_own_locks(p: &PPrepared, s: &PStep) -> Vec<String> {
    let Some(r) = s.run() else {
        return Vec::new();
    };
    let executor = p
        .executors
        .get(&r.step.executor)
        .map(|e| e.executor.locks.as_slice())
        .unwrap_or_default();
    own_locks(&p.run_locks, &r.locks, executor)
}

fn plan(p: &PPrepared) -> Plan {
    let main = p.steps[..p.main]
        .iter()
        .map(|s| match s.kind {
            Kind::Approve(_) => Planned::Approve,
            Kind::Run(_) => Planned::Run {
                step_locks: !step_own_locks(p, s).is_empty(),
            },
        })
        .collect();
    let finally = p.steps[p.main..]
        .iter()
        .map(|s| FinallyPlan {
            always: s.finally == Some(ordo_model::pipeline::FinallyWhen::Always),
            step_locks: !step_own_locks(p, s).is_empty(),
        })
        .collect();
    Plan { main, finally }
}

/// What the run's steps left so far, by global index.
struct Done {
    ran: Vec<Option<Ran>>,
    approved: Vec<Option<StepRecord>>,
}

impl Done {
    /// The records of the steps that ran, with the engine's outcomes, in run order.
    fn records(&self, engine: &Run) -> Vec<StepRecord> {
        let mut out = Vec::new();
        for (i, r) in self.ran.iter().enumerate() {
            let record = match (r, self.approved.get(i).and_then(Option::as_ref)) {
                (Some(r), _) => r.record.clone(),
                (None, Some(a)) => a.clone(),
                (None, None) => continue,
            };
            out.push(with_outcome(record, engine, i));
        }
        out
    }

    /// What finished steps expose to references (spec 10.4): passed or waived gates, exported
    /// vars, rc.
    fn values(&self, engine: &Run) -> BTreeMap<String, StepValues> {
        let mut out = BTreeMap::new();
        for (i, r) in self.ran.iter().enumerate() {
            let Some(r) = r else {
                continue;
            };
            let waived_step = engine.outcome(i) == Some(StepOutcome::Waived);
            let mut v = StepValues {
                rc: r.record.rc,
                vars: r.exported.iter().cloned().collect(),
                ..StepValues::default()
            };
            for g in &r.record.gates {
                let waived = waived_step && g.waiver.is_some();
                if g.result != GateResult::Pass && !waived {
                    continue;
                }
                // The raw value kept in memory; the record holds it redacted (10.4).
                if let Some(a) = r.actuals.get(&g.name) {
                    v.gates.insert(g.name.clone(), a.clone());
                }
                if waived {
                    v.waived.insert(g.name.clone());
                }
            }
            out.insert(r.record.id.clone(), v);
        }
        out
    }
}

fn with_outcome(mut record: StepRecord, engine: &Run, i: usize) -> StepRecord {
    record.outcome = engine.outcome(i);
    record.reason = engine.reason(i).map(str::to_owned);
    if record.outcome == Some(StepOutcome::Waived) {
        for g in &mut record.gates {
            if g.waiver.is_some() {
                g.result = GateResult::Waived;
            }
        }
    }
    record
}

/// A record for a step without a process: an approve step, or a step that never started.
fn bare_step(p: &PStep, prepared: &PPrepared) -> StepRecord {
    let (step_type, executor, handoff) = match &p.kind {
        Kind::Approve(_) => (
            StepType::Approve,
            String::new(),
            ordo_model::project::Handoff::Stdin,
        ),
        Kind::Run(r) => (
            StepType::Run,
            r.step.executor.clone(),
            prepared
                .executors
                .get(&r.step.executor)
                .map_or(ordo_model::project::Handoff::Stdin, |e| e.executor.handoff),
        ),
    };
    StepRecord {
        n: p.n,
        stage: p.stage.clone(),
        id: p.id.clone(),
        step_type,
        executor,
        handoff,
        handoff_sha256: None,
        handoff_encoding: None,
        io: Io::Pipe,
        text: p.run().map(|r| r.text.clone()).unwrap_or_default(),
        started: None,
        ended: None,
        rc_expected: p.run().map_or(0, |r| r.step.rc),
        rc: None,
        killed: false,
        outcome: None,
        reason: None,
        locks: Vec::new(),
        normaliser: ordo_exec::normalise::VERSION,
        no_gates: p.run().and_then(|r| r.step.no_gates.clone()),
        gates: Vec::new(),
        parsed: BTreeMap::new(),
        infos: Vec::new(),
        vars: Vec::new(),
        warnings: Vec::new(),
        redactions: BTreeMap::new(),
        lossy_chars: 0,
        artifacts: Vec::new(),
        output: Default::default(),
    }
}

/// Which locks a wait is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Run,
    Step,
}

struct Driver<'a> {
    project: &'a Project,
    store: &'a ProjectStore,
    p: &'a PPrepared,
    engine: Run,
    done: Done,
    approvals: Vec<Approval>,
    by: String,
    run_held: Option<HeldLocks>,
    step_held: Option<HeldLocks>,
    step_locks: Vec<String>,
    want: Want,
    started_at: Option<String>,
    start: Instant,
}

impl<'a> Driver<'a> {
    fn journal(&self, ev: &str, fields: Value) -> std::io::Result<()> {
        self.store
            .append_event(&self.p.run_id, &event(ev, self.start, fields))
    }

    fn step(&self) -> Result<&'a PStep, Fail> {
        let p: &'a PPrepared = self.p;
        p.steps.get(self.engine.current()).ok_or_else(|| {
            Fail::new(
                Exit::Internal,
                "engine-unexpected: no step at the current index",
            )
        })
    }

    fn acquire(&mut self, want: Want) -> Result<Option<Input>, Fail> {
        let locks = match want {
            Want::Run => self.p.run_locks.clone(),
            Want::Step => step_own_locks(self.p, self.step()?),
        };
        self.want = want;
        match acquire_all(self.store.dir(), &locks) {
            Ok(h) => {
                self.hold(want, h, locks);
                Ok(Some(Input::LocksAcquired))
            }
            Err(LockError::Busy(holder)) => Ok(Some(Input::LocksBusy { holder })),
            Err(e) => Err(Fail::new(Exit::State, e.to_string())),
        }
    }

    fn hold(&mut self, want: Want, h: HeldLocks, locks: Vec<String>) {
        let _ = self.journal("lock-acquired", json!({ "locks": locks }));
        match want {
            Want::Run => self.run_held = Some(h),
            Want::Step => {
                self.step_held = Some(h);
                self.step_locks = locks;
            }
        }
    }

    fn wait(&mut self, holder: &str, term: &mut Term) -> Result<Input, Fail> {
        let _ = self.journal("blocked", json!({ "lock": holder }));
        println!("blocked: lock {holder} is held by another run; waiting (Ctrl-C to cancel)");
        let locks = match self.want {
            Want::Run => self.p.run_locks.clone(),
            Want::Step => step_own_locks(self.p, self.step()?),
        };
        let mut held = None;
        let input = wait_for_locks(self.store, &locks, &mut held, term);
        if let Some(h) = held {
            self.hold(self.want, h, locks);
        }
        Ok(input)
    }

    fn check_trees(&mut self) -> Input {
        if self.started_at.is_none() {
            self.started_at = Some(now());
        }
        let config = &self.project.config;
        let (changed, _) =
            self.p
                .checked
                .recheck(config, &config.policy.definitions, self.p.commit.as_deref());
        let _ = self.journal(
            "tree-checked",
            json!({ "n": self.step().map(|s| s.n).ok(), "changed": changed }),
        );
        Input::TreesChecked { changed }
    }

    fn start_step(&mut self, term: &mut Term) -> Result<Input, Fail> {
        let index = self.engine.current();
        let s = self.step()?;
        let Kind::Run(r) = &s.kind else {
            return Err(Fail::new(
                Exit::Internal,
                "engine-unexpected: StartStep at an approve step",
            ));
        };
        let values = self.done.values(&self.engine);
        let nonce = ordo_store::files::random_hex(16).map_err(internal("random"))?;
        let fill = |step: &str, name: &str| {
            let Some(v) = values.get(step) else {
                return Fill::NotRun;
            };
            v.vars
                .get(name)
                .map_or(Fill::NotSet, |x| Fill::Value(x.clone()))
        };
        // A fill error fails this step before anything is spawned; it never aborts the run (D28).
        let filled = r.template.fill(&nonce, &fill);
        let (text, unassigned, fill_error) = match filled {
            Ok((text, unassigned)) => (text, unassigned, None),
            Err(e) => (r.text.clone(), Vec::new(), Some(e.to_string())),
        };
        let refs = RunRefs {
            inputs: self.p.inputs.clone(),
            steps: values.clone(),
            run_started_at: self.started_at.clone(),
            step_started_at: Some(now()),
        };
        let e = self.p.executors.get(&r.step.executor).ok_or_else(|| {
            Fail::new(
                Exit::Internal,
                format!("executor {} not prepared", r.step.executor),
            )
        })?;
        let mut locks = self.p.run_locks.clone();
        locks.extend(self.step_locks.iter().cloned());
        locks.sort();
        locks.dedup();
        let timeout = step_timeout(r.step.timeout.as_deref())?;
        let job = Job {
            n: s.n,
            stage: s.stage.clone(),
            id: s.id.clone(),
            name: &r.step.executor,
            executor: &e.executor,
            program: e.program.clone(),
            run_id: &self.p.run_id,
            text,
            nonce,
            tty: r.step.tty,
            timeout,
            rc_expected: r.step.rc,
            gates: &r.step.gates,
            sets: Some(&r.step.sets),
            no_gates: r.step.no_gates.clone(),
            refs: &refs,
            locks,
        };
        let config = &self.project.config;
        let mut ran = if let Some(e) = fill_error {
            unspawned(&job, config, Cause::Preamble, &e)?
        } else if let Err(e) = self.journal("step-started", json!({ "n": s.n, "id": s.id })) {
            // Written before the spawn; without it nothing is spawned (12.1).
            unspawned(&job, config, Cause::Journal, &e.to_string())?
        } else {
            println!("--- step {} {}", s.n, s.id);
            run_job(&job, config, self.store, term)?
        };
        for (g, spec) in ran.record.gates.iter_mut().zip(&r.step.gates) {
            g.input_waived = refs.input_waived(spec);
        }
        for u in unassigned {
            ran.record.warnings.push(Warning {
                code: "var-unassigned".into(),
                detail: u.line,
            });
        }
        print_gates(&ran.record);
        let end = ran.end.clone();
        if let Some(slot) = self.done.ran.get_mut(index) {
            *slot = Some(ran);
        }
        Ok(Input::StepEnded(end))
    }

    fn ask_approval(&mut self, term: &mut Term) -> Result<Input, Fail> {
        let index = self.engine.current();
        let s = self.step()?;
        let Kind::Approve(a) = &s.kind else {
            return Err(Fail::new(
                Exit::Internal,
                "engine-unexpected: AskApproval at a run step",
            ));
        };
        let records = self.done.records(&self.engine);
        let output = stored_output(self.store, &self.p.run_id);
        let doc = step_document(&self.p.run_id, a, &self.p.doc_sha256, &records, &output);
        let sha = show_step_document(&doc);
        let _ = self.journal("waiting", json!({ "next": format!("approve {}", s.id) }));
        // D29: a stored output that changed leaves no hash to type, only decline or cancel.
        let changed = output_changed(&doc);
        let prompt = if changed {
            format!(
                "approve step {}: {OUTPUT_CHANGED}; n to decline, Ctrl-C to cancel: ",
                s.id
            )
        } else {
            format!(
                "approve step {}: type the first 8 hex digits of the step document sha256, or n to decline: ",
                s.id
            )
        };
        let mut record = bare_step(s, self.p);
        record.started = Some(now());
        let answer = loop {
            match term.ask(&prompt) {
                Line::Text(t) if !changed && t.trim() == &sha[..8] => break Input::StepApproved,
                Line::Text(t) if !matches!(t.trim(), "n" | "N" | "no") => {
                    println!("that is not the step document's hash");
                }
                Line::Interrupt => break Input::Cancel,
                _ => break Input::StepDeclined,
            }
        };
        record.ended = Some(now());
        if answer == Input::StepApproved {
            self.approvals.push(Approval {
                what: format!("step:{}", s.id),
                by: self.by.clone(),
                at: now(),
                sha256: sha.clone(),
                lints: Vec::new(),
            });
            let _ = self.journal("step-approved", json!({ "id": s.id, "sha256": sha }));
        } else {
            let _ = self.journal("step-declined", json!({ "id": s.id }));
        }
        if let Some(slot) = self.done.approved.get_mut(index) {
            *slot = Some(record);
        }
        Ok(answer)
    }

    fn ask_finally(&mut self, tree_changed: bool, term: &mut Term) -> Result<Input, Fail> {
        let s = self.step()?;
        let _ = self.journal("waiting", json!({ "next": format!("finally {}", s.id) }));
        if tree_changed {
            println!(
                "TREE CHANGED since approval: finally step {} is not run automatically",
                s.id
            );
        }
        let always = s.finally == Some(ordo_model::pipeline::FinallyWhen::Always);
        if always {
            println!(
                "ALWAYS: finally step {} is a cleanup that runs after every outcome",
                s.id
            );
        }
        let prompt = format!("run finally step {} ({})? [y/N] ", s.id, s.n);
        // D66: Ctrl-C or end of input skips this and every later finally step.
        match term.ask(&prompt) {
            Line::Text(t) if matches!(t.trim(), "y" | "Y" | "yes") => {}
            Line::Text(_) => {
                let _ = self.journal("finally-declined", json!({ "id": s.id }));
                return Ok(Input::FinallyDeclined);
            }
            Line::Interrupt | Line::Eof => {
                let _ = self.journal("finally-declined", json!({ "id": s.id, "rest": true }));
                return Ok(Input::Cancel);
            }
        }
        self.approvals.push(Approval {
            what: format!("finally:{}", s.id),
            by: self.by.clone(),
            at: now(),
            sha256: String::new(),
            lints: Vec::new(),
        });
        let _ = self.journal("finally-accepted", json!({ "id": s.id }));
        Ok(Input::FinallyAccepted)
    }

    fn waivers(&mut self, gates: &[String], term: &mut Term) -> Result<Vec<Input>, Fail> {
        let index = self.engine.current();
        let id = self.step()?.id.clone();
        let store = self.store;
        let run_id = self.p.run_id.clone();
        let start = self.start;
        let journal =
            |ev: &str, fields: Value| store.append_event(&run_id, &event(ev, start, fields));
        let ran = self.done.ran.get_mut(index).and_then(Option::as_mut);
        Ok(ask_waivers(
            gates,
            &id,
            ran,
            &mut self.approvals,
            &self.by,
            &journal,
            term,
        ))
    }

    /// One engine action; `Some` input to feed back, `None` when the action needs none.
    fn act(
        &mut self,
        action: Action,
        actions: &mut VecDeque<Action>,
        ended: &mut Option<(RunState, Option<&'static str>)>,
        term: &mut Term,
    ) -> Result<Option<Input>, Fail> {
        let input = match action {
            Action::AcquireLocks => self.acquire(Want::Run)?,
            Action::AcquireStepLocks => self.acquire(Want::Step)?,
            Action::WaitForLocks { holder } => Some(self.wait(&holder, term)?),
            Action::CheckTrees => Some(self.check_trees()),
            Action::StartStep => Some(self.start_step(term)?),
            Action::KillStep => None,
            Action::AskWaiver { gates } => {
                let mut answers = self.waivers(&gates, term)?;
                let last = answers.pop();
                for answer in answers {
                    actions.extend(self.engine.input(answer).map_err(engine_fail)?);
                }
                last
            }
            Action::AskApproval => Some(self.ask_approval(term)?),
            Action::AskFinally { tree_changed } => Some(self.ask_finally(tree_changed, term)?),
            Action::ReleaseStepLocks => {
                self.step_held = None;
                let _ = self.journal("lock-released", json!({ "locks": self.step_locks }));
                self.step_locks.clear();
                None
            }
            Action::ReleaseLocks => {
                self.step_held = None;
                self.run_held = None;
                let _ = self.journal("lock-released", json!({ "locks": self.p.run_locks }));
                None
            }
            Action::End { state, reason } => {
                *ended = Some((state, reason));
                None
            }
        };
        Ok(input)
    }
}

/// Runs an approved pipeline: journal, locks, re-checks, steps, approve steps, waivers, finally
/// steps, then the record. Returns the run's exit code as `wait` would.
pub fn execute(
    project: &Project,
    store: &ProjectStore,
    p: &PPrepared,
    term: &mut Term,
) -> CmdResult {
    let start = Instant::now();
    let created_at = now();
    store.create_run(&p.run_id).map_err(internal("run"))?;
    let by = term::operator();
    let mut d = Driver {
        project,
        store,
        p,
        engine: Run::new(plan(p)),
        done: Done {
            ran: (0..p.steps.len()).map(|_| None).collect(),
            approved: vec![None; p.steps.len()],
        },
        approvals: vec![Approval {
            what: "run".into(),
            by: by.clone(),
            at: now(),
            sha256: p.doc_sha256.clone(),
            lints: p.lints.clone(),
        }],
        by: by.clone(),
        run_held: None,
        step_held: None,
        step_locks: Vec::new(),
        want: Want::Run,
        started_at: None,
        start,
    };
    d.journal("created", created_fields(p))
        .map_err(internal("journal"))?;
    d.journal("approved", json!({ "sha256": p.doc_sha256, "by": by }))
        .map_err(internal("journal"))?;
    if let Origin::Request { sub, .. } = &p.origin {
        let _ = store.finish_take(sub);
    }
    let mut actions: VecDeque<Action> =
        d.engine.input(Input::Approved).map_err(engine_fail)?.into();
    let mut ended = None;
    while let Some(action) = actions.pop_front() {
        let input = d.act(action, &mut actions, &mut ended, term)?;
        if let Some(input) = input {
            actions.extend(d.engine.input(input).map_err(engine_fail)?);
        }
    }
    d.run_held = None;
    d.step_held = None;
    let (state, reason) = ended.unwrap_or((RunState::Failed, Some("engine")));
    finish(&d, state, reason, created_at)
}

fn step_records(d: &Driver) -> (Vec<StepRecord>, Vec<StepRecord>) {
    let mut main = Vec::new();
    let mut finally = Vec::new();
    for (i, s) in d.p.steps.iter().enumerate() {
        let record = match (&d.done.ran[i], &d.done.approved[i]) {
            (Some(r), _) => r.record.clone(),
            (None, Some(a)) => a.clone(),
            (None, None) if d.engine.outcome(i).is_some() => bare_step(s, d.p),
            (None, None) => continue,
        };
        let record = with_outcome(record, &d.engine, i);
        let _ = d.journal(
            "step-ended",
            json!({ "n": record.n, "id": record.id, "outcome": record.outcome.map(StepOutcome::as_str),
                    "rc": record.rc, "reason": record.reason }),
        );
        if i < d.p.main {
            main.push(record);
        } else {
            finally.push(record);
        }
    }
    (main, finally)
}

fn finish(
    d: &Driver,
    state: RunState,
    reason: Option<&'static str>,
    created_at: String,
) -> CmdResult {
    let p = d.p;
    let (steps, finally) = step_records(d);
    let worst = steps
        .iter()
        .chain(&finally)
        .filter_map(|s| s.outcome)
        .find(|o| matches!(o, StepOutcome::UnknownOnTarget | StepOutcome::Interrupted))
        .map(StepOutcome::as_str);
    let (git_ref, commit, blobs, source) = match &d.project.source {
        Source::Worktree => (None, None, BTreeMap::new(), DefinitionSource::Worktree),
        Source::Ref {
            name,
            commit,
            blobs,
        } => (
            Some(name.clone()),
            Some(commit.clone()),
            blobs.clone(),
            DefinitionSource::Ref,
        ),
    };
    let (submission_sha256, submitted_by, context) = match &p.origin {
        Origin::Start => (None, None, None),
        Origin::Request {
            sha256,
            submitted_by,
            context,
            ..
        } => (Some(sha256.clone()), submitted_by.clone(), context.clone()),
    };
    let record = RunRecord {
        record_schema: runs::RECORD_SCHEMA,
        ordo_version: env!("CARGO_PKG_VERSION").into(),
        run: p.run_id.clone(),
        project: d.project.config.id.clone(),
        kind: RunKind::Pipeline,
        title: p.title.clone(),
        state,
        reason: reason.map(str::to_owned),
        release_required: p.release_required,
        created: created_at,
        started: d.started_at.clone(),
        ended: Some(now()),
        duration_ms: u64::try_from(d.start.elapsed().as_millis()).ok(),
        definition: Definition {
            source,
            git_ref,
            commit,
            blobs,
            submission_sha256,
            submitted_by,
            context,
        },
        trees: p.trees.clone(),
        approvals: d.approvals.clone(),
        inputs: p.inputs.clone(),
        executors: p
            .executors
            .iter()
            .map(|(n, e)| {
                (
                    n.clone(),
                    ExecutorRecord {
                        snapshot_sha256: e.snapshot_sha256.clone(),
                        verified: false,
                    },
                )
            })
            .collect(),
        steps,
        finally,
        obligations: ObligationsRecord::default(),
        release: None,
    };
    d.store.write_record(&record).map_err(internal("record"))?;
    d.journal(
        "ended",
        json!({ "state": runs::state_name(state), "reason": reason, "outcome": worst }),
    )
    .map_err(internal("journal"))?;
    println!(
        "{}: {}{}",
        p.run_id,
        runs::state_name(state),
        reason.map(|r| format!(" ({r})")).unwrap_or_default()
    );
    if reason == Some("declined") && !record.steps.is_empty() {
        println!("declined at an approve step; earlier steps ran, see the record");
    }
    if p.release_required {
        println!("the agent sees output after `ordo release {}`", p.run_id);
    }
    Ok(exit_for(state, worst, reason))
}
```

File `crates/ordo-cli/src/runs.rs` (exact diff; save the block as `$env:TEMP\p1-t14-38.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/runs.rs b/crates/ordo-cli/src/runs.rs
index ab9dcb9..738a872 100644
--- a/crates/ordo-cli/src/runs.rs
+++ b/crates/ordo-cli/src/runs.rs
@@ -118,7 +118,11 @@ pub fn bare_record(
         ordo_version: env!("CARGO_PKG_VERSION").into(),
         run: run.into(),
         project: project.into(),
-        kind: RunKind::Block,
+        kind: if field("kind").as_deref() == Some("pipeline") {
+            RunKind::Pipeline
+        } else {
+            RunKind::Block
+        },
         title: field("title").unwrap_or_default(),
         state,
         reason: Some(reason.into()),
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t14-38.patch"
Remove-Item "$env:TEMP\p1-t14-38.patch"
```

File `crates/ordo-cli/src/trees.rs` (exact diff; save the block as `$env:TEMP\p1-t14-39.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/trees.rs b/crates/ordo-cli/src/trees.rs
index 5919931..6a47f80 100644
--- a/crates/ordo-cli/src/trees.rs
+++ b/crates/ordo-cli/src/trees.rs
@@ -216,10 +216,6 @@ impl Trees {
 
     /// D31: the first git tree whose HEAD differs from the definitions commit, as a message
     /// naming both ids.
-    #[cfg_attr(
-        not(test),
-        expect(dead_code, reason = "the pipeline driver uses it; it follows in P1a")
-    )]
     pub fn head_mismatch(&self, commit: &str) -> Option<String> {
         self.records
             .iter()
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t14-39.patch"
Remove-Item "$env:TEMP\p1-t14-39.patch"
```

File `crates/ordo-cli/tests/pipeline.rs` (full contents):

```rust
//! Pipeline runs in the operator client, end to end in a pseudo-terminal (spec 11; D28-D31,
//! D35, D38, D46): the input form, the approval document, approve steps, `::set` values reaching
//! later steps, references to earlier gates, waivers and finally steps.

mod common;

use common::{Fixture, code, document_hash, record};

const FLOW: &str = r#"schema = 1
id = "flow"
kind = "pipeline"
title = "flow {{ inputs.target }}"
locks = ["host:{{ inputs.target }}"]
[inputs.target]
type = "choice"
choices.glob = ".ordo/targets/*"
[inputs.count]
type = "int"
[[stages]]
id = "check"
  [[stages.steps]]
  id = "check"
  type = "run"
  executor = "sh"
  script = "echo checking $ORDO_INPUT_TARGET $ORDO_INPUT_COUNT\nordo_set x seven\nordo_gate n 7"
  sets = ["x"]
  [[stages.steps.gates]]
  name = "n"
  eq = "7"
  [[stages.steps]]
  id = "ok"
  type = "approve"
  show = ["check.output", "check.gates"]
[[stages]]
id = "real"
  [[stages.steps]]
  id = "real"
  type = "run"
  executor = "sh"
  script = "echo got $ORDO_VAR_CHECK_X\nordo_gate m 7"
  [[stages.steps.gates]]
  name = "m"
  eq = "${steps.check.gates.n}"
[[finally]]
id = "cleanup"
type = "run"
when = "always"
executor = "sh"
script = "echo cleanup"
no_gates = "cleanup"
"#;

const FAIL: &str = r#"schema = 1
id = "fail"
kind = "pipeline"
title = "fail"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "ordo_gate n 8"
  [[stages.steps.gates]]
  name = "n"
  eq = "7"
  waivable = true
[[finally]]
id = "always1"
type = "run"
when = "always"
executor = "sh"
script = "echo always"
no_gates = "cleanup"
[[finally]]
id = "offer1"
type = "run"
when = "offer"
executor = "sh"
script = "echo offered"
no_gates = "cleanup"
"#;

const GATE_FIRST: &str = r#"schema = 1
id = "gatefirst"
kind = "pipeline"
title = "approve first"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "go"
  type = "approve"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo a"
  no_gates = "demo"
[[finally]]
id = "cleanup"
type = "run"
when = "always"
executor = "sh"
script = "echo cleanup"
no_gates = "cleanup"
"#;

fn with_pipelines(f: &Fixture) {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(".ordo/pipelines/flow.toml", FLOW);
    f.put(".ordo/pipelines/fail.toml", FAIL);
    f.put(".ordo/pipelines/gatefirst.toml", GATE_FIRST);
    f.put(".ordo/targets/alpha", "");
    f.put(".ordo/targets/beta", "");
}

/// The last hash printed after `label`.
fn last_hash(text: &str, label: &str) -> String {
    let at = text
        .rfind(label)
        .unwrap_or_else(|| panic!("no {label:?} in:\n{text}"));
    text[at + label.len()..].chars().take(64).collect()
}

fn whats(r: &serde_json::Value) -> Vec<String> {
    r["approvals"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| a["what"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn start_refuses_in_an_agent_context() {
    let f = Fixture::new("start-agent");
    with_pipelines(&f);
    let o = f.run(&["start", "flow"], "");
    assert_eq!(code(&o), 14);
}

#[test]
fn a_pipeline_runs_with_an_approve_step_set_values_and_references() {
    let f = Fixture::new("flow");
    with_pipelines(&f);
    let mut pty = f.pty(&["start", "flow", "--input", "count=3"]);
    pty.expect("input target (number");
    pty.type_line("1");
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(text.contains("flow: flow alpha"), "{text}");
    assert!(
        text.contains("# ORDO_VAR_CHECK_X: assigned at step start from step check"),
        "{text}"
    );
    let hash = document_hash(&text);
    pty.type_line(&hash[..8]);
    let text = pty.expect("approve step ok: type");
    assert!(text.contains("checking alpha 3"), "{text}");
    let step_hash = last_hash(&text, "step document sha256: ");
    pty.type_line(&step_hash[..8]);
    pty.expect("succeeded");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["kind"], "pipeline");
    assert_eq!(r["state"], "succeeded");
    assert_eq!(r["title"], "flow alpha");
    assert_eq!(r["inputs"]["target"], "alpha");
    assert_eq!(r["inputs"]["count"], "3");
    assert_eq!(whats(&r), ["run", "step:ok"]);
    assert_eq!(r["approvals"][0]["sha256"], hash.as_str());
    assert_eq!(r["approvals"][1]["sha256"], step_hash.as_str());
    let steps = r["steps"].as_array().cloned().unwrap_or_default();
    let ids: Vec<&str> = steps.iter().filter_map(|s| s["id"].as_str()).collect();
    assert_eq!(ids, ["check", "ok", "real"]);
    assert_eq!(steps[1]["type"], "approve");
    assert!(
        steps[2]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("seven"),
        "{}",
        steps[2]["text"]
    );
    assert_eq!(steps[2]["gates"][0]["resolved"]["eq"], "7");
    assert_eq!(steps[2]["gates"][0]["result"], "pass");
    assert_eq!(steps[2]["locks"][0], "host:alpha");
    assert_eq!(r["finally"][0]["id"], "cleanup");
    assert_eq!(r["finally"][0]["n"], 4);
    assert_eq!(r["finally"][0]["outcome"], "passed");
}

#[test]
fn declining_at_an_approve_step_rejects_the_run_and_runs_always_finally_steps() {
    let f = Fixture::new("flow-decline");
    with_pipelines(&f);
    let mut pty = f.pty(&[
        "start",
        "flow",
        "--input",
        "count=3",
        "--input",
        "target=beta",
    ]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("approve step ok: type");
    pty.type_line("n");
    pty.expect("earlier steps ran");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "rejected");
    assert_eq!(r["reason"], "declined");
    assert_eq!(r["steps"][0]["outcome"], "passed");
    assert_eq!(r["steps"][1]["outcome"], "failed");
    assert_eq!(r["finally"][0]["outcome"], "passed");
}

#[test]
fn a_waiver_in_a_pipeline_is_recorded_per_step_and_gate() {
    let f = Fixture::new("pwaive");
    with_pipelines(&f);
    let mut pty = f.pty(&["start", "fail"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("a: gate n failed and is waivable");
    pty.type_line("eight is fine");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(whats(&r), ["run", "waiver:a/n"]);
    assert_eq!(r["steps"][0]["outcome"], "waived");
    let finally: Vec<&str> = r["finally"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["outcome"].as_str())
        .collect();
    assert_eq!(finally, ["passed", "passed"]);
}

#[test]
fn after_a_failure_always_steps_run_and_offer_steps_are_asked_d46() {
    let f = Fixture::new("poffer");
    with_pipelines(&f);
    let mut pty = f.pty(&["start", "fail"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("note to waive it");
    pty.type_line("");
    pty.expect("run finally step offer1");
    pty.type_line("y");
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed");
    assert_eq!(whats(&r), ["run", "finally:offer1"]);
    assert_eq!(r["finally"][0]["outcome"], "passed");
    assert_eq!(r["finally"][1]["outcome"], "passed");
    assert_eq!(r["finally"][1]["n"], 3);
}

#[test]
fn finally_steps_are_skipped_when_no_run_step_was_spawned_d46() {
    let f = Fixture::new("pskip");
    with_pipelines(&f);
    let mut pty = f.pty(&["start", "gatefirst"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("approve step go: type");
    pty.type_line("n");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "rejected");
    assert_eq!(r["finally"][0]["outcome"], "skipped");
    assert_eq!(r["finally"][0]["rc"], serde_json::Value::Null);
}

const SECRET: &str = r#"schema = 1
id = "secret"
kind = "pipeline"
title = "secret"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "ordo_gate tok \"tok-$(echo abc)\""
  [[stages.steps.gates]]
  name = "tok"
  match = "tok-.*"
  [[stages.steps]]
  id = "b"
  type = "run"
  executor = "sh"
  script = "ordo_gate same \"tok-$(echo abc)\""
  [[stages.steps.gates]]
  name = "same"
  eq = "${steps.a.gates.tok}"
"#;

#[test]
fn references_resolve_from_raw_values_and_the_record_holds_them_redacted() {
    let f = Fixture::new("predact");
    with_pipelines(&f);
    f.edit_project(
        "[policy.release]",
        "[[policy.redact]]\nname = \"tok\"\npattern = 'tok-[a-z]+'\n[policy.release]",
    );
    f.put(".ordo/pipelines/secret.toml", SECRET);
    let mut pty = f.pty(&["start", "secret"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "succeeded");
    assert_eq!(r["steps"][1]["gates"][0]["result"], "pass");
    assert_eq!(
        r["steps"][1]["gates"][0]["resolved"]["eq"],
        "[REDACTED:tok]"
    );
    assert_eq!(r["steps"][1]["gates"][0]["actual"], "[REDACTED:tok]");
    assert!(!r.to_string().contains("tok-abc"), "{r}");
}

const NUL_VALUE: &str = r#"schema = 1
id = "crvalue"
kind = "pipeline"
title = "cr value"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "printf '::set %s x=one\\000two\\n' \"$ORDO_NONCE\"\nexit 1"
  sets = ["x"]
  no_gates = "demo"
[[finally]]
id = "after"
type = "run"
when = "always"
executor = "sh"
script = "echo \"got [$ORDO_VAR_A_X]\""
no_gates = "cleanup"
"#;

#[test]
fn a_value_with_nul_is_never_exported_and_the_run_goes_on_d28() {
    let f = Fixture::new("pcr");
    with_pipelines(&f);
    f.put(".ordo/pipelines/crvalue.toml", NUL_VALUE);
    let mut pty = f.pty(&["start", "crvalue"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("got []");
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed");
    let warnings = r["steps"][0]["warnings"].to_string();
    assert!(warnings.contains("var-not-exported"), "{warnings}");
    assert_eq!(r["finally"][0]["outcome"], "passed");
    let text = r["finally"][0]["text"].as_str().unwrap_or_default();
    assert!(text.contains("# ORDO_VAR_A_X:"), "{text}");
    assert!(text.contains("unset ORDO_VAR_A_X"), "{text}");
}

#[test]
fn an_approve_step_refuses_an_output_that_changed_since_the_step_ran_d29() {
    let f = Fixture::new("ptamper");
    with_pipelines(&f);
    let runs = f.project_state().join("runs");
    let runs = runs.to_string_lossy().replace('\\', "/");
    let tamper = format!(
        r#"schema = 1
id = "tamper"
kind = "pipeline"
title = "tamper"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo hello"
  no_gates = "demo"
  [[stages.steps]]
  id = "b"
  type = "run"
  executor = "sh"
  script = "for f in '{runs}'/*/steps/1/out.raw; do echo changed >> \"$f\"; done"
  no_gates = "demo"
  [[stages.steps]]
  id = "ok"
  type = "approve"
  show = ["a.output"]
"#
    );
    f.put(".ordo/pipelines/tamper.toml", &tamper);
    let mut pty = f.pty(&["start", "tamper"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("n to decline, Ctrl-C to cancel:");
    let doc = &text[text.find("approve step ok").unwrap_or_default()..];
    assert!(
        doc.contains("a.output: output changed or unreadable since the step ran"),
        "{text}"
    );
    assert!(!doc.contains("hello"), "{text}");
    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
    pty.expect("that is not the step document's hash");
    pty.type_line("n");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "rejected");
    assert_eq!(whats(&r), ["run"]);
}

const CANCEL_FINALLY: &str = r#"schema = 1
id = "cfin"
kind = "pipeline"
title = "cancel in finally"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "exit 1"
  no_gates = "demo"
[[finally]]
id = "slow"
type = "run"
when = "always"
executor = "sh"
script = "echo slow-$((1 + 1))\nwhile :; do :; done"
no_gates = "cleanup"
[[finally]]
id = "two"
type = "run"
when = "always"
executor = "sh"
script = "echo two-ran"
no_gates = "cleanup"
[[finally]]
id = "three"
type = "run"
when = "offer"
executor = "sh"
script = "echo three-ran"
no_gates = "cleanup"
"#;

#[test]
fn a_cancel_during_finally_offers_the_remaining_finally_steps_d66() {
    let f = Fixture::new("pcfin");
    with_pipelines(&f);
    f.put(".ordo/pipelines/cfin.toml", CANCEL_FINALLY);
    let mut pty = f.pty(&["start", "cfin"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("slow-2");
    pty.type_bytes(b"\x03");
    pty.expect("cancel the run? [y/N]");
    pty.type_line("y");
    let text = pty.expect("run finally step two");
    assert!(
        text.contains("ALWAYS: finally step two is a cleanup"),
        "{text}"
    );
    pty.type_line("y");
    pty.expect("run finally step three");
    pty.type_bytes(b"\x03");
    // The run had failed before the cancel: its result stays failed.
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed");
    let outcomes: Vec<&str> = r["finally"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["outcome"].as_str())
        .collect();
    assert_eq!(outcomes, ["cancelled", "passed", "skipped"]);
    assert_eq!(whats(&r), ["run", "finally:two"]);
}

#[test]
fn a_step_whose_started_event_cannot_be_written_is_not_spawned() {
    let f = Fixture::new("pjournal");
    with_pipelines(&f);
    let flag = f.project_state().join("go");
    let broken = format!(
        r#"schema = 1
id = "broken"
kind = "pipeline"
title = "journal breaks"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo a-$((1 + 1))\nwhile [ ! -e '{}' ]; do :; done"
  no_gates = "demo"
  [[stages.steps]]
  id = "b"
  type = "run"
  executor = "sh"
  script = "echo b-$((1 + 1))"
  no_gates = "demo"
"#,
        flag.to_string_lossy().replace('\\', "/")
    );
    f.put(".ordo/pipelines/broken.toml", &broken);
    let mut pty = f.pty(&["start", "broken"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("a-2");
    // The journal becomes unwritable while step a runs: a directory where the file was.
    let runs = f.project_state().join("runs");
    for run in std::fs::read_dir(&runs).unwrap_or_else(|e| panic!("{e}")) {
        let events = run
            .unwrap_or_else(|e| panic!("{e}"))
            .path()
            .join("events.jsonl");
        std::fs::remove_file(&events).unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir(&events).unwrap_or_else(|e| panic!("{e}"));
    }
    std::fs::write(&flag, "").unwrap_or_else(|e| panic!("{e}"));
    pty.expect("journal-failed");
    pty.wait();
    assert!(!pty.text().contains("b-2"), "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed");
    assert_eq!(r["reason"], "journal-failed");
    assert_eq!(r["steps"][0]["outcome"], "passed");
    assert_eq!(r["steps"][1]["outcome"], "failed");
    assert_eq!(r["steps"][1]["rc"], serde_json::Value::Null);
    assert_eq!(r["steps"][1]["warnings"][0]["code"], "journal-failed");
}
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 66 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/approve.rs' 'crates/ordo-cli/src/ctx.rs' 'crates/ordo-cli/src/driver.rs' 'crates/ordo-cli/src/main.rs' 'crates/ordo-cli/src/pipeline.rs' 'crates/ordo-cli/src/prun.rs' 'crates/ordo-cli/src/runs.rs' 'crates/ordo-cli/src/trees.rs' 'crates/ordo-cli/tests/pipeline.rs'
  git commit -q -m 'P1-T14: the operator client runs pipelines'
  "committed P1-T14"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T14
```

### P1-T15: agent commands for pipelines

**Goal:** Agent commands for pipelines: `pipelines`, `submit pipeline`, `validate` detection, and what `wait` and `status` report.

**Files**

- Modify `crates/ordo-cli/src/agent.rs` (blob `4661892cc6b3f67416c2da7a7a5869ed1b66786a`)
- Modify `crates/ordo-cli/src/driver.rs` (blob `151218dd63e70d2d2bcade0fa044338e38c4cd97`)
- Modify `crates/ordo-cli/src/main.rs` (blob `67664bd2ea43906e101df69c636cb77b5a4f0460`)
- Modify `crates/ordo-cli/src/read.rs` (blob `f3f42e9b2119b745731f2e4b0362cf364313d461`)
- Modify `crates/ordo-cli/tests/common/mod.rs` (blob `b107e60611a09a9e3b3db54d8f2df14e5b8ceff5`)
- Modify `crates/ordo-cli/tests/pipeline.rs` (blob `fc3b668cf8f8155d6f7de45f11bcc750382272f0`)
- Modify `crates/ordo-config/src/lib.rs` (blob `2046507c2a5e468280ba79f4a5d6c205f086fa9b`)

**Step 1 — write the files**

File `crates/ordo-cli/src/agent.rs` (exact diff; save the block as `$env:TEMP\p1-t15-40.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/agent.rs b/crates/ordo-cli/src/agent.rs
index 439d639..4661892 100644
--- a/crates/ordo-cli/src/agent.rs
+++ b/crates/ordo-cli/src/agent.rs
@@ -1,14 +1,19 @@
-//! Agent commands that submit (spec 13.1): `executors`, `validate`, `submit block`, `withdraw`.
+//! Agent commands that submit (spec 13.1): `executors`, `pipelines`, `validate`, `submit block`,
+//! `submit pipeline`, `withdraw`.
 //! None of them executes or approves anything (hard rule 4).
 
+use std::collections::BTreeMap;
 use std::io::Read;
 use std::path::Path;
 
+use ordo_config::inputs::{check_given, discover, parse_pair};
+use ordo_model::pipeline::{InputValue, Pipeline, StartKind, StartRequest};
+
 use ordo_config::check::{BlockError, check_block, lints};
 use ordo_exec::env::resolve_program;
 use ordo_model::Submission;
 use ordo_store::QueueState;
-use serde_json::json;
+use serde_json::{Value, json};
 
 use crate::ctx::{self, Project, var};
 use crate::exit::{CmdResult, Exit, Fail};
@@ -91,21 +96,162 @@ pub fn executors(flag: Option<&Path>, as_json: bool) -> CmdResult {
     Ok(Exit::Ok)
 }
 
-/// `ordo validate <file|->`.
-pub fn validate(flag: Option<&Path>, file: &str) -> CmdResult {
-    let project = ctx::load_project(flag)?;
+/// What `validate` reads (D53).
+#[derive(Debug, Clone, Copy, PartialEq, Eq)]
+pub enum Kind {
+    /// A block submission (JSON).
+    Block,
+    /// A pipeline start request (JSON).
+    Start,
+    /// A pipeline file (TOML).
+    Pipeline,
+    /// A project config (TOML).
+    Project,
+}
+
+impl Kind {
+    /// Parses `--kind`.
+    pub fn parse(text: &str) -> Result<Kind, Fail> {
+        match text {
+            "block" => Ok(Kind::Block),
+            "start" => Ok(Kind::Start),
+            "pipeline" => Ok(Kind::Pipeline),
+            "project" => Ok(Kind::Project),
+            other => Err(Fail::new(
+                Exit::Usage,
+                format!("--kind {other}: block, start, pipeline or project"),
+            )),
+        }
+    }
+}
+
+/// D53: the first non-whitespace character after an optional UTF-8 byte order mark decides:
+/// `{` is JSON (a block or a start request by its `kind`), anything else TOML (a pipeline when
+/// it has a top-level `kind` key, else a project config).
+pub fn detect(text: &str) -> Kind {
+    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
+    if body.trim_start().starts_with('{') {
+        return match ordo_config::submission_kind(body).as_deref() {
+            Some("start") => Kind::Start,
+            _ => Kind::Block,
+        };
+    }
+    if ordo_config::toml_has_key(body, "kind") == Some(true) {
+        Kind::Pipeline
+    } else {
+        Kind::Project
+    }
+}
+
+/// `ordo validate <file|-> [--kind ...]` (D53).
+pub fn validate(flag: Option<&Path>, file: &str, kind: Option<&str>) -> CmdResult {
     let text = read_input(file)?;
-    checked_block(&project, &text)?;
-    println!("valid");
+    let kind = match kind {
+        Some(k) => Kind::parse(k)?,
+        None => detect(&text),
+    };
+    let body = text.strip_prefix('\u{feff}').unwrap_or(&text);
+    if kind == Kind::Project {
+        let config = ordo_config::project_from_toml(body)
+            .map_err(|e| Fail::new(Exit::Invalid, format!("project config: {e}")))?;
+        let errors = ordo_config::check::check_project(&config);
+        if !errors.is_empty() {
+            return Err(Fail::new(Exit::Invalid, errors.join("; ")));
+        }
+        println!("valid project config");
+        return Ok(Exit::Ok);
+    }
+    let project = ctx::load_project(flag)?;
+    match kind {
+        Kind::Block => {
+            checked_block(&project, body)?;
+            println!("valid");
+        }
+        Kind::Start => {
+            let request = ordo_config::start_from_json(body)
+                .map_err(|e| Fail::new(Exit::Invalid, format!("start request: {e}")))?;
+            checked_start(&project, &request.pipeline, &request.inputs)?;
+            println!("valid start request");
+        }
+        Kind::Pipeline | Kind::Project => {
+            let pipe = ordo_config::pipeline_from_toml(file, body)
+                .map_err(|e| Fail::new(Exit::Invalid, format!("pipeline: {e}")))?;
+            let (errors, forbid) = ordo_config::pipeline::check_pipeline(
+                &project.config,
+                &pipe,
+                &project.defs.scripts,
+            );
+            if !errors.is_empty() {
+                return Err(Fail::new(Exit::Invalid, errors.join("; ")));
+            }
+            if !forbid.is_empty() {
+                return Err(Fail::new(
+                    Exit::Policy,
+                    format!("forbidden: {}", forbid.join("; ")),
+                ));
+            }
+            println!("valid pipeline");
+        }
+    }
     Ok(Exit::Ok)
 }
 
-/// `ordo submit block <file|->`: checks, then writes the submission into the queue as given.
-pub fn submit_block(flag: Option<&Path>, file: &str, as_json: bool) -> CmdResult {
+/// Checks a start request's pipeline and given inputs against the definitions (section 7.4):
+/// input names, types, string patterns and glob choices; exit 10 otherwise.
+fn checked_start<'a>(
+    project: &'a Project,
+    id: &str,
+    given: &BTreeMap<String, InputValue>,
+) -> Result<&'a Pipeline, Fail> {
+    let loaded = project
+        .defs
+        .pipelines
+        .get(id)
+        .ok_or_else(|| Fail::new(Exit::Invalid, format!("pipeline {id} is not defined")))?;
+    let tree = ctx::definitions_tree(project)?;
+    let choices =
+        discover(&loaded.pipeline, tree.as_ref()).map_err(|e| Fail::new(Exit::Invalid, e))?;
+    check_given(&loaded.pipeline, given, &choices)
+        .map_err(|e| Fail::new(Exit::Invalid, e.join("; ")))?;
+    Ok(&loaded.pipeline)
+}
+
+/// `ordo submit pipeline <id> --input k=v... [--context <text>] [--json]`: queues a start
+/// request (section 7.4); inputs not given are asked for when the human takes it (D35).
+pub fn submit_pipeline(
+    flag: Option<&Path>,
+    id: &str,
+    pairs: &[String],
+    context: Option<&str>,
+    as_json: bool,
+) -> CmdResult {
     let project = ctx::load_project(flag)?;
-    let text = read_input(file)?;
-    checked_block(&project, &text)?;
-    let state = ctx::state(&project, true)?;
+    let mut inputs = BTreeMap::new();
+    for pair in pairs {
+        let (k, v) = parse_pair(pair).map_err(|e| Fail::new(Exit::Invalid, e))?;
+        if inputs.insert(k.clone(), InputValue::Text(v)).is_some() {
+            return Err(Fail::new(
+                Exit::Invalid,
+                format!("--input {k} is given twice"),
+            ));
+        }
+    }
+    checked_start(&project, id, &inputs)?;
+    let request = StartRequest {
+        schema: 1,
+        kind: StartKind::Start,
+        pipeline: id.to_owned(),
+        inputs,
+        context: context.map(str::to_owned),
+        submitted_by: None,
+    };
+    let text =
+        serde_json::to_string(&request).map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
+    enqueue(&project, &text, as_json)
+}
+
+fn enqueue(project: &Project, text: &str, as_json: bool) -> CmdResult {
+    let state = ctx::state(project, true)?;
     let suffix = ordo_store::files::random_hex(2)
         .map_err(|e| Fail::new(Exit::Internal, format!("random: {e}")))?;
     let id = ordo_store::files::new_id('s', jiff::Timestamp::now(), &suffix);
@@ -124,6 +270,74 @@ pub fn submit_block(flag: Option<&Path>, file: &str, as_json: bool) -> CmdResult
     Ok(Exit::Ok)
 }
 
+/// `ordo pipelines [--json]`: id, kind, title (untemplated), inputs with types and discovered
+/// glob choices, and whether it needs a definitions ref (D33).
+pub fn pipelines(flag: Option<&Path>, as_json: bool) -> CmdResult {
+    let project = ctx::load_project(flag)?;
+    let tree = ctx::definitions_tree(&project)?;
+    let from_ref = matches!(project.source, ctx::Source::Ref { .. });
+    let mut list = Vec::new();
+    for (id, loaded) in &project.defs.pipelines {
+        let p = &loaded.pipeline;
+        let choices = discover(p, tree.as_ref()).map_err(|e| Fail::new(Exit::Invalid, e))?;
+        let inputs: Vec<_> = p
+            .inputs
+            .iter()
+            .map(|(name, spec)| {
+                json!({ "name": name, "type": spec.input_type, "multi": spec.multi,
+                        "pattern": spec.pattern, "choices": choices.get(name) })
+            })
+            .collect();
+        let command = p
+            .inputs
+            .values()
+            .any(|s| s.choices.as_ref().is_some_and(|c| c.command.is_some()));
+        list.push(
+            json!({ "id": id, "kind": p.kind, "title": p.title, "path": loaded.path,
+                          "inputs": inputs, "needs_definitions_ref": command && !from_ref }),
+        );
+    }
+    if as_json {
+        println!("{}", json!({ "schema": 1, "pipelines": list }));
+        return Ok(Exit::Ok);
+    }
+    for p in &list {
+        let marker = if p["needs_definitions_ref"] == true {
+            "  (needs definitions ref)"
+        } else {
+            ""
+        };
+        println!(
+            "{}: {}{marker}",
+            p["id"].as_str().unwrap_or_default(),
+            p["title"].as_str().unwrap_or_default()
+        );
+        for i in p["inputs"].as_array().into_iter().flatten() {
+            let choices = i["choices"]
+                .as_array()
+                .map(|c| {
+                    let names: Vec<&str> = c.iter().filter_map(Value::as_str).collect();
+                    format!(" [{}]", names.join(", "))
+                })
+                .unwrap_or_default();
+            println!(
+                "  input {}: {}{choices}",
+                i["name"].as_str().unwrap_or_default(),
+                i["type"].as_str().unwrap_or_default()
+            );
+        }
+    }
+    Ok(Exit::Ok)
+}
+
+/// `ordo submit block <file|->`: checks, then writes the submission into the queue as given.
+pub fn submit_block(flag: Option<&Path>, file: &str, as_json: bool) -> CmdResult {
+    let project = ctx::load_project(flag)?;
+    let text = read_input(file)?;
+    checked_block(&project, &text)?;
+    enqueue(&project, &text, as_json)
+}
+
 /// `ordo withdraw <sub-id>`.
 pub fn withdraw(flag: Option<&Path>, id: &str) -> CmdResult {
     if !ordo_store::files::is_id('s', id) {
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t15-40.patch"
Remove-Item "$env:TEMP\p1-t15-40.patch"
```

File `crates/ordo-cli/src/driver.rs` (exact diff; save the block as `$env:TEMP\p1-t15-41.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/driver.rs b/crates/ordo-cli/src/driver.rs
index bb13f99..151218d 100644
--- a/crates/ordo-cli/src/driver.rs
+++ b/crates/ordo-cli/src/driver.rs
@@ -880,6 +880,7 @@ pub fn ask_waivers(
 ) -> Vec<Input> {
     let mut answers = Vec::new();
     for gate in gates {
+        let _ = journal("waiting", json!({ "next": format!("waiver {step}") }));
         let at_step = if step == STEP_ID {
             String::new()
         } else {
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t15-41.patch"
Remove-Item "$env:TEMP\p1-t15-41.patch"
```

File `crates/ordo-cli/src/main.rs` (exact diff; save the block as `$env:TEMP\p1-t15-42.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/main.rs b/crates/ordo-cli/src/main.rs
index 422d1a5..67664bd 100644
--- a/crates/ordo-cli/src/main.rs
+++ b/crates/ordo-cli/src/main.rs
@@ -45,6 +45,22 @@ enum Submit {
         #[arg(long)]
         json: bool,
     },
+    /// Queue a pipeline start request (spec 7.4); inputs not given are asked for when the human
+    /// takes it; prints its id.
+    #[command(after_help = "Agent: safe")]
+    Pipeline {
+        /// The pipeline id.
+        id: String,
+        /// An input value, <name>=<value>; repeat for more.
+        #[arg(long = "input")]
+        inputs: Vec<String>,
+        /// Where the request comes from; shown at approval and recorded.
+        #[arg(long)]
+        context: Option<String>,
+        /// Print {"schema":1,"id":...}.
+        #[arg(long)]
+        json: bool,
+    },
 }
 
 #[derive(Subcommand)]
@@ -68,8 +84,18 @@ enum Command {
     /// Check a block submission against the project without queueing it.
     #[command(after_help = "Agent: safe")]
     Validate {
-        /// The submission file, or - for stdin.
+        /// The file (a block or start request, a pipeline, a project config), or - for stdin.
         file: String,
+        /// What it is, instead of the detection (D53): block, start, pipeline or project.
+        #[arg(long)]
+        kind: Option<String>,
+    },
+    /// List the project's pipelines with their inputs and discovered choices.
+    #[command(after_help = "Agent: safe")]
+    Pipelines {
+        /// Print JSON.
+        #[arg(long)]
+        json: bool,
     },
     /// Queue a submission for the human.
     #[command(subcommand, after_help = "Agent: safe")]
@@ -203,8 +229,15 @@ fn main() -> ExitCode {
     let result = match cli.command {
         Command::Schema { name, write } => schema(name.as_deref(), write),
         Command::Executors { json } => agent::executors(project, json),
-        Command::Validate { file } => agent::validate(project, &file),
+        Command::Validate { file, kind } => agent::validate(project, &file, kind.as_deref()),
+        Command::Pipelines { json } => agent::pipelines(project, json),
         Command::Submit(Submit::Block { file, json }) => agent::submit_block(project, &file, json),
+        Command::Submit(Submit::Pipeline {
+            id,
+            inputs,
+            context,
+            json,
+        }) => agent::submit_pipeline(project, &id, &inputs, context.as_deref(), json),
         Command::Withdraw { id } => agent::withdraw(project, &id),
         Command::Wait {
             id,
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t15-42.patch"
Remove-Item "$env:TEMP\p1-t15-42.patch"
```

File `crates/ordo-cli/src/read.rs` (exact diff; save the block as `$env:TEMP\p1-t15-43.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/read.rs b/crates/ordo-cli/src/read.rs
index 7873404..f3f42e9 100644
--- a/crates/ordo-cli/src/read.rs
+++ b/crates/ordo-cli/src/read.rs
@@ -70,6 +70,9 @@ struct Seen {
     release_required: bool,
     record: Option<RunRecord>,
     title: String,
+    /// What the run waits for from the human (`approve <step>`, `waiver <step>`, `finally
+    /// <step>`), from the last journal event when it is `waiting`.
+    next: Option<String>,
 }
 
 fn str_of(e: &Event, k: &str) -> Option<String> {
@@ -109,11 +112,17 @@ fn seen(store: &ProjectStore, run: &str) -> Result<Seen, Fail> {
             release_required,
             record,
             title,
+            next: None,
         });
     }
     let last_block = events.iter().rposition(|e| e.ev == "blocked");
     let last_acquired = events.iter().rposition(|e| e.ev == "lock-acquired");
+    let next = events
+        .last()
+        .filter(|e| e.ev == "waiting")
+        .and_then(|e| str_of(e, "next"));
     let state = match (last_block, last_acquired) {
+        _ if next.is_some() => RunState::WaitingHuman,
         (Some(b), a) if a.is_none_or(|a| a < b) => RunState::Blocked,
         _ if events.iter().any(|e| e.ev == "approved") => RunState::Running,
         _ => RunState::AwaitingStart,
@@ -128,9 +137,22 @@ fn seen(store: &ProjectStore, run: &str) -> Result<Seen, Fail> {
         release_required,
         record,
         title,
+        next,
     })
 }
 
+/// D29: the note for a run declined at an approve step.
+fn declined_note(record: Option<&RunRecord>) -> Option<String> {
+    let step = record?.steps.iter().find(|s| {
+        s.step_type == ordo_model::record::StepType::Approve
+            && s.reason.as_deref() == Some("declined")
+    })?;
+    Some(format!(
+        "declined at approve step {}; earlier steps may have run, see the record",
+        step.id
+    ))
+}
+
 impl Seen {
     fn withheld(&self) -> bool {
         (self.release_required || self.release_mismatch) && !self.released
@@ -254,6 +276,9 @@ pub fn show(flag: Option<&Path>, id: &str, as_json: bool, output: bool) -> CmdRe
     let Some(record) = &seen.record else {
         return Ok(Exit::Ok);
     };
+    if let Some(note) = declined_note(Some(record)) {
+        println!("{note}");
+    }
     for t in &record.trees {
         if let Some(head) = &t.head {
             println!("tree {}: HEAD {head}", t.executor);
@@ -459,11 +484,12 @@ fn observe(state: &State, id: &str, until_released: bool) -> Result<Observed, Fa
             let s = seen(store, &run)?;
             let failed = failed_gates(s.record.as_ref());
             let next = match s.state {
-                RunState::WaitingHuman => "waiver block",
-                _ if s.ended && s.withheld() => "release",
-                _ => "none",
+                RunState::WaitingHuman => s.next.clone().unwrap_or_else(|| "waiver block".into()),
+                _ if s.ended && s.withheld() => "release".into(),
+                _ => "none".into(),
             };
-            let mut note = None;
+            let declined = declined_note(s.record.as_ref());
+            let mut note: Option<&str> = declined.as_deref();
             let mut exit = None;
             // --until released: once released, the run's own outcome code, as without it.
             if s.ended && (!until_released || s.released || !s.release_required) {
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t15-43.patch"
Remove-Item "$env:TEMP\p1-t15-43.patch"
```

File `crates/ordo-cli/tests/common/mod.rs` (exact diff; save the block as `$env:TEMP\p1-t15-44.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/tests/common/mod.rs b/crates/ordo-cli/tests/common/mod.rs
index 1d5638a..b107e60 100644
--- a/crates/ordo-cli/tests/common/mod.rs
+++ b/crates/ordo-cli/tests/common/mod.rs
@@ -53,6 +53,9 @@ reason = "no decryption in ordo"
 default = "required"
 "#;
 
+/// A project config with no executors, for `validate`.
+pub const PROJECT_MINIMAL: &str = "schema = 1\nid = \"p\"\nname = \"p\"\n[executors]\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n";
+
 /// The fixture.
 pub struct Fixture {
     /// Everything lives under here.
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t15-44.patch"
Remove-Item "$env:TEMP\p1-t15-44.patch"
```

File `crates/ordo-cli/tests/pipeline.rs` (exact diff; save the block as `$env:TEMP\p1-t15-45.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/tests/pipeline.rs b/crates/ordo-cli/tests/pipeline.rs
index 8ae5619..fc3b668 100644
--- a/crates/ordo-cli/tests/pipeline.rs
+++ b/crates/ordo-cli/tests/pipeline.rs
@@ -540,3 +540,146 @@ id = "only"
     assert_eq!(r["steps"][1]["rc"], serde_json::Value::Null);
     assert_eq!(r["steps"][1]["warnings"][0]["code"], "journal-failed");
 }
+
+#[test]
+fn pipelines_lists_inputs_and_discovered_glob_choices() {
+    let f = Fixture::new("plist");
+    with_pipelines(&f);
+    let o = f.run(&["pipelines", "--json"], "");
+    assert_eq!(code(&o), 0, "{}", common::err(&o));
+    let v: serde_json::Value =
+        serde_json::from_str(&common::out(&o)).unwrap_or_else(|e| panic!("{e}"));
+    let flow = v["pipelines"]
+        .as_array()
+        .into_iter()
+        .flatten()
+        .find(|p| p["id"] == "flow")
+        .cloned()
+        .unwrap_or_default();
+    assert_eq!(flow["title"], "flow {{ inputs.target }}");
+    assert_eq!(flow["needs_definitions_ref"], false);
+    let target = flow["inputs"]
+        .as_array()
+        .into_iter()
+        .flatten()
+        .find(|i| i["name"] == "target")
+        .cloned()
+        .unwrap_or_default();
+    assert_eq!(target["type"], "choice");
+    assert_eq!(target["choices"], serde_json::json!(["alpha", "beta"]));
+}
+
+#[test]
+fn submit_pipeline_checks_inputs_and_the_operator_takes_the_request() {
+    let f = Fixture::new("psubmit");
+    with_pipelines(&f);
+    for bad in [
+        vec!["submit", "pipeline", "flow", "--input", "target=gamma"],
+        vec!["submit", "pipeline", "flow", "--input", "count=three"],
+        vec!["submit", "pipeline", "flow", "--input", "nope=1"],
+        vec!["submit", "pipeline", "absent"],
+    ] {
+        let o = f.run(&bad, "");
+        assert_eq!(code(&o), 10, "{bad:?}: {}", common::err(&o));
+    }
+    let o = f.run(
+        &[
+            "submit",
+            "pipeline",
+            "flow",
+            "--input",
+            "target=beta",
+            "--input",
+            "count=2",
+            "--context",
+            "from a test",
+        ],
+        "",
+    );
+    assert_eq!(code(&o), 0, "{}", common::err(&o));
+    let id = common::out(&o).trim().to_owned();
+    let mut pty = f.pty(&["approve", &id]);
+    let text = pty.expect("approve: type the first 8 hex digits");
+    assert!(text.contains("(fixed by the request)"), "{text}");
+    assert!(text.contains("context: from a test"), "{text}");
+    pty.type_line(&document_hash(&text)[..8]);
+    pty.expect("approve step ok: type");
+    let w = f.run(&["wait", &id, "--json", "--timeout", "1s"], "");
+    assert_eq!(code(&w), 6, "{}", common::err(&w));
+    let v: serde_json::Value =
+        serde_json::from_str(&common::out(&w)).unwrap_or_else(|e| panic!("{e}"));
+    assert_eq!(v["state"], "waiting_human");
+    assert_eq!(v["next"], "approve ok");
+    pty.type_line("n");
+    assert_eq!(pty.wait(), 5, "{}", pty.text());
+    let w = f.run(&["wait", &id, "--json"], "");
+    assert_eq!(code(&w), 5, "{}", common::err(&w));
+    let v: serde_json::Value =
+        serde_json::from_str(&common::out(&w)).unwrap_or_else(|e| panic!("{e}"));
+    assert_eq!(
+        v["note"],
+        "declined at approve step ok; earlier steps may have run, see the record"
+    );
+    let r = record(&f);
+    assert_eq!(r["definition"]["context"], "from a test");
+    assert_eq!(r["inputs"]["target"], "beta");
+}
+
+#[test]
+fn a_queued_request_or_block_that_is_not_utf8_is_invalid() {
+    let block = r#"{"schema":1,"kind":"block","title":"t","executor":"sh","script":"echo hi","no_gates":"x"}"#;
+    for kind in ["start", "block"] {
+        let f = Fixture::new(&format!("putf8-{kind}"));
+        with_pipelines(&f);
+        let o = match kind {
+            "start" => f.run(
+                &["submit", "pipeline", "flow", "--input", "target=beta"],
+                "",
+            ),
+            _ => f.run(&["submit", "block", "-"], block),
+        };
+        assert_eq!(code(&o), 0, "{}", common::err(&o));
+        let id = common::out(&o).trim().to_owned();
+        let queued = f.project_state().join("queue").join(format!("{id}.json"));
+        let mut bytes = std::fs::read(&queued).unwrap_or_else(|e| panic!("{e}"));
+        let at = bytes.len() / 2;
+        bytes.insert(at, 0xff);
+        std::fs::write(&queued, bytes).unwrap_or_else(|e| panic!("{e}"));
+        let mut pty = f.pty(&["approve", &id]);
+        pty.expect("not valid UTF-8");
+        assert_eq!(pty.wait(), 10, "{kind}: {}", pty.text());
+        assert_eq!(record(&f)["state"], "rejected", "{kind}");
+    }
+}
+
+#[test]
+fn validate_detects_what_it_reads_d53() {
+    let f = Fixture::new("pvalidate");
+    with_pipelines(&f);
+    let block = "\u{feff}  {\"schema\":1,\"kind\":\"block\",\"title\":\"t\",\"executor\":\"sh\",\"script\":\"true\",\"no_gates\":\"x\"}";
+    let start = r#"{"schema":1,"kind":"start","pipeline":"flow","inputs":{"target":"alpha"}}"#;
+    let cases: Vec<(String, Vec<&str>, &str)> = vec![
+        (block.to_owned(), vec![], "valid\n"),
+        (start.to_owned(), vec![], "valid start request\n"),
+        (FLOW.to_owned(), vec![], "valid pipeline\n"),
+        (
+            common::PROJECT_MINIMAL.to_owned(),
+            vec![],
+            "valid project config\n",
+        ),
+        (FLOW.to_owned(), vec!["--kind", "project"], ""),
+    ];
+    for (text, extra, said) in cases {
+        let mut args = vec!["validate", "-"];
+        args.extend(extra.iter().copied());
+        let o = f.run(&args, &text);
+        if said.is_empty() {
+            assert_eq!(code(&o), 10, "{args:?}: {}", common::out(&o));
+            continue;
+        }
+        assert_eq!(code(&o), 0, "{args:?}: {}", common::err(&o));
+        assert_eq!(common::out(&o), said);
+    }
+    let bad = start.replace("alpha", "gamma");
+    assert_eq!(code(&f.run(&["validate", "-"], &bad)), 10);
+}
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t15-45.patch"
Remove-Item "$env:TEMP\p1-t15-45.patch"
```

File `crates/ordo-config/src/lib.rs` (exact diff; save the block as `$env:TEMP\p1-t15-46.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-config/src/lib.rs b/crates/ordo-config/src/lib.rs
index fe5b85f..2046507 100644
--- a/crates/ordo-config/src/lib.rs
+++ b/crates/ordo-config/src/lib.rs
@@ -187,6 +187,14 @@ pub fn start_from_json(text: &str) -> Result<StartRequest, LoadError> {
     from_json("start request", text)
 }
 
+/// Whether TOML `text` has the top-level key `key`; `None` when the text is not TOML (D53:
+/// `validate` tells a pipeline from a project config this way).
+pub fn toml_has_key(text: &str, key: &str) -> Option<bool> {
+    text.parse::<toml::Table>()
+        .ok()
+        .map(|t| t.contains_key(key))
+}
+
 /// A queued submission's kind, read leniently from its JSON: `Some("block")`, `Some("start")`,
 /// or whatever string `kind` holds; `None` when the text is not a JSON object with a string
 /// `kind`.
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t15-46.patch"
Remove-Item "$env:TEMP\p1-t15-46.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 66 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/agent.rs' 'crates/ordo-cli/src/driver.rs' 'crates/ordo-cli/src/main.rs' 'crates/ordo-cli/src/read.rs' 'crates/ordo-cli/tests/common/mod.rs' 'crates/ordo-cli/tests/pipeline.rs' 'crates/ordo-config/src/lib.rs'
  git commit -q -m 'P1-T15: agent commands for pipelines'
  "committed P1-T15"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T15
```

### P1-T16: records and rendering for multi-step runs

**Goal:** Records and rendering for multi-step runs; process-only fields absent for steps without a process (D72).

**Files**

- Modify `crates/ordo-cli/src/approve.rs` (blob `c8a2e9f759517e923ccdeca11539bbd9a897ab7f`)
- Modify `crates/ordo-cli/src/driver.rs` (blob `58869322a0936b89a00a1752627aeaafd29a7ca3`)
- Modify `crates/ordo-cli/src/pipeline.rs` (blob `2adf2ff7db869123d88ffd13b45e69d266eb469a`)
- Modify `crates/ordo-cli/src/prun.rs` (blob `32477cced4d133e18f84d28d46655f6d36235964`)
- Modify `crates/ordo-cli/src/read.rs` (blob `40e43db6d3b9dba69a729de5de70842125494253`)
- Modify `crates/ordo-cli/tests/pipeline.rs` (blob `e8dd655b043106abfa1aaa6705ba4d5e9f35ffa9`)
- Modify `crates/ordo-model/src/record.rs` (blob `0126a13a6e10764523464c29b2ae042ae19cfaba`)
- Modify `schema/v1/record.json` (blob `bea8957e3e2302eb6d3eae754bb64e00be399a94`)

`schema/v1/record.json` is regenerated with `cargo run -p ordo-cli -- schema --write`; record_schema stays 1.

**Step 1 — write the files**

File `crates/ordo-cli/src/approve.rs` (exact diff; save the block as `$env:TEMP\p1-t16-47.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/approve.rs b/crates/ordo-cli/src/approve.rs
index 79fd01a..c8a2e9f 100644
--- a/crates/ordo-cli/src/approve.rs
+++ b/crates/ordo-cli/src/approve.rs
@@ -703,7 +703,7 @@ pub fn release(flag: Option<&std::path::Path>, run: &str) -> CmdResult {
         record.title,
         runs::state_name(record.state)
     );
-    for s in &record.steps {
+    for s in record.steps.iter().chain(&record.finally) {
         print_gates(s);
     }
     let mut term = Term::start();
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t16-47.patch"
Remove-Item "$env:TEMP\p1-t16-47.patch"
```

File `crates/ordo-cli/src/driver.rs` (exact diff; save the block as `$env:TEMP\p1-t16-48.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/driver.rs b/crates/ordo-cli/src/driver.rs
index 151218d..5886932 100644
--- a/crates/ordo-cli/src/driver.rs
+++ b/crates/ordo-cli/src/driver.rs
@@ -412,24 +412,24 @@ pub fn run_job(
         stage: job.stage.clone(),
         id: job.id.clone(),
         step_type: StepType::Run,
-        executor: job.name.to_owned(),
-        handoff: job.executor.handoff,
+        executor: Some(job.name.to_owned()),
+        handoff: Some(job.executor.handoff),
         handoff_sha256: run.handoff_sha256.clone(),
         handoff_encoding: match job.executor.handoff {
             Handoff::File => job.executor.file.as_ref().map(FileHandoff::encoding),
             Handoff::Stdin => None,
         },
-        io,
+        io: Some(io),
         text,
         started: Some(started),
         ended: Some(ended),
         rc_expected: job.rc_expected,
         rc: run.rc,
-        killed: run.killed,
+        killed: Some(run.killed),
         outcome: None,
         reason: None,
         locks: job.locks.clone(),
-        normaliser: ordo_exec::normalise::VERSION,
+        normaliser: Some(ordo_exec::normalise::VERSION),
         no_gates: job.no_gates.clone(),
         gates,
         parsed: BTreeMap::new(),
@@ -437,9 +437,9 @@ pub fn run_job(
         vars,
         warnings,
         redactions: streams.rules_mut().counts().clone(),
-        lossy_chars: normalised.lossy,
+        lossy_chars: Some(normalised.lossy),
         artifacts: Vec::new(),
-        output: streams.outputs(),
+        output: Some(streams.outputs()),
     };
     let end = StepEnd {
         cause,
@@ -495,21 +495,21 @@ pub fn unspawned(
         stage: job.stage.clone(),
         id: job.id.clone(),
         step_type: StepType::Run,
-        executor: job.name.to_owned(),
-        handoff: job.executor.handoff,
+        executor: None,
+        handoff: None,
         handoff_sha256: None,
         handoff_encoding: None,
-        io: Io::Pipe,
+        io: None,
         text: rules.value(&job.text),
         started: None,
         ended: None,
         rc_expected: job.rc_expected,
         rc: None,
-        killed: false,
+        killed: None,
         outcome: None,
         reason: None,
         locks: Vec::new(),
-        normaliser: ordo_exec::normalise::VERSION,
+        normaliser: None,
         no_gates: job.no_gates.clone(),
         gates: Vec::new(),
         parsed: BTreeMap::new(),
@@ -520,9 +520,9 @@ pub fn unspawned(
             detail: rules.value(detail),
         }],
         redactions: rules.counts().clone(),
-        lossy_chars: 0,
+        lossy_chars: None,
         artifacts: Vec::new(),
-        output: Default::default(),
+        output: None,
     };
     eprintln!("ordo: step {}: {}: {detail}", job.id, cause_code(cause));
     Ok(Ran {
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t16-48.patch"
Remove-Item "$env:TEMP\p1-t16-48.patch"
```

File `crates/ordo-cli/src/pipeline.rs` (exact diff; save the block as `$env:TEMP\p1-t16-49.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/pipeline.rs b/crates/ordo-cli/src/pipeline.rs
index 04168f3..2adf2ff 100644
--- a/crates/ordo-cli/src/pipeline.rs
+++ b/crates/ordo-cli/src/pipeline.rs
@@ -617,13 +617,14 @@ pub fn step_document(
             ),
             "infos" => json!(r.infos),
             "output" => {
-                let bytes = output(r.n).filter(|b| sha256_hex(b) == r.output.out.sha256);
-                let Some(bytes) = bytes else {
+                let stored = r.output.as_ref().map(|o| o.out.sha256.clone());
+                let bytes = output(r.n).filter(|b| Some(sha256_hex(b)) == stored);
+                let (Some(bytes), Some(sha256)) = (bytes, stored) else {
                     items.push(json!({ "item": item, "changed": OUTPUT_CHANGED }));
                     continue;
                 };
                 let normalised = ordo_exec::normalise::normalise(&bytes);
-                json!({ "text": normalised.lines.join("\n"), "sha256": r.output.out.sha256 })
+                json!({ "text": normalised.lines.join("\n"), "sha256": sha256 })
             }
             _ => Value::Null,
         };
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t16-49.patch"
Remove-Item "$env:TEMP\p1-t16-49.patch"
```

File `crates/ordo-cli/src/prun.rs` (exact diff; save the block as `$env:TEMP\p1-t16-50.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/prun.rs b/crates/ordo-cli/src/prun.rs
index f32109c..32477cc 100644
--- a/crates/ordo-cli/src/prun.rs
+++ b/crates/ordo-cli/src/prun.rs
@@ -12,8 +12,8 @@ use ordo_engine::{Action, Cause, FinallyPlan, Input, Plan, Planned, Run};
 use ordo_exec::template::Fill;
 use ordo_gate::refs::{RunRefs, StepValues};
 use ordo_model::record::{
-    Approval, Definition, DefinitionSource, ExecutorRecord, GateResult, Io, ObligationsRecord,
-    RunKind, RunRecord, RunState, StepOutcome, StepRecord, StepType, Warning,
+    Approval, Definition, DefinitionSource, ExecutorRecord, GateResult, ObligationsRecord, RunKind,
+    RunRecord, RunState, StepOutcome, StepRecord, StepType, Warning,
 };
 use ordo_store::ProjectStore;
 use ordo_store::locks::{HeldLocks, LockError, acquire_all, own_locks};
@@ -156,42 +156,32 @@ fn with_outcome(mut record: StepRecord, engine: &Run, i: usize) -> StepRecord {
 }
 
 /// A record for a step without a process: an approve step, or a step that never started.
-fn bare_step(p: &PStep, prepared: &PPrepared) -> StepRecord {
-    let (step_type, executor, handoff) = match &p.kind {
-        Kind::Approve(_) => (
-            StepType::Approve,
-            String::new(),
-            ordo_model::project::Handoff::Stdin,
-        ),
-        Kind::Run(r) => (
-            StepType::Run,
-            r.step.executor.clone(),
-            prepared
-                .executors
-                .get(&r.step.executor)
-                .map_or(ordo_model::project::Handoff::Stdin, |e| e.executor.handoff),
-        ),
+/// The process fields are absent (D72).
+fn bare_step(p: &PStep) -> StepRecord {
+    let step_type = match &p.kind {
+        Kind::Approve(_) => StepType::Approve,
+        Kind::Run(_) => StepType::Run,
     };
     StepRecord {
         n: p.n,
         stage: p.stage.clone(),
         id: p.id.clone(),
         step_type,
-        executor,
-        handoff,
+        executor: None,
+        handoff: None,
         handoff_sha256: None,
         handoff_encoding: None,
-        io: Io::Pipe,
+        io: None,
         text: p.run().map(|r| r.text.clone()).unwrap_or_default(),
         started: None,
         ended: None,
         rc_expected: p.run().map_or(0, |r| r.step.rc),
         rc: None,
-        killed: false,
+        killed: None,
         outcome: None,
         reason: None,
         locks: Vec::new(),
-        normaliser: ordo_exec::normalise::VERSION,
+        normaliser: None,
         no_gates: p.run().and_then(|r| r.step.no_gates.clone()),
         gates: Vec::new(),
         parsed: BTreeMap::new(),
@@ -199,9 +189,9 @@ fn bare_step(p: &PStep, prepared: &PPrepared) -> StepRecord {
         vars: Vec::new(),
         warnings: Vec::new(),
         redactions: BTreeMap::new(),
-        lossy_chars: 0,
+        lossy_chars: None,
         artifacts: Vec::new(),
-        output: Default::default(),
+        output: None,
     }
 }
 
@@ -417,7 +407,7 @@ impl<'a> Driver<'a> {
                 s.id
             )
         };
-        let mut record = bare_step(s, self.p);
+        let mut record = bare_step(s);
         record.started = Some(now());
         let answer = loop {
             match term.ask(&prompt) {
@@ -619,7 +609,7 @@ fn step_records(d: &Driver) -> (Vec<StepRecord>, Vec<StepRecord>) {
         let record = match (&d.done.ran[i], &d.done.approved[i]) {
             (Some(r), _) => r.record.clone(),
             (None, Some(a)) => a.clone(),
-            (None, None) if d.engine.outcome(i).is_some() => bare_step(s, d.p),
+            (None, None) if d.engine.outcome(i).is_some() => bare_step(s),
             (None, None) => continue,
         };
         let record = with_outcome(record, &d.engine, i);
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t16-50.patch"
Remove-Item "$env:TEMP\p1-t16-50.patch"
```

File `crates/ordo-cli/src/read.rs` (exact diff; save the block as `$env:TEMP\p1-t16-51.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/read.rs b/crates/ordo-cli/src/read.rs
index f3f42e9..40e43db 100644
--- a/crates/ordo-cli/src/read.rs
+++ b/crates/ordo-cli/src/read.rs
@@ -169,15 +169,17 @@ impl Seen {
 fn failed_gates(record: Option<&RunRecord>) -> Vec<String> {
     record
         .into_iter()
-        .flat_map(|r| r.steps.iter())
+        .flat_map(|r| r.steps.iter().chain(&r.finally))
         .flat_map(|s| s.gates.iter())
         .filter(|g| g.result == ordo_model::record::GateResult::Fail)
         .map(|g| g.name.clone())
         .collect()
 }
 
-/// The record as the agent may see it: before release, without output summaries' hashes kept,
-/// actual values, parsed values, vars, infos and step texts' output removed.
+/// The record as the agent may see it: before release, without output summaries, actual
+/// values, parsed values, vars and infos, in main and finally steps. A pipeline step's text and
+/// its gates' resolved operands are withheld too: the text carries earlier steps' `::set` values
+/// (D28) and a resolved operand can carry an earlier gate's actual value (D39).
 fn visible(record: &RunRecord, withheld: bool, mismatch: bool) -> Value {
     let mut v = serde_json::to_value(record).unwrap_or(Value::Null);
     if let Some(o) = v.as_object_mut() {
@@ -189,33 +191,89 @@ fn visible(record: &RunRecord, withheld: bool, mismatch: bool) -> Value {
     if !withheld {
         return v;
     }
-    for step in v["steps"].as_array_mut().into_iter().flatten() {
-        let Some(s) = step.as_object_mut() else {
+    let pipeline = record.kind == ordo_model::record::RunKind::Pipeline;
+    for list in ["steps", "finally"] {
+        for step in v[list].as_array_mut().into_iter().flatten() {
+            withhold_step(step, pipeline);
+        }
+    }
+    v
+}
+
+fn withhold_step(step: &mut Value, pipeline: bool) {
+    let Some(s) = step.as_object_mut() else {
+        return;
+    };
+    for k in [
+        "parsed",
+        "infos",
+        "vars",
+        "output",
+        "redactions",
+        "lossy_chars",
+    ] {
+        s.remove(k);
+    }
+    if pipeline {
+        s.remove("text");
+    }
+    for gate in s
+        .get_mut("gates")
+        .and_then(Value::as_array_mut)
+        .into_iter()
+        .flatten()
+    {
+        let Some(g) = gate.as_object_mut() else {
             continue;
         };
-        for k in [
-            "parsed",
-            "infos",
-            "vars",
-            "output",
-            "redactions",
-            "lossy_chars",
-        ] {
-            s.remove(k);
+        g.remove("actual");
+        g.remove("line");
+        if pipeline {
+            g.remove("resolved");
         }
-        for gate in s
-            .get_mut("gates")
-            .and_then(Value::as_array_mut)
-            .into_iter()
-            .flatten()
-        {
-            if let Some(g) = gate.as_object_mut() {
-                g.remove("actual");
-                g.remove("line");
-            }
+    }
+}
+
+/// Prints one step's status line, gate table, waivers, and (when released) infos and warnings.
+fn print_step(s: &ordo_model::record::StepRecord, finally: bool, withheld: bool) {
+    let outcome = s.outcome.map(|o| o.as_str()).unwrap_or("?");
+    let place = match (&s.stage, finally) {
+        (_, true) => " (finally)".to_owned(),
+        (Some(stage), false) => format!(" (stage {stage})"),
+        (None, false) => String::new(),
+    };
+    if s.step_type == ordo_model::record::StepType::Approve {
+        println!("step {} {}{place}: approve, {outcome}", s.n, s.id);
+        return;
+    }
+    let rc = s.rc.map_or_else(|| "-".into(), |r| r.to_string());
+    println!(
+        "step {} {}{place}: {outcome} rc {rc} (expected {})",
+        s.n, s.id, s.rc_expected
+    );
+    for g in &s.gates {
+        let expected = serde_json::to_value(&g.declared)
+            .map(|v| v.to_string())
+            .unwrap_or_default();
+        let actual = if withheld {
+            "(withheld)".into()
+        } else {
+            g.actual.clone().unwrap_or_else(|| "-".into())
+        };
+        println!("  {} | {expected} | {actual} | {:?}", g.name, g.result);
+        if let Some(w) = &g.waiver {
+            println!("  waived by {} at {}: {}", w.by, w.at, w.note);
         }
     }
-    v
+    if withheld {
+        return;
+    }
+    for i in &s.infos {
+        println!("  info {} = {}", i.name, i.value);
+    }
+    for w in &s.warnings {
+        println!("  warning {}: {}", w.code, w.detail);
+    }
 }
 
 /// `ordo show <id> [--json] [--output]`.
@@ -287,40 +345,28 @@ pub fn show(flag: Option<&Path>, id: &str, as_json: bool, output: bool) -> CmdRe
     for a in &record.approvals {
         println!("approved {} by {} at {}", a.what, a.by, a.at);
     }
-    for s in &record.steps {
-        let outcome = s.outcome.map(|o| o.as_str()).unwrap_or("?");
-        let rc = s.rc.map_or_else(|| "-".into(), |r| r.to_string());
+    if let Some(commit) = &record.definition.commit {
         println!(
-            "step {} {}: {outcome} rc {rc} (expected {})",
-            s.n, s.id, s.rc_expected
+            "definitions: {} at {commit}",
+            record.definition.git_ref.as_deref().unwrap_or("?")
         );
-        for g in &s.gates {
-            let expected = serde_json::to_value(&g.declared)
-                .map(|v| v.to_string())
-                .unwrap_or_default();
-            let actual = if seen.withheld() {
-                "(withheld)".into()
-            } else {
-                g.actual.clone().unwrap_or_else(|| "-".into())
-            };
-            println!("  {} | {expected} | {actual} | {:?}", g.name, g.result);
-        }
-        if seen.withheld() {
-            continue;
-        }
-        for i in &s.infos {
-            println!("  info {} = {}", i.name, i.value);
-        }
-        for w in &s.warnings {
-            println!("  warning {}: {}", w.code, w.detail);
-        }
+    }
+    for (name, value) in &record.inputs {
+        println!("input {name} = {value:?}");
+    }
+    for s in &record.steps {
+        print_step(s, false, seen.withheld());
+    }
+    for s in &record.finally {
+        print_step(s, true, seen.withheld());
     }
     if seen.withheld() {
         println!("output withheld until release");
         return Ok(Exit::Ok);
     }
     if output {
-        for s in &record.steps {
+        let runs = record.steps.iter().chain(&record.finally);
+        for s in runs.filter(|s| s.step_type == ordo_model::record::StepType::Run) {
             let raw = std::fs::read(
                 store
                     .run_dir(&run)
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t16-51.patch"
Remove-Item "$env:TEMP\p1-t16-51.patch"
```

File `crates/ordo-cli/tests/pipeline.rs` (exact diff; save the block as `$env:TEMP\p1-t16-52.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/tests/pipeline.rs b/crates/ordo-cli/tests/pipeline.rs
index fc3b668..e8dd655 100644
--- a/crates/ordo-cli/tests/pipeline.rs
+++ b/crates/ordo-cli/tests/pipeline.rs
@@ -176,6 +176,18 @@ fn a_pipeline_runs_with_an_approve_step_set_values_and_references() {
     let ids: Vec<&str> = steps.iter().filter_map(|s| s["id"].as_str()).collect();
     assert_eq!(ids, ["check", "ok", "real"]);
     assert_eq!(steps[1]["type"], "approve");
+    for k in [
+        "executor",
+        "handoff",
+        "io",
+        "killed",
+        "normaliser",
+        "lossy_chars",
+        "output",
+    ] {
+        assert!(steps[1].get(k).is_none(), "D72: {k} in an approve step");
+        assert!(steps[0].get(k).is_some(), "{k} missing in a step that ran");
+    }
     assert!(
         steps[2]["text"]
             .as_str()
@@ -274,6 +286,8 @@ fn finally_steps_are_skipped_when_no_run_step_was_spawned_d46() {
     assert_eq!(r["state"], "rejected");
     assert_eq!(r["finally"][0]["outcome"], "skipped");
     assert_eq!(r["finally"][0]["rc"], serde_json::Value::Null);
+    assert!(r["finally"][0].get("executor").is_none(), "D72");
+    assert!(r["finally"][0].get("output").is_none(), "D72");
 }
 
 const SECRET: &str = r#"schema = 1
@@ -683,3 +697,62 @@ fn validate_detects_what_it_reads_d53() {
     let bad = start.replace("alpha", "gamma");
     assert_eq!(code(&f.run(&["validate", "-"], &bad)), 10);
 }
+
+#[test]
+fn before_release_a_pipeline_record_withholds_values_in_every_step() {
+    let f = Fixture::new("pwithhold");
+    with_pipelines(&f);
+    let mut pty = f.pty(&[
+        "start",
+        "flow",
+        "--input",
+        "count=3",
+        "--input",
+        "target=alpha",
+    ]);
+    let text = pty.expect("approve: type the first 8 hex digits");
+    pty.type_line(&document_hash(&text)[..8]);
+    let text = pty.expect("approve step ok: type");
+    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
+    assert_eq!(pty.wait(), 0, "{}", pty.text());
+    let run = record(&f)["run"].as_str().unwrap_or_default().to_owned();
+    let o = f.run(&["show", &run, "--json"], "");
+    assert_eq!(code(&o), 0, "{}", common::err(&o));
+    let v: serde_json::Value =
+        serde_json::from_str(&common::out(&o)).unwrap_or_else(|e| panic!("{e}"));
+    assert_eq!(v["released"], false);
+    for s in v["steps"]
+        .as_array()
+        .into_iter()
+        .flatten()
+        .chain(v["finally"].as_array().into_iter().flatten())
+    {
+        for k in ["text", "vars", "infos", "output"] {
+            assert!(s.get(k).is_none(), "{k} visible in {s}");
+        }
+        for g in s["gates"].as_array().into_iter().flatten() {
+            assert!(
+                g.get("actual").is_none() && g.get("resolved").is_none(),
+                "{g}"
+            );
+        }
+    }
+    assert!(!common::out(&o).contains("seven"), "{}", common::out(&o));
+    let o = f.run(&["show", &run], "");
+    let text = common::out(&o);
+    assert!(text.contains("step 4 cleanup (finally): passed"), "{text}");
+    assert!(
+        text.contains("step 2 ok (stage check): approve, passed"),
+        "{text}"
+    );
+    assert!(text.contains("output withheld until release"), "{text}");
+    assert_eq!(code(&f.run(&["log", &run, "--step", "4"], "")), 8);
+    let mut pty = f.pty(&["release", &run]);
+    pty.expect("release the full record");
+    pty.type_line("y");
+    assert_eq!(pty.wait(), 0, "{}", pty.text());
+    let o = f.run(&["show", &run, "--json"], "");
+    assert!(common::out(&o).contains("seven"), "{}", common::out(&o));
+    let o = f.run(&["show", &run, "--output"], "");
+    assert!(common::out(&o).contains("cleanup"), "{}", common::out(&o));
+}
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t16-52.patch"
Remove-Item "$env:TEMP\p1-t16-52.patch"
```

File `crates/ordo-model/src/record.rs` (exact diff; save the block as `$env:TEMP\p1-t16-53.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-model/src/record.rs b/crates/ordo-model/src/record.rs
index 9f3051e..0126a13 100644
--- a/crates/ordo-model/src/record.rs
+++ b/crates/ordo-model/src/record.rs
@@ -381,17 +381,20 @@ pub struct StepRecord {
     /// The step type.
     #[serde(rename = "type")]
     pub step_type: StepType,
-    /// The executor.
-    pub executor: String,
-    /// The hand-off used.
-    pub handoff: Handoff,
+    /// The executor; absent when no process ran (approve steps, steps never spawned; D72).
+    #[serde(default, skip_serializing_if = "Option::is_none")]
+    pub executor: Option<String>,
+    /// The hand-off used; absent when no process ran (D72).
+    #[serde(default, skip_serializing_if = "Option::is_none")]
+    pub handoff: Option<Handoff>,
     /// The sha256 of the hand-off file's bytes as written, byte order mark included (file
     /// hand-off).
     pub handoff_sha256: Option<String>,
     /// The hand-off file's encoding (file hand-off, D26).
     pub handoff_encoding: Option<crate::project::FileEncoding>,
-    /// The I/O mode.
-    pub io: Io,
+    /// The I/O mode; absent when no process ran (D72).
+    #[serde(default, skip_serializing_if = "Option::is_none")]
+    pub io: Option<Io>,
     /// The step text, preamble plus script (redacted).
     pub text: String,
     /// When it started.
@@ -402,16 +405,18 @@ pub struct StepRecord {
     pub rc_expected: i32,
     /// The actual rc; `None` when killed or not run.
     pub rc: Option<i32>,
-    /// Whether ordo killed it.
-    pub killed: bool,
+    /// Whether ordo killed it; absent when no process ran (D72).
+    #[serde(default, skip_serializing_if = "Option::is_none")]
+    pub killed: Option<bool>,
     /// The outcome.
     pub outcome: Option<StepOutcome>,
     /// Why it failed, when it did: a stable code (`rc`, `gate`, `timeout`, `spawn`, ...).
     pub reason: Option<String>,
     /// The locks it held.
     pub locks: Vec<String>,
-    /// The normaliser version.
-    pub normaliser: u32,
+    /// The normaliser version; absent when no process ran (D72).
+    #[serde(default, skip_serializing_if = "Option::is_none")]
+    pub normaliser: Option<u32>,
     /// The no-gates reason, when declared.
     pub no_gates: Option<String>,
     /// Gates.
@@ -426,12 +431,14 @@ pub struct StepRecord {
     pub warnings: Vec<Warning>,
     /// Redaction counts per rule.
     pub redactions: BTreeMap<String, u64>,
-    /// Replacement characters from lossy decoding.
-    pub lossy_chars: u64,
+    /// Replacement characters from lossy decoding; absent when no process ran (D72).
+    #[serde(default, skip_serializing_if = "Option::is_none")]
+    pub lossy_chars: Option<u64>,
     /// Artifacts.
     pub artifacts: Vec<ArtifactRecord>,
-    /// The stored streams.
-    pub output: Outputs,
+    /// The stored streams; absent when no process ran (D72).
+    #[serde(default, skip_serializing_if = "Option::is_none")]
+    pub output: Option<Outputs>,
 }
 
 /// Obligations opened and closed by the run (P1).
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t16-53.patch"
Remove-Item "$env:TEMP\p1-t16-53.patch"
```

File `schema/v1/record.json` (exact diff; save the block as `$env:TEMP\p1-t16-54.patch`, outside the repository, then apply it):

```diff
diff --git a/schema/v1/record.json b/schema/v1/record.json
index 5114187..bea8957 100644
--- a/schema/v1/record.json
+++ b/schema/v1/record.json
@@ -1035,8 +1035,11 @@
           ]
         },
         "executor": {
-          "description": "The executor.",
-          "type": "string"
+          "description": "The executor; absent when no process ran (approve steps, steps never spawned; D72).",
+          "type": [
+            "string",
+            "null"
+          ]
         },
         "gates": {
           "description": "Gates.",
@@ -1046,8 +1049,15 @@
           }
         },
         "handoff": {
-          "description": "The hand-off used.",
-          "$ref": "#/$defs/Handoff"
+          "description": "The hand-off used; absent when no process ran (D72).",
+          "anyOf": [
+            {
+              "$ref": "#/$defs/Handoff"
+            },
+            {
+              "type": "null"
+            }
+          ]
         },
         "handoff_encoding": {
           "description": "The hand-off file's encoding (file hand-off, D26).",
@@ -1079,12 +1089,22 @@
           }
         },
         "io": {
-          "description": "The I/O mode.",
-          "$ref": "#/$defs/Io"
+          "description": "The I/O mode; absent when no process ran (D72).",
+          "anyOf": [
+            {
+              "$ref": "#/$defs/Io"
+            },
+            {
+              "type": "null"
+            }
+          ]
         },
         "killed": {
-          "description": "Whether ordo killed it.",
-          "type": "boolean"
+          "description": "Whether ordo killed it; absent when no process ran (D72).",
+          "type": [
+            "boolean",
+            "null"
+          ]
         },
         "locks": {
           "description": "The locks it held.",
@@ -1094,8 +1114,11 @@
           }
         },
         "lossy_chars": {
-          "description": "Replacement characters from lossy decoding.",
-          "type": "integer",
+          "description": "Replacement characters from lossy decoding; absent when no process ran (D72).",
+          "type": [
+            "integer",
+            "null"
+          ],
           "format": "uint64",
           "minimum": 0
         },
@@ -1113,8 +1136,11 @@
           ]
         },
         "normaliser": {
-          "description": "The normaliser version.",
-          "type": "integer",
+          "description": "The normaliser version; absent when no process ran (D72).",
+          "type": [
+            "integer",
+            "null"
+          ],
           "format": "uint32",
           "minimum": 0
         },
@@ -1130,8 +1156,15 @@
           ]
         },
         "output": {
-          "description": "The stored streams.",
-          "$ref": "#/$defs/Outputs"
+          "description": "The stored streams; absent when no process ran (D72).",
+          "anyOf": [
+            {
+              "$ref": "#/$defs/Outputs"
+            },
+            {
+              "type": "null"
+            }
+          ]
         },
         "parsed": {
           "description": "Values parsers exposed.",
@@ -1211,23 +1244,16 @@
         "n",
         "id",
         "type",
-        "executor",
-        "handoff",
-        "io",
         "text",
         "rc_expected",
-        "killed",
         "locks",
-        "normaliser",
         "gates",
         "parsed",
         "infos",
         "vars",
         "warnings",
         "redactions",
-        "lossy_chars",
-        "artifacts",
-        "output"
+        "artifacts"
       ]
     },
     "StepType": {
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t16-54.patch"
Remove-Item "$env:TEMP\p1-t16-54.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 66 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/approve.rs' 'crates/ordo-cli/src/driver.rs' 'crates/ordo-cli/src/pipeline.rs' 'crates/ordo-cli/src/prun.rs' 'crates/ordo-cli/src/read.rs' 'crates/ordo-cli/tests/pipeline.rs' 'crates/ordo-model/src/record.rs' 'schema/v1/record.json'
  git commit -q -m 'P1-T16: records and rendering for multi-step runs'
  "committed P1-T16"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T16
```

### P1-T17: raw files are re-hashed on read (D54)

**Goal:** Raw files are re-hashed on read (D54).

**Files**

- Modify `crates/ordo-cli/src/approve.rs` (blob `0d01c5e7a117a1e97b54b21119d788e017fed56f`)
- Modify `crates/ordo-cli/src/read.rs` (blob `610d185e019326be36ebb258d7be6419cb7b1f2f`)
- Modify `crates/ordo-cli/src/runs.rs` (blob `7dd6b850b96d9a27322f984912af1dc3904f5a21`)
- Modify `crates/ordo-cli/tests/read.rs` (blob `97acd26b99e96399ba9a372437d11b467de831b1`)

**Step 1 — write the files**

File `crates/ordo-cli/src/approve.rs` (exact diff; save the block as `$env:TEMP\p1-t17-55.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/approve.rs b/crates/ordo-cli/src/approve.rs
index c8a2e9f..0d01c5e 100644
--- a/crates/ordo-cli/src/approve.rs
+++ b/crates/ordo-cli/src/approve.rs
@@ -698,6 +698,16 @@ pub fn release(flag: Option<&std::path::Path>, run: &str) -> CmdResult {
         println!("{run} is already released");
         return Ok(Exit::Ok);
     }
+    let bad = runs::raw_mismatches(&record, &store.run_dir(run));
+    if !bad.is_empty() {
+        return Err(Fail::new(
+            Exit::State,
+            format!(
+                "{run}: output hash mismatch ({}); not released (D54)",
+                bad.join(", ")
+            ),
+        ));
+    }
     println!(
         "{run}: {} — {}",
         record.title,
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t17-55.patch"
Remove-Item "$env:TEMP\p1-t17-55.patch"
```

File `crates/ordo-cli/src/read.rs` (exact diff; save the block as `$env:TEMP\p1-t17-56.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/read.rs b/crates/ordo-cli/src/read.rs
index 40e43db..610d185 100644
--- a/crates/ordo-cli/src/read.rs
+++ b/crates/ordo-cli/src/read.rs
@@ -70,6 +70,8 @@ struct Seen {
     release_required: bool,
     record: Option<RunRecord>,
     title: String,
+    /// Raw files whose sha256 no longer matches the record (D54), as `step <n> <stream>`.
+    raw_mismatch: Vec<String>,
     /// What the run waits for from the human (`approve <step>`, `waiver <step>`, `finally
     /// <step>`), from the last journal event when it is `waiting`.
     next: Option<String>,
@@ -112,6 +114,7 @@ fn seen(store: &ProjectStore, run: &str) -> Result<Seen, Fail> {
             release_required,
             record,
             title,
+            raw_mismatch: Vec::new(),
             next: None,
         });
     }
@@ -137,6 +140,7 @@ fn seen(store: &ProjectStore, run: &str) -> Result<Seen, Fail> {
         release_required,
         record,
         title,
+        raw_mismatch: Vec::new(),
         next,
     })
 }
@@ -160,9 +164,28 @@ impl Seen {
 
     /// Prints the mismatch warning on stderr, when there is one.
     fn warn(&self, run: &str) {
-        if self.release_mismatch {
+        if self.release_mismatch && self.raw_mismatch.is_empty() {
             eprintln!("ordo: release hash mismatch for {run}");
         }
+        for m in &self.raw_mismatch {
+            eprintln!("ordo: output hash mismatch for {run} {m}");
+        }
+    }
+
+    /// D54: once the release verifies, re-hashes the raw files; a mismatch reads as withheld,
+    /// like a release hash mismatch.
+    fn rehash(&mut self, store: &ProjectStore, run: &str) {
+        if !self.released {
+            return;
+        }
+        let Some(record) = &self.record else {
+            return;
+        };
+        self.raw_mismatch = runs::raw_mismatches(record, &store.run_dir(run));
+        if !self.raw_mismatch.is_empty() {
+            self.released = false;
+            self.release_mismatch = true;
+        }
     }
 }
 
@@ -304,7 +327,8 @@ pub fn show(flag: Option<&Path>, id: &str, as_json: bool, output: bool) -> CmdRe
         }
         Target::Run { id, sub } => (id, sub),
     };
-    let seen = seen(store, &run)?;
+    let mut seen = seen(store, &run)?;
+    seen.rehash(store, &run);
     seen.warn(&run);
     if output && seen.withheld() {
         return Err(Fail::new(
@@ -399,7 +423,8 @@ pub fn log(
     let Target::Run { id: run, .. } = target(store, id)? else {
         return Err(Fail::new(Exit::Withheld, "output withheld: no run yet"));
     };
-    let seen = seen(store, &run)?;
+    let mut seen = seen(store, &run)?;
+    seen.rehash(store, &run);
     seen.warn(&run);
     if seen.withheld() {
         return Err(Fail::new(
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t17-56.patch"
Remove-Item "$env:TEMP\p1-t17-56.patch"
```

File `crates/ordo-cli/src/runs.rs` (exact diff; save the block as `$env:TEMP\p1-t17-57.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/runs.rs b/crates/ordo-cli/src/runs.rs
index 738a872..7dd6b85 100644
--- a/crates/ordo-cli/src/runs.rs
+++ b/crates/ordo-cli/src/runs.rs
@@ -20,6 +20,28 @@ pub fn release_hash(record: &RunRecord) -> Result<String, serde_json::Error> {
     Ok(ordo_exec::process::sha256_hex(&bytes))
 }
 
+/// D54: re-hashes every raw file the record has a sha256 for (`out.raw`, `err.raw` of main and
+/// finally steps) and names each that no longer matches, as `step <n> <stream>`.
+pub fn raw_mismatches(record: &RunRecord, run_dir: &std::path::Path) -> Vec<String> {
+    let mut bad = Vec::new();
+    for s in record.steps.iter().chain(&record.finally) {
+        let dir = run_dir.join("steps").join(s.n.to_string());
+        let Some(output) = &s.output else {
+            continue;
+        };
+        for (stream, summary) in [("out", &output.out), ("err", &output.err)] {
+            if summary.sha256.is_empty() {
+                continue;
+            }
+            let bytes = std::fs::read(dir.join(format!("{stream}.raw"))).unwrap_or_default();
+            if ordo_exec::process::sha256_hex(&bytes) != summary.sha256 {
+                bad.push(format!("step {} {stream}", s.n));
+            }
+        }
+    }
+    bad
+}
+
 /// What a record's release says.
 #[derive(Debug, Clone, Copy, PartialEq, Eq)]
 pub enum ReleaseCheck {
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t17-57.patch"
Remove-Item "$env:TEMP\p1-t17-57.patch"
```

File `crates/ordo-cli/tests/read.rs` (exact diff; save the block as `$env:TEMP\p1-t17-58.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/tests/read.rs b/crates/ordo-cli/tests/read.rs
index e1c5eee..97acd26 100644
--- a/crates/ordo-cli/tests/read.rs
+++ b/crates/ordo-cli/tests/read.rs
@@ -219,3 +219,38 @@ fn a_released_event_without_a_record_release_releases_nothing() {
     let waited = f.run(&["wait", &id, "--until", "released", "--timeout", "1s"], "");
     assert_eq!(code(&waited), 6);
 }
+
+#[test]
+fn a_raw_file_changed_after_release_reads_as_withheld_d54() {
+    let f = Fixture::new("rawtamper");
+    let (id, run, dir) = approved_run(&f);
+    release(&f, &run);
+    let shown = f.run(&["show", &id, "--json"], "");
+    assert_eq!(json(&shown)["released"], true);
+    let raw = dir.join("steps").join("1").join("out.raw");
+    let text = std::fs::read_to_string(&raw).unwrap_or_else(|e| panic!("{e}"));
+    std::fs::write(&raw, text.replace("hello-42", "hello-43")).unwrap_or_else(|e| panic!("{e}"));
+    let warning = format!("ordo: output hash mismatch for {run} step 1 out");
+    let shown = f.run(&["show", &id, "--json"], "");
+    assert_eq!(code(&shown), 0);
+    assert!(err(&shown).contains(&warning), "{}", err(&shown));
+    assert_eq!(json(&shown)["released"], false);
+    assert_eq!(json(&shown)["release_mismatch"], true);
+    assert!(json(&shown)["steps"][0]["gates"][0].get("actual").is_none());
+    let logged = f.run(&["log", &id], "");
+    assert_eq!(code(&logged), 8);
+    assert!(err(&logged).contains(&warning), "{}", err(&logged));
+}
+
+#[test]
+fn release_refuses_when_a_raw_file_no_longer_matches_d54() {
+    let f = Fixture::new("rawrelease");
+    let (_id, run, dir) = approved_run(&f);
+    let raw = dir.join("steps").join("1").join("out.raw");
+    std::fs::write(&raw, "changed\n").unwrap_or_else(|e| panic!("{e}"));
+    let mut pty = f.pty(&["release", &run]);
+    pty.expect("output hash mismatch");
+    assert_eq!(pty.wait(), 13, "{}", pty.text());
+    let text = std::fs::read_to_string(dir.join("record.json")).unwrap_or_else(|e| panic!("{e}"));
+    assert!(text.contains("\"release\": null"), "{text}");
+}
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t17-58.patch"
Remove-Item "$env:TEMP\p1-t17-58.patch"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 66 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/approve.rs' 'crates/ordo-cli/src/read.rs' 'crates/ordo-cli/src/runs.rs' 'crates/ordo-cli/tests/read.rs'
  git commit -q -m 'P1-T17: raw files are re-hashed on read (D54)'
  "committed P1-T17"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T17
```

### P1-T18: P1a fixture pipelines

**Goal:** Generic fixture pipelines over two execution trees with definitions from a ref.

**Files**

- Modify `crates/ordo-cli/src/pipeline.rs` (blob `3d97a6f7483cb3a279bb97365967263a64d8f196`)
- Modify `crates/ordo-cli/tests/common/mod.rs` (blob `039f86e7ec135a8c5b8183d1f86f4eabd10a08c3`)
- Create `crates/ordo-cli/tests/fixtures.rs` (blob `c67c3441ed24189fb33b826d0a2e71ac6c2261b9`)
- Create `tests/fixtures/pipelines/check-approve-real.toml` (blob `a285d349eef91d4910b388f2d92c9bcdf30fdf4f`)
- Create `tests/fixtures/pipelines/check.sh` (blob `4c793f41abb956eb71246bd14c027a551764d364`)
- Create `tests/fixtures/pipelines/real.sh` (blob `228c53c50299ac6fb1093f821d2b184f4379aebb`)
- Create `tests/fixtures/pipelines/waivers.toml` (blob `44d0ba5d2e79eaf51cae22ea8249619ae8b247c5`)

**Step 1 — write the files**

File `crates/ordo-cli/src/pipeline.rs` (exact diff; save the block as `$env:TEMP\p1-t18-59.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/src/pipeline.rs b/crates/ordo-cli/src/pipeline.rs
index 2adf2ff..3d97a6f 100644
--- a/crates/ordo-cli/src/pipeline.rs
+++ b/crates/ordo-cli/src/pipeline.rs
@@ -362,8 +362,12 @@ pub fn prepare(
         return Err(Refused::policy(
             kind,
             format!(
-                "executor {}: refused by policy.definitions: {kind}",
-                tree.executor
+                "executor {}: refused by policy.definitions: {kind}{}",
+                tree.executor,
+                tree.error
+                    .as_deref()
+                    .map(|e| format!(": {e}"))
+                    .unwrap_or_default()
             ),
         ));
     }
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t18-59.patch"
Remove-Item "$env:TEMP\p1-t18-59.patch"
```

File `crates/ordo-cli/tests/common/mod.rs` (exact diff; save the block as `$env:TEMP\p1-t18-60.patch`, outside the repository, then apply it):

```diff
diff --git a/crates/ordo-cli/tests/common/mod.rs b/crates/ordo-cli/tests/common/mod.rs
index b107e60..039f86e 100644
--- a/crates/ordo-cli/tests/common/mod.rs
+++ b/crates/ordo-cli/tests/common/mod.rs
@@ -138,6 +138,11 @@ impl Fixture {
     /// Runs hardened git in the repo for setup (global config excluded, identity given on the
     /// command line); the user's git config is never read or written.
     pub fn git(&self, args: &[&str]) -> Vec<u8> {
+        self.git_at(&self.repo(), args)
+    }
+
+    /// Hardened git in `dir`, as `git` does in the repo.
+    pub fn git_at(&self, dir: &Path, args: &[&str]) -> Vec<u8> {
         use ordo_exec::env::{child_env, resolve_program};
         use ordo_exec::git::{Git, Global, native};
         let lookup = |k: &str| std::env::var(k).ok();
@@ -153,7 +158,7 @@ impl Fixture {
         .unwrap_or_else(|e| panic!("{e}"));
         let git = Git {
             place,
-            workdir: self.repo().to_string_lossy().into_owned(),
+            workdir: dir.to_string_lossy().into_owned(),
             global: Global::Excluded,
         };
         let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t18-60.patch"
Remove-Item "$env:TEMP\p1-t18-60.patch"
```

File `crates/ordo-cli/tests/fixtures.rs` (full contents):

```rust
//! The P1a fixture pipelines (tests/fixtures/pipelines) end to end: check / approve / real /
//! post-check over two execution trees with definitions from a ref (D31), a tree that changes
//! while the run waits (D30, D46), and a reference to a waived gate (D39).

mod common;

use std::path::Path;

use common::{Fixture, code, document_hash, err, record};

const CHANGE: &str = include_str!("../../../tests/fixtures/pipelines/check-approve-real.toml");
const CHECK: &str = include_str!("../../../tests/fixtures/pipelines/check.sh");
const REAL: &str = include_str!("../../../tests/fixtures/pipelines/real.sh");
const WAIVERS: &str = include_str!("../../../tests/fixtures/pipelines/waivers.toml");

const PROJECT: &str = r#"schema = 1
id = "example"
name = "Example"
pipelines = [".ordo/pipelines/*.toml"]

[executors.here]
program = 'SH'
args = ["-s"]
handoff = "stdin"
dialect = "sh"
os = "OS"
target = "local"
routed = false
workdir = 'TREE_A'
git = "git"

[executors.there]
program = 'SH'
args = ["-s"]
handoff = "stdin"
dialect = "sh"
os = "OS"
target = "local"
routed = false
workdir = 'TREE_B'
git = "git"

[resources]
allowed = ["host:*"]

[policy.definitions]
ref = "main"
dirty = "refuse"
[policy.adhoc]
dirty = "flag"
[policy.approval]
max_lines = 40
[policy.release]
default = "required"
"#;

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap_or_else(|e| panic!("{e}"));
    for item in std::fs::read_dir(from).unwrap_or_else(|e| panic!("{e}")) {
        let item = item.unwrap_or_else(|e| panic!("{e}"));
        let target = to.join(item.file_name());
        if item.file_type().is_ok_and(|t| t.is_dir()) {
            copy_dir(&item.path(), &target);
        } else {
            std::fs::copy(item.path(), &target).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}

/// The definitions repo (tree `here`) with everything committed on `main`, and a second
/// clone of it (tree `there`), both at the same commit.
fn two_clones(f: &Fixture) -> std::path::PathBuf {
    let there = f.root.join("there");
    let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh)
        .map_or_else(|| "sh".to_owned(), |p| slash(&p));
    let os = if cfg!(windows) { "windows" } else { "linux" };
    let project = PROJECT
        .replace("SH", &sh)
        .replace("OS", os)
        .replace("TREE_A", &slash(&f.repo()))
        .replace("TREE_B", &slash(&there));
    f.put(".ordo/project.toml", &project);
    f.put(".ordo/pipelines/change.toml", CHANGE);
    f.put(".ordo/pipelines/waivers.toml", WAIVERS);
    f.put(".ordo/scripts/check.sh", CHECK);
    f.put(".ordo/scripts/real.sh", REAL);
    f.put(".ordo/targets/alpha", "");
    f.commit_all();
    copy_dir(&f.repo(), &there);
    there
}

fn last_hash(text: &str, label: &str) -> String {
    let at = text
        .rfind(label)
        .unwrap_or_else(|| panic!("no {label:?} in:\n{text}"));
    text[at + label.len()..].chars().take(64).collect()
}

fn head(f: &Fixture, dir: &Path) -> String {
    String::from_utf8_lossy(&f.git_at(dir, &["rev-parse", "HEAD"]))
        .trim()
        .to_owned()
}

#[test]
fn check_approve_real_post_check_runs_over_two_clones_at_the_definitions_commit() {
    let f = Fixture::new("fx-change");
    let there = two_clones(&f);
    let commit = head(&f, &f.repo());
    let mut pty = f.pty(&["start", "change", "--input", "target=alpha"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(
        text.contains(&format!("definitions: main at {commit}")),
        "{text}"
    );
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("approve step review: type");
    assert!(text.contains("checking alpha"), "{text}");
    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "succeeded", "{r}");
    assert_eq!(r["definition"]["source"], "ref");
    assert_eq!(r["definition"]["commit"], commit.as_str());
    assert!(
        r["definition"]["blobs"][".ordo/scripts/check.sh"].is_string(),
        "{}",
        r["definition"]
    );
    let heads: Vec<&str> = r["trees"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["head"].as_str())
        .collect();
    assert_eq!(heads, [commit.as_str(), commit.as_str()], "{}", r["trees"]);
    let steps = r["steps"].as_array().cloned().unwrap_or_default();
    let ids: Vec<&str> = steps.iter().filter_map(|s| s["id"].as_str()).collect();
    assert_eq!(ids, ["check", "review", "real", "post-check"]);
    assert!(
        steps[2]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("plan-alpha")
    );
    assert_eq!(steps[2]["gates"][0]["resolved"]["eq"], "3");
    assert_eq!(steps[3]["executor"], "there");
    assert_eq!(steps[3]["outcome"], "passed");
    assert_eq!(r["finally"][0]["outcome"], "passed");
    assert_eq!(head(&f, &there), commit);
}

#[test]
fn a_tree_not_at_the_definitions_commit_refuses_the_run_d31() {
    let f = Fixture::new("fx-head");
    let there = two_clones(&f);
    f.git(&["commit", "-q", "--allow-empty", "-m", "newer"]);
    let o = f.run(&["start", "change", "--input", "target=alpha"], "");
    // `start` refuses in a non-terminal context first; run it in a terminal.
    assert_eq!(code(&o), 14, "{}", err(&o));
    let mut pty = f.pty(&["start", "change", "--input", "target=alpha"]);
    let text = pty.expect("policy-head");
    assert!(text.contains(&head(&f, &there)), "{text}");
    assert!(text.contains(&head(&f, &f.repo())), "{text}");
    assert_eq!(pty.wait(), 11, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "rejected");
    assert_eq!(r["reason"], "policy-head");
}

#[test]
fn a_tree_that_changes_while_the_run_waits_fails_it_and_offers_finally_steps_d30_d46() {
    let f = Fixture::new("fx-changed");
    let there = two_clones(&f);
    let mut pty = f.pty(&["start", "change", "--input", "target=alpha"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("approve step review: type");
    f.git_at(&there, &["commit", "-q", "--allow-empty", "-m", "moved"]);
    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
    pty.expect("TREE CHANGED since approval: finally step report");
    pty.type_line("n");
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed");
    assert_eq!(r["reason"], "tree-changed");
    let ids: Vec<&str> = r["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["id"].as_str())
        .collect();
    assert_eq!(ids, ["check", "review"], "the real step never started");
    assert_eq!(r["finally"][0]["outcome"], "skipped");
}

#[test]
fn a_gate_that_refers_to_a_waived_value_is_marked_input_waived_d39() {
    let f = Fixture::new("fx-waivers");
    two_clones(&f);
    let mut pty = f.pty(&["start", "waivers"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("measure: gate count failed and is waivable");
    pty.type_line("eight is expected here");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["steps"][0]["outcome"], "waived");
    assert_eq!(r["steps"][1]["gates"][0]["resolved"]["eq"], "8");
    assert_eq!(r["steps"][1]["gates"][0]["input_waived"], true);
    assert_eq!(r["steps"][1]["outcome"], "passed");
}
```

File `tests/fixtures/pipelines/check-approve-real.toml` (full contents):

```toml
# A generic check / approve / real / post-check pipeline over two execution trees: `here` runs
# the check and the real change, `there` (a second clone) verifies afterwards. The scripts stand
# in for a tool that reports how many changes it would make and then makes them.
schema = 1
id = "change"
kind = "pipeline"
title = "change {{ inputs.target }}"
locks = ["host:{{ inputs.target }}"]

[inputs.target]
type = "choice"
choices.glob = ".ordo/targets/*"

[[stages]]
id = "check"
  [[stages.steps]]
  id = "check"
  type = "run"
  executor = "here"
  file = ".ordo/scripts/check.sh"
  sets = ["plan_id"]
  [[stages.steps.gates]]
  name = "changes"
  int = { le = 5 }
  [[stages.steps]]
  id = "review"
  type = "approve"
  show = ["check.gates", "check.output"]

[[stages]]
id = "real"
  [[stages.steps]]
  id = "real"
  type = "run"
  executor = "here"
  file = ".ordo/scripts/real.sh"
  [[stages.steps.gates]]
  name = "changed"
  eq = "${steps.check.gates.changes}"

[[stages]]
id = "verify"
  [[stages.steps]]
  id = "post-check"
  type = "run"
  executor = "there"
  file = ".ordo/scripts/check.sh"
  [[stages.steps.gates]]
  name = "changes"
  eq = "3"

[[finally]]
id = "report"
type = "run"
when = "always"
executor = "there"
script = "echo report for $ORDO_INPUT_TARGET"
no_gates = "a report only"
```

File `tests/fixtures/pipelines/check.sh` (full contents):

```bash
echo "checking $ORDO_INPUT_TARGET"
ordo_set plan_id "plan-$ORDO_INPUT_TARGET"
ordo_gate changes 3
```

File `tests/fixtures/pipelines/real.sh` (full contents):

```bash
echo "applying $ORDO_VAR_CHECK_PLAN_ID"
ordo_gate changed 3
```

File `tests/fixtures/pipelines/waivers.toml` (full contents):

```toml
# A failed waivable gate, and a later gate whose operand refers to the waived value: the record
# marks that later gate `input_waived`.
schema = 1
id = "waivers"
kind = "pipeline"
title = "waivers"

[[stages]]
id = "only"
  [[stages.steps]]
  id = "measure"
  type = "run"
  executor = "here"
  script = "ordo_gate count 8"
  [[stages.steps.gates]]
  name = "count"
  eq = "7"
  waivable = true
  [[stages.steps]]
  id = "use"
  type = "run"
  executor = "here"
  script = "ordo_gate seen 8"
  [[stages.steps.gates]]
  name = "seen"
  eq = "${steps.measure.gates.count}"
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 66 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/pipeline.rs' 'crates/ordo-cli/tests/common/mod.rs' 'crates/ordo-cli/tests/fixtures.rs' 'tests/fixtures/pipelines/check-approve-real.toml' 'tests/fixtures/pipelines/check.sh' 'tests/fixtures/pipelines/real.sh' 'tests/fixtures/pipelines/waivers.toml'
  git commit -q -m 'P1-T18: P1a fixture pipelines'
  "committed P1-T18"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T18
```

### P1-T19: docs/cli.md, exit codes and help for P1a

**Goal:** `docs/cli.md`, the exit codes and help for P1a.

**Files**

- Modify `crates/ordo-cli/src/exit.rs` (blob `cf6984534db1b7bda1fb744c401e572fc503ad53`)
- Modify `crates/ordo-cli/tests/docs.rs` (blob `bf6f1f0359af3d31f22e28fe79e94f0c9e36f6dc`)
- Modify `docs/cli.md` (blob `c4356aa2f6b47a1415c3916a87da45875f984b3c`)

**Step 1 — write the files**

File `crates/ordo-cli/src/exit.rs` (full contents):

```rust
//! The exit-code table (spec section 13.3, decision D12). Gaps are reserved; a code is never
//! reused for another meaning.

use std::process::ExitCode;

/// Every exit code ordo uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// Done; `wait`/`approve`: the run succeeded.
    Ok = 0,
    /// `wait`/`approve`: the run failed.
    Failed = 1,
    /// Usage error.
    Usage = 2,
    /// `wait`/`approve`: the run was cancelled.
    Cancelled = 3,
    /// `wait`/`approve`: interrupted, `unknown_on_target`, or the operator client died.
    Interrupted = 4,
    /// `wait`/`approve`: rejected (the human declined) or withdrawn.
    Rejected = 5,
    /// `wait`: timeout before the condition held.
    Timeout = 6,
    /// Output withheld (not released).
    Withheld = 8,
    /// Invalid definition, config or submission.
    Invalid = 10,
    /// Policy refusal (ref, dirty, forbid, git filter).
    Policy = 11,
    /// Not found.
    NotFound = 12,
    /// Project or state error.
    State = 13,
    /// Operator command refused in an agent context.
    AgentContext = 14,
    /// Internal error.
    Internal = 70,
}

impl Exit {
    /// The numeric code.
    pub fn code(self) -> u8 {
        self as u8
    }

    /// Every code with its meaning, in order: the table `ordo help exit-codes` prints.
    pub const TABLE: &'static [(Exit, &'static str)] = &[
        (Exit::Ok, "done; wait/approve: run succeeded"),
        (Exit::Failed, "wait/approve: run failed"),
        (Exit::Usage, "usage error"),
        (Exit::Cancelled, "wait/approve: run cancelled"),
        (
            Exit::Interrupted,
            "wait/approve: interrupted, unknown_on_target, or the operator client died during the run",
        ),
        (
            Exit::Rejected,
            "wait/approve: rejected (the human declined) or withdrawn; after a decline at an approve step, earlier steps may have run and the record lists them (D29)",
        ),
        (Exit::Timeout, "wait: timeout before the condition held"),
        (Exit::Withheld, "output withheld (not released)"),
        (
            Exit::Invalid,
            "invalid definition, config or submission; wait/approve: the block was invalid when taken",
        ),
        (
            Exit::Policy,
            "policy refusal (ref, dirty, forbid, git filter, HEAD not at the definitions commit (D31), failed executor check (D34), definitions not from a ref (D33)); wait/approve: the policy refused the run when it was taken",
        ),
        (Exit::NotFound, "not found"),
        (
            Exit::State,
            "project or state error (no project, state dir unreachable, read-only state dir for a write, WSL without state_dir, collision, second operator client, release refused on a raw-file hash mismatch (D54)); wait/approve: a tty block refused without the operator client's own job (D27)",
        ),
        (
            Exit::AgentContext,
            "operator command refused in an agent context",
        ),
        (Exit::Internal, "internal error"),
    ];
}

impl From<Exit> for ExitCode {
    fn from(e: Exit) -> ExitCode {
        ExitCode::from(e.code())
    }
}

/// A command's failure: an exit code and one diagnostic line (printed `ordo: <message>`).
#[derive(Debug)]
pub struct Fail {
    /// The exit code.
    pub exit: Exit,
    /// The message.
    pub message: String,
}

impl Fail {
    /// A failure with `exit` and `message`.
    pub fn new(exit: Exit, message: impl Into<String>) -> Fail {
        Fail {
            exit,
            message: message.into(),
        }
    }
}

/// A command's result: the exit code on success (`wait` maps outcomes to codes).
pub type CmdResult = Result<Exit, Fail>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_lists_each_code_once_in_order_and_skips_the_reserved_gaps() {
        let codes: Vec<u8> = Exit::TABLE.iter().map(|(e, _)| e.code()).collect();
        assert_eq!(codes, [0, 1, 2, 3, 4, 5, 6, 8, 10, 11, 12, 13, 14, 70]);
    }
}
```

File `crates/ordo-cli/tests/docs.rs` (full contents):

```rust
//! docs/cli.md stays in step with the binary: the exit code table and every command.

mod common;

use common::{Fixture, code, out};

fn cli_md() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/cli.md");
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn the_documented_exit_codes_are_the_binarys() {
    let f = Fixture::new("docs");
    let o = f.run(&["help", "exit-codes"], "");
    assert_eq!(code(&o), 0);
    let doc = cli_md();
    let mut rows = 0;
    for line in out(&o)
        .lines()
        .filter(|l| l.starts_with(' ') || l.chars().next().is_some_and(|c| c.is_ascii_digit()))
    {
        let (num, meaning) = line
            .trim()
            .split_once("  ")
            .unwrap_or_else(|| panic!("{line:?}"));
        let row = format!("| {num} | {} |", meaning.trim());
        assert!(doc.contains(&row), "docs/cli.md lacks {row:?}");
        rows += 1;
    }
    assert_eq!(rows, 14);
    assert_eq!(
        doc.matches("\n| ").count() - doc.matches("\n| `ordo").count() - 2,
        rows
    );
}

#[test]
fn every_command_is_documented_with_its_agent_mode() {
    let f = Fixture::new("docscmds");
    let doc = cli_md();
    for (command, mode) in [
        ("executors", "safe"),
        ("pipelines", "safe"),
        ("validate", "safe"),
        ("submit", "safe"),
        ("withdraw", "safe"),
        ("wait", "safe"),
        ("status", "safe"),
        ("runs", "safe"),
        ("show", "safe"),
        ("log", "safe"),
        ("schema", "safe"),
        ("doctor", "safe"),
        ("help", "safe"),
        ("approve", "interactive"),
        ("start", "interactive"),
        ("release", "interactive"),
        ("prune", "interactive"),
    ] {
        let o = f.run(&[command, "--help"], "");
        assert!(
            out(&o).contains(&format!("Agent: {mode}")),
            "{command}: {}",
            out(&o)
        );
        assert!(
            doc.contains(&format!("| `ordo {command}")),
            "docs/cli.md lacks {command}"
        );
    }
}
```

File `docs/cli.md` (full contents):

```markdown
# ordo command line (P0, P1a)

One binary, two kinds of commands. Agents submit and read; only the human, in the operator client, approves and
executes (spec section 14). Every command's `--help` ends with its agent mode.

## Commands

| Command | Agent mode | What it does |
|---|---|---|
| `ordo executors [--json]` | safe | the project's executors |
| `ordo pipelines [--json]` | safe | the project's pipelines: id, kind, title (untemplated), inputs with types, discovered glob choices, and whether one needs a definitions ref (D33) |
| `ordo validate <file\|-> [--kind block\|start\|pipeline\|project]` | safe | checks a block, start request, pipeline or project config; queues nothing (D53) |
| `ordo submit block <file\|-> [--json]` | safe | queues a block for the human; prints its submission id |
| `ordo submit pipeline <id> [--input k=v...] [--context <text>] [--json]` | safe | queues a pipeline start request; prints its submission id |
| `ordo withdraw <sub-id>` | safe | withdraws a queued submission the operator client has not taken |
| `ordo wait <id> [--until terminal\|released] [--timeout <dur>] [--json]` | safe | waits for a block or run to end, or to be released |
| `ordo status [<id>] [--json]` | safe | the queue and active runs, or one id |
| `ordo runs [--state <s>] [--limit N] [--json]` | safe | runs, newest first |
| `ordo show <id> [--json] [--output]` | safe | a run's record; output and values only after release |
| `ordo log <id> [--step N] [--stream out\|err\|merged] [--text\|--raw] [--tail N]` | safe | a step's stored output; exit 8 before release |
| `ordo schema [<name>] [--write]` | safe | prints a JSON Schema, or regenerates `schema/v1` |
| `ordo doctor [--json]` | safe | what this ordo sees: state dir, mode, project, shells, operator client |
| `ordo help exit-codes` | safe | the exit code table below |
| `ordo approve [<sub-id>]` | interactive | takes a block or start request, shows the approval view, runs it after the human types the short hash |
| `ordo start <pipeline> [--input k=v...]` | interactive | starts a pipeline: asks for missing inputs, shows the approval view, runs it after the human types the short hash |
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

## Pipelines in line mode

`ordo validate` decides what it reads from the first non-whitespace character after an optional UTF-8 byte order
mark: `{` is JSON (a block, or a start request when its `kind` is `start`); anything else is TOML (a pipeline when it
has a top-level `kind` key, else a project config). `--kind` overrides the detection.

`ordo submit pipeline` checks what it can at submit (pipeline id, input names, types, string patterns, glob
choices) and refuses with exit 10 otherwise. Inputs it gives are fixed: shown in the approval view, not editable.
`ordo start` takes the same `--input` values. Either way, inputs not given are asked for in the operator client's
input form (a numbered list for a choice); an empty answer quits and the run ends `rejected`, reason `declined`.

The approval view of a pipeline shows the definitions (the ref and its commit, or the working tree), the inputs, the
executors, every execution tree with HEAD, dirty status and gitlinks, the run's locks, and per step its stage, executor,
timeout, expected rc, step locks, declared `sets`, gates (waivable marked), `no_gates` and the full step text. A step
text's lines for the nonce and for values set by earlier steps read `# ORDO_NONCE: assigned at step start` and
`# ORDO_VAR_<STEP>_<NAME>: assigned at step start from step <id>`; at step start they become assignments, or
`# ... did not run` / `# ... did not set it` comments (D28). With `policy.definitions.ref`, every tree's HEAD must be
the definitions commit (`rejected`, `policy-head`, exit 11, D31).

The run holds the pipeline's locks from start to end, and takes step and executor locks it does not already hold
around each step (D48). Before every run step every tree is checked again; a change fails the run (`tree-changed`,
D30). An approve step shows its own document (the items its `show` names) and asks for that document's short hash;
`n` declines, the run ends `rejected` (exit 5) and finally steps are handled as after a cancel (D29). A failed
waivable gate asks for a note (approval `waiver:<step>/<gate>`). Finally steps run in order after the main steps:
`always` steps run, `offer` steps run after a success and are asked for after a failure, a cancel or a decline
(approval `finally:<id>`); a finally step whose tree changed is asked for, not run; none run when no run step was
spawned (D46).

## Release

While a record needs release (`policy.release.default = "required"`), the agent commands show state, rc and gate
pass/fail only: no output, actual values, parsed values, vars or infos. `show` prints `output withheld until release`
and `show --json` carries `"released": false`; `show --output` and `log` exit 8. The human releases with
`ordo release <run>`.

A record counts as released only when its `release` is present and the record, serialised with `release` set to null,
still hashes to `release.sha256`; a journal `released` event alone releases nothing. On a mismatch `show`, `log` and
`wait` treat the record as unreleased, print `ordo: release hash mismatch for <run>` on stderr, and their JSON carries
`"release_mismatch": true`.

Raw files are re-hashed on read (D54): once the release verifies, `show` and `log` re-hash every `out.raw` and
`err.raw` the record has a sha256 for. A mismatch reads like a release hash mismatch, with `ordo: output hash
mismatch for <run> step <n> <stream>` on stderr. `ordo release` re-hashes them first and refuses on a mismatch
(exit 13). Before release, a pipeline run's step texts and its gates' resolved operands are withheld as well: they
can carry earlier steps' values.

## wait

- `--until terminal` (default) returns when the run ended; `--until released` when its record is released (or needs
  no release). Either way it exits with the run's outcome code (0, 1, 3, 4, 5, 10, 11, 13).
- `--json`: `{ "schema": 1, "id", "run", "state", "outcome", "reason", "failed_gates", "released", "next", "note" }`;
  `next` is `start`, `approve <step>`, `waiver <step>`, `finally <step>`, `release` or `none`.
- A run declined at an approve step: exit 5 with note `declined at approve step <id>; earlier steps may have run,
  see the record`; `show` prints the same line under its header.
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
| 5 | wait/approve: rejected (the human declined) or withdrawn; after a decline at an approve step, earlier steps may have run and the record lists them (D29) |
| 6 | wait: timeout before the condition held |
| 8 | output withheld (not released) |
| 10 | invalid definition, config or submission; wait/approve: the block was invalid when taken |
| 11 | policy refusal (ref, dirty, forbid, git filter, HEAD not at the definitions commit (D31), failed executor check (D34), definitions not from a ref (D33)); wait/approve: the policy refused the run when it was taken |
| 12 | not found |
| 13 | project or state error (no project, state dir unreachable, read-only state dir for a write, WSL without state_dir, collision, second operator client, release refused on a raw-file hash mismatch (D54)); wait/approve: a tty block refused without the operator client's own job (D27) |
| 14 | operator command refused in an agent context |
| 70 | internal error |

Gaps (7, 9, 15-69, 71 and up) are reserved; codes are never reused for another meaning. `show`, `status` and `runs`
exit 0 when they printed what was asked, whatever the run's outcome.
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 66 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'crates/ordo-cli/src/exit.rs' 'crates/ordo-cli/tests/docs.rs' 'docs/cli.md'
  git commit -q -m 'P1-T19: docs/cli.md, exit codes and help for P1a'
  "committed P1-T19"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T19
```

### P1-T20: decisions D28-D75 and the roadmap for P1a

**Goal:** `docs/decisions.md` gets D28-D75 and the roadmap records P1a, the settled VERIFY items and the new open points. No code.

**Files**

- Modify `docs/decisions.md` (blob `99ea4f1de8ae4245131d5aea53f9b34c8428b0fc`)
- Modify `docs/roadmap.md` (blob `cc0ba375a1c2d481ab7eec59ac8eb6c004f82af0`)

**Step 1 — write the files**

File `docs/decisions.md` (exact diff; save the block as `$env:TEMP\p1-t20-61.patch`, outside the repository, then apply it):

```diff
diff --git a/docs/decisions.md b/docs/decisions.md
index ffc92e2..99ea4f1 100644
--- a/docs/decisions.md
+++ b/docs/decisions.md
@@ -151,8 +151,9 @@ One line each; no other dependency without a new line here.
 - thiserror: error types with stable codes in library crates.
 - windows-sys: job objects and console mode where hand-declared FFI is not enough.
 - libc: process groups where hand-declared FFI is not enough.
-- globset: `dirty_ignore`, `choices.glob` and `pipelines` globs (`*`, `**`, `?`, `[...]`; `/` separator; case-insensitive
-  on Windows, case-sensitive on Linux).
+- globset: `dirty_ignore`, `choices.glob` and `pipelines` globs (`*`, `**`, `?`, `[...]`; `/` separator; in the working
+  tree case-insensitive on Windows, case-sensitive on Linux; at the policy ref, `pipelines` and `choices.glob` match git
+  tree paths case-sensitively on every OS, D32).
 - semver: `min_ordo`, semver 2.0 precedence.
 - crossterm: raw mode and alternate screen for passthrough in line mode (P0); ratatui uses it in P2.
 - ratatui (P2): the console TUI.
@@ -187,8 +188,11 @@ rc and gate pass/fail until the human releases; release hashes `record.json`, wh
 (integrity against accidents, not tampering). `release = "none"` per pipeline for probes and drift checks. Sensitive
 artifacts are deleted on every exit path and first in crash recovery. (B6, S11.8, S12)
 
-Sources (V21, pending): Terraform documentation on sensitive values in saved plan files and in `terraform show -json`
-output; to be cited from developer.hashicorp.com when V21 is settled.
+Sources (V21, settled by the reviewer):
+https://developer.hashicorp.com/terraform/cli/commands/show (retrieved 2026-12-18, docs v1.17.x): "any sensitive
+values in Terraform state will be displayed in plain text" (with `-json`);
+https://developer.hashicorp.com/terraform/language/manage-sensitive-data (retrieved 2026-12-18): "Terraform stores
+values with the `sensitive` argument in both state and plan files". The holding-in-memory design stays.
 
 Rejected:
 
@@ -433,3 +437,632 @@ Rejected:
 - A warning and run anyway (P0-T20): a guarantee that silently does not hold.
 - Refusing every step: pipe steps do not depend on the outer job.
 
+## D28 What the human approves for a pipeline's later steps
+
+Decision: the run's approval document carries, per step, the full static step text: the assignments known at
+approval (run id, step id, inputs, artifact paths), the helpers, `init`, the separator and the script, plus one
+placeholder comment per run-time assignment (`ORDO_NONCE` and each declared `ORDO_VAR_<STEP>_<NAME>` the step
+receives). At step start ordo fills only those lines, with dialect-quoted values, into the in-memory approved text and
+records the final text verbatim. The nonce is made at step start. A placeholder whose source step never ran (a
+finally step or a recovery run after an early stop) is not assigned: its line becomes the comment
+`# ORDO_VAR_<STEP>_<NAME>: step <id> did not run`, the record says so, and a gate referencing it is
+`unresolved-reference`; there is no implicit empty value. (S8.1, S11.1, S11.6, S12.4)
+
+Rationale: spec 8.1 had the human approve "the parts known at approval" without saying what they see or when the
+nonce exists. Fixing the static text and naming every run-time slot keeps hard rule 5 (values reach scripts only
+through the quoted preamble), and the approved text is exact apart from values whose slots are named.
+
+Rejected:
+
+- Re-approving each step's full preamble at step start: a second hash per step for values the run produced.
+- A nonce made at approval: it would be in the approved text, readable before the step runs.
+- An implicit empty value for a source step that never ran: a silent default.
+
+## D29 Approve steps
+
+Decision: the document hashed at an approve step is canonical JSON of the run id, the approve-step id, the run
+document's sha256 and the shown items (gates with resolved operand, actual value and result; infos; the normalised
+output and its sha256). The human types its first 8 hex digits. `show` targets must be earlier run steps (load
+check). Decline: run `rejected`, reason `declined`, exit 5; finally steps are handled as after a cancel (`always`
+runs, `offer` is offered). `docs/cli.md`, `ordo help exit-codes`, `wait` and `show` state that exit 5 after an
+approve step means earlier steps may have run and that the record lists them. Each shown output is re-hashed against
+the record before it goes into the document; an output that changed or cannot be read shows "output changed or
+unreadable since the step ran" with no text, and the prompt then accepts only decline or cancel. (S6.8, S11.1, S11.4,
+S13.3, S13.4)
+
+Rationale: an approve step pins what the human saw at that moment, the same way the run approval does. A changed
+stored output would otherwise be approved under a hash of something else.
+
+Rejected:
+
+- A plain `y/N` at approve steps: no binding between what was shown and what was approved.
+- A new run state for a decline after steps ran: `rejected` with an explicit note keeps the state set closed.
+
+## D30 Trees are re-checked before every run step
+
+Decision: HEAD and dirty status of every involved execution tree are re-checked before every run step (and before
+each finally step, D46), not only before the first. A change fails the run with reason `tree-changed`. (S11.1)
+
+Rationale: a run can wait for hours at an approve step; "a run that waited" in spec 11.1 did not clearly cover that.
+
+Rejected:
+
+- Re-checking only before the first step: misses changes during approve-step waits.
+
+## D31 Execution-tree HEAD equals the definitions commit
+
+Decision: for pipeline runs with a definitions ref, each execution tree's HEAD must equal the definitions commit, at
+approval and at every re-check. At approval a mismatch is `rejected`, reason `policy-head`, exit 11, with both ids
+shown; at a re-check it fails the run with reason `tree-changed`. Blocks record HEAD only. Without a ref there is no
+equality check. (S11.1, S13.3, S14.2)
+
+Rationale: spec 14.2.3 required the equality without naming the run kinds. A block's text is self-contained and
+governed by `policy.adhoc`; a pipeline's scripts come from the definitions commit, so the trees must match it.
+
+Rejected:
+
+- Applying it to blocks too: a block does not come from the definitions commit.
+
+## D32 Paths read at the ref
+
+Decision: `pipelines` globs and `file` paths lie under `.ordo/`; anything else is a load error. `choices.glob` is
+matched against the commit's tree (`ls-tree`, limited to the glob's literal prefix) when a ref is set, and against the
+working tree otherwise; its values are part of the approval document. A trailing `/` matches tree entries
+(directories) only, otherwise blobs only. Path grammar: relative, `/` separators, no empty, `.` or `..` segment, no
+`\`. At the ref, the `pipelines` globs and `choices.glob` match git tree paths case-sensitively on every OS;
+working-tree matching keeps D9's OS rule. (S3, S6.8, S7.1, S7.5, S9.6)
+
+Rationale: `choices.glob` reaches outside `.ordo` while spec 9.6 listed only `.ordo`. Case-sensitive matching at the
+ref gives the same input the same behaviour on every OS.
+
+Rejected:
+
+- Reading `choices.glob` from the working tree with a ref set: unpinned values in a pinned run.
+- OS-dependent case rules at the ref: the same commit would offer different choices on Windows and Linux.
+
+## D33 "Passed the definitions policy"
+
+Decision: definitions pass the policy when `policy.definitions.ref` is set and the config and pipeline came from blobs
+of the resolved commit. Working-tree definitions never pass: executors stay unverified, and a pipeline with
+`choices.command` is refused at start (exit 11, reason `policy-definitions`); `pipelines` marks it "needs definitions
+ref". (S6.3, S13.1, S13.3)
+
+Rationale: spec 6.3 and 7.5 used "passed" without defining it; running a check or a choices command from unpinned
+files would bypass the definitions policy.
+
+Rejected:
+
+- Letting clean working-tree definitions pass: a clean tree is not a reviewed commit.
+
+## D34 Executor `check` (O14)
+
+Decision: the check runs once per operator-client start (`approve` or `start`), through `argv_prefix`, and passes on
+rc 0; rc and output, redacted before they reach disk, go into the executor snapshot. `check_timeout` is required when
+`check` is set (a load error otherwise). A failed check gives `verified: false, check: "failed"` and refuses runs on
+that executor at take, blocks included (exit 11, reason `policy-executor-check`). (S6.3, S6.8, S11.1, S12.3, S13.3)
+
+Rationale: the pass criterion, time limit and consequence were unstated. A required timeout keeps "no implicit
+defaults".
+
+Rejected:
+
+- A documented 60 s constant: an implicit default.
+- Showing a failed check and allowing approval: the run would execute on an executor known to be broken.
+
+## D35 Inputs in start requests
+
+Decision: no input has a default; every input is required. Inputs an agent gives are fixed and shown; the human
+approves or declines them. Missing inputs are asked in the operator's input form. An agent value for a command choice
+is validated against the command's output at take; a value not found is `rejected`, reason `invalid`, exit 10.
+`submit pipeline` validates what it can at submit (types, pattern, glob choices). Multi values use repeated
+`--input k=v`. (S7.1, S7.4, S13.1)
+
+Rationale: the spec said the human approves "definition plus inputs" without saying who may set or edit them.
+
+Rejected:
+
+- Letting the human edit agent-given inputs: the request the agent made would no longer be the one approved.
+- Defaults: implicit values.
+
+## D36 Running `choices.command`
+
+Decision: the input form shows the executor and the script and asks `run choices command for <input>? [y/N]`; the
+answer is recorded as approval `choices:<input>`. Preamble: helpers, `init`, `ORDO_RUN_ID`; no inputs and no gates.
+The executor's locks are try-acquired; a busy lock refuses the form and names the lock. rc must be 0; empty lines are
+skipped; a duplicate value is an error; a `timeout` is required. The run is created at take, so the output is recorded
+even if the run is later declined. The output is redacted before it is recorded, its hand-off file is removed on every
+exit path (crash recovery included), and its values go into the approval document. (S7.1, S7.5)
+
+Rationale: the command executes before any hash approval; it needs its own explicit human action and the same
+recording and clean-up rules as a step.
+
+Rejected:
+
+- Running it without a prompt: execution without a human action (hard rule 3).
+
+## D37 Canonical multi value
+
+Decision: multi values are sorted by byte order; duplicates are refused; the empty set is allowed (empty string).
+`{{ }}` and `${inputs.<n>}` use the same form. (S7.5)
+
+Rationale: the spec gave no order, duplicate rule or empty case; the same input must render the same text.
+
+Rejected:
+
+- Keeping the given order: two equal sets would render differently.
+
+## D38 Declared `::set` names
+
+Decision: a pipeline run step declares `sets = [...]`. The load check covers every (step, name) pair for collisions
+after mangling, and references `steps.<id>.vars.<n>` and `self.vars.<n>` are checked against declarations. An
+undeclared `::set` is a warning (`undeclared-set`), recorded and not exported. A declared name that is missing fails
+the step (`set-missing`); one set twice fails it (`set-duplicate`). Blocks keep P0's behaviour exactly: `::set` feeds
+`self.vars` without a declaration, and `sets` is not allowed in a block. (S6.8, S7.1, S7.3, S10.2)
+
+Rationale: spec 6.8 asked for a load-time collision check on names only known at run time (step `a-b` var `c` and
+step `a` var `b.c` both mangle to `ORDO_VAR_A_B_C`). Declarations make the check possible.
+
+Rejected:
+
+- A run-time collision check that fails the step: the error shows up after earlier steps ran.
+
+## D39 References checked at load
+
+Decision: at load, `steps.<id>` must exist and be an earlier main step (finally steps may reference any main step);
+`gates.<n>` must be declared on that step and `vars.<n>` declared (D38); `parsed.<n>` must belong to a parser declared
+on that step (the exact `tf.*`/`tf_apply.*` names, or the `ansible.<host>.<counter>` and `ansible.total.*` shapes).
+Any failure is exit 10. (S6.8)
+
+Rationale: spec 6.8 covered executors, resources, artifacts and inputs, not step references.
+
+Rejected:
+
+- Resolving references only at run time: a typo surfaces after earlier steps ran.
+
+## D40 Names of parser gates
+
+Decision: parser gate names are `ansible.<host>.<counter>`, where host is `[A-Za-z0-9_.-]+` and the counter, the last
+segment, is one of the seven recap counters. A recap host named `total` is a parser error. Contract names keep their
+grammar. (S6.8, S10.7)
+
+Rationale: inventory hosts can contain `-` or uppercase letters, and a host named `total` collides with
+`ansible.total.*`.
+
+Rejected:
+
+- Mangling host names to the contract grammar: two hosts could map to one name.
+
+## D41 Which failures can be waived
+
+Decision: a waiver is offered only when the value was present (reasons `mismatch`, `not-an-int`, `not-a-time`), never
+for `missing`, `duplicate`, `unresolved-reference`, `parser-error` or `parser-not-run`. (S10.6)
+
+Rationale: a referenced waived gate yields its recorded actual value (S10.4); a gate without a value has nothing to
+yield.
+
+Rejected:
+
+- Waiving any declared-waivable gate: references to it would resolve to nothing.
+
+## D42 Order of work at step end
+
+Decision: contract gates are always evaluated, also after an rc failure (S10.2). Scriptless parsers (`ansible-recap`,
+`terraform-apply`) also run after an rc failure, because they read output already in memory, and their gates are
+recorded. Produced-artifact hashing and parser scripts run only after rc passed; a parser that does not run for that
+reason fails its gates with reason `parser-not-run` (not waivable). A missing artifact gives reason
+`artifact-missing` (not waivable). `waived` counts as passed for consumers and for opens/closes. (S10.2, S11.8)
+
+Rationale: the spec's lists conflicted (parsers read artifacts before the step could pass). Evaluating what is
+already in memory gives the human the most information about a failed step.
+
+Rejected:
+
+- Skipping everything after an rc failure: loses gate values the output already holds.
+
+## D43 Artifact details
+
+Decision: ordo creates `<console_root>/<run-id>/` after approval. `hash_command` stdout must start with 64 hex digits
+followed by whitespace or end of line; anything else is an error. Paths follow D32's grammar. A produced path must be
+a regular file, checked with `symlink_metadata` through `console_root` (V4, D59). Non-sensitive files stay until
+`ordo prune` removes the run. Sensitive files are deleted after the finally steps; a failed deletion is a warning,
+`deleted: false`, listed by `status` and `doctor`. (S11.8)
+
+Rationale: the spec left directory creation, hash output parsing, the path grammar, symlinks and lifetimes open.
+
+Rejected:
+
+- Deleting every artifact at run end: removes evidence the record refers to; deletion is an operator action (D11).
+
+## D44 `tf.no_changes` with imports
+
+Decision: `tf.no_changes` also requires `tf.import` = 0. V7 settles whether `deferred` entries need the same
+treatment. (S10.7)
+
+Rationale: an import whose actions are `["no-op"]` would otherwise give `no_changes = true` for a plan that changes
+state.
+
+Rejected: none considered.
+
+## D45 Parser scripts
+
+Decision: a parser script's hand-off file is `<n>-parser-<k><ext>`; it always runs on pipes, never tty; an optional
+`timeout` has no default, as for steps; its stderr is stored, redacted, in `steps/<n>/parser-<k>.err.raw` with its
+sha256 in `record.json`. (S7.1, S10.7, S12.3)
+
+Rationale: the step's own hand-off name would collide, and the spec named no place for parser stderr.
+
+Rejected: none considered.
+
+## D46 Finally details
+
+Decision: finally steps run in declared order; every `always` step runs even after an earlier finally step failed.
+There are no waiver stops in finally steps; failures are recorded. Finally steps run only if at least one run step was
+spawned; otherwise each is `skipped`. If a tree changed at the re-check before a finally step, that step is offered
+instead of run, with the change highlighted. Accepting an offer is `y`, recorded as approval `finally:<id>`. A finally
+failure fails a run that had succeeded. Step numbers continue after the main steps. (S11.4, S12.3)
+
+Rationale: the spec left order, failures, waivers, the nothing-ran case, tree changes and numbering open.
+
+Rejected:
+
+- Stopping at the first failed finally step: clean-up steps after it would not run.
+
+## D47 Finally steps after a crash
+
+Decision: at approval the approval document is stored as history in `runs/<id>/approval.json`. Recovery creates a new
+run with `definition.source = "recovery"` and `recovers: <run>`. Its document is the finally steps from the stored
+document, after checking its sha256 against the `approved` event, plus the journal vars they would receive; the vars
+are part of the hashed recovery document. The document states the original definitions commit and records the
+current tree states; a HEAD that differs from that commit is highlighted, and the D30 re-check applies between the
+recovery approval and each step. The human approves it by short hash like any run. (S11.6, S12.3)
+
+Rationale: hard rule 3 requires the executed text to be an in-memory approved copy; after a crash there is none.
+A new human approval of a document built from history keeps disk as history and the human as the authority.
+
+Rejected:
+
+- Executing the stored text after a `y`: disk would be authority to execute.
+
+## D48 Locks across stages
+
+Decision: pipeline locks are held for the whole run. A step or executor lock the run already holds is not taken again
+and not released after the step. In P1 one operator client runs one run at a time per project (`console.lock`), so
+contention comes only from another holder of a lock file; deadlock between concurrent runs is open point O15 (P2).
+(S11.2)
+
+Rationale: taking a held lock again in the same process is reported busy; the overlap between levels was unstated.
+
+Rejected:
+
+- Releasing and re-taking pipeline locks around steps: another run could take them in between.
+
+## D49 Blackout details
+
+Decision: `weekdays` and `days` combine with AND. For a window that crosses midnight the conditions are evaluated on
+the start day. `from == to` is a load error. Local times resolve with jiff's `Disambiguation::Compatible`. An override
+applies to one step's start. Approve steps are exempt. jiff's bundled tz database is used on every OS and its version
+is recorded. (S6.4, S6.8, S11.2, S12.3)
+
+Rationale: the spec left combination, midnight, DST, override scope and tz data open; the same window must behave the
+same on Windows and Linux.
+
+Rejected:
+
+- The OS tz database: a Debian without tzdata or a musl build would behave differently.
+
+## D50 Obligations
+
+Decision: `closes` with none open is a warning (`obligation-not-open`) and the step still passes. `opens` when
+already open rewrites the file, keeps the earlier opener in `previous`, and warns `obligation-reopened`. New
+interactive command `ordo dismiss <name>`: it prompts for a note and exits 14 in an agent context. (S11.7, S13.1)
+
+Rationale: the spec left both edge cases and the dismiss path open.
+
+Rejected:
+
+- Failing the step on either edge case: the step's own work succeeded.
+
+## D51 One bad pipeline file refuses the config
+
+Decision: an invalid pipeline file refuses every command that loads the config, `submit block` included (exit 10).
+(S6.8)
+
+Rationale: spec 6.1 has no partial configs; the same rule applies to pipeline files.
+
+Rejected:
+
+- Per-pipeline errors that block only that pipeline: a partial config.
+
+## D52 Probes in P1
+
+Decision: probe pipelines are parsed and validated in full, so the schema is stable; `start` refuses `kind = "probe"`
+until P3. (S7.1)
+
+Rationale: the schema must not change when P3 adds probe execution.
+
+Rejected: none considered.
+
+## D53 `validate` detects the input kind
+
+Decision: input whose first non-whitespace character (after a UTF-8 BOM, if present) is `{` is a submission, block or
+start by its `kind`. Otherwise it is TOML: with a `kind` key a pipeline, without one a project config. `--kind`
+overrides the detection. (S13.1)
+
+Rationale: P1 adds two input kinds to `ordo validate`.
+
+Rejected:
+
+- A required `--kind`: the detection is unambiguous for every valid input.
+
+## D54 Raw files re-hashed on read
+
+Decision: every `show` form and `log` re-hash every raw file with a sha256 in the record (parser stderr included) of a
+released run. A mismatch counts as a release mismatch: stderr `ordo: output hash mismatch for <run> step <n>
+<stream>`, JSON `release_mismatch: true`, output withheld. `ordo release` re-hashes first and refuses on a mismatch
+(exit 13). (S12.3, S13.3)
+
+Rationale: carried from the P0 review; release hashes the record, and the record names the raw files' hashes.
+
+Rejected: none considered.
+
+## D55 `record_schema` stays 1
+
+Decision: the P1 record changes are additive (new approval `what` values, `recovers`, finally numbering, block
+`parsers`, the start submission kind, D68, D72), so `record_schema` stays 1. (S12.3)
+
+Rationale: there is no consumer of the record format before 1.0.
+
+Rejected:
+
+- `record_schema` 2: a version bump without a consumer to protect.
+
+## D56 A network exception for fixtures (withdrawn)
+
+Decision: withdrawn in the P1 review. There is no network exception beyond D17 and D25. Fixture output for V7, V8 and
+V9 comes from Rens running generic configurations at the pinned versions; V21 was settled by the reviewer's citation
+(D11).
+
+Rationale (of the withdrawal): the fixtures can be produced without ordo's environment reaching the network.
+
+Rejected:
+
+- A scoped download of Terraform and ansible-core: widens D17 for output Rens can produce.
+
+## D57 P1 in two generated plans
+
+Decision: P1 is one phase with one spec amendment reviewed as a whole and two generated plans with continuous
+`P1-T<n>` numbering: P1a (pipeline core, P1-T1..P1-T20) and P1b (artifacts, parsers, O14 and command choices, multi
+via command, blackout, obligations, crash-recovery offers), with a handover after P1a. (S19)
+
+Rationale: P1 was larger than P0; P1a needs no external-tool VERIFY item, P1b does.
+
+Rejected:
+
+- One plan: too large to review and execute in one piece.
+- Two phases: the spec amendment covers both halves.
+
+## D58 What counts toward `changed_tasks`
+
+Decision: handlers count under their own name; loop lines count once per task; diff text is skipped. (I) until the
+V9 fixtures confirm or correct it. (S10.7)
+
+Rationale: spec 10.7 did not cover `RUNNING HANDLER` headers, loop lines or `--diff` blocks.
+
+Rejected: none considered before the fixtures.
+
+## D59 Deleting a symlinked artifact (V4)
+
+Decision: every path component under `<root>/<run-id>/` is checked with `symlink_metadata`, not only the last one,
+both at hash time and at delete time. A symlinked component anywhere fails hashing (`artifact-missing`) and is never
+deleted through. A final-component symlink is removed with the fixed argv `rm -f -- <root>/<run-id>/<path>` through
+`argv_prefix`, or with `remove_file` when there is no prefix. Any failure is recorded as `deleted: false` plus a
+warning, and `status` and `doctor` list it. (S11.8)
+
+Rationale: V4 showed that deleting a symlink through `\\wsl.localhost` fails with os error 3 and leaves the link; `rm`
+and `remove_file` follow parent links out of the root, so a symlinked parent must never be deleted through.
+
+Rejected:
+
+- Checking only the last component: a symlinked parent directory escapes the root.
+- `rm -rf --` of the whole run directory at run end: deletes through links as well.
+
+## D60 Line-ending-only differences (amended)
+
+Decision (amended in the P1a review to option C): there is no byte rule. Line-ending-only differences follow `git diff
+HEAD` on the private index copy. Requirement 4 of spec 9.6 states this; under `core.autocrlf=input` a CRLF file in the
+worktree therefore runs with bytes that differ from the commit, and spec 9.6 documents it. (S9.6)
+
+Rationale: V17 showed four configurations where `git status` reports ` M` and `git diff HEAD` reads clean. The first
+decision (option B: compare the raw bytes of stat-dirty candidates with `cat-file --filters HEAD:<path>`) reported a
+touched LF file dirty under Git for Windows' system `core.autocrlf=true`, contradicting requirement 4 and two P0
+tests. A probe of option A (compare only where the clean-filtered bytes differ from the index blob) on Windows (git
+2.52.0.windows.1) differed from `git status --porcelain` in all four line-ending cases and agreed in the P0 set-ups,
+so the gated fallback, option C, applies.
+
+Rejected:
+
+- Option B (the byte rule as first decided): contradicts requirement 4 on a touched file under `core.autocrlf=true`.
+- Option A (index comparison): disagrees with `git status` in every line-ending case probed.
+
+## D61 Submodules are not pinned
+
+Decision: spec 14.2.4 states that submodule contents and gitlink changes are not pinned. The approval view and the
+record list each tree's gitlinks (D68). Detecting a moved gitlink is open point O16. (S9.6, S11.1, S14.2)
+
+Rationale: the check never looks into submodules (`--ignore-submodules=all`); looking would need git to run inside
+them, which widens the hardening surface.
+
+Rejected:
+
+- Refusing trees with a modified gitlink: needs git inside submodules.
+
+## D62 Status-only keys
+
+Decision: `status.showUntrackedFiles` and `core.ignorecase=false` on a case-insensitive filesystem follow ordo:
+pinning counts every untracked non-ignored file (S14.2.4), and a case-only rename reads dirty on both sides.
+Requirement 4 names these keys as expected differences. (S9.6)
+
+Rationale: V17 showed that both keys change only what `git status` displays, and that ordo's check is the stricter
+side.
+
+Rejected:
+
+- Following `status.showUntrackedFiles=no`: untracked files would escape pinning.
+
+## D63 Keys that hide edits
+
+Decision: `core.ignoreStat=true` and `core.checkStat=minimal` at any applying level are refused like
+`core.splitIndex`: `dirty-check-failed`, with a message naming the key. `core.ignoreStat` is read with
+`config --type=bool --get-all`, so every boolean form counts as true, and a value git cannot parse is
+`dirty-check-failed`. (S9.6)
+
+Rationale: V17 showed that `ignoreStat=true` hides an appended edit from both `git status` and the check, and
+`checkStat=minimal` hides a same-size edit with its mtime restored.
+
+Rejected:
+
+- Refusing only `ignoreStat`: `checkStat=minimal` also hides edits.
+- Comparing the string `true`: `2`, `on` and `yes` are also true to git.
+
+## D64 `{{` in scripts
+
+Decision: `{{` is allowed in scripts, inline or from a file; scripts are never scanned for templates. Elsewhere `{{`
+is allowed only in title, locks, opens, closes and no_gates. (S7.1)
+
+Rationale: scripts legitimately contain `{{` (Go templates, `docker --format`, Jinja), and script files were already
+not checked; inline and file scripts now behave the same.
+
+Rejected:
+
+- Refusing `{{` in inline scripts only: inline and file scripts would differ.
+
+## D65 A forbid match in a pipeline is exit 11
+
+Decision: a forbid match in a pipeline script refuses the config with exit 11 (policy refusal), not 10; every command
+that loads the config refuses with 11. (S6.8)
+
+Rationale: spec 13.3 lists forbid as a policy refusal.
+
+Rejected:
+
+- Exit 10: a forbid match is a valid definition refused by policy, not an invalid one.
+
+## D66 Cancel during the finally phase
+
+Decision: a cancel while a finally step runs kills it (outcome `cancelled` or `unknown_on_target`); each remaining
+finally step is then offered `y/N`, `always` steps highlighted, as in crash recovery. A second cancel or end of input
+at such an offer records it and every later finally step as `skipped`. The cancel does not change the result the main
+phase already had: a run that had already failed stays `failed` (exit 1), and the record shows the killed finally step
+`cancelled`. (S11.4)
+
+Rationale: clean-up steps should not be dropped silently because one of them was cancelled, and they must not run
+without the human either.
+
+Rejected:
+
+- Skipping every later finally step (as first implemented): `always` clean-up would be lost without a choice.
+- Letting the cancel turn the run `cancelled`: hides that the main phase had failed.
+
+## D67 A source step that did not set its var
+
+Decision: a source step that ran but did not set a declared name exactly once gives the placeholder comment
+`# ORDO_VAR_<STEP>_<NAME>: step <id> did not set it`; only names set exactly once are exported. Every unassigned slot
+is followed by a line that clears the variable (`unset` in bash and sh, `Remove-Item Env:<NAME> -ErrorAction Ignore`
+in pwsh), so no inherited value fills it, and it is recorded as the step warning `var-unassigned`. A `::set` value
+with CR or NUL is never exported (warning `var-not-exported`). A fill error at step start fails that step (reason
+`preamble-failed`, not spawned) and the run continues to its finally steps. (S8.1)
+
+Rationale: D28 covered only a source step that never ran. An inherited environment value must never stand in for an
+unassigned slot, and a variable never aborts a run.
+
+Rejected:
+
+- Leaving the variable as inherited: an implicit value from the operator's environment.
+
+## D68 `trees[].gitlinks` in the record
+
+Decision: each execution tree in the record lists its gitlinks (D61); the field is skipped when empty, so P0 records
+serialise unchanged. (S12.3)
+
+Rationale: the record must show what was not pinned.
+
+Rejected: none considered.
+
+## D69 Lock names checked at prepare
+
+Decision: every lock name (pipeline and step) is rendered and checked when the run is prepared, before approval. An
+invalid name ends the run `rejected`, reason `invalid`, exit 10. A step therefore never fails at run time for an
+invalid lock name. (S11.1)
+
+Rationale: all inputs are known at prepare; refusing before approval is earlier and simpler than a run-time refusal.
+
+Rejected:
+
+- Failing the step before spawn: later than necessary, and needs a new engine cause.
+
+## D70 `wait` reports an offered finally step
+
+Decision: while the operator client asks about an offered finally step, `wait`'s `next` is `finally <step>`. (S13.4)
+
+Rationale: the run waits for a human action, and the agent should see which one.
+
+Rejected:
+
+- `none`: hides that the run waits for the human.
+
+## D71 Withholding pipeline values before release
+
+Decision: before release, the agent view of a pipeline run also drops each step's `text` and each gate's `resolved`;
+finally steps are withheld like main steps. Block records are unchanged. A gate's resolved operand goes through the
+redaction rules like its actual value; references to earlier gates resolve from the unredacted values held in memory,
+never from the record. (S12.4, S10.4)
+
+Rationale: a step text carries earlier steps' `::set` values (D28) and a resolved operand can carry an earlier gate's
+actual value (D39); spec 12.4 withholds both kinds of value, and redaction happens before disk.
+
+Rejected:
+
+- Withholding only `actual`: the same value leaks through `resolved` or the next step's text.
+
+## D72 Records of steps without a process
+
+Decision: the fields only a process has (`executor`, `handoff`, `io`, `killed`, `normaliser`, `lossy_chars`, `output`)
+are optional in record_schema 1 and absent for approve steps and for run steps that were never spawned. Steps that ran
+carry them as before. (S12.3)
+
+Rationale: neutral placeholder values (`handoff = "stdin"`, `executor = ""`) would state things that did not happen.
+
+Rejected:
+
+- Neutral values in required fields: the record would claim a hand-off and an I/O mode that never existed.
+
+## D73 `submit pipeline --context`
+
+Decision: `submit pipeline` takes `--context <text>`, which fills the start request's `context`; `submitted_by` stays
+unset from the CLI. (S7.4)
+
+Rationale: spec 7.4 has `context` in the request, but the command line gave no way to set it.
+
+Rejected: none considered.
+
+## D74 Lints of pipeline steps
+
+Decision: the run approval's `lints` list stays flat; each message is prefixed with the step id
+(`<step>: <message>`). (S11.1)
+
+Rationale: a flat list without the step id does not say where the lint applies.
+
+Rejected:
+
+- Nested lints per step: changes the record shape for one display need.
+
+## D75 Declining the input form
+
+Decision: an empty answer, Ctrl-C or end of input in the operator's input form ends the run `rejected`, reason
+`declined`, exit 5; a run record exists. The same holds for `ordo start`. (S7.4)
+
+Rationale: the human declined before approval; the request is answered and recorded.
+
+Rejected:
+
+- Leaving the request queued: a declined request would be offered again.
```

```powershell
git apply --whitespace=nowarn "$env:TEMP\p1-t20-61.patch"
Remove-Item "$env:TEMP\p1-t20-61.patch"
```

File `docs/roadmap.md` (full contents):

```markdown
# Roadmap

Phases, open points and VERIFY items. Source: the design spec `docs/superpowers/specs/2026-12-19-ordo-design.md`
(S19, S21, S22) and `docs/brainstorm.md` (section 11). Decisions are in `docs/decisions.md`.

## Phases

Each phase ends with fmt, clippy (warnings are errors) and test passing on Windows and Linux, plus its exit criteria,
and a handover in `docs/handovers/`.

| Phase | Contents | Exit criteria | Status |
|---|---|---|---|
| P0 | blocks end to end: workspace, model, two-pass loading, schemas, user config and state dir, store, exec (pipes, PTY, passthrough, normaliser, redaction, kill-tree, timeouts, hand-off), preamble and quoting, contract gates, adhoc dirty policy with the hardened git module, forbid, approval lints, records and rendering, agent commands, `approve` (line mode), `release`, `prune`, crash detection, exit codes and `docs/cli.md` | a block runs end to end on Windows and Linux with a local and a fake-remote executor; refusals (dirty, forbid, read-only state dir, agent context) return their codes; a killed operator client is detected and marked by the next start; records render complete | done (2026-12-19): P0-T1..P0-T29 on main; CI run 50500635878 green on windows-latest and ubuntu-latest at `7326828` |
| P1 | pipelines: stages, run and approve steps, inputs, definitions from blobs at the policy ref, clones, execution-tree checks, `::set` and references, artifacts, parsers, waivers, finally steps, resource locks, `submit pipeline`, `start`, `pipelines`; multi choice, blackout windows, obligations | sanitised fixture pipelines for plan/approve/apply, check/approve/real/post-check, rotation, waivers, finally always/offer, blackout wait and override, obligations open and close | P1a implemented (2026-12-19): P1-T1..P1-T20 (pipeline core: stages, run and approve steps, inputs and glob choices, definitions at the ref, execution trees with HEAD equality and re-checks, `::set` and references, waivers, finally steps, locks across stages, `start`, `submit pipeline`, `pipelines`, records and rendering), plan `docs/superpowers/plans/2026-12-19-p1a-pipelines.md` (D57). P1b open: artifacts, parsers, O14 and command choices, multi via command, blackout, obligations, crash-recovery offers |
| P2 | TUI console: queue, approval, live runs, records, obligations, passthrough, cancel, close refusal, crash-recovery prompts | every P0/P1 operator flow possible in the console; line mode unchanged | open |
| P3 | probes and status page; `for_each`; `stale_after`; `status --probes`; probe matrix | probe fixtures render on the page with ages and stale markers | open |
| P4 | Claude Code integration: `claude` subcommands, plugin files, vendored kit, drift guards, install scripts, evals e1-e8, doctor's Claude Code checks | `Invoke-Kit.ps1 audit -Run` passes; evals pass 3 consecutive runs | open |
| P5 | release workflow (Windows msvc, Linux musl, `SHA256SUMS`, schemas), mise install test from a pre-release tag (V16), `docs/cli.md` final | a pre-release installs through mise at the first consumer's pinned version | open |

## Linux tests

Planned: local Linux tests in the Debian WSL distro with a user-level rustup (`~/.cargo`, `~/.rustup`; no apt, no
sudo). Status (2026-12-19): the distro has no C linker (`cc`, `gcc`, `ld`), no `curl` or `wget` for the rustup
installer and no `git`, so the fallback applies: Linux tests run in CI only (ubuntu-latest, once the plan lands on
main). Locally each task's gate adds `cargo clippy --locked --all-targets --target x86_64-unknown-linux-musl -- -D
warnings`, which type-checks and lints the Linux code paths without linking.

`.github/workflows/ci.yml` (D25) runs fmt, clippy and `test --locked` on windows-latest and ubuntu-latest with
`ORDO_REQUIRE_SHELLS=1`, the tests with `--no-fail-fast`. P0's exit criterion "Linux" is met: CI run 50500635878
(2026-12-19, `7326828`) passed on windows-latest (130 tests) and ubuntu-latest (125 tests; the difference is the
Windows-only tests). The first run on main (50499608614, `b7d587c`) failed on both jobs; P0-T29 fixed the two test
defects it found (a bash-only keys script under dash, a hardcoded Git for Windows path).

## P1 starting list

Carried from the P0 review; P1's own contents are in the phase table.

- `log` and `show` re-hash `out.raw` and `err.raw` against the record's output sha256 on read after release; a
  mismatch withholds as for a record mismatch. Done in P1-T17 (D54).
- Note: an end-to-end test for D27 (tty blocks refused without the outer job), if a way to make `contain_self` fail
  in a test appears. Today the refusal is tested as a function and through its exit mapping. V33 found no trigger
  (2026-12-19), so the note stays open.

## Open points

| # | Point | Status |
|---|---|---|
| O1 | A planrun Manual step hands a block to ordo. Not in this project. | open |
| O2 | A kit `guard` rule mode in rens-claude-marketplace: always deny, no retry, exempt from C5, limited to commands the tool declares interactive. Its own spec and a kit minor version; ordo adopts it when it ships. | open |
| O3 | SessionStart lines only when `.ordo/` is present (a kit change: session-start reads `cwd`). | open |
| O4 | "Start a new run from stage X" after an interrupted or failed run. | open |
| O5 | `ordo watch`, streaming events for Claude Code's Monitor tool. | open |
| O6 | Build provenance attestations, and whether the consumer's mise pin can verify them. | open |
| O7 | References across runs (values stored by an earlier run). Deferred. | open |
| O8 | A terminal emulator inside the TUI instead of passthrough. | open |
| O9 | GitHub issues if adopter bugs pile up. | open |
| O10 | First-consumer adoption, in that project: its adoption conflicts, missing recipes, the self-hosted runner decision. | open |
| O11 | Phase split P0-P5. | settled: spec section 19 |
| O12 | A liveness signal for readers that cannot probe locks (D15), e.g. a console heartbeat file read as history to report the status, never as authority; replaces "operator client status unknown". Not in v1. | open |
| O13 | Busy locks name the holder. P0 shows only the lock name ("lock <name> is held by another run"); P2 derives the holding run from the journals' `lock-acquired` events. | accepted for P0, P2 |
| O14 | `ordo check` (executor verification). Never runs in P0, so every executor shows as unverified in the approval view; it moves to P1 with the definitions policy. | accepted for P0, P1b (D33, D34) |
| O15 | Deadlock between concurrent runs that hold pipeline locks and wait for step locks (D48). Not possible in P1 (one run at a time per operator client); P2's console decides the rule. | open, P2 |
| O16 | Detecting a moved gitlink (e.g. `--ignore-submodules=dirty`), once a probe shows that it runs no git inside the submodule and writes nothing (D61). | open |

## VERIFY

An item is (I) until a test or probe settles it; no spec text, plan step or test relies on it before then.

| # | Item | Spec | Status |
|---|---|---|---|
| V1 | ConPTY rendering of `ssh.exe -t` output | 9.2 | open |
| V2 | ConPTY wrapping at 32767 columns | 9.2 | settled, holds (2026-12-19): through portable-pty 0.9 on Windows 11 26300, a 40000-character line arrives as one line at 32767 columns; at 40 columns ConPTY breaks it with CRLF and cursor moves. Pinned by the test `a_tty_step_streams_one_merged_unwrapped_stream_and_its_rc` |
| V3 | `File::lock` across 9P/drvfs, including probing `console.lock` through a read-only mount | 4.4 | settled, contradicts the spec, amended by D15 (2026-12-19): Windows `File::lock` held, `flock -n` shared and exclusive through `/mnt/c` succeeded from a distro mounting `C:` read-only and one mounting it read-write; `flock` held in WSL, Windows `try_lock` returned Ok |
| V4 | reading, hashing and deleting artifacts through `\\wsl.localhost\<distro>\...` | 11.8 | settled for regular files, contradicts the spec for symlinks, resolved by D59 (2026-12-19, Debian distro, `/tmp` only): sha256 through UNC from Rust equals `sha256sum` in the distro at 1 MiB and 100 MiB; `symlink_metadata` through UNC reports a symlink as a symlink; a regular file deleted through UNC is gone in the distro; deleting a symlink through UNC fails with os error 3 and leaves the link (targets intact). Its tests come with P1b's artifact tasks and are local-only (CI has no WSL) |
| V5 | tty file hand-off to a remote side with `ssh.exe -t` | 6.3 | open |
| V6 | hand-off files written through a console path into a WSL distro | 8.4 | settled (2026-12-19): file written through `\\wsl.localhost\<distro>\tmp\...` from pwsh, re-read sha256 equal, WSL `sha256sum` identical, executed by bash, owned by the distro user, removed; holds with interop disabled |
| V7 | `terraform show -json` top-level fields at the pinned `format_version` | 10.7 | open: fixtures taken (2026-12-19, Terraform 1.16.4, sanitised, not yet committed); settled in P1b's parser tasks |
| V8 | `terraform apply` summary forms at the pinned version | 10.7 | open: fixtures taken (2026-12-19, Terraform 1.16.4). Terraform 1.16.4 prints no forgotten count: a `removed` block with `destroy = false` shows only in the plan text and in show.json (`["forget"]`); plan and apply summaries read `0 to add, 0 to change, 0 to destroy` and `0 added, 0 changed, 0 destroyed`. The forgotten apply form stays open and is a parser error until a fixture shows it. Imported form: `Resources: 1 imported, 0 added, 1 changed, 0 destroyed.` |
| V9 | Ansible recap and `changed_tasks` output at the pinned version | 10.7 | open: fixtures taken (2026-12-19, ansible-core 2.21.4, including a recap with failed and unreachable hosts); settled in P1b's parser tasks (D58 stays (I) until then) |
| V10 | Claude Code sandbox on native Windows | 14.3 | open |
| V11 | `isatty` under the Claude Code Bash tool on Windows | 13.1 | settled (2026-12-19): under the Claude Code Bash tool on Windows, `IsTerminal` is false for stdin, stdout and stderr; `CLAUDECODE=1` |
| V12 | Claude Code woken while idle by a background command's exit | 13.5 | open |
| V13 | Bash tool timeout cap | 13.5 | open |
| V14 | plugin-shipped `permissions.deny` | 15 | open |
| V15 | permission-rule syntax for absolute Windows paths | 14.4 | open |
| V16 | mise `github:`/`ubi:` asset detection at the pinned mise | 19 | open |
| V17 | git config keys a dirty check can act on, at the git version used | 9.6 | settled for Windows (2026-12-19, git 2.52.0.windows.1), Linux open: agree with `git status --porcelain` for `core.autocrlf` false, `core.filemode`, `core.symlinks` false, `core.ignorecase` true, `core.trustctime` false, `core.untrackedCache`, `core.excludesFile` (local, `--worktree`, `include.path`, `includeIf`), `core.attributesFile`, `index.version` 4, `index.skipHash`, sparse checkout, non-ASCII names and the default global ignore and attributes files; line-ending-only differences follow `git diff HEAD` (D60 amended, option C; the option A probe differed from status in all four line-ending cases); submodules not pinned (D61); `status.showUntrackedFiles` and `core.ignorecase=false` follow ordo (D62); `core.ignoreStat` true and `core.checkStat` minimal refused (D63). Linux cases run in CI |
| V18 | tool-manager tools through a WSL executor's `init` (adoption side) | 6.3 | open |
| V19 | check-jsonschema reading TOML at the consumer's pinned version | 6 | open |
| V20 | `File::lock` stabilisation (1.89) and Windows semantics, cited | 4.4 | settled: std source `library/std/src/fs.rs` at rustc 1.100.1 (`#[stable(since = "1.89.0")]`, `LockFileEx` with `LOCKFILE_EXCLUSIVE_LOCK` on Windows, `flock` on Unix); Microsoft Learn LockFileEx page cited in D4; Windows `try_lock` against a held lock returned `WouldBlock` |
| V21 | Terraform documentation on sensitive values in plan files and `show -json`, cited | 10.7 | settled by the reviewer (retrieved 2026-12-18): `terraform show -json` displays sensitive values in state in plain text; Terraform stores `sensitive` values in state and plan files; cited in D11. The holding-in-memory design stays |
| V22 | WSL detection signals (`WSL_DISTRO_NAME`, `WSLInterop`) with interop disabled | 4.1 | settled, contradicts the spec, amended by D14 (2026-12-19): no `WSLInterop*` under `/proc/sys/fs/binfmt_misc` in two distros (interop disabled and enabled); `WSL_DISTRO_NAME` unset under `env -i`; `/proc/sys/kernel/osrelease` = `6.6.87.2-microsoft-standard-WSL2` in both, also under `env -i` |
| V23 | PowerShell treats U+2018-U+201B as single quotes in single-quoted strings | 8.2 | settled (2026-12-19): doubling each of U+0027, U+2018, U+2019, U+201A, U+201B inside a single-quoted string round-trips in pwsh 7.6.11 and Windows PowerShell 5.1; each undoubled is a parse error |
| V24 | `wsl.exe -e` argv passing without shell re-parse, and `--cd` | 6.3 | settled (2026-12-19): `wsl.exe -d <distro> --cd /tmp -e /usr/bin/printf "[%s]\n" <args>` from a Rust `Command` returned 11 arguments byte-exact (spaces, `$HOME`, quotes, `;`, backticks, `*`, tab, backslashes, non-ASCII, empty); `--cd /usr/share` gave `pwd` = `/usr/share` |
| V25 | jiff's bundled tz database on Windows | 11.2 | settled (2026-12-19): jiff 0.2.46 with default features on Windows resolves Europe/Amsterdam from its bundled database (`TimeZoneDatabase(Bundled)`): +01:00 before and +02:00 from 2026-03-29T01:00Z, +02:00 before and +01:00 from 2026-10-25T01:00Z |
| V26 | dirty check agrees with `git status --porcelain` on Windows (`core.autocrlf` true and false), in WSL, and with an LFS-tracked file; no index write (index mtime and hash unchanged) | 9.6 | settled, contradicts the spec, amended by D16 (2026-12-19): `git diff --quiet ... HEAD --` agreed with `git status --porcelain` (clean, touched, modified, untracked; autocrlf system/false/true; LFS repo) but rewrote `.git/index` after a touch (git 2.52.0.windows.1, git 2.43.0 in WSL; also with `GIT_OPTIONAL_LOCKS=0`); settled method, the private index copy (`GIT_INDEX_FILE`): agreement on clean, touched, modified, deleted, chmod (Windows) and clean, touched, modified, untracked (WSL), repo index hash unchanged. Git for Windows defines `filter.lfs.*` at system level; P0-T11 tests on Windows (git 2.52.0.windows.1): touched clean tree clean with index hash and mtime unchanged, modified and untracked paths equal `git status --porcelain`, autocrlf true and false, repo and global-only filters, split index refused. WSL and LFS cases remain for the namespace tests in CI. Executor namespaces (2026-12-19): `env -i` dropped the user's HOME, so the filter listing missed global config and a global-only filter was skipped as undefined; the check now resolves the namespace user's HOME and XDG_CONFIG_HOME through `<prefix> printenv` and records undefined drivers (`filters_undefined`). Tested through a stub namespace on Windows (Git for Windows' `sh` as prefix, `a_stub_namespace_check_finds_the_user_s_global_only_filter`) and with an empty prefix on Linux in CI (`a_namespace_check_finds_the_user_s_global_only_filter`); a real WSL namespace is not tested. Linux settled (2026-12-19, CI run 50500635878, ubuntu-latest): the dirty-check tests (touched tree without an index write, modified and untracked against `git status`, autocrlf, split index, global-only filters) and `a_namespace_check_finds_the_user_s_global_only_filter` pass. Still open: LFS (no test has an LFS-tracked file) and a real WSL namespace |
| V27 | CR inside a single-quoted value survives the bash and sh dialects on every executor shell | 8.2 | settled, contradicts the spec on Git for Windows (2026-12-19), resolved by D21 (CR refused in every dialect): Git for Windows bash 5.x and its sh strip CR from script text even inside single quotes (`V='a<CR>b'` prints `61 62`, by file, stdin and `-c`; `set -o igncr` off); Debian bash keeps it (`61 0d 62`); pwsh round-trips CR. Pinned by the test `msys_bash_strips_cr_inside_single_quotes` |
| V28 | ConPTY's start-up cursor query | 9.2 | settled (2026-12-19), resolved by D22: ConPTY (portable-pty 0.9) writes `ESC[6n` first and the child does not run until it is answered; unanswered, the child ended with 0xC0000142. ordo answers every query with `ESC[1;1R`, also one split across reads, and never forwards it to the operator's screen; the raw record keeps it. Pinned by the PTY tests (`every_cursor_query_is_found_also_split_across_chunks`, `a_program_s_own_cursor_query_is_answered_and_kept_off_the_screen`) |
| V29 | No descendant of a step starts before the step's process is in its job object | 9.1 | settled for pipes, residual for PTY (2026-12-19). Windows pipes: the child starts `CREATE_SUSPENDED`, is assigned to its job, then its thread is resumed (Toolhelp snapshot, `ResumeThread`). Windows PTY: portable-pty 0.9 calls `CreateProcessW` with fixed flags (`EXTENDED_STARTUPINFO_PRESENT \| CREATE_UNICODE_ENVIRONMENT`), so the operator client puts itself in a kill-on-close outer job at start and its children inherit it; the per-run job stays. Residual: a grandchild the PTY child starts before the per-run assignment escapes a per-run cancel but not the outer job (killed when the operator client ends). Linux: `setsid` before `exec` (pipes) and in portable-pty's child (PTY). Tests: `a_cancel_kills_a_grandchild_of_a_pipe_step`, `a_cancel_kills_a_grandchild_of_a_tty_step` (pass on Windows; Linux in CI), `a_contained_client_s_children_start_in_its_job`. Linux settled (2026-12-19, CI run 50500635878, ubuntu-latest): `a_cancel_kills_a_grandchild_of_a_pipe_step` and `a_cancel_kills_a_grandchild_of_a_tty_step` pass. The PTY residual on Windows stays open |
| V31 | Switching the terminal to raw mode reaches a read already waiting on it | 9.2 | settled on Windows (2026-12-19): a cooked `ReadConsole` already waiting when the console switches to raw keeps waiting for Enter, so passthrough keys never reached the PTY (found by the D24 approve PTY test). The operator client now keeps console input raw for its whole session on Windows and edits prompt lines itself. Linux: prompts stay cooked and rely on the kernel re-reading the termios of a blocked `read`; settled on Linux (2026-12-19, CI run 50500635878, ubuntu-latest): `ctrl_c_goes_to_the_program_and_ctrl_bracket_asks_to_cancel` and `passthrough_sends_keystrokes_to_the_pty_and_never_to_the_record` pass |
| V30 | A non-ASCII contract value written by the pwsh helpers reaches ordo as UTF-8 in PowerShell 7 and Windows PowerShell 5.1 | 8.3 | settled (2026-12-19): without an explicit output encoding both wrote a run-time value `h` U+00E4 U+20AC U+2713 to a redirected stdout in another encoding (not UTF-8); with `[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false` first in the preamble both write UTF-8. Pinned by `pwsh_7_writes_non_ascii_gate_values_as_utf8` and `windows_powershell_writes_non_ascii_gate_values_as_utf8` |
| V32 | Windows PowerShell 5.1 reads a file hand-off script as UTF-8 | 8.4 | settled (2026-12-19), resolved by D26: `powershell.exe -File` read a BOM-less `.ps1` holding `'ä'` as ANSI (UTF-8 bytes `c3 83 c2 a4` instead of `c3 a4`); pwsh 7 read it as UTF-8. ordo writes hand-off files without a BOM, so a non-ASCII value or script text is altered under an executor running Windows PowerShell 5.1. D26: a pwsh file hand-off names its encoding; with `utf8-bom` a non-ASCII input value reaches 5.1 intact, without the mark 5.1 does not even parse the text (`a_non_ascii_value_reaches_windows_powershell_intact_with_utf8_bom`) |
| V33 | A way to make the operator client's `contain_self` fail, for an end-to-end test of D27 | 9.1 | probed, no trigger (2026-12-19): `contain_self` succeeded inside a parent job with no limits, with `KILL_ON_JOB_CLOSE`, with an `ACTIVE_PROCESS` limit of 2 and with every `JOB_OBJECT_UILIMIT_*` flag. The D27 note stays open |
| V34 | `terraform_data` can be imported (an `import` block) at the pinned Terraform version | 10.7 | settled (2026-12-19, Terraform 1.16.4): show.json has `terraform_data.imported` with an `importing` object (`{"id": "dummy-import-id"}`), and the apply reads `Resources: 1 imported, 0 added, 1 changed, 0 destroyed.` |
```

**Step 2 — verify**

Gate:

```powershell
$env:ORDO_REQUIRE_SHELLS = '1'; cargo fmt --check; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo clippy -q --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test -q --locked }; $gate = $LASTEXITCODE; "gate exit code: $gate"
```

Expected (exit code 0; summary lines):

```text
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 66 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in …s
gate exit code: 0
```

**Step 3 — commit**

Only the task's paths are staged, only when the gate's exit code above was 0:

```powershell
if ($gate -eq 0) {
  git add -- 'docs/decisions.md' 'docs/roadmap.md'
  git commit -q -m 'P1-T20: decisions D28-D75 and the roadmap for P1a'
  "committed P1-T20"
} else { "the gate failed (exit code $gate): fix the task before committing" }
```

Expected (exit code 0; summary lines):

```text
committed P1-T20
```

## After execution

1. Check that main's tree equals the scratch head's and that `ae51203..main` is exactly P1-T1..P1-T20, then commit
   this plan, push main (fast-forward) and let `ci.yml` run on both runners.
2. When CI is green, write the P1a-to-P1b handover. The P1b plan follows from the same spec.
