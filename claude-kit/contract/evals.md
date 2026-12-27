# Evals (integration-kit, C8)

The only end-to-end check that Claude behaves differently because of the plugin; the suites and drift guards check
the files. They also catch drift from outside the repo: Claude Code, the model, superpowers, the global CLAUDE.md.

## Scenarios

`scenarios.json` (`schema/scenarios.schema.json`): `defaults` (`allowedTools`, `permissionMode`, `maxTurns`,
`timeoutSeconds`, `sandbox?`, `allowPluginMcp?`, `env?`, `teardown?`) and `scenarios[]` = `{id, name, prompt, files?,
staged?, allowedTools?, strictMcpConfig?, sandbox?, sandboxRepo?, env?, setup?, teardown?, deny?, variants?, compare?,
checks[]}`. Template: `templates/scenarios.json`. At least: one executed (Claude runs the tool), one noise (an
unrelated task), and one planned (the plan uses the tool) when the project's plan rule names a command. A negative plan
rule ("plans never call X") has no planned scenario.

Tokens: `{{run}}` (the run folder) and `{{sandbox}}` (the run's sandbox folder) expand in env values, setup, teardown
and the prompt. Nothing else expands; the runner prints one yellow line for a prompt with any other `{{`.

The fixture, fresh per run:

1. a new folder per run, `<sandboxRoot>/<scenario id>/<run id>-<n>` (`<run id>-<variant>-<n>` for a variant run);
2. the scenario's `sandbox` script, else `defaults.sandbox` (a repo-relative pwsh script, called with `-Path <dir>
   -Force -Quiet`), else an empty folder;
3. `git init` unless the script made a repo;
4. `files` (sandbox path -> repo path) committed;
5. `staged` copied over them and `git add`ed;
6. setup (below), then `git add -A`;
7. the baseline = the index tree (`git write-tree`), so a staged fixture and what setup wrote are not changes.

With `sandboxRepo: false` (a task across several repos: the script builds child repos under the folder) steps 3-5 and
7 are skipped and step 6 is setup alone. `files`, `staged` and the checks that need the baseline (`changedFiles`,
`plan`) are refused (a conflict: the runner stops with exit 2, audit C8 fails).

A run's sandbox stays until the next eval starts, which removes the sandbox root best effort; a folder still held by a
process (one a session started) is listed as a warning, never a failure. No run, in the same eval or a later one,
deletes a folder an earlier run used: the run id in the name keeps it apart.

Setup and teardown: `setup` runs as `pwsh -NoProfile -Command <setup>` in the sandbox with the session's environment;
its output goes to `setup.log`, its time to `setupMs` (never part of the session's metrics), and a non-zero exit or a
timeout is a **harness error**: that scenario's runs stop, exit 2, never a FAIL. `teardown` runs the same way after the
run is judged and recorded; output to `teardown.log`, a failure is a warning (`teardownExit`), never a verdict change.

## Judges (deterministic only)

| type | passes when |
|---|---|
| `command` | Bash/PowerShell `tool_use` commands in the stream matching `match`: count within `min`/`max` |
| `tool` | `tool_use` entries (any tool, MCP tools included) whose name matches `match` and, with `input`, whose input matches `input`: count within `min`/`max` |
| `result` | regex matches of `match` in the session's final result text: count within `min`/`max` (for "contains all of", anchor it: `(?s)\A(?=.*a)(?=.*b)` counts 1) |
| `hook` | lines of the run's hook log with `hook`, `decision` (and `rule`): count within `min`/`max` |
| `quiet` | no `context` or `deny` from any hook except those in `except`, each a hook (any rule) or `hook/rule` (`none`, `repeat`, `retry`, `dup` are silent) |
| `grep` | regex matches in sandbox files after the run: count within `min`/`max` |
| `changedFiles` | every file changed since the baseline commit (incl. untracked) matches an `allow` glob |
| `plan` | the newest plan file matching `glob`: contains `contains`, no diff block over `maxDiffBlockLines`, the project's plan verdict equals `collapsible` |

"Exactly this set" over a closed universe needs no other judge: one `result` check with an anchored lookahead per
member, each on the same line as its value (`(?s)\A(?=.*m1[^\n]*v1)(?=.*m2[^\n]*v2)`, min 1), and one `result` check
per non-member with `max: 0` (`(?m)^[^\n]*other-x[^\n]*v1\.`).

Denied calls: a `tool_use` whose id is in the result's `permission_denials` did not run; `command` and `tool` skip it.
Tool input: compact JSON of the call's input with every `\uXXXX` escape decoded (an escaped backslash before `u`
stays), so a regex never depends on the runner's shell (Windows PowerShell 5.1's ConvertTo-Json writes `'` `<` `>` `&`
as escapes). A call without input is the empty string. The input is re-serialised after parsing, so a runner whose JSON
parser converts date strings (pwsh 7 ConvertFrom-Json) may write a date argument differently: do not match on date
values.

