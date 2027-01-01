# ordo command line

One binary, two kinds of commands. Agents submit and read; only the human, in the operator client, approves and
executes (spec section 14). Every command's `--help` ends with its agent mode.

## Installing

There are releases for Windows and Linux on x86_64, at https://github.com/Renseck/ordo/releases. You always name the
version; nothing installs "the newest". `0.1.0-rc.6` below is an example.

**With the script.** Take it from the tag of the release, read it, and run it:

    # Windows, PowerShell 7
    curl.exe -fsSLo install.ps1 https://raw.githubusercontent.com/Renseck/ordo/v0.1.0-rc.6/scripts/install.ps1
    ./install.ps1 -Version 0.1.0-rc.6 [-Root <root>] [-NoClaude]

    # Linux
    curl -fsSLo install.sh https://raw.githubusercontent.com/Renseck/ordo/v0.1.0-rc.6/scripts/install.sh
    sh install.sh --version 0.1.0-rc.6 [--root <root>] [--no-claude]

- The binary goes into `%LOCALAPPDATA%\Programs\ordo\bin` or `~/.local/bin`, or into `<root>/bin` (D175). The script checks
  the download first. When something is wrong it says so, exits 1, and an ordo that was there stays as it was.
- On Windows a running `ordo.exe` cannot be replaced. Close the console and every `ordo wait`, and try again.
- When that folder is not on PATH, or another `ordo` comes first, the script prints the one command that solves it. It does
  not change PATH itself. An open terminal keeps the PATH that it had, and so does VS Code until it is restarted.
- Then the plugin for Claude Code, when `claude` is on PATH; see "Claude Code" below.

A pre-release comes before its version: a project with `min_ordo = "0.1.0"` refuses `0.1.0-rc.6`.

**With mise** (tried with `0.1.0-rc.1` and `0.1.0-rc.2` on Linux, with mise 2026.9.16; not tried on Windows):

    [tools]
    "github:Renseck/ordo" = "0.1.0-rc.6"

An exact version works for a pre-release too. `mise ls-remote` does not show it, and `latest` does not find it, unless the
option `prerelease` is on. mise installs the binary only; the plugin is then three commands:

    claude plugin marketplace remove ordo
    claude plugin marketplace add 'Renseck/ordo#v0.1.0-rc.6'
    claude plugin install ordo@ordo

**From a clone**, with git and Rust:

    scripts/install.ps1 -FromSource [-Root <root>] [-NoClaude]        # Windows, PowerShell 7
    scripts/install.sh --from-source [--root <root>] [--no-claude]    # Linux

The binary goes into `<root>/bin`. Without a root that is cargo's own folder: `CARGO_INSTALL_ROOT`, else `CARGO_HOME`, else
`~/.cargo`. The `install.root` of a cargo config is not looked at (D170).

**From a clone to a release**: install the release first. Then take the old one out, which may come first on PATH: `cargo
uninstall --root <root> ordo-cli`, and the folder `ordo-claude-marketplace` beside it, once `claude plugin marketplace list`
shows that `ordo` comes from `Renseck/ordo`.

**What the checksum does not prove.** The scripts compare the archive with `SHA256SUMS`. That shows that the download is
whole. It does not show who made it: both files come from the same release, so whoever could replace one could replace the
other. `gh release verify-asset v0.1.0-rc.6 <file> --repo Renseck/ordo` asks GitHub whether the file is the one that was
published in that release. It needs a newer gh than 2.78.0: that one looks for an older form of GitHub's statement and says
`no attestations found`, although there is one. Which version is new enough has not been tried (I) (V53). Neither shows from
which source it was built.

**To take it out**: `claude plugin uninstall ordo@ordo` and `claude plugin marketplace remove ordo`. Then delete the binary;
one that was built from a clone goes with `cargo uninstall --root <root> ordo-cli`, and beside it is the folder
`ordo-claude-marketplace`.

## Commands

