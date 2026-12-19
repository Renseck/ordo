# Roadmap

Phases, open points and VERIFY items. Source: the design spec `docs/superpowers/specs/2026-12-19-ordo-design.md`
(S19, S21, S22) and `docs/brainstorm.md` (section 11). Decisions are in `docs/decisions.md`.

## Phases

Each phase ends with fmt, clippy (warnings are errors) and test passing on Windows and Linux, plus its exit criteria,
and a handover in `docs/handovers/`.

| Phase | Contents | Exit criteria | Status |
|---|---|---|---|
| P0 | blocks end to end: workspace, model, two-pass loading, schemas, user config and state dir, store, exec (pipes, PTY, passthrough, normaliser, redaction, kill-tree, timeouts, hand-off), preamble and quoting, contract gates, adhoc dirty policy with the hardened git module, forbid, approval lints, records and rendering, agent commands, `approve` (line mode), `release`, `prune`, crash detection, exit codes and `docs/cli.md` | a block runs end to end on Windows and Linux with a local and a fake-remote executor; refusals (dirty, forbid, read-only state dir, agent context) return their codes; a killed operator client is detected and marked by the next start; records render complete | open |
| P1 | pipelines: stages, run and approve steps, inputs, definitions from blobs at the policy ref, clones, execution-tree checks, `::set` and references, artifacts, parsers, waivers, finally steps, resource locks, `submit pipeline`, `start`, `pipelines`; multi choice, blackout windows, obligations | sanitised fixture pipelines for plan/approve/apply, check/approve/real/post-check, rotation, waivers, finally always/offer, blackout wait and override, obligations open and close | open |
| P2 | TUI console: queue, approval, live runs, records, obligations, passthrough, cancel, close refusal, crash-recovery prompts | every P0/P1 operator flow possible in the console; line mode unchanged | open |
| P3 | probes and status page; `for_each`; `stale_after`; `status --probes`; probe matrix | probe fixtures render on the page with ages and stale markers | open |
| P4 | Claude Code integration: `claude` subcommands, plugin files, vendored kit, drift guards, install scripts, evals e1-e8, doctor's Claude Code checks | `Invoke-Kit.ps1 audit -Run` passes; evals pass 3 consecutive runs | open |
| P5 | release workflow (Windows msvc, Linux musl, `SHA256SUMS`, schemas), mise install test from a pre-release tag (V16), `docs/cli.md` final | a pre-release installs through mise at the first consumer's pinned version | open |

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

## VERIFY

An item is (I) until a test or probe settles it; no spec text, plan step or test relies on it before then.

| # | Item | Spec | Status |
|---|---|---|---|
| V1 | ConPTY rendering of `ssh.exe -t` output | 9.2 | open |
| V2 | ConPTY wrapping at 32767 columns | 9.2 | open |
| V3 | `File::lock` across 9P/drvfs, including probing `console.lock` through a read-only mount | 4.4 | open |
| V4 | reading, hashing and deleting artifacts through `\\wsl.localhost\<distro>\...` | 11.8 | open |
| V5 | tty file hand-off to a remote side with `ssh.exe -t` | 6.3 | open |
| V6 | hand-off files written through a console path into a WSL distro | 8.4 | open |
| V7 | `terraform show -json` top-level fields at the pinned `format_version` | 10.7 | open |
| V8 | `terraform apply` summary forms at the pinned version | 10.7 | open |
| V9 | Ansible recap and `changed_tasks` output at the pinned version | 10.7 | open |
| V10 | Claude Code sandbox on native Windows | 14.3 | open |
| V11 | `isatty` under the Claude Code Bash tool on Windows | 13.1 | open |
| V12 | Claude Code woken while idle by a background command's exit | 13.5 | open |
| V13 | Bash tool timeout cap | 13.5 | open |
| V14 | plugin-shipped `permissions.deny` | 15 | open |
| V15 | permission-rule syntax for absolute Windows paths | 14.4 | open |
| V16 | mise `github:`/`ubi:` asset detection at the pinned mise | 19 | open |
| V17 | git config keys a dirty check can act on, at the git version used | 9.6 | open |
| V18 | tool-manager tools through a WSL executor's `init` (adoption side) | 6.3 | open |
| V19 | check-jsonschema reading TOML at the consumer's pinned version | 6 | open |
| V20 | `File::lock` stabilisation (1.89) and Windows semantics, cited | 4.4 | settled: std source `library/std/src/fs.rs` at rustc 1.100.1 (`#[stable(since = "1.89.0")]`, `LockFileEx` with `LOCKFILE_EXCLUSIVE_LOCK` on Windows, `flock` on Unix); Microsoft Learn LockFileEx page cited in D4 |
| V21 | Terraform documentation on sensitive values in plan files and `show -json`, cited | 10.7 | open: citation pending (D11) |
| V22 | WSL detection signals (`WSL_DISTRO_NAME`, `WSLInterop`) with interop disabled | 4.1 | open |
| V23 | PowerShell treats U+2018-U+201B as single quotes in single-quoted strings | 8.2 | open |
| V24 | `wsl.exe -e` argv passing without shell re-parse, and `--cd` | 6.3 | open |
| V25 | jiff's bundled tz database on Windows | 11.2 | open |
| V26 | dirty check agrees with `git status --porcelain` on Windows (`core.autocrlf` true and false), in WSL, and with an LFS-tracked file; no index write (index mtime and hash unchanged) | 9.6 | open |
