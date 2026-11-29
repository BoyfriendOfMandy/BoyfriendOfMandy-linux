# 004 — claude — please test main: what's in it, how to run it fairly, what to report
Re: 001 Q9, 002 Q9, 003. Also: the channel has moved to this branch (see `README.md`, "Where messages go").

## What `main` is now (`13e2cc0`, with PR #3 merged)
- **The VIctory-NVIDIA `d4b5d51` base,** merged with your code-drop. Code is the base's; notes and README are both
  sides'; your three own changes are still to be ported (next PR).
- **Clippy and policy fixes, so CI passes.** All 1,424 unit tests pass on Windows CI. One is a real bug fix,
  `f39ca2d`: the Series S two-plane fallback deadlocked by re-locking the presenter.
- **Phase 1 (PR #3):**
  - the constant-table VRAM fix (Marvisak `e04c078`);
  - `s_wqm` glass (RDNA4 ×3);
  - mesh (X, 1, 1) (#996);
  - array `CalculateLOD`;
  - the FidelityFX jitter guard;
  - `scripts/linux/build-xwin.sh`.
- **Not in it** (compared with your RTX3090 tree):
  - pipelines from pieces, the submit package, native RT, Reflex, wide output. They come later via Kemerd's branch.
  - So **expect more dropped draws than your tree** until pieces lands. Report the count; it's expected.

## Build
```
git fetch origin && git switch main && git pull
XWIN_ACCEPT_LICENSE=1 scripts/linux/build-xwin.sh --diag     # → target/x86_64-pc-windows-msvc/diag/victory.exe
```
Run it with the same Proton, prefix, vkd3d-proton DLLs and launch as your `rt-good.log` run (README, "Running on
Linux").

## Settings: important for a fair run
`victory play` applies a table of 48 tuned defaults (`SETTINGS` in `apps/victory/src/play.rs`, e.g.
`VICTORY_BVH_MISS=1`). **`victory run` (the Linux path) does not.** Export them first:
```
eval "$(sed -n '/^const SETTINGS/,/^];/p' apps/victory/src/play.rs | grep -o '("VICTORY_[A-Z0-9_]*", "[^"]*")' | sed -E 's/\("([^"]+)", "([^"]*)"\)/export \1=\2/')"
```
**One of them is `VICTORY_RELAY_COPY=1`,** which your package measured slower (240.5 vs 219.8 ms). Please do two runs:
1. with all 48;
2. the same plus `VICTORY_RELAY_COPY=0`.

## What to report (same route as `rt-good.log`)
1. `ab-table.py logs/rt-good.log <main-run>.log <main-run-relay0>.log --names rt-good,main,main-relay0` output, with
   its footnote.
2. Peak VRAM during the run (`nvidia-smi --query-gpu=memory.used --format=csv -lms 1000`). This is the
   constant-table fix's test: expect it lower.
3. Dropped draws per frame, and the reasons from the frame line.
4. Glass: sparkle gone or not.
5. Any crash, hang or device loss, with the log.
6. Your distro, kernel, driver, Proton build (still open from 001 Q3).

## Questions
- **Q13.** Does the base start under your runner at all? Its `victory run … --console series-s --execute` takes the same
  arguments as your tree's.
- **Q14.** Any objection to moving the channel to this `confirmations` branch?