| Command | Agent mode | What it does |
|---|---|---|
| `ordo executors [--json]` | safe | the project's executors, and which of them are routed: their program runs only through ordo |
| `ordo pipelines [--json]` | safe | the project's pipelines: id, kind, title (untemplated), inputs with types, discovered glob choices, and whether one needs a definitions ref (D33) |
| `ordo validate <file\|-> [--kind block\|start\|pipeline\|project]` | safe | checks a block, start request, pipeline or project config; queues nothing (D53) |
| `ordo submit block <file\|-> [--json]` | safe | queues a block for the human; prints its submission id |
| `ordo submit pipeline <id> [--input k=v...] [--context <text>] [--json]` | safe | queues a pipeline start request; prints its submission id |
| `ordo withdraw <sub-id>` | safe | withdraws a queued submission the operator client has not taken |
| `ordo wait <id> [--until terminal\|released] [--timeout <dur>] [--json]` | safe | waits for a block or run to end, or to be released |
| `ordo status [<id>] [--json]` | safe | the queue with the title of each entry, active runs (a run blocked by a blackout window highlighted), sensitive artifacts not deleted, runs whose recovery deleted nothing, and open obligations; or one id |
| `ordo status --probes [--json]` | safe | the newest result of every probe and value, whether it is stale and why, the one before it, and the open obligations |
| `ordo runs [--state <s>] [--limit N] [--json]` | safe | runs, newest first |
| `ordo show <id> [--json] [--output]` | safe | a run's record, output and values only after release; or a queued submission, as submitted |
| `ordo log <id> [--step N] [--stream out\|err\|merged] [--text\|--raw] [--tail N]` | safe | a step's stored output; exit 8 before release |
| `ordo schema [<name>] [--write]` | safe | prints a JSON Schema, or regenerates `schema/v1` |
| `ordo doctor [--json]` | safe | what this ordo sees: state dir, mode, project, definitions source and policy result, executors (program resolves, can be verified; no check runs), shells, operator client, sensitive artifacts not deleted, open obligations; and for Claude Code the permission rules it expects and which are missing, the plugin and its version, the sandbox |
| `ordo claude context` | safe | the lines that ordo's Claude Code plugin adds at the start of a session |
| `ordo claude hook <hook>` | safe | answers a hook of the plugin (`session-start`, `skill-nudge`) for Claude Code; exits 0 whatever happens |
| `ordo claude plugin [--check]` | safe | writes the generated files of the plugin, or names those that differ (exit 1); only at the top of a clone of ordo, elsewhere exit 13 |
| `ordo help exit-codes` | safe | the exit code table below |
| `ordo approve [<sub-id>]` | interactive | takes a block or start request, shows the approval view, runs it after the human types the short hash |
| `ordo start <pipeline> [--input k=v...]` | interactive | starts a pipeline: asks for missing inputs, shows the approval view, runs it after the human types the short hash |
| `ordo refresh [<probe>...]` | interactive | refreshes the probes that are named, or all of them: one document, one short hash, then one run after another |
| `ordo release <run>` | interactive | releases a run's full record to the agent |
| `ordo cancel <id> [--timeout <dur>]` | interactive | asks the operator client that runs `<id>` to cancel it, and waits for the run to end (D107) |
| `ordo prune` | interactive | offers runs past `[retention]` for deletion; runs named by an open obligation and the newest results of probes are kept |
| `ordo console` | interactive | the operator client as a full-screen console, see below; exits 0, 10, 11, 13 or 14 |
| `ordo dismiss <name>` | interactive | dismisses an open obligation after asking for a note (D50, D90) |

`--project <dir>` (every command) names the definitions tree; without it, ordo uses the first `.ordo/project.toml` at
or above the current directory. The spelling makes no difference: slashes, `.` or a link lead to the same project. Another
folder with the same project id is refused (exit 13) unless `[[clones]]` lists it; `ordo doctor` tells why as `root_error`.
Ids are submission ids (`s-...`) or run ids (`r-...`); a submission id follows its run once the human took it. Durations are
`<int>(s|m|h)`.

