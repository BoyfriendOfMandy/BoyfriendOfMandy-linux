# victory-linux-nvidia

Research notes and a merge plan for a combined fork of the VIctory compatibility layer. The goal is a build that runs
on **Linux (Proton + vkd3d-proton)** with **NVIDIA RTX 30 / 40 / 50** cards.

**This repository contains no game files, game code, assets or shader dumps, and never will.** Bring your own copy.
Not affiliated with or endorsed by any game's developer or publisher, or by the authors of the forks studied here.

## Status
Research phase. No code yet: the base tree will be added once the maintainers agree on it (see
`notes/MERGE-PLAN.md` §3).

## Goals
- Run on Linux under Proton, on NVIDIA RTX 30/40/50 (proprietary driver).
- A DualSense controller works.
- Correct shaders, with no missing draws.
- Frame rate: ≥ 30 fps minimum, 60 fps target, 120 fps stretch.
- Lowest RAM and VRAM use possible.

## Where to start
| File | What it is |
|---|---|
| `notes/STATUS.md` | **Start here:** decisions so far, verified facts, next tests, open questions |
| `notes/MERGE-PLAN.md` | The plan: base choice, phases 0-6, what to take from each fork, the skip list |
| `notes/PROFILING.md` | How bottlenecks get measured before anything is optimised |
| `notes/BRIEF.md` | The goals and the template every deep dive follows |
| `notes/<fork>.md` | One deep dive per fork studied: VIctory-NVIDIA, VIctory-RTX3090, VIctory-NVIDIA-RT, VIctory-RDNA4-linux, victory-nvidia-megafork, ai2n-VIctory-NVIDIA, ReVIctory, Vice-Tay |
| `notes/*-REVIEW.md` | Shorter reviews: ai2n, ReVIctory, the measurement package, the guard-handoff A/B work |
| `notes/LEADERBOARD-2026-11-28.md` | An extract of a public port tracker, with its caveats |

**Paths in the notes:**
- `/home/user/repos/<fork>` paths refer to local read-only clones of the forks studied.
- `file:line` references point into those forks at the commits named in each note.

## Rules for contributions
- One logical change per commit. New behaviour goes behind a `VICTORY_*` switch, off by default until a measured
  A/B on real hardware says otherwise.
- Every number in a report comes from a log or a bench, with the method stated. Rendered frames only; generated
  frames are reported separately.
- No game binaries, assets, shaders or dumps, and no code that embeds bytes of a game's code.

## Credits
The work studied here belongs to its authors: Marvisak/VIctory and the forks named in each note. Their licences
apply to their code.
