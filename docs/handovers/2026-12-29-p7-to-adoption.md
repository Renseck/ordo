# Handover: P7 to the adoption (2026-12-29)

A new session starts here; it needs no earlier conversation. P7 is done: ordo reads the output of a tty step as the rows of a
terminal, and that is released as `v0.1.0-rc.3`. Next is the adoption by the first consumer, in that project (O10). ordo
itself has no phase planned.

## Where everything is

| What | Where |
|---|---|
| What ordo is, the hard rules, how to work, known failures | `CLAUDE.md` |
| The design | `docs/superpowers/specs/2026-12-19-ordo-design.md`; its head names the sections that P7 changed |
| Decisions with reasons | `docs/decisions.md`, D1-D193; the next free number is D194 |
| Phases, open points (O), unverified behaviour (V) | `docs/roadmap.md`; the next free numbers are O30 and V55 |
| Installing, the command line, the plugin | `docs/cli.md`; the places in the console: `docs/console.md` |
| The reader of a terminal | `crates/ordo-exec/src/terminal.rs` reads the rows, `hold.rs` keeps the bytes until their rows are final, `redact.rs` has the rules |
| Its proof | `crates/ordo-exec/src/hold_frames.rs` (simulated frames), `crates/ordo-cli/tests/tty_reader.rs` (whole steps), the captures of V54 |
| The release | `tools/release.ps1`, `.github/workflows/build.yml` and `release.yml`; how one is made: `2026-12-28-p5-to-p6.md` |
| The agent's build tool and the hook that enforces it | `tools/dev.ps1` (its head lists the subcommands), `.claude/hooks/guard.ps1` |

## State at the end of P7

- `v0.1.0-rc.3` is published: a pre-release, immutable, with seven files. The tag is on `679e4e2`, the merge of pull request
  28. The four schemas are the same as in rc.2.
- Rens' PC has ordo and the plugin from that release: `ordo 0.1.0-rc.3`, the marketplace at `v0.1.0-rc.3`, the plugin
  `0.1.0-rc.3`.
- rc.3 has not been tried through mise. rc.1 and rc.2 were, on Linux.
- No eval ran: of the plugin only the version changed (D177).

| Commit | CI run | Windows | Ubuntu | musl | Stress |
|---|---|---|---|---|---|
| `9b53afd`, P7-T1..P7-T6 | 52560440125 | green | green | green | red: the test of the installers, see the retro |
| `10e228c`, with the repair of that test | 52563121766 | green | green | green | 552 runs, 0 red, 1681 s |
| `91dfc45`, with the repairs of the review | 52575599231 | 852 tests | 843 | 843 | 552 runs, 0 red, 1598 s |
| `679e4e2`, the merge, the released one | 52586699543 | 852 tests | 843 | 843 | the same tree as `91dfc45` |

The release run is 52609999897. The merge ran as a block through ordo itself, with seven gates.

## Decisions of P7, one line each

- D190: libraries by name come from the system folder only.
- D191: a pseudo-terminal's stream is read as a terminal (normaliser version 2); an old record is read as before.
- D192: a terminal's rows are redacted and stored when they cannot change any more.
- D193: a terminal that was not followed fails closed, with `cursor-unresolved`.

## The retro of P7

Range `4a4b9d5..679e4e2`. Sources: the ledger and the reflog of the scratch clone, the CI runs, the logs of the stress and the
two reviews of pull request 28. The guard hook blocked nothing: the scratch clone has no `target/dev/blocked.jsonl`, and the
one in the main clone has no line of P7. The reflog has no rewritten commit.

| What happened | Times | Cost | Found by |
|---|---|---|---|
| A piece of a secret was stored beside its marker, for a secret drawn in two frames. The property test asserted that no match of the *rule* was left, and a piece of a secret is no match | 1 | a review round of about 2 hours: three repairs, each with a gate, then CI and the stress | the reviewer |
| The test of the installers started `pwsh` without `-NoProfile`, so Rens' profile wrote into its output. The fault was there since P5 | 1 | a red stress, then a second CI and stress: about 45 minutes | the stress |
| Red gates and long runs while a new property test looked for failures: six red gates, and two runs of 561 s and 605 s. Eight copies side by side in a release build found the same kind of failure in 88 to 173 s | 8 | about 45 minutes | the test itself |
| `dev.ps1` said SET ASIDE for that property test, though each red had another input and a proven cause | 3 | minutes | `dev.ps1` |
| Reading one row took time that grew with the square of its length (632 ms, now 31 ms) | 1 | one of the three repairs | the reviewer |

No CI run was red. Nothing was lost, and nothing wrong reached main.

**Proposed, for Rens to decide**; nothing of it is in `CLAUDE.md`:

1. A rule under "Code conventions", level 5: a test of redaction uses letters for the secret that occur nowhere else, and
   asserts that none of them is stored. Proven on the real case: with the fault put back, the weak assertion passed all 3000
   simulated streams, and the assertion on the letters failed in 4 tests of 4. The test that exists asserts it already
   (`hold_frames.rs`); the rule is for the next one. No stronger level fits, for no tool sees what a test forgets to assert.
2. A row in "Known failures": a `pwsh` that a test starts without `-NoProfile` loads the profile of the user. The search found
   no other place.

**An open question**: whether SET ASIDE should count a property test per input. It blocked valid work here
(`tools/dev.ps1:121-131`), but a change to it has not been proven.

**Pruned**: nothing. The stress, which P6 kept without a red run, found the test of the installers.

## VERIFY and open points

- Settled in P7: V54, on Windows 11 build 26300, and V18, at the first consumer. New: O26 and O27, from the first consumer; O28, the rest of a longer match
  in a gate value; O29, a secret with an escape sequence inside it that is then partly drawn over.
- Open from before: O1-O10, O12, O16, O17, O23-O25; V1, V5, V19, V46, V47, V49 to V51, V53, V17 on Linux beyond CI's cases,
  V26 (LFS, a real WSL namespace).

## Rules that have cost us most

- **Assert what must not happen, not that the rule no longer matches.** See the retro.
- The rules of `2026-12-28-p5-to-p6.md` and of `2026-12-29-p6-to-adoption.md` still hold.

## The machine

The PC has 16 GB. The gates of P7 left as little as 1 MB of memory free, and none failed by it. Run nothing heavy beside one.

## Starting list

1. **The adoption by the first consumer (O10)**, in that project and with a session of its own. The trial of rc.3 through mise
   belongs to it.
2. O28 and O29, which are about secrets, before O23 to O25. All are small, except that O29 may need a decision.