Interactive commands refuse with exit 14 when stdin or stdout is not a terminal, or `CLAUDECODE` is set. This is not
enforcement (spec 14.3).

## Approval in line mode

`ordo approve` recovers runs a dead operator client left behind (hand-off files first, then the run is marked
`interrupted`; nothing runs), lists the queue, takes the chosen block and shows the approval view: the step text in
full (preamble and script), the executor, the tree with HEAD and dirty status, locks, timeout, expected rc, gates,
`no_gates`, outcomes, lints and the release requirement, then the document's sha256. The human types its first 8 hex
digits to approve, or `n` to decline; they are bold and underlined in the hash, in line mode and in the console
(D198). The step text has a colour per kind of token (comment, string, variable, keyword, operator), by the dialect of
its executor, when the output is a terminal that takes escape sequences and `NO_COLOR` is not set; the characters are
the same without them, and line mode prints no line numbers (D207). The run then executes in that terminal; pipe output is shown as it arrives, a `tty` block gets the terminal
(raw mode; keystrokes go to the program and nowhere else). Ctrl-C during a pipe step asks
`cancel the run? [y/N]`; in a `tty` step Ctrl-C belongs to the program and Ctrl-] asks (D24). A failed waivable gate
asks for a note; an empty note does not waive. The command exits with the run's code, as `wait` would.

Text that an agent wrote or a step printed is shown with every control and invisible character as a visible escape
(`\x1b`, `\u{202e}`), here and in the text output of every agent command (D110); a line break inside a one-line field
reads `\n`. The live output of a pipe step passes colour and style sequences only, and the style is reset before a
prompt and when the step ends. `--json` output and `log --raw` are the stored bytes; a `tty` block's terminal is its own.

Ctrl-] is also Ctrl-5 in terminals that send the same byte for both. VS Code's terminal keeps Ctrl-] for itself. There,
cancel with `ordo cancel <run>` from another terminal, or set `terminal.integrated.allowChords` to `false` in VS Code
(I).

## The console

`ordo console` is the operator client as a full-screen program (spec section 17). It does what `ordo approve` does at
its start (crash recovery, the executor checks, the recovery offers), shows that on a screen of its own, and then
stays: several runs at once, each approved by the same short hash. Only one operator client runs per project, so
`approve` and `start` refuse while it is open (exit 13); the agent commands go on, and so do `release`, `dismiss` and
`cancel` from another terminal.

- It has nine tabs: 1 Needs you, 2 Queue, 3 Runs, 4 Pipelines, 5 Status, 6 Project, 7 Health, 8 Tools and
  9 Settings.
- 9 Settings goes to another project of the state dir without closing (D106). That is refused while a close would be,
  and the new project begins with a start of its own.
- Its view defaults are in `console.toml` next to the user config; 9 Settings writes it, after a diff and a `y` (D108).
  One that cannot be read refuses the console with exit 13, one that is not valid with exit 10.
- A new entry of the queue plays a short sound; `queue_sound` in 9 Settings is `every` (the default), `first` (only when
  the queue was empty) or `off` (D197). On Linux it is the terminal's bell. Once the key is saved, the console of
  0.1.0-rc.5 and older refuses the file with exit 10.
- The keys of the pane that has the focus are in the footer; `?` lists every key; `:` takes the commands of this page
  (`:show <run>`, `:log <run> --step 2`). `docs/console.md` has the place of every command, field and state.
- It needs a terminal of at least 100x30. Below that it shows only the counts and takes no key; runs go on.
- `q` or Ctrl-C closes it, and is refused while a run or an approval is open, naming it. Closing the terminal's window
  cannot be refused: the steps are killed and the next start offers the recovery.
- What is typed or pasted before a question is on the screen, or before the console then found no input for 100 ms,
  answers nothing (D141).
