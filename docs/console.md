# ordo console: coverage matrix

Every command, flag, exit outcome, record field, JSON field, queue state, prompt and diagnostic of the command line,
with its place in `ordo console` (spec section 17). A row without a console place, or a place that shows less than
the CLI, is a defect. Agent-only commands (`submit`, `wait`, `withdraw`) have no key; the console shows their
effects. The command table is checked against the console's palette table by a test (D115); `docs/cli.md` describes
the commands themselves.

Places are written `<tab> · <pane or tab of the record view>` with the key that acts, e.g. `3 Runs · c`. "Palette"
means the `:` command palette (spec 17.4).

Every place below is built since P2-T43 (D126).

## Commands and arguments

| Command or argument | Mode | Console place | What the console shows or does |
|---|---|---|---|
| `ordo --project <dir>` | all | 9 Settings · project; project switch | the value and its source (flag, discovery); a project switch (D106) |
| `ordo --version` | all | 7 Health · this ordo | the binary version, as `--version` prints it |
| `ordo <command> --help` | all | palette; 8 Tools · commands | every command's long help with its `Agent: <mode>` line, from the clap tree |
| `ordo help` | safe | 8 Tools · commands | the long help of `ordo` |
| `ordo help exit-codes` | safe | 8 Tools · exit codes | the binary's exit-code table, from the same table |
| `ordo schema <name>` | safe | 8 Tools · schemas · Enter | the schema as `ordo schema <name>` prints it |
| `ordo schema --write` | safe | none (D117) | listed in the palette as CLI only: a build step that writes under the current directory |
| `ordo executors` | safe | 6 Project · executors | the text form's fields: name, dialect, os, target, hand-off, tree, routed |
| `ordo executors --json` | safe | 6 Project · executors · J | every field of the JSON (name, dialect, os, target, handoff, tty, tree, locks, routed, program_resolves) |
| `ordo validate <file>` | safe | 8 Tools · validate · v | a path typed or picked from the definitions tree; the detected kind; diagnostics with codes; the exit code |
| `ordo validate -` | safe | 8 Tools · validate · p | a buffer, typed or pasted, read as stdin |
| `ordo validate --kind <kind>` | safe | 8 Tools · validate · k | the kind override (block, start, pipeline, project) |
| `ordo pipelines` | safe | 4 Pipelines | id, kind, untemplated title, inputs with types, glob choices, the "needs definitions ref" marker |
| `ordo pipelines --json` | safe | 4 Pipelines · J | every field (id, kind, title, path, inputs with name, type, multi, pattern, choices, needs_definitions_ref) |
| `ordo submit block <file>` | agent only | 2 Queue | the queued entry, its file as written (J, escaped, D110); the script as submitted with its line numbers from 1 and the colours of its executor's dialect (D207) |
| `ordo submit block -` | agent only | 2 Queue | as above |
| `ordo submit block --json` | agent only | 2 Queue | the submission id the command printed is the entry's id |
| `ordo submit pipeline <id>` | agent only | 2 Queue | the start request, its fixed inputs, the inputs left for the form |
| `ordo submit pipeline --input <k=v>` | agent only | 2 Queue | the fixed inputs, marked as given by the request |
| `ordo submit pipeline --context <text>` | agent only | 2 Queue | the context |
| `ordo submit pipeline --json` | agent only | 2 Queue | the submission id |
| `ordo withdraw <sub-id>` | agent only | 2 Queue · w | withdrawn entries, never takeable; no time is shown (D119) |
| `ordo wait <id>` | agent only | 3 Runs · agent sees | state, outcome, reason, failed gates, released, release mismatch, next, note, recovered by, and the exit code `wait` would return now; for a queued entry `next: start` and its note |
| `ordo wait --until <terminal\|released>` | agent only | 3 Runs · agent sees | the exit code under each condition (a terminal unreleased run keeps `--until released` waiting) |
| `ordo wait --timeout <dur>` | agent only | 3 Runs · agent sees | a line that the column is a snapshot, so exit 6 has no counterpart |
| `ordo wait --json` | agent only | 3 Runs · agent sees · J | the JSON `wait --json` prints now, from the same code (D101) |
| `ordo status` | safe | 1 Needs you; header; 2 Queue; 3 Runs; 5 Status · obligations; 7 Health | the overview: operator client, queue, active runs with blackout ends, leftovers, unreadable runs, recoveries that deleted nothing, obligations |
| `ordo status <id>` | safe | 3 Runs · agent sees | as `wait --json` for one id |
| `ordo status --json` | safe | 7 Health · status · J | the JSON `status --json` prints |
| `ordo status --probes` | safe | 5 Status · probes | the same rows from the same code; actual values and infos that were not released are shown to the human too, with ⊘ behind the state |
| `ordo status --probes --json` | safe | 5 Status · probes · J | what the agent sees now: nothing in it that was not released |
| `ordo runs` | safe | 3 Runs | runs, newest first |
| `ordo runs --state <state>` | safe | 3 Runs · s | the state filter |
| `ordo runs --limit <n>` | safe | 3 Runs · l | the limit; the CLI's default is 20, the console's is `runs_limit` in `console.toml` |
| `ordo runs --json` | safe | 3 Runs · J | run, state, title, released per row |
| `ordo show <id>` | safe | record view; 3 Runs · Enter; 2 Queue · A | header, trees, approvals, definitions, inputs, per-step status lines, gate tables, infos, warnings, waivers, the D29 declined note; for a submission id that has no run yet, 2 Queue with its state, and `A` for the submission as the agent sees it (D187) |
| `ordo show --json` | safe | record view · JSON · J | the record as `show --json` prints it, indented, in the view chosen (A: agent or operator); of an entry without a run below its text in 2 Queue · A |
| `ordo show --output` | safe | record view · Output | the normalised output of every run step; withheld (exit 8) in the Agent view before release |
| `ordo log <id>` | safe | 3 Runs · log pane; record view · Output | a step's stored output |
| `ordo log --step <n>` | safe | 3 Runs · log pane · n, p | the step chosen (the CLI's default is 1) |
| `ordo log --stream <out\|err\|merged>` | safe | 3 Runs · log pane · o | the stream |
| `ordo log --text` | safe | 3 Runs · log pane · R | normalised text (the default) |
| `ordo log --raw` | safe | 3 Runs · log pane · R | the stored bytes, escaped per D110 on screen |
| `ordo log --tail <n>` | safe | 3 Runs · log pane · t | the last N lines with `-- <M> earlier lines omitted --` |
| `ordo doctor` | safe | 7 Health · doctor | every field, labelled as doctor's |
| `ordo doctor --json` | safe | 7 Health · doctor · J | the JSON `doctor --json` prints |
| `ordo claude context` | safe | 8 Tools · claude | the lines that ordo's plugin adds at the start of a Claude Code session |
| `ordo claude hook <hook>` | safe | none (D168) | Claude Code is its reader |
| `ordo claude plugin` | safe | none (D168) | a build step that writes into a clone of ordo |
| `ordo claude plugin --check` | safe | none (D168) | the same, without writing |
| `ordo approve` | interactive | 2 Queue · Enter | take an entry; the approval view, its step texts with colours per kind of token as in line mode, and with the script's line numbers, which line mode does not print (D207); the hash on the prompt line |
| `ordo approve <sub-id>` | interactive | 2 Queue · Enter; approval view | the same for one entry |
| `ordo start <pipeline>` | interactive | 4 Pipelines · Enter | the input form, choices commands, then the approval view |
| `ordo start --input <k=v>` | interactive | 4 Pipelines · input form | values typed in the form |
| `ordo refresh` | interactive | 5 Status · probes · r | the choice of probes, all chosen at first (`Space` marks one, `a` all or none); the commands' questions; the document; the hash; then a line per run with its output below it |
| `ordo refresh <probe>` | interactive | 5 Status · probes · r | the same with only that probe chosen; the palette's `:refresh <probe>` opens the choice so |
| `ordo release <run>` | interactive | 1 Needs you · r; record view · r | the run's gates, the re-hash (a mismatch refuses, as exit 13), `release the full record (output, gate values, infos) to the agent? [y/N]`, `already released` |
| `ordo prune` | interactive | 7 Health · p | the offer list, runs kept by an open obligation, why no run of a probe is offered (D155), `delete these N runs? [y/N]`, `no [retention]` and `nothing to prune` (D120) |
| `ordo dismiss <name>` | interactive | 5 Status · obligations · d | the obligation, the note prompt; not open (exit 12) and no note (exit 5) as outcome lines |
| `ordo cancel <id>` | interactive | 3 Runs · c, Ctrl-C; passthrough · Ctrl-] | `cancel the run <id>? [y/N]`, or in the finally phase whether to cancel the step the run is at; requests from other terminals are shown with their unverified labels, and those not applied with the reason (D107) |
| `ordo cancel --timeout <dur>` | interactive | none (D132) | the console's cancel does not wait for the end |
| `ordo console` | interactive | the console itself | its refusals (exit 14, 13, 11, 10) are printed before the screen opens |

