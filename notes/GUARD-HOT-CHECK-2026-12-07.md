# VICTORY_GUARD_HOT=200 check (2026-12-07) — DROPPED

Why tried: fault books (`scripts/faultmap.py`, run 8) showed 81–109 blocks (5–7 MB) of the
title's 16 GiB streaming area faulting in nearly every frame outdoors, 77–85 % of all guard
faults, plus 113–141 re-protections a frame of their other view. `VICTORY_GUARD_HOT` already
leaves such blocks open and copies them whole instead.

Same exe (diag, diagnostics+mimalloc, dfda1d92), same settings, fault books at 240–840 s.
Run 8 = without, run 9 = `VICTORY_GUARD_HOT=200`. RTX 5060 Ti, i5-10400, GE-Proton11-15.

| | run 8 | run 9 (HOT=200) |
|---|---|---|
| ping-pong blocks (books 3–5) | 81 / 92 / 109 | 0 / 0 / 0 |
| guard faults a frame (books 3–5) | 125 / 137 / 156 | 40 / 20 / 126 |
| ms in fault handling a frame (books 3–5) | 16.4 / 18.9 / 19.7 | 5.4 / 3.1 / 11.3 |
| gameplay mean fps / ms a frame (host lines < 40 fps) | 13.4 / 76.6 | 12.7 / 80.5 |
| preparing ms | 54.5 | 57.0 |
| copies ms / MB a frame | 23.5 / 22.3 | 28.5 / 38.7 |

No crash, no guarded-page fault (the Nov 28 report did not reproduce in ~25 min).

Result: the guards' churn went away as intended, but copies rose ~74 % and frames were ~5 %
slower overall — the same net-slowdown pattern Windows saw (45.6 → 47.8 ms). Dropped per
the rule set before the run.

Caveat: one run each, not an in-run A/B; run 9 stood still in a scene waiting on a button
prompt for its last minutes, run 8 walked. The copy growth is not scene-dependent, the fps
difference could be partly.

Not tried (would only matter if copying got cheaper): a frame-count trigger instead of a time
window. Next: query/watch cost.
