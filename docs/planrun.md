# Generating plans

**History since 2026-12-28 (D183).** This repository gets no new plan: main changes by pull request (CLAUDE.md, "Working with
Rens"). planrun still makes the scratch clones. What follows is how the plans up to P5-1 were made; the table of failures
stays useful for a scratch clone and for tests under another PATH.

This file describes planrun 0.5.1. Its `generate` is the same as 0.5.0's (D119-D123 in planrun's decisions); 0.5.1
changed only the TUI (D124, D125). Check `planrun --version` before every generate. When planrun changes, re-check
this file against its decisions and handover before the next generate.

Plans are generated from the scratch clone's task commits with `planrun generate`, never written by hand (CLAUDE.md,
"Working with Rens"). Read this file before every generate and follow it exactly. A failure listed below gets its
listed fix, once. A failure that is not listed, or a second failure of the same kind, stops the work. Report it with
planrun's output and propose the row for the table; do not experiment.

## The invocation

Run it from any folder: `--scratch` resolves the scratch from the main clone, the scratch clone or elsewhere (D121).
`-o` is relative to the current folder, so give it as an absolute path:

    planrun generate <base>..<head> --scratch <name> -o <scratch clone>\docs\superpowers\plans\<date>-<phase>.md --json
    planrun check <scratch clone>\docs\superpowers\plans\<date>-<phase>.md

- `<base>` is the main branch commit the phase starts from; `<head>` is the scratch branch's last task commit.
- `<name>` is the scratch's name (`planrun scratch list`), e.g. `p1b-pipelines`.
- Run it from PowerShell under the registry PATH (Machine + User), not from Git Bash.
- planrun reuses the leading passed tasks of an earlier run from `<scratch>/ledger.json`, when the run used the same
  planrun and DevReady versions (D122). Add `--fresh` only when a reused result is suspect; it reuses nothing and
  still records into the ledger.
- The plan goes into the scratch clone, never into the main clone (nothing is written to the main clone without
  Rens' go). Rens moves it.

## Preflight, before the first generate

1. Every task is green at its own commit. Each task's full gate (fmt, clippy for Windows and musl, test with
   `ORDO_REQUIRE_SHELLS=1`, all `--locked`) passed at that commit under the registry PATH (row 6).
2. Hand-written derived steps only where planrun's own would not do. planrun writes a derived step, ending in a
   SHA-256 check, for any file with control characters (CR, ESC, NUL) or binary content up to 1 MiB (D120, D123).
   A file over 1 MiB still needs a hand-written `derived` entry in `prose.toml`, and so does such a file with the text
   `git commit` (row 9). A prose entry wins over planrun's own, so existing hand-written steps stay valid. A
   hand-written step uses only pure string methods (`.Replace`, `Set-Content`, a `Get-FileHash` check), never a static
   .NET call such as `[Convert]::FromBase64String` (row 3).
3. Never reuse a `--keep-run` folder without reading its kept header. The first line of the kept file says `(fresh)`
   or `(resumed, ...)`; only a resumed run reuses build output (row 5).
4. List the files of the range that have mode 100755: `git ls-tree -r <head>`, compared with `<base>`. When a task adds or
   changes one, the commit that sets the bits is planned from the start, with its own block after the plans (row 10). A
   trial of the blocks that cherry-picks the commits does not show the lost bit.
5. Draft every plan with `--no-replay` into the scratch's drafts folder, once the commits are squashed and before their
   gates, the stress and the review push, and run `planrun check --draft` on it. It takes seconds and shows errors of
   form, such as row 9. A draft is never used as a plan.

## A failing test in the replay