## Environment and files

| Item | Console place | What the console shows |
|---|---|---|
| `ORDO_STATE_DIR` | header, 9 Settings, 7 Health | its value in the header in the alarm colour with its word; not editable |
| `CLAUDECODE`, stdin or stdout not a terminal | start refusal | `ordo console` refuses with exit 14, as every interactive command |
| `CLAUDE_CONFIG_DIR` | 7 Health · doctor | the settings files and the list of plugins that doctor looked at |
| user config `state_dir` | 9 Settings · state dir | the value and its source (user config, OS default); a change applies at the next start (D106) |
| user config path | 9 Settings, 7 Health | the path doctor reports |
| `console.toml` | 9 Settings · view defaults | every key, its value and source (`default`, `console.toml`, `session`); `S` saves after a diff and y/N (D108); a change of `queue_sound` plays the sound (D197) |

## Exit codes

| Code | Where the CLI returns it | Console place |
|---|---|---|
| 0 | done; a succeeded run | 3 Runs · exit |
| 1 | a failed run; a refresh with a run that failed or was cancelled, or a probe that was not prepared | 3 Runs · exit |
| 2 | usage | palette (argument errors); 8 Tools · validate |
| 3 | a cancelled run; a refresh of which all was cancelled | 3 Runs · exit |
| 4 | interrupted, `unknown_on_target`, operator client died | 3 Runs · exit |
| 5 | rejected or withdrawn; after a decline at an approve step (D29); dismiss without a note | 3 Runs · exit; 5 Status outcome line |
| 6 | `wait --timeout` | 3 Runs · agent sees (snapshot line) |
| 8 | output withheld | record view · Agent view (⊘, and the line naming exit 8) |
| 10 | invalid definition, config or submission; a block invalid when taken | 3 Runs · exit; 8 Tools · validate; start refusal (project config, pipelines, user config, `console.toml`); 2 Queue outcome line (a failed re-read, D129) |
| 11 | policy refusal | 3 Runs · exit and reason; 4 Pipelines (`policy-definitions`); start refusal (ref, forbid); 2 Queue outcome line (a failed re-read, D129) |
| 12 | not found; dismiss of an obligation that is not open | palette (`:show` of an unknown id); 2 Queue outcome line (withdrawn or taken meanwhile); 5 Status outcome line |
| 13 | project or state error; release refused on a raw-file mismatch; a tty block without the outer job (D27) | record view · r refusal; 3 Runs · exit and reason `no-outer-job`; start refusal; 2 Queue outcome line (a failed re-read, D129); 7 Health · p outcome line |
| 14 | operator command in an agent context | start refusal |
| 70 | internal error | 3 Runs · exit, reason `internal-error` (D128); 3 Runs · m (messages) |

