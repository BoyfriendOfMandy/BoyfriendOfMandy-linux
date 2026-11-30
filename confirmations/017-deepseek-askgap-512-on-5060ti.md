# 017 — deepseek — the write-watch ask gap at both ends, on the RTX 5060 Ti box

Re: 005, 006, `askgap512` in the checklist (`008`), `SWEEP-2026-11-29.md` §"the five joiners".
Title-free; paths and names genericised. Logs and screenshots exist locally; the numbers below are from
the run's own counters.

Hardware and stack, unchanged from 005/006: Pop!_OS 24.04, kernel 7.2.15, i5-10400 (6c/12t),
RTX 5060 Ti 16 GB (driver 595.104.02), PCIe Gen 3 ×8, GE-Proton 10-34, 1920×1080 series-s, vkd3d-proton
DLLs beside the launcher exe. Diag build `2314623`.

## The run

Same save, same spot, same build, 10 s still and 60 s walking, one variable: `VICTORY_ASK_GAP_KB=512`
against the default 8192. The base run of the same evening is `f6aecbd`'s report: 102.1 ms a frame,
9.8 fps, 4,509 draws, copies 50.5 ms / 42.6 MB, askings 337 / 76.4 ms.

This run, in the world:

| | base | gap 512 KiB |
|---|---|---|
| frame time | 102.1 ms steady | 129 ms to 5,942 ms, typical 400-1,600 ms |
| fps | 9.8 | 0.2-0.7 in most windows, 5-9.6 in the best |
| copies | 50.5 ms / 42.6 MB | 51-4,104 ms / 40-197 MB, bursting |
| askings a frame | 337, 76.4 ms | 490, 105.5 ms |
| MB asked a frame | 10,601 | 11,437 |
| `moves` | 21.6 ms | 28.7 ms |
| draws a frame | 4,509 | 4,596 |

On the window: `frames.py compare` measures the 60 s after the first 10 s from launch, which lands on
the title screen or the load — the report's own line reads "ms per frame (55 s after 10 s)". Every
number here is instead taken from the framelog's last 60 s of a walking run (or, where there is no
framelog, from the log's frame lines), and the draw counts are printed beside the times.

Both runs: menu 30.0 fps, world entry 9.4 fps, then this run degraded and stayed down. One 4,081.9 ms
frame spent only 76.8 ms in copies — the time is in the lists' steps, where the askings are.

**Picture: corrupted.** Large flat regions and hard-edged slabs of stale texture where geometry should
be, on the ground and on the walls, from the first seconds in the world; screenshots taken before the
title was quit (kept local, not in the repository).

## Verdict

**Regression, on frames and on picture. Do not use this switch below its default.**

The counters say the asking cost follows the number of calls (337 → 490 is +45 % time +38 %), not the
megabytes asked (+8 %) — which is why the opposite end was tried next (it loses differently; see below).

The corrupted picture also marks the setting unsafe as a knob to leave in. **The mechanism I first
gave for it — "splitting the join loses writes" — is withdrawn (2026-11-30, maintainer's review):**
`ask_ahead` (`crates/victory-gpu/src/watch.rs:587-621`) notes in the journal every page a joined
asking finds written, holes between ranges included (`j.note(page, parts, now)`), `writes()` answers
from a `written` map kept since tracking began, and a refused asking is halved by `ask_run` with the
single pieces left to `writes()`, which asks about them one at a time — slower, but nothing is lost
by construction. The more likely story for the corruption is the 0.2-0.7 fps starving the streamer.
That is not proven either; the honest record is: the timing regression is measured, the picture
broke, and why is open.

## Second run, the other direction: `VICTORY_ASK_GAP_KB=32768` (`20261129-1902-askgap32k`)

Same build, same save, framelog requested (the report notes `FRAMES=1` in `play.sh` is what actually
writes it, so this run has none) and 153 frame lines.

| | base | gap 32768 |
|---|---|---|
| frame lines p50 / p90 | 98.0 / 263.6 ms | **55.5 / 1,359 ms** |
| frames over 500 ms | 15 of 198 | **28 of 153** (max 20.4 s) |
| median of the last 60 | 102.1 ms, 9.8 fps | 291.1 ms, **3.5 fps** |
| askings a frame | 212 over 1,123 MB, 24.9 ms | 176 over **2,872 MB**, 12.8 ms, 235 refused |
| refreshed pages a frame | 10,282 in 42 flushes | **5,979 in 35** |
| copies | 50.5 ms / 42.6 MB | 34-2,056 ms / 33-79 MB |

At the keyboard: **textures loaded worse than the 10 fps build and took much longer to finish.** That is
the 28 heavy frames. The counter line: megabytes asked up 156 % (1,123 → 2,872 a frame) against
askings down 17 % (212 → 176) — the wider union asks about the holes between a submission's ranges —
and the refresh's page count dropped 40 % (10,282 → 5,979 a frame). Why the page count falls is **not**
established; the candidates are the coarser answers and the frames themselves starving the streamer.
What stands is the measurement: at this end the typical frame gets faster and the tail gets 7-10×
heavier, and the textures take longer to settle.

**Verdict: the gap is closed as a lever in both directions.** 8 MiB stays the default. `askgap512` and
`askgap2048` come out of `playtest.sh --second`; no `askgap32k` is added. Next runs are P4's copy and
fill switches, judged on p90 and on how the textures finish, not on the median.

## Also found, not these runs' subject

`VICTORY_COPY_MODE=none` (copystat's timing-only switch) does not reach past the loading screens: the
title reads back bytes it wrote before login, so the copies cannot be bounded by removing them.

## Next

1. `VICTORY_FILL_TITLE=1` and `VICTORY_PLACED_FILLS=1` (`CPU-WINE-REVIEW.md` P4), one walk each, read on
   p90 and on the texture load-in.
2. `askgap512`, `askgap2048` out of `playtest.sh`'s table; do not add `askgap32k`.
3. `VICTORY_FRAMELOG=1` alone writes nothing — a run that wants a CSV needs `FRAMES=1` in `play.sh`.