- A `tty` step waits, with nothing of it started, until `f` gives it the terminal. The console then leaves the screen,
  what the terminal showed before scrolls away, and every key goes to the program, except Ctrl-]. When the step
  ended its last output stays until Enter. Other runs go on meanwhile; a question of theirs waits.
- `NO_COLOR` (set and not empty) turns colours off.
- Exit codes: 0 when the human closes it; 10, 11 and 13 when the project, the policy or the state dir refuses it, before
  its screen opens; 14 in an agent context, before anything is read; 70 when the console itself fails.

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
spawned (D46). An accepted offer covers the trees as they were when it was shown: before the step starts, the blackout
windows and the trees are checked again, and trees that moved meanwhile make ordo offer the step again (D123).

## P1b in line mode

Operator-client start (`ordo approve`, `ordo start`), in this order: crash recovery (sensitive artifacts first, D85),
every executor `check` once (D34, D87), then the recovery offers.

- Executor checks: each executor with a `check` runs it once per operator-client start, within `check_timeout`. The
  approval view shows `executor <name>: check passed (verified)`, `CHECK FAILED` with the output, or `unverified (no
  check ran)` (no check, or definitions from the working tree, D33). A failed check refuses every run that uses the
  executor: `rejected`, `policy-executor-check`, exit 11. Agents see the check's state, never its output.
- Crash recovery offer (spec 11.6, D47, D91): a pipeline run the operator client died in is offered once, as a new
  recovery run of its unfinished finally steps, rebuilt from the stored step texts (a mismatch offers nothing and says
  why). The recovery run is approved by its short hash like any run; `n` ends it `rejected`, `declined`. Either way
  the interrupted run's journal names the recovery run, `status` prints `recovered by: <run>`, and it is not offered
  again.
- One operator client per project: `approve`, `start` and the console hold `console.lock` for their whole life. A busy
  lock is tried again for at most 250 ms, because a status probe holds it for an instant; then exit 13 (D122).
- Waiting for a lock (D103): the line `blocked: ...` names the lock and the run that holds it. When no run of this client
  holds it, it names the run whose journal took it last and never released it, or says that no run is known. A run that
  could deadlock with running ones waits as `blocked`, reason `lock-order`, naming them, and starts by itself. An
  error on a lock file (not a busy lock) is shown and ends the run `failed`, reason `lock-failed`, exit 1; at a finally
  step's own lock only that step fails.
- Multi choices (D37, D89): the input form takes numbers or values separated by spaces, or `-` for the empty set; the
  value is one canonical set (sorted, no duplicates). `--input name=value` repeats for a multi input. `-` is never a
  choice value.
- Choices commands (D36, D88): an input whose choices come from a command shows the command and asks `run choices
  command for <input>? [y/N]`; the approval is stored and recorded as `choices:<input>`. Its stdout lines are the
  choices (in memory); its stderr is stored, redacted. A line that is `-`, or that a redaction rule changes, ends the
  form (`value-dash`, `value-redacted`, exit 10). Any error ends the form; a decline ends it `declined`, exit 5.
  While the command runs, Ctrl-C asks `cancel the run? [y/N]`: `y` kills its process tree and ends the form the same
  way, with reason `cancelled` in the command's result (D124). A pipeline with a choices command needs definitions that pass the policy: else `policy-definitions`, exit 11.
- Blackout windows (D49, D88, D94): a run step that would take a lock inside a window waits as `blocked`; `status`
  and `wait` say `blocked by blackout until <time>`. Ctrl-C then asks: `c` cancels, `o` overrides with a non-empty
  note (approval `override:<step>`), Enter keeps waiting. A choices command inside a window asks for an override note
  instead; an empty note ends the form. The record states the bundled tz database (`tzdb`).