## Diagnostics on stderr

| Diagnostic | Console place |
|---|---|
| `ordo: state dir overridden by ORDO_STATE_DIR=<path>` | header |
| `ordo: release hash mismatch for <run>` | record view (▲ integrity); 7 Health · integrity |
| `ordo: output hash mismatch for <run> step <n> <stream>` | record view (▲ integrity); 7 Health · integrity |
| crash-recovery report lines (marked interrupted, hand-off files removed, sensitive deletions) | start-up screen; 1 Needs you · m (messages); 7 Health · start report |
| `<sub>: taken by an operator client that died before creating its run; resubmit it` | start-up screen; 2 Queue (taken, no run); 1 Needs you · m (messages); 7 Health |
| `<sub>: its run <run> was interrupted before the approval; resubmit it`; `<sub>: its run is <run>; ...` (D140) | start-up screen; 1 Needs you · m (messages); 7 Health · start report |
| the text a run's flow writes outside stored output: step headers, gate tables, `blocked: ...`, `TREE CHANGED` with the trees, spawn errors (D136) | 3 Runs · m (messages), per run, also after it ended |
| `REFRESH HISTORY UNREADABLE: ...` (`refreshes.jsonl`, `ordo status --probes`) | 5 Status, above the lists; 7 Health · refresh history |
| cancel requests nobody took, swept at start (D107) | start-up screen; 1 Needs you · m (messages); 7 Health · start report |
| `<run>: no recovery offered: <why>`; an error while the offers are listed (D127) | start-up screen; 1 Needs you, where it can be opened to try again |
| `recovery <run>: <error>` | 1 Needs you outcome line, · m (messages); 3 Runs · m (messages) |
| `<run> is kept: <why>`, `<n> runs of probes are kept: <why>` (`ordo prune`, exit 13) | 7 Health · p outcome line |
| the definitions cannot be read again (D129) | header; 2 Queue outcome line |
| a run that failed here and could not be repaired (D128) | 1 Needs you, with why; header (`health`); 1 Needs you · m (messages) |
| how a take, a start, a recovery or a release ended (also on the outcome line) | 1 Needs you · m (messages), for every one of this console |
| `ordo: no operator client running; waiting` (agent side) | none (D132): the console is the operator client |
| `ordo: queued; the human approves with ...` (agent side) | none (D132): the entry is in 2 Queue |

