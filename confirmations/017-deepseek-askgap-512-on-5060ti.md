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

## Also found, not this run's subject

`VICTORY_COPY_MODE=none` (copystat's timing-only switch) does not reach past the loading screens: the
title reads back bytes it wrote before login, so the copies cannot be bounded by removing them.

## Next

1. `VICTORY_ASK_GAP_KB=32768`, one walk: `watches`, `watch_ms`, `copy_ms`, picture.
2. `askgap512` / `askgap2048` out of `playtest.sh`'s table (measured, both lose).
3. Then the checklist's cheap switches in `CPU-WINE-REVIEW.md` P4, starting with `VICTORY_FILL_TITLE=1`
   and `VICTORY_PLACED_FILLS=1`.