- `ordo prune` (D120) lists the runs past `[retention]` with the artifact directories they left, and asks once. For each
  run it deletes `<console_root>/<run-id>/` of every executor in the run's stored approval document, undeclared files
  included and never through a symlink, then the run itself. A run it cannot clean is kept with its record and named on
  stderr, with the reason: its approval document does not match or is missing while the record has artifacts, or a file
  could not be deleted. The other runs go on; exit 13 when any was kept.
  Of the runs of probes (D155) it never offers the newest attempt that counts of each probe and value, while the probe
  is defined. They do not count for `keep_min_runs`. When `refreshes.jsonl` cannot be used, no run of a probe is offered;
  prune says why and exits 13 when there were any past `[retention]`. After the `y` it looks again, and keeps a run that
  came to count, or that an obligation came to name, while the question was open.
- Obligations (spec 11.7, D50, D90): a run step with `opens` or `closes` changes the obligation when it passes or is
  waived. Names are rendered and checked when the run is prepared: an invalid one ends it `rejected`, `invalid`, exit
  10, before approval. `ordo dismiss <name>` shows the obligation and asks for a note; the dismissal is appended to
  `obligations/dismissed.jsonl`. Not open: exit 12. An empty note, Ctrl-C or end of input dismisses nothing: exit 5.
- Cancel during the finally phase of a succeeded run ends it `cancelled`, `finally-cancelled`, exit 3, unless a
  finally step had already failed (D95).

