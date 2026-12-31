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

The gate for every task: fmt, clippy (warnings are errors) and test, with ORDO_REQUIRE_SHELLS=1 locally. Clippy and the
tests of the hooks run once more with the feature `conformance` of ordo-cli.

`claude-kit/` is the integration-kit, vendored: never edit a file in it. `tools/dev.ps1 kit audit -Run` checks the whole
Claude Code integration. An eval starts Claude sessions; only Rens starts one.

Agents run these, repeats, WSL and CI pushes only through `tools/dev.ps1` (its head lists the subcommands; D144). The
hook `.claude/hooks/guard.ps1` blocks the direct calls, and those of `gh` that change main, a release or a setting
(D183). A script file written to get around it breaks this rule. When the hook cannot run, every shell call is blocked:
restore the script, or ask Rens to.

They need Windows, PowerShell 7 as `pwsh`, git, cargo and planrun; Debian under WSL only for `dev.ps1 debian`. dev.ps1
stops with one line that names what is missing. Before a push it wants a green `gate` of the tree (D186). Without
`pwsh` the hook cannot start, so every shell call should be blocked too (I): `onFailure` is `block`, but nobody has
tried it on a host without `pwsh`.

## Failures and repeats

Read the table below before diagnosing a failure; docs/planrun.md has the one for the time of the plans.

1. Reproduce a failure in the environment where it failed. A repeat elsewhere proves nothing about it.
2. Before a second run, write down the hypothesis and what result would refute it. Look at the failing process's own
   output first.
3. Two diagnosed attempts or 30 minutes without a proven cause: set it aside, finish what does not depend on it, and
   report evidence, hypotheses tried and what is missing. Build nothing on top of it. dev.ps1 then refuses that test (SET
   ASIDE). The way out: `gate` and `stress` are never refused for it, and a green gate on the changed tree clears it.
4. A test that asserts something is gone, killed or released first asserts that it was there. A test waits for the
   state that its next step needs, never for a text that comes from another source or was there already.
5. Nothing is rewritten and nothing is squashed, also before the first push. A repair is a commit of its own on the tip,
   `P<N>-T<n> repair: <what>`, and the tip is gated (D186).
6. Claims about the host and GitHub come with the raw query and its output, or are not made. Claims about ordo's own code
   come with the path and line that was read, or are not made.

Known failures:

| # | Cause | Symptom | Fix that worked | Source |
|---|---|---|---|---|
| 1 | Git Bash's tools are not on the registry PATH: Git for Windows adds only its `cmd` folder, without `sh`, `sleep`, `od` and the other coreutils | `sh: command not found` or `od: command not found` on a step's stderr; a step that ends at once; a grandchild that never lived, so a test of its death passed | Shell builtins and a subshell, `( while :; do :; done ) &`, or the script sets `PATH=/usr/bin:/bin:$PATH`; the test asserts that the process lives first | P0-T6; P2-T19; docs/planrun.md, row 6 |
| 2 | The wording of an OS error differs per OS | An assertion on `os error` fails on Linux, one on `No such file or directory` on Windows | Compare codes, or one expected text per OS | P2-T19 |
| 3 | Tests share state of the process: the table of process groups, file handles between fork and exec, MSYS's `/tmp` | A test fails only next to others; a released lock reads as busy | A table of the test's own; an explicit unlock on drop; `child_env` for MSYS processes | P2-T15; D128; docs/planrun.md, row 7 |
| 4 | The Debian distro has no git and no C linker | Tests that make a repository fail there and pass in CI | Only prebuilt musl tests that need no git; the rest in CI | docs/roadmap.md, "Linux tests" |
| 5 | A test waits for a text that was on the screen already, or that comes from another source (the record, while the next step needs the console's flow) | A console test fails now and then, under load or in CI, on a key that reached the wrong row or a program that did not close. Ten keys without effect had a cause in ordo: with drawings of more than 0.5 s its quiet moment never ended (D141) | Repaired in P3-T23; a key that comes during a drawing is still dropped. Not proven as a cause of a slow runner: steps that wait without a pause, a core each (P3-T25). Wait for the state itself: the selected row before Enter, the typed text before the answer (`enter_in`, `answer`, `approve`); `dev.ps1 stress` | CI runs 51523443308, 51528009771 and 51971152543; 51950684527 fits, not proven |
| 6 | Not proven. A `pwsh -NoProfile -NonInteractive -File` stood still while it started: 0.2 s of CPU in 73 minutes, `amsi.dll` and the virus scanner's `eamsi.dll` loaded. Seen once; 20 repeats of the test were green. Fits, not proven: a `pwsh` with `threads.ps1` gave no answer within 20 s, once, on a runner of CI | `preamble::tests::pwsh_quoting_round_trips` "has been running for over 60 seconds", and the gate does not end; `NO ANSWER within 20 s` in `a_failed_wait_finds_the_console_host_of_its_own_console` | None. `dev.ps1 gate` ends itself after 20 minutes (exit 4) and names the test. Seen again: get the stack of the `pwsh` before it is stopped. `threads.ps1` tells on stderr since P4-T18 whether it began and whether it compiled | P2c, gate of 2026-12-24 12:12; CI run 52098309475, attempt 1 |
| 7 | A path with `..` behind a folder that does not exist: Windows resolves it as text, Linux looks the folder up | Green on Windows, in the gate and in the stress. On Linux the path is an error: `assertion failed: o.see().contains("shows this project already")` for `nowhere/../repo` | The test goes through a folder that exists | P5-T14; CI run 52356665349 |
| 8 | A test starts `pwsh` without `-NoProfile`: it loads the profile of the user, which writes into the output that the test reads | Green in CI, red on Rens' PC: the output has lines of the profile. The test of the installers had it since P5, and a stress of P7 found it | `-NoProfile` in every call of `pwsh` | P7-T6 repair, `10e228c` |

## Code conventions

- Library code: no unwrap/expect. Every public item has a doc comment.
- Errors and diagnostics have stable kebab-case codes; CLI exit codes are the documented table, never reused.
- Prefer enums over strings; keep functions flat (guard clauses, at most three levels of nesting).
- The engine is pure: events in, actions out; processes, files and clocks are behind traits.
- Tests never touch the real state dir (ORDO_STATE_DIR) or the user's git config. Tests set CLAUDECODE and other env
  only on child processes or through injected env, never on the test runner's process.
- When something lives on where it used to end (a switch for a close, a repair for a restart), search the decisions,
  the spec and the code for what relies on that end ("next start", "client ends") and answer each hit in the report.
- A test of redaction gives the secret letters that occur nowhere else, also not in a marker, and asserts that none of them
  is stored. That the rule no longer matches proves nothing: a piece of a secret is no match.
- Beside other flows: reserve, then look, then act. A test stops between the steps.

## Working with Rens

- Workflow: brainstorm, then design spec (Rens reviews), then a pull request (D183). When the spec is approved, ask in the
  same question whether a release follows. If so, the version bump is the last commit of the same pull request (D202).
- Propose before editing; nothing is written without Rens' go. Exception: specs under docs/superpowers/** are written
  without a prior go; Rens reviews them as a whole.
- main changes by pull request only, with green CI on its three jobs and a merge commit. There is no plan file and no
  `planrun generate` for this repository any more; planrun makes the scratch clones. The way of work:
  1. A scratch clone from origin/main, a branch `review/<name>`, one commit per task, each with its gate.
     A hand trial by Rens comes before the push. Its result goes into the text of the pull request, and into the roadmap with
     the next change of code or the closing documents, never as a new commit on a green pull request (D202).
  2. `dev.ps1 push-review`, which wants a green gate of the tree, and a draft pull request. When code changed, the short
     stress (`dev.ps1 stress`) starts right after the push, beside CI (D186, D199). A red CI stops it. Without a change of code
     none is needed; `dev.ps1 stress` tells whether an earlier green one counts.
  3. The draft becomes ready for review when CI and that stress are both green on its head commit.
  4. The reviewer reads. Rens merges, from a block with the number and the reviewed commit:
     `gh pr merge <n> --merge --match-head-commit <sha>`, never `--admin`, never `--auto`; then, in the same block,
     `git pull --ff-only` in Rens' clone.
  5. A trial that must not reach main, such as a temporary job, has a branch and a pull request of its own, closed unmerged.
- A release: the full stress, `dev.ps1 stress -Full`, runs once, on the commit to be tagged, when code changed since the last
  green full one. You give no tag block without it (D202). Its CI is green on main, or on the pull request with the same tree
  (D201); a red run on main is diagnosed all the same.
- You use Rens' login, and as the owner Rens can get around the rules on main. You never do. You never merge, tag, publish or
  change a setting on GitHub; the hook stops the usual forms.
- One commit per task, message `P<N>-T<n>: <title>`. Never commit, push or rewrite history unless asked.
- Commit messages end with a Co-Authored-By: Claude trailer.
- Direct and technically precise, no flattery. Anything to paste elsewhere goes in a code block. Refer to code as
  path:line.
- Rens works on Windows with PowerShell 7; commands for Rens are PowerShell 7.
- Before every phase handover, a retro of the phase: evidence (ledger, reflog, CI, logs), not memory; only what an
  existing guard does not cover; a new guard is proven on the real case; at most three new ones; prune the old ones.
- ordo is used to build ordo (D181). What you may do yourself, you keep doing yourself: ordo is no detour for your own
  work, and Rens gets no more to do than before.
- What you need Rens for and would give as a block in the chat, you submit with `ordo submit block`, when ordo can run it.
  A block states its gates, or why nothing can be checked. It asks nothing on the keyboard; typing the hash is the
  question.
- A submission is no way around the hook or a missing go: a push, or anything else that needs a go, needs it before you
  submit.
- Not through ordo, but a block to paste: installing or updating ordo; the settings of the repository, the tag and
  publishing; anything in the distro Ubuntu-24.04; anything where ordo itself is what fails.
- Always the installed ordo, never a build from a clone. Always `--project <the main clone>`: the scratch clones have the
  same id, and the state dir belongs to the first root that submits (spec 4.3). Never submit from a scratch, not once.
- When a phase is done, write `docs/handovers/YYYY-MM-DD-p<N>-to-p<N+1>.md`; a new session starts from the latest.

## Reporting to the reviewer

- Everything meant for the reviewer goes into `response.md` in the root of the main clone, overwritten each turn:
  reports, diffs verbatim, probe output, proposals, the changed-files list. `/response.md` is git-ignored.
- One line per point of the envelope: done, not done or changed, with the reason.
- The chat keeps only what Rens must run (one block at a time, its first line naming the terminal) and a one-line
  status. Of a submission to ordo: its id and one line on what it does. Then `ordo wait <id> --json` in the background,
  and `ordo show <id> --json` after Rens' release.