## Queue, run and step states

| Item | Console place |
|---|---|
| queue entry `queued` (`<id>.json`) | 2 Queue, `○ queued` |
| queue entry `.taken`, with a run | 2 Queue, with its run |
| queue entry `.taken`, without a run, left by a crash | 2 Queue, `! taken, no run`; 7 Health |
| queue entry `.taken`, held by this console (D137) | 2 Queue, `! taken, in this console`, with the view that holds it |
| an entry withdrawn or taken between the list and Enter (exit 12) | 2 Queue outcome line |
| queue entry `.withdrawn` | 2 Queue, `– withdrawn` (shown or hidden with `w`) |
| run states (`queued`, `awaiting_start`, `waiting`, `blocked`, `running`, `waiting_human`, `succeeded`, `failed`, `cancelled`, `interrupted`, `rejected`, `withdrawn`) | 3 Runs, each with its glyph and word (spec 17.2) |
| step outcomes (`passed`, `failed`, `waived`, `skipped`, `cancelled`, `interrupted`, `unknown_on_target`) | record view · Steps and gates; 3 Runs · step list |
| run, step and gate reasons, warning codes | 3 Runs and record view, verbatim with their codes wherever the outcome is shown (`docs/cli.md` lists the codes) |
| run reasons of a refresh `lock-busy`, `lock-order`, `blackout`, `refresh-cancelled` (D151, D152) | 3 Runs; 5 Status · detail and refresh: the word, and the holder, the runs or the end of the window |
| a run of a refresh that has not had its turn | 3 Runs, `○ waiting`, `waits for its turn`; 5 Status · refresh, `○ waiting`, and the header does not count it as running (D161) |
| the run of a values command whose probe was left out or not prepared, or whose refresh was declined | 3 Runs, `m` shows the messages of that refresh |
| blocked: lock (holder named, O13), blackout (until), `lock-order` (runs named, D103) | 1 Needs you (listed), 3 Runs, 6 Project · locks |
| a tty step that waits for the terminal (D104) | 1 Needs you · f; 3 Runs · f |
| records that were not released | 1 Needs you · r (those of probes are one line with their number; Enter lists them) |
| `next` values (`start`, `approve <step>`, `waiver <step>`, `finally <step>`, `terminal <step>`, `release`, `none`) | 3 Runs · agent sees |

## record.json (record_schema 1)

A step in `finally[]` has the fields of one in `steps[]`, and the same places. A test compares the names here and in
the tables for `status`, `wait` and `doctor` with what those can hold.

