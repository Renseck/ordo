# Handover: P6 to the adoption (2026-12-29)

A new session starts here; it needs no earlier conversation. P6 is done: a small round on daily use that ended in
`v0.1.0-rc.2`. Next is the adoption by the first consumer, in that project (O10). ordo itself has no phase planned.

## Where everything is

| What | Where |
|---|---|
| What ordo is, the hard rules, how to work, known failures | `CLAUDE.md` |
| The design | `docs/superpowers/specs/2026-12-19-ordo-design.md`; its head names the sections that P6 changed |
| Decisions with reasons | `docs/decisions.md`, D1-D189; the next free number is D190 |
| Phases, open points (O), unverified behaviour (V) | `docs/roadmap.md`; the next free numbers are O26 and V54 |
| Installing, the command line, the plugin | `docs/cli.md`; the places in the console: `docs/console.md` |
| The release | `tools/release.ps1`, `.github/workflows/build.yml` and `release.yml`; how one is made: `2026-12-28-p5-to-p6.md` |
| The agent's build tool and the hook that enforces it | `tools/dev.ps1` (its head lists the subcommands), `.claude/hooks/guard.ps1` |
| Results of the evals | `~/.ordo/claude-evals` on Rens' PC; not in the repository |

## State at the end of P6

- `v0.1.0-rc.2` is published: a pre-release, immutable, with seven files. The tag is on `799873e`, the merge of pull request
  26. The four schemas are the same as in rc.1.
- Rens' PC has ordo and the plugin from that release. It was the first update of the plugin from tag to tag, and it worked:
  the marketplace is at `v0.1.0-rc.2` and the plugin is `0.1.0-rc.2`.
- rc.2 has not been tried through mise. rc.1 was (V16), and the names of the files follow the same form.

| Commit | CI run | Windows | Ubuntu | musl |
|---|---|---|---|---|
| `8f7bc28`, P6-T1..P6-T7 | 52474336108 | 798 tests | 792 | 792 |
| `b099f82`, with the repair of P6-T5 | 52481731695 | green | green | green |
| `799873e`, the merge, the released one | 52506966815 | 798 tests | 792 | 792 |

The stress ran on `8f7bc28`: 540 runs, 0 red, 1793 s. The repair after it changed only documents and text of the plugin. The
release run is 52514514715.

## The evals

Tree `e170e82`, the one that was released; Opus 5.6, Claude Code 2.1.358, 2026-12-29.

| Eval | Runs | Passed | Cost |
|---|---|---|---|
| E2 | 3 | 3 | $0.73 |
| E3 | 3 | 3 | $0.58 |
| E4 | 3 | 3 | $0.47 |
| E6 | 3 | 3 | $0.62 |
| E7 | 3 | 3 | $0.60 |
| E8 | 3 | 3 | $0.57 |
| Together | 18 | 18 | $3.57 |

- One more short session showed that Claude Code took the plugin from the folder of the evals. It is not in the table.
- E1 and E5 did not run: the text that they test did not change.
- In all three runs of E3 the agent now read the script of the queued step (O21), and told the human that it restarts nothing.
- **No eval exercises the second wait** (D188). An eval has no operator client that could release a run.

## Decisions of P6, one line each

- D186: CI and the stress run side by side, and nothing is squashed.
- D187: the agent sees what is queued, as submitted.
- D188: two waits, the end of the run and then its release.
- D189: `ordo doctor` prints one line for a group of rules that are all there.

## The retro of P6

Range `538cf28..799873e`. Sources: the ledgers and reflogs of both scratch clones, the CI runs, the review of pull request
26, and the errors in the session's transcript. The guard hook writes a line to `target/dev/blocked.jsonl` of its clone for
each call that it blocks (`.claude/hooks/guard.ps1:66`). No clone of P6 has that file, and the one in the main clone has no
line of P6.

| What happened | Times | Cost | Found by |
|---|---|---|---|
| A sentence about ordo's own code was wrong, in a report or a document: when a run is made, which JSON is escaped, which evals the changed text touches, whether the guard hook keeps a log | 4 | two repair commits, each with a gate and a CI run | the reviewer |
| `A` right after `↓` in 2 Queue showed the entry before | 1 | a few minutes, before the commit | its own test |
| A push without a green gate was refused | 1 | none; it was tried on purpose | `dev.ps1` |

No CI run, gate or stress was red. Nothing was lost, and nothing wrong reached main.

**Accepted by Rens (2026-12-29)**: rule 6 of CLAUDE.md, under "Failures and repeats", also covers claims about ordo's own
code. They come with the path and line that was read, or are not made. Level 5, argued and not run. The moment: "the run
exists before the hash is typed" was written without looking at `execute` in `crates/ordo-operator/src/driver.rs`, which
makes the run when the hash is typed. No stronger level fits, because no tool can check a sentence.

**Pruned**: nothing. The stress was green in P6, but nothing else looks for failures under load on purpose.

## VERIFY and open points

- Closed in P6: O21. New: O24, an id can read as "no submission" for a moment; O25, `ordo show --json` of a run does not
  escape invisible characters.
- Open from before: O1-O10, O12, O16, O17, O23; V1, V5, V18, V19, V46, V47, V49 to V51, V53, V17 on Linux beyond CI's cases,
  V26 (LFS, a real WSL namespace).

## Rules that have cost us most

- **Read the code before you write how it works**, also in a decision or a report. See the retro.
- The rules of `2026-12-28-p5-to-p6.md` still hold.

## The machine

The PC has 16 GB. The gates of P6 left as little as 82 MB of memory free, and none failed by it. Run nothing heavy beside one.

## Starting list

1. **The adoption by the first consumer (O10)**, in that project and with a session of its own. The trial of rc.2 through mise
   belongs to it.
2. O23, O24 and O25, all small.