A test that fails in the replay is a defect, never bad luck. Find the cause and fix it in the task that owns the code,
as the P1b `Pty::wait` fix went into P1-T30 (the task that last touched the helper before the failing test's task).
Re-gate every rewritten task, then generate again. Never re-run hoping it passes. A failure only the replay shows is
usually a race that its fresh build's timing exposes.

## Known failures

| # | Cause | Symptom (planrun's message) | Fix that worked | Source |
|---|---|---|---|---|
| 1 | `planrun generate` run with the scratch clone as the working directory (planrun 0.4.3) | `planrun: <path>\clone-<name> is not a scratch: it has no scratch.toml; make it with planrun scratch new <name>` | Fixed in planrun 0.5.0 (D121); kept for history | P1b, 2026-12-20, envelope-3 session log |
| 2 | A changed file holds CR bytes (PTY captures with CRLF, `-text` in `.gitattributes`) (planrun 0.4.3) | `unwritable-content`: `<path> in <task>: it holds CR bytes, which plan text cannot carry: make it a derived change` | Fixed in planrun 0.5.0 (D119/D123): planrun derives it itself; kept for history | P1b, 2026-12-20, envelope-3 report |
| 3 | A derived step wrote the bytes with `[IO.File]::WriteAllBytes(..., [Convert]::FromBase64String(...))` (planrun 0.4.3) | `<task> step <n>: L<line> script (pwsh): Destructive, the whole script` | Fixed in planrun 0.5.0 (D119/D123): Destructive scripts are refused before the run (`needs-question`), and planrun writes its own derived steps; kept for history | P1b, 2026-12-20, envelope-3 report |
| 4 | A test helper race: `Pty::wait` returned at process exit, before ConPTY delivered the rest of the output; a P1-T32 test saw truncated text in the P1-T33 replay | `<task> step <n>: MISMATCH (Exited(101)): exit: expected Success, got Exited(101). Fix the commits or the prose file` | Fix the helper in its owning task (drop the PTY master after exit, wait for the reader to reach the end); re-gate the rewritten tasks | P1b, 2026-12-20, envelope-3 report |
| 5 | Compiler or linker crash in a fresh replay build. LNK1103 seen twice; LNK1314 once; 0xC0000005 / 0xC000001D in earlier gates; planrun saw STATUS_ACCESS_VIOLATION and STATUS_HEAP_CORRUPTION. Cause: likely the defective memory that was taken out on 2026-12-25, not proven | `MISMATCH` with the crash text in the kept output (e.g. `fatal error LNK1103: debugging information corrupt; recompile module`); kept header `(fresh)` | Stop and report. Only when rustc, clippy-driver or the linker itself died and the lowest commit in that moment was under 1 GB (dev.ps1 and the ledger tell it): free memory and rerun once (Rens, 2026-12-26; before, two reruns were allowed). A crash of an ordo binary or a test binary is a defect, never this row | P1b, 2026-12-20, envelopes 3 and 4; P2, 2026-12-22, envelope 4 (0xC0000374 in a gate) |
| 6 | The gate ran under Git Bash's PATH; under planrun's PATH Git for Windows' `usr\bin` is missing | a P0-T6 run under planrun failed on `od: command not found` | Gate under the registry PATH (Machine + User); tests that call coreutils set `PATH=/usr/bin:/bin:$PATH` themselves | `docs/handovers/2026-12-19-p0-to-p1.md`, "Working notes" |
| 7 | Test helpers started an MSYS process with PATH only; the first live MSYS process sets the shared `/tmp` mapping, so a concurrent `mktemp` in another test was refused; not a planrun or host failure. A Git for Windows process without TEMP and TMP maps `/tmp` to `C:\WINDOWS`, and every MSYS process started while it lives inherits that, even with TEMP set (P1-T26's `fixed.rs` `sh` and `artifacts.rs` `sh_hash` held it for about 1 s) | `<task> step <n>: MISMATCH (Exited(101))`; kept output `mktemp: failed to create file via template '/tmp/tmp.XXXXXXXXXX': Permission denied` in `a_stub_namespace_check_finds_the_user_s_global_only_filter` (it fails closed: `dirty-check-failed`) | Tests start MSYS processes with the OS-minimum environment (`child_env`), never PATH alone | P1b, 2026-12-20, envelopes 5-7; the envelope-7 probe: a PATH-only `sh` holder made a concurrent `sh` print `C:\WINDOWS` for `/tmp` and fail `mktemp`, twice, against a `%TEMP%` baseline |
| 8 | The tasks are not numbered in the order of their commits: a later number was committed first | `task ordinals must rise in commit order (P2-T34 comes after T45)` | P2c became two plans, one for P2-T45 and one for P2-T34..T43. Tasks are numbered in the order of their commits, and the prose is checked for that before the gates | P2c, 2026-12-24; D126 |
| 9 | A file with control characters has the text `git commit`; planrun's own derived step carries that text, and the parser takes the step for the commit (planrun 0.5.1) | `the round trip failed: … does not parse: commit-not-last, commit-twice`, within seconds and before a task runs | A prose `derived` entry for that file: planrun's text form with the text `git commit` split by a marker, and the SHA-256 check | P4-2, 2026-12-28, P4-T9 `claude-kit/tools/kit-eval.ps1` |
| 10 | A task adds a file with mode 100755, and the plan runs on Windows: planrun sets no executable bit there, and `git add` with `core.filemode=false` records 100644 (planrun 0.5.1) | None from planrun: `verified: true` and exit 0. main's tree differs from the scratch's in the mode only | After the plans one commit with `git update-index --chmod=+x <file>`; before the generate, `git ls-tree -r <head>` tells which files have the mode | P4-2, 2026-12-28, P4-T12 `scripts/install.sh`, P4-T14 `hostrun` |

The P1a generate runs (`target/p1-generate.out`, `target/p1-generate2.out` in the main clone) both passed
(`verified: true`). No other P0 or P1a failure is recorded in the main clone's `target/` logs, handovers or plan
notes.

## On failure

1. Read the kept file's first line first: `(fresh)` or `(resumed, ...)`.
2. Then read the kept output (`planrun: kept <path>`, JSON `kept`).
3. A cause in the table with a fix: apply its fix, once, then generate again.
4. A cause not in the table, a row without a fix, or the same kind failing a second time: stop. Row 5 allows its one
   rerun only under its own condition. Report it in `response.md` with planrun's output, and propose the table row (cause,
   symptom, fix, source).