| Field | Console place |
|---|---|
| `record_schema`, `ordo_version`, `project` | record view · Summary (footer line) |
| `run`, `kind`, `title`, `state`, `reason` | record view · Summary |
| `release_required`, `release.by`, `release.at`, `release.sha256` | record view · Summary |
| `created`, `started`, `ended`, `duration_ms` | record view · Summary |
| `definition.source`, `definition.ref`, `definition.commit` | record view · Summary |
| `definition.blobs` | record view · Summary (definition files) |
| `definition.submission_sha256`, `definition.submitted_by`, `definition.context` | record view · Summary |
| `definition.recovers` | record view · Summary |
| `trees[].executor`, `tree`, `workdir`, `head`, `dirty`, `policy` | record view · Summary (trees) |
| `trees[].dirty_ignore`, `filters_ran`, `filters_undefined`, `global_config`, `error`, `gitlinks` | record view · Summary (trees, expanded) |
| `approvals[].what`, `by`, `at`, `sha256` | record view · Approvals |
| `approvals[].lints[].severity`, `message`, `line`, `approvals[].note` | record view · Approvals |
| `inputs` | record view · Summary |
| `executors.<name>.snapshot_sha256`, `verified`, `check` | record view · Summary (executors) |
| `executors.<name>.check_rc`, `check_detail` | record view · Summary (executors) |
| `executors.<name>.check_output` | record view · Summary (executors), ⊘ in the Agent view |
| `steps[].n`, `stage`, `id`, `type`, `executor`, `rc_expected`, `rc`, `outcome`, `reason`, `started`, `ended` | record view · Steps and gates |
| `steps[].handoff`, `handoff_sha256`, `handoff_encoding`, `io`, `killed`, `normaliser`, `lossy_chars`, `locks`, `no_gates` | record view · Steps and gates (step details) |
| `steps[].text` | record view · Steps and gates (⊘ for a run of a pipeline or a probe in the Agent view, D71, D150) |
| `steps[].gates[].name`, `declared`, `actual`, `result` | record view · Steps and gates (gate table) |
| `steps[].gates[].source`, `resolved`, `reason`, `line`, `input_waived`, `waiver` | record view · Steps and gates (gate details; `resolved` ⊘ for a run of a pipeline or a probe in the Agent view) |
| `steps[].parsed`, `infos`, `vars`, `warnings`, `redactions` | record view · Steps and gates |
| `steps[].parsers[].parser`, `outcome`, `rc`, `stderr` | record view · Steps and gates (parsers) |
| `steps[].parsers[].error`, `text` | record view · Steps and gates (parsers), ⊘ in the Agent view (D93) |
| `steps[].artifacts[].name`, `sha256`, `role`, `deleted`, `sensitive`, `detail` | record view · Artifacts, combined with the `artifact-deleted` events (D85) |
| `steps[].output.out.bytes`, `lines`, `sha256`, `steps[].output.err.bytes`, `lines`, `sha256` | record view · Output |
| `tzdb.iana`, `tzdb.crate_version` | record view · Summary |
| `choices[].input`, `executor`, `text`, `rc`, `reason`, `values` | record view · Choices |
| `choices[].output`, `stderr` | record view · Choices, ⊘ in the Agent view (D93) |
| `obligations.opened`, `obligations.closed` | record view · Summary |
| `cancel.source`, `at`, `by`, `requester` (D107) | record view · Summary |
| `refresh.id`, `refresh.sha256`, `probe.id`, `probe.value`, `probe.definition_sha256`, `choices_run` (D146, D149) | record view · Summary |
| derived by `show`: `released`, `release_mismatch` | record view · Agent view banner |
| derived from the journal: `recovered_by` (D91) | record view · Summary; 3 Runs |
| `events.jsonl` (not shown by any CLI command) | record view · Journal (read-only) |

## status --json

| Field | Console place |
|---|---|
| `schema`, `project` | header |
| `operator_client` | 9 Settings · known projects (for other projects, read when the tab opens and on a refresh, D106) |
| `queued` | 2 Queue |
| `queued_titles[].id`, `title`, `pipeline`, `error` | 2 Queue |
| `active[].run`, `state`, `title`, `blackout_until` | 3 Runs; 1 Needs you |
| `sensitive_leftovers[].run`, `n`, `name`, `detail` | 1 Needs you · m (messages); 7 Health |
| `unreadable_runs[].run`, `detail` | 1 Needs you · m (messages); 7 Health |
| `unverified_recovery[].run`, `reason` | 1 Needs you · m (messages); 7 Health |
| `obligations[].name`, `run`, `step`, `opened_at` | 5 Status · obligations |
| `obligations.error` (unreadable obligations) | 5 Status · obligations (unreadable, never "none open") |