Run reasons added in P1b: `policy-executor-check`, `policy-definitions` (exit 11); `artifact-dir-exists`,
`artifact-dir-failed` (the run's artifact directory, D84; exit 1, no step runs); `finally-cancelled` (exit 3). Step
reasons: `artifact-missing` (D42, D86), `parser-error`, `parser-not-run` (D45). Warning codes on a
step: `artifact-not-deleted`, `obligation-reopened`, `obligation-not-open`, `obligation-failed` (the obligation file
could not be written; the step still passes), `journal-failed` (D91), `stream-left-open` (D147), `cursor-unresolved`
(D193).

`cursor-unresolved`: ordo reads the output of a tty step as the rows of a terminal. When the program did something that ordo
does not follow, such as the alternate screen of an editor, or drew over a line that has text below it, the lines may differ
from what the terminal showed. The warning says in which line and what. Every gate that reads this output then fails with that
reason and cannot be waived, and so does a pipeline step with `sets`. The rc counts as always. Leave out `tty` when the step
needs no terminal, or put the check in a step after it.

`stream-left-open`: when a step's process has ended, ordo reads its output for 5 seconds at most. A process that the
step left behind outside its tree (on Linux with `setsid`) can hold the output longer: what it writes later is not in
the record, and the step's rc and gates stay as they are. A parser script fails with that code (`parser-error`), and so
do a choices command, an executor check, a `hash_command` and an `rm`. Give such a process its own output (`> file 2>&1
< /dev/null`).

Run reasons of an `interrupted` run, both exit 4: `operator-client-died` (marked at the next operator-client start) and
`internal-error` (the run failed inside a console that lives on, which repaired it, D128).

## Cancel from another terminal

`ordo cancel <id>` asks `cancel the run <id>? [y/N]`, writes a request, and waits for the run to end, as `wait` does. It
kills nothing itself: the operator client that runs `<id>` takes the request and does what its own cancel does at that
point, without asking. `<id>` is a run id, or a submission id once the human took it.

- At the run approval, the input form and a choices command the run ends `rejected`, `declined`, exit 5. In a lock or
  blackout wait, a running step, an approve step and a waiver it ends `cancelled`, exit 3 (4 when a remote step's
  outcome is unknown); finally steps follow as after any cancel.
- In the finally phase `ordo cancel` asks about the finally step the run is at, also when the run was already cancelled,
  and the request is for that step only: the step is killed or its wait ends, as with Ctrl-C there. A request that
  finds the run at another step is not applied: run `ordo cancel` again.
- A finally offer is never answered by a request. `ordo cancel` then prints why the request was not applied and keeps
  waiting.
- The operator client shows who asked, and the record keeps it: `cancel.source` is `console` or `request`, with the
  requester's user, process id and terminal as unverified labels. It is the first cancel; later ones are in the journal.
- Exits: the run's own code once it ended, also for a run that had ended already; 0 when not answered `y`; 6 when
  `--timeout` expires or Ctrl-C ends the wait (the request stays); 4 when no operator client runs; 12 for an unknown id and for a submission
  still in the queue (`ordo withdraw` removes that one).
- A request nobody took is removed and journaled in its run at the next operator-client start.

## Refreshing the probes

A probe is a pipeline with `kind = "probe"`. It runs only from `ordo refresh`: `start`, `submit pipeline`, `approve` and
`validate` refuse one. ordo cannot verify that a probe only reads.

With `for_each` a probe is a matrix: one run, and one result, per value of the choice input that it names.

```toml
schema = 1
id = "disk"
kind = "probe"
title = "disk of {{ inputs.target }}"
stale_after = "4h"
for_each = "target"

[inputs.target]
type = "choice"
choices.glob = ".ordo/targets/*"
```

The stages follow as in every pipeline; each run step needs a `timeout`. The values can also come from
`choices.command`.

`ordo refresh` and `r` in 5 Status of `ordo console` do the same and ask the same. In the console a choice of the probes
comes first, which approves nothing.

1. The values of each `for_each` are found. A command that lists them asks its own `y/N` first; anything but `y` leaves
   that probe out, and Ctrl-C declines the whole refresh.
2. ordo shows every run that would start, folded per probe: a line that all runs of the probe have in common stands once
   and is marked `=`, and one that differs is marked with the number of its run. What could not be prepared is named
   with the reason.
3. The human types the first 8 hex digits of the refresh document's sha256, `v <number>` to see one run in full, or `n`.
4. The runs go one after another. One that fails does not stop the next. A run does not wait for a busy lock, the lock
   order or a blackout window: it ends `failed`, reason `lock-busy`, `lock-order` or `blackout`, and says what was in the
   way. Its clean-up steps do wait.

Ctrl-C asks `cancel <run> (y), the whole refresh (a), or nothing [N]`. After `y` the next run starts. After `a` every run
that did not start ends `cancelled`, reason `refresh-cancelled`. `ordo cancel <run>` from another terminal cancels that
one run, also one that waits for its turn. Until the first step of a run starts its state is `waiting`, in `ordo status`,
`runs`, `show` and `wait` (D161).

The exit code is the first that applies: 14, 13, 10, 11 as for `start` (13 also when the history below cannot be
written: nothing starts then); 12 for a probe that is not defined; 5 when the human declined or left out every probe; 4
when a run was interrupted or its outcome on the target is unknown; 3 when the whole refresh was cancelled; 1 when a run
failed or was cancelled, or a probe could not be prepared; 0 when every run succeeded, or no probe is defined.

When the operator client dies during a refresh, nothing goes on by itself. The next start marks every run without an end
`interrupted` and offers the clean-up of those that had started a step. Refresh again.

## The results of the probes

`ordo status --probes` shows per probe and value the newest attempt, never an older success in its place; the one before
it stands under it as `previous`. It runs nothing, a command that lists values included, and exits 0 whatever it shows.

A result is `fresh`, or `STALE` with every reason: it is as old as `stale_after` or older, it did not start or was never
refreshed, the definition changed since, the value or the probe is gone, it is dated in the future, its run cannot be
read, its operator client died or cannot be seen, or the history below does not name it or cannot be read.

Of an unreleased run it shows what `show` does: the state, the reason and the gates' pass or fail, with no actual values
and no infos. That holds for the previous one too. A probe whose infos the agent should see sets `release = "none"`.

`--json` has `schema`, `project`, `read_only_verified` (always false), `operator_client`, `history_error`, `probes[]`,
`unreadable_runs[]` and `obligations`. A probe has `id`, `title`, `defined`, `stale_after`, `values_error` and
`results[]`; a result has `value`, `listed`, `last_seen`, `run`, `refresh`, `state`, `reason`, `started`, `ended`,
`age_seconds`, `stale`, `stale_because[]`, `released`, `gates[]`, `infos[]` and `previous`.

## The history of refreshes

`refreshes.jsonl` in the project's state dir has one line per refresh of the probes. It decides which result of a probe
is the newest. ordo appends to it and never repairs or deletes it.

When the file cannot be read, or a line in it does not parse, ordo cannot tell which result is the newest. Every result
is then stale, and `ordo status --probes` names the file and the number of the line. To get out of that:

1. Close the operator client, so that nothing writes to the file.
2. Move the file aside, for example to `refreshes.jsonl.damaged`. Do not edit it: a line that was mended by hand can put
   the wrong result first.
3. Refresh the probes. The refresh starts a new file.

The results from before that are in no line of the new file. They count as older than every new result and are always
stale; the refresh puts right each probe that it covers. As long as runs of a refresh exist without the file, ordo says
that the history is missing. An unfinished last line, without its newline, is what a crash leaves. It belongs to a
refresh that ran nothing. ordo skips it and cuts it off before it writes the next line; nothing needs to be done.

`ordo prune` never offers the run of a newest result while its probe is defined. While the history cannot be used, it
offers no run of a probe, and names the file and the line.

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

## What is queued

An entry of the queue that has no run is a submission, and the agent may read it (D187):

- `ordo status` gives its title. A start request has the title of its pipeline, as the definition writes it.
- `ordo show <id>` gives a block with its context, who submitted it, the executor, the script, gates, outcomes, locks and
  timeout, and a start request with the pipeline and the inputs that were given, never a script.

It is shown as submitted. That is no approval, and what runs can differ from it. It stays readable while you have it open for
approval. The run is made when you type the hash, or at the take for a pipeline with a choices command; from then on
`ordo show` shows the run and what is withheld of it, as described above.

The project's `[[policy.redact]]` rules go over it first, and control characters are shown as escapes. A file that is no
submission is `damaged`, and nothing in it is shown; 2 Queue in the console shows it to you. In `--json`: `queued_titles` in
`status`, and `title`, `error`, `note` and `as_submitted` in `show`.

## wait

- `--until terminal` (default) returns when the run ended; `--until released` when its record is released (or needs
  no release). Either way it exits with the run's outcome code (0, 1, 3, 4, 5, 10, 11, 13).
- `--json`: `{ "schema": 1, "id", "run", "state", "outcome", "reason", "failed_gates", "released", "next", "note" }`;
  `next` is `start`, `approve <step>`, `waiver <step>`, `finally <step>`, `terminal <step>`, `release` or `none`.
  `terminal <step>`: a tty step in the console waits, with nothing of it started, until the human gives it the
  terminal (D104).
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
- `CLAUDE_CONFIG_DIR`: the Claude Code folder that `ordo doctor` looks in and that the installers register the plugin
  in; without it `.claude` in the home directory.
- `ORDO_HOOK_LOG`: where the hooks write their log, instead of `~/.ordo/claude-hooks.log`.

## Claude Code

ordo has a Claude Code plugin of its own. It teaches an agent to submit, to wait and to read, and never to approve. It
denies nothing (D163): the operator commands refuse by themselves, and the deny rules are yours to set.

The scripts of "Installing" register it: from a release as the marketplace `Renseck/ordo` at the release's tag, from a clone
as the folder `ordo-claude-marketplace` beside the binary, with a copy of the plugin's files. They remove the marketplace
`ordo` first, because Claude Code takes no other source for a name that it has, and that uninstalls the plugin for a moment.
They say in which Claude Code folder it goes. When it fails, that is a warning with the commands to do it by hand, and the
binary stays.

After it, run `ordo doctor`. It prints the permission rules that are missing, ready to copy, in two groups: those for
your user settings, and those for the settings of this project only, which name the programs of its routed executors. It
prints those that are not known in the same way, and of those that are there only the number; `--json` and 7 Health in the
console have every rule (D189). Neither doctor nor the installers write a settings file (D164).

This block does the copying. Run it yourself, in PowerShell 7 and in the project's folder. It shows the rules that are
missing and the files, asks, keeps a copy of each file, and adds the rules. The rules for the user go into your user
settings, those of the project into its `.claude/settings.local.json`. It changes nothing else in them.

```powershell
& {
    $ErrorActionPreference = 'Stop'
    $claude = (ordo doctor --json | Out-String | ConvertFrom-Json).claude
    if (-not $claude) { throw 'ordo doctor gave no answer' }
    $todo = foreach ($pair in @('user', 'user'), @('project', 'project-local')) {
        $rules = @($claude.rules.($pair[0]) | Where-Object state -ne 'there')
        if (-not $rules) { continue }
        $file = $claude.settings | Where-Object scope -eq $pair[1]
        if ($rules.state -contains 'not-known') { throw "a settings file cannot be read; run ordo doctor and repair it first" }
        Write-Host "`n$($file.path)"
        $rules | ForEach-Object { Write-Host "  $($_.list): $($_.rule)" }
        [pscustomobject]@{ Path = $file.path; Rules = $rules }
    }
    if (-not $todo) { Write-Host 'Every rule is there.'; return }
    if ((Read-Host "`nType yes to add these rules") -cne 'yes') { Write-Host 'Nothing was changed.'; return }
    foreach ($one in $todo) {
        $text = '{}'
        if (Test-Path -LiteralPath $one.Path) {
            $text = Get-Content -Raw -LiteralPath $one.Path
            Copy-Item -LiteralPath $one.Path "$($one.Path).$(Get-Date -Format yyyyMMdd-HHmmss).bak"
        }
        $json = [Text.Json.Nodes.JsonNode]::Parse($text)
        if ($null -eq $json['permissions']) { $json['permissions'] = [Text.Json.Nodes.JsonObject]::new() }
        $permissions = $json['permissions']
        foreach ($rule in $one.Rules) {
            if ($null -eq $permissions[$rule.list]) { $permissions[$rule.list] = [Text.Json.Nodes.JsonArray]::new() }
            $permissions[$rule.list].Add([Text.Json.Nodes.JsonValue]::Create($rule.rule))
        }
        $options = [Text.Json.JsonSerializerOptions]::new()
        $options.WriteIndented = $true
        $options.Encoder = [Text.Encodings.Web.JavaScriptEncoder]::UnsafeRelaxedJsonEscaping
        $null = New-Item -ItemType Directory -Force (Split-Path $one.Path)
        [IO.File]::WriteAllText($one.Path, $json.ToJsonString($options) + "`n")
    }
    $after = (ordo doctor --json | Out-String | ConvertFrom-Json).claude.rules
    $left = @(@($after.user) + @($after.project) | Where-Object { $_ -and $_.state -ne 'there' })
    Write-Host "Done: $($left.Count) rules are missing now. Start Claude Code again to use them."
}
```

The plugin has two hooks, `session-start` and `skill-nudge`. Both only add lines to a session. They exit 0 whatever
happens; an error is one line on stderr and the decision `error` in the log. The log has the hook, the event, the tool,
the ids of the session and of the call, the decision and the time it took. It has no text of the session.

The evals start Claude Code sessions, so only you start them, and only in a Claude Code folder of their own (spec 15.7):

    $env:CLAUDE_CONFIG_DIR = '<the folder of the evals>'
    claude-kit/tools/Invoke-Kit.ps1 eval -Project . -Model claude-opus-5-6

## Exit codes

| Code | Meaning |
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

Gaps (7, 9, 15-69, 71 and up) are reserved; codes are never reused for another meaning. `show`, `status` and `runs`
exit 0 when they printed what was asked, whatever the run's outcome.