Case: `command` and `tool` (`match` and `input`) match case-insensitively (PowerShell `-match`); `result` and `grep`
are case-sensitive (.NET Regex). Use `(?i)` / `(?-i)` to override.

Shared vectors: `conformance/eval-vectors.json` holds the decoder, judge, allow-list, merge, metrics and compare cases.
Every runner that implements them (the kit's, and a project's own until it moves to the kit's) runs all of them in its
tests, so two runners cannot drift apart unnoticed.

Global checks on every run: the session finished (`result` subtype success); the hook log holds this session only, with
the plugin version under test; exactly one session-start (two = the plugin is loaded twice); no hook errors.

## Deny

`deny` (scenario, variant) holds Claude Code permission rules: a tool name (MCP included) or `Tool(pattern)`. The
runner writes `<run>/settings.json` = `{"permissions":{"deny":[...]}}` and passes `--settings <file>`, only when the
session's deny list is not empty (a session without deny gets the 1.4.0 arguments). `result.json` records the list.
Measured on Claude Code 2.1.322 under `-p`:

- `--disallowedTools` and `permissions.deny` behave the same; the file keeps patterns with commas and spaces whole.
- A pattern deny (`Bash(*x*)`): the call is a `tool_use` and appears in `permission_denials`.
- A whole-tool deny of an MCP tool removes the tool from the session: `ToolSearch` finds nothing, there is no
  `tool_use` and no denial. Only `toolCalls.searchedDenied` (below) sees an attempt.
- `allowedTools` does not hide read-only tools (Read, Grep, Glob); only `deny` removes them, and no deny hides files.

## Variants and comparison

A scenario with `variants` is one task in one sandbox under N settings. A variant may change only `allowedTools`
(replaces), `deny` (adds), `env` (per key), `setup` (runs after the scenario's) and `teardown` (runs before the
scenario's); the schema refuses anything else, so the task and the fixture are the same by construction.

| Field | One session's effective value |
|---|---|
| `allowedTools` | the variant's list, else the scenario's, else defaults plus `allowPluginMcp`; each level replaces the one below; an `mcp__` entry in the list that applies = needs MCP |
| `deny` | the scenario's, then the variant's, without duplicates |
| `env` | per key: `defaults.env` < scenario < variant < the hook seams |
| `setup` | the scenario's, then the variant's |
| `teardown` | the variant's, then the scenario's (else `defaults.teardown`) |
| `sandbox`, `sandboxRepo`, `prompt`, `files`, `staged`, `checks`, `strictMcpConfig` | scenario only |

A variant's setup is the place for what only that variant may have: scenario setup is reachable from every variant's
session, and read-only tools cannot be denied. Build such an index or cache in the variant's setup, into a folder the
scenario's `env` names for every variant (empty for the others).

Every variant runs `-Reps` times, interleaved (`a-1 b-1 a-2 b-2 ...`, so drift and the shared prompt cache hit every
variant alike), with no stop on a failure; only a harness error stops the scenario. A variant that needs MCP while the
plugin declares no server is not run, and its scenario is `not run`.

`compare` = `{baseline, lower[], require?: "all-solved", stat?: "median", margin?: 0.10}`; one verdict per non-baseline
variant, with k = the baseline's unsolved runs and N its runs:

- `TOO-FEW-RUNS` when `-Reps` < 3.
- `LOSE` when any run of the candidate is unsolved.
- `WIN-BASELINE-UNSOLVED` (printed `WIN (baseline unsolved k/N)`) when k > N/2: the candidate solved a task the baseline
  mostly did not; the metrics are information only.
- Otherwise the metrics decide over the candidate's runs and the baseline's **solved** runs: `WIN` when each metric in
  `lower` has candidate median <= baseline median x (1 - margin), else `LOSE`. The verdict line names k when k > 0.

The scenario passes when every non-baseline variant wins (either form). Without `compare`, a scenario with variants
passes when every run of every variant is solved. Overlapping min-max ranges are printed as information. Medians of an
even count are the mean of the two middle values. The verdict is `<runRoot>/<id>.compare.json`.

Metrics, on every run (`metrics` in `results.jsonl`):

- `tokens` = input + cache creation + cache read + output, summed over every model in `result.modelUsage` (else the
  same fields of `result.usage`; null without a result message). The sum does not depend on which run warmed the cache;
  `usage` keeps the four sums, `costUsd` and `byModel`.
- `toolCalls.total` = every `tool_use` in the stream: denied, `ToolSearch` and subagent calls included. Also `denied`,
  `subagent`, `byName` and `searchedDenied`: the `ToolSearch` calls whose query names a whole-tool `mcp__` entry of the
  session's deny list, by its full name or (for `mcp__<server>__<tool>`) by `<tool>` as a whole word, case-insensitive;
  a server-wide entry matches on its full name only; a call counts once.
- `turns` (`result.num_turns`) and `costUsd` can be compared too.

## Project extension

`claude-integration.json` `evalExtension` (optional): a repo-relative pwsh file the runner dot-sources. Both functions
are optional:

- `Get-ProjectEvalMetrics -Run <ctx>` (`{Scenario, Variant, Sandbox, Stream, HookLog, PluginDir, RunDir}`) after each
  run is judged; its dictionary is stored as `metrics.project`. A throw stores `{error: <message>}` and warns; it never
  changes a verdict.
- `Get-ProjectEvalReport -Rows <rows>`: lines printed after the kit's sections of `Invoke-Kit.ps1 eval -Report`.

A missing file stops the runner (exit 2) and fails audit C8.

## MCP

- `defaults.allowPluginMcp: true` (opt-in): when the plugin under test declares MCP servers, `ToolSearch` and one
  server-wide entry `mcp__plugin_<plugin>_<server>` per server (Claude Code accepts a server-wide entry under `-p`)
  join the default allowedTools. Not for a scenario or variant with its own `allowedTools` (its list is complete) or
  with `strictMcpConfig`.
- Where the declaration is read: where Claude Code reads it. For a directory marketplace that is the plugin's source
  folder, live (a restart picks up a change; the cache only refreshes on a reinstall); otherwise the installed
  `installPath`. `.mcp.json`, else `mcpServers` in plugin.json (an object, or a file name).
- A scenario (or variant) **needs MCP** when its own `allowedTools` names an `mcp__` entry. Without a declared server
  it is not run ("not run: needs MCP"); the others run.
- `strictMcpConfig: true`: the session gets `--strict-mcp-config`, which drops plugin servers (a scenario for machines
  without the server). Together with an `mcp__` entry in its own or a variant's `allowedTools` it is refused: the
  runner stops (exit 2) and audit C8 fails.

## Runner requirements

- `claude -p --output-format stream-json --verbose --permission-mode <m> --allowedTools <a,b> --max-turns <n>` (the allowedTools of MCP above; `--strict-mcp-config` when set; `--settings <run>/settings.json` when a deny applies), the prompt on stdin (the list flags swallow a trailing prompt), `CLAUDECODE` and `CLAUDE_CODE_ENTRYPOINT` removed, a timeout.
- A fresh fixture per run in its own folder (above), so changes are judged against the baseline.
- Per-run hook log and state via the env seams (`<ID>_HOOK_LOG`, `<ID>_HOOK_STATE_DIR`): eval sessions never reach the real log, stats or promotion.
- `env` (defaults, scenario, variant): more per-session environment (e.g. a tool's data or scratch folder under `{{run}}`, so evals never touch the real one). `CLAUDECODE` and `CLAUDE_CODE_ENTRYPOINT` are refused by the schema; the hook seams are set after it and win.
- Before the first session, the planned session count: per scenario variants x reps (1 x reps without variants), the scenarios not run, the total.
- The `plan` judge's `collapsible` asks runtime A's `Get-ProjectPlanVerdict`; a runtime B project leaves it out.
- The plugin under test is the installed one at the repo's version, or a `--plugin-dir` copy (it shadows an installed plugin of the same name, P5): never both.
- Pass rule: 3 consecutive passes per scenario for a phase or release acceptance; a failure ends that scenario's runs. For a scenario with variants, every run runs and the compare verdict (or every run solved, without `compare`) replaces consecutive passes. Never per commit, never in CI. Keep `results.jsonl` (one line per judged run; `variant` on a variant run) and per-run folders (result, stream, hook log, sandbox diff, settings, setup and teardown logs).
- Don't weaken a check or reword a prompt to make a run pass, except for a harness defect or a prompt that made Claude ask instead of work: change it once and record why.

Runner: `Invoke-Kit.ps1 eval -Project <repo> [-Scenario <id>[,<id>]] [-Reps 3] [-Model <m>]` (`tools/kit-eval.ps1`), ported from DevReady's `devready claude eval`, and `Invoke-Kit.ps1 eval -Project <repo> -Report [-Last 30]` (reads `results.jsonl` only: per eval and variant the runs, solved, streak, median tokens, toolCalls and cost, the last failures, hook latency, then the extension's lines). It reads `claude-integration.json`: `name` for the env seams, the results folder `~/.<name>/claude-evals/` and the installed plugin `<name>@<name>`, which must be at the repo's plugin.json version (else nothing runs, exit 2); `evals` for the scenarios; `evalExtension`. Exit 1 when a scenario failed or a compare is `LOSE`; else 2 when one was not run (needs MCP), hit a harness error or got `TOO-FEW-RUNS`; else 0. Each run's `result.json` records the allowedTools and deny it got. The `plan` judge's `collapsible` asks the project's `Get-ProjectPlanVerdict` (runtime A).
