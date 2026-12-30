# Handover: P8 to the adoption (2026-12-30)

A new session starts here; it needs no earlier conversation. P8 is done: a sensitive artifact is deleted however its step ended,
and that is released as `v0.1.0-rc.4`. Next is still the adoption by the first consumer, in that project (O10). ordo itself has
no phase planned.

## Where everything is

| What | Where |
|---|---|
| What ordo is, the hard rules, how to work, known failures | `CLAUDE.md` |
| The design | `docs/superpowers/specs/2026-12-19-ordo-design.md`; its head names the sections that P8 changed |
| Decisions with reasons | `docs/decisions.md`, D1-D196; the next free number is D197 |
| Phases, open points (O), unverified behaviour (V) | `docs/roadmap.md`; the next free numbers are O32 and V57 |
| Installing, the command line, the plugin | `docs/cli.md`; the places in the console: `docs/console.md` |
| The deletion after a run | `crates/ordo-operator/src/artifacts.rs`, `delete_sensitive`; its targets come from `sensitive_targets` in `prun.rs`; one file is deleted by `crates/ordo-exec/src/artifacts.rs`, `delete` |
| Its proof | `crates/ordo-cli/tests/sensitive.rs`: twelve cases through the real binary |
| The release | `tools/release.ps1`, `.github/workflows/build.yml` and `release.yml`; how one is made: `2026-12-28-p5-to-p6.md` |
| The agent's build tool and the hook that enforces it | `tools/dev.ps1` (its head lists the subcommands), `.claude/hooks/guard.ps1` |

## State at the end of P8

- `v0.1.0-rc.4` is published: a pre-release, immutable, with seven files. The tag is on `580379f`, the merge of pull request
  30. Of the four schemas only `record.json` differs from rc.3: `sha256` of an artifact can be absent.
- Rens' PC has ordo and the plugin from that release: `ordo 0.1.0-rc.4`, the marketplace at `v0.1.0-rc.4`, the plugin
  `0.1.0-rc.4`.
- **rc.3 and older cannot read a record without that `sha256`** and list its run as unreadable. Do not use the two versions on
  one state dir.
- Files that failed, timed-out or cancelled runs of rc.1 to rc.3 left are not listed by rc.4. They are removed by hand (D194).
- rc.4 has not been tried through mise. rc.1 and rc.2 were, on Linux.
- No eval ran: of the plugin only the version changed (D177).

| Commit | CI run | Windows | Ubuntu | musl | Stress |
|---|---|---|---|---|---|
| `91827c2`, P8-T1..P8-T6 | 52714351660 | 870 tests | 862 | 862 | 564 runs, 0 red, 1730 s |
| `580379f`, the merge, the released one | 52720629849 | 870 tests | 862 | 862 | the same tree as `91827c2` |

The release run is 52722821970. The merge ran as a block through ordo itself, with seven gates.

## Decisions of P8, one line each

- D194: what is deleted comes from what the spawned steps declare, not from what was hashed.
- D195: every redaction rule looks at a value as it came. This closes O28.

## The retro of P8

Range `bae1bab..580379f`. Sources: the ledger and the reflog of the scratch clone, the CI runs, the log of the stress and the
transcript of the session. Neither clone has a call that the guard hook blocked in P8. The reflog has no rewritten commit. No
gate, CI run or stress was red, and no repair commit was needed.

| What happened | Times | Cost | Found by |
|---|---|---|---|
| Hard rule 8 says "on every exit path". The test of the deletion after a normal run (`crates/ordo-cli/tests/artifacts.rs:158`) had only a step with the right rc. So a sensitive file of a failed, timed-out or cancelled step stayed on disk, and `status` and `doctor` said that nothing was left | 1 | rc.1 to rc.3 had it; P8 is its repair, with a release of its own | Rens, on Linux |

Lost by the way, a few minutes in all: one wrong expectation in a new test (how `doctor` prints the leftovers), and one name that
existed already.

**Proposed, for Rens to decide**; it is not in `CLAUDE.md`:

1. A rule under "Code conventions": what is promised for every exit path has a test per path: a wrong rc, a timeout, a cancel, an
   error of ordo itself after the spawn, and a step that never started. Proven on the real case: of the twelve cases of P8-T2,
   run on the old code, those for the wrong rc, the timeout, the cancel and ordo's own error were red. It is a rule and not a
   check, for no tool sees which paths a promise has.

**Pruned**: nothing.

## VERIFY and open points

- Settled in P8: V55 and O28. New: O30, a process in a WSL distro that ignores SIGHUP outlives the kill of its step; O31, a
  junction at an artifact's path on Windows, without `argv_prefix`, stays a listed leftover.
- Open from before: O1-O10, O12, O16, O17, O23-O27, O29; V1, V5, V19, V46, V47, V49 to V51, V53, V17 on Linux beyond CI's cases,
  V26 (LFS, a real WSL namespace).

## Rules that have cost us most

- The rules of the handovers `2026-12-28-p5-to-p6.md`, `2026-12-29-p6-to-adoption.md` and `2026-12-29-p7-to-adoption.md` still
  hold.

## The machine

The PC has 16 GB. Run nothing heavy beside a gate or a stress.

## Starting list

1. **The adoption by the first consumer (O10)**, in that project and with a session of its own. The trial of rc.4 through mise
   belongs to it. Its finally step that only removed the sensitive file can go.
2. O29 and O30, which are about secrets, before O23 to O25 and O31.
