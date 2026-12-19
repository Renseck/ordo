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