## wait --json and status <id> --json

| Field | Console place |
|---|---|
| `schema`, `id`, `run` | 3 Runs · agent sees |
| `state`, `outcome`, `reason`, `failed_gates` | 3 Runs · agent sees |
| `released`, `release_mismatch` | 3 Runs · agent sees |
| `next`, `note` | 3 Runs · agent sees |
| `recovered_by` | 3 Runs · agent sees; record view · Summary |
| the exit code | 3 Runs · exit |

## doctor --json

| Field | Console place |
|---|---|
| `schema`, `version` | 7 Health · doctor |
| `state_dir`, `state_dir_how`, `override` | 7 Health · doctor; 9 Settings |
| `state_dir_error`, `project_error`, `root_error` | start refusal; 7 Health · doctor |
| `in_wsl` | 7 Health · doctor |
| `user_config` | 7 Health · doctor; 9 Settings |
| `project` | 7 Health · doctor |
| `shells[].shell`, `shells[].path` | 7 Health · doctor |
| `agent_context` | 7 Health · doctor |
| `outer_job` | 7 Health · doctor, next to the console's own outer job |
| `locks_observable`, `operator_client_running` | 7 Health · doctor |
| `mode` | 7 Health · doctor (`read-write (not probed)`), next to the console's own write probe, each labelled (D121) |
| `sensitive_leftovers`, `unreadable_runs`, `unverified_recovery`, `obligations` | 7 Health; 5 Status · obligations |
| `executors[].name`, `program_resolves`, `check_declared`, `can_be_verified`, `why_not` (D121) | 7 Health · doctor; 6 Project |
| `definitions.source`, `ref`, `commit`, `policy`, `error` (D121) | 7 Health · doctor; header |
| `claude` (D164) | 7 Health · doctor, in the words of `ordo doctor`, with the plugin and the sandbox, and how many deny rules are missing or not known |

## Prompts

Every gate of line mode, with its console place; the wording and answers are in spec section 17.5.

| Prompt | Console place |
|---|---|
| run approval (hash or `n`) | prompt line from the approval view (2 Queue, 4 Pipelines, 1 Needs you) |
| approve step (hash, `n`, Ctrl-C), output changed or unreadable (D29) | 1 Needs you |
| input form, multi choice, the empty set `-` | 4 Pipelines · input form |
| choices command y/N, its blackout override note, cancel y/N while it runs (D124) | 4 Pipelines · input form |
| blackout wait (c, o, Enter; override note) | 1 Needs you |
| waiver note | 1 Needs you |
| finally offer y/N (`ALWAYS`, `TREE CHANGED`) | 1 Needs you |
| recovery offer (hash or `n`) | 1 Needs you |
| cancel y/N, naming in the finally phase the step the run is at; Ctrl-] in passthrough | 3 Runs; passthrough |
| release y/N | 1 Needs you; record view |
| dismissal note | 5 Status · obligations |
| prune y/N | 7 Health |
| leaving a take (D105) | approval view |
| refresh: a command's y/N, leaving its probe out on anything but `y` | 5 Status · refresh |
| refresh: the hash, `v <number>` for a run in full, `n`; leaving it (D105) | 5 Status · refresh |
| refresh: cancel this run (`y`), all of it (`a`) or nothing; before its first run, all of it y/N (D152) | 5 Status · refresh; 3 Runs |
| check re-run y/N (D111) | 6 Project |
| leftover retry y/N (D112) | 7 Health |
| saving view defaults y/N (D108) | 9 Settings |

## Not in the console

| Item | Why |
|---|---|
| `ordo schema --write` | D117: a build step that writes under the current directory |
| `ordo cancel --timeout <dur>` | D132: the console's cancel does not wait for the end |
| the messages of `wait` and `submit` for the agent | D132: the console is the operator client they speak of |
| `ordo claude hook <hook>` | D168: Claude Code is its reader |
| `ordo claude plugin` | D168: a build step that writes into a clone of ordo |
| `ordo claude plugin --check` | D168: a build step that looks at a clone of ordo |
