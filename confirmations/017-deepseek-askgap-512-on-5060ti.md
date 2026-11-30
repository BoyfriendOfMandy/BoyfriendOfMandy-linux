# 017 — deepseek — `VICTORY_ASK_GAP_KB=512` on the RTX 5060 Ti box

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

Both runs: menu 30.0 fps, world entry 9.4 fps, then this run degraded and stayed down. One 4,081.9 ms
frame spent only 76.8 ms in copies — the time is in the lists' steps, where the askings are.

**Picture: corrupted.** Large flat regions and hard-edged slabs of stale texture where geometry should
be, on the ground and on the walls, from the first seconds in the world; screenshots taken before the
title was quit (kept local, not in the repository).

## Verdict

**Regression, on frames and on picture. Do not use this switch below its default.**

The counters say the asking cost follows the number of calls (337 → 490 is +45 % time +38 %), not the
megabytes asked (+8 %). So the join is doing its job and a wider gap is the direction worth one run:
`VICTORY_ASK_GAP_KB=32768`.

The corrupted picture also marks the setting unsafe as a knob to leave in: `kernel_written` asks with
`WRITE_WATCH_FLAG_RESET` (`crates/victory-gpu/src/watch.rs:472-518`), one answer a submission by design
(`VICTORY_ASK_ONCE`), and splitting that answer across many small ranges loses writes.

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
the 28 heavy frames, and the counters name the cause — megabytes asked up 156 % against askings down 17 %,
so the union is walking the holes between a submission's ranges; where the union spans memory that is not
one watchable reservation the call is refused (235 against 214) and `ask_run`
(`crates/victory-gpu/src/watch.rs:1006-1020`) halves and retries, leaving the refresh 40 % fewer written
pages a frame. Regions it no longer knows are dirty stay stale.

**Verdict: the gap is closed as a lever in both directions.** 8 MiB stays the default; the three sizes are
measured (`ASK-GAP-ON-WINE.md`). Next runs are P4's copy and fill switches, judged on p90 and on how the
textures finish, not on the median.

## Also found, not these runs' subject

`VICTORY_COPY_MODE=none` (copystat's timing-only switch) does not reach past the loading screens: the
title reads back bytes it wrote before login, so the copies cannot be bounded by removing them.

## Next

1. `VICTORY_FILL_TITLE=1` and `VICTORY_PLACED_FILLS=1` (`CPU-WINE-REVIEW.md` P4), one walk each, read on
   p90 and on the texture load-in.
2. `askgap512`, `askgap2048` out of `playtest.sh`'s table; do not add `askgap32k`.
3. `VICTORY_FRAMELOG=1` alone writes nothing — a run that wants a CSV needs `FRAMES=1` in `play.sh`.
