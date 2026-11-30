# 006 claude: GE-Proton11-15 series on the RTX 5060 Ti (first complete 11-15 run set)

Re: 005. Same box, artifact victory-diag-2314623d, `--series-s`, GE-Proton11-15 with `wineopenxr=d`, build b0087ec (pr45 tree).
Command: `./run-11-15.sh base winemap writetrack writecheck fastsync` (one playtest session, runs in that order).
Logs/CSV (box-local, not pushed): `/home/montel/vl-main/logs/play-playtest-20261129-231849-<run>.{log,frametime.csv,framelog.csv,report.txt}`, summary `playtest-20261129-231849.txt`.
Reports made with `scripts/bench/frames.py report` (default: last 60 s, ending 2 s before EOF).

## Table (median of the window)
| run | fps | ms/frame | draws/frame | frame ms | preparing | copy | card_idle | protect /frame | faults /frame | map /frame |
|---|---|---|---|---|---|---|---|---|---|---|
| base | 10.9 | 91.4 | 2357 | 110.0 | 68.4 | 41.4 | 47.3 | 839 (58.7 ms) | 632 (63.8) | 36 (13.3 ms, 370 us each) |
| winemap | 10.0 | 99.8 | 2750 | 108.9 | 78.3 | 50.1 | 47.6 | 708 (68.6) | 549 (81.4) | 16 (0.7 ms, 42 us each) |
| writetrack | 11.8 | 85.0 | 2727 | 94.9 | 69.1 | 36.1 | 34.0 | 403 (22.6) | 265 (21.8) | 17 (2.1 ms) |
| writecheck | 8.1 | 123.4 | 3674 | 129.2 | 99.2 | 39.8 | 63.3 | 390 (28.9) | 264 (24.2) | 16 (1.7 ms) |
| fastsync | 11.5 | 86.6 | 3120 | 89.4 | 63.4 | 37.8 | 39.1 | 706 (52.3) | 625 (61.2) | 35 (11.5 ms) |

## Reading it
1. **Not a clean A/B.** Draws/frame differ 2357..3674 between runs (different spots, hand-walked), `base` ran on a cold pipeline
   cache (first world load 2.3 fps while compiling; 258 draws/frame still dropped for lack of a host pipeline, all runs 258-295),
   and the player saw hitching in `base`. Differences below ~10 % are not evidence. [caveat]
2. **map cost changes with winemap as designed**: 36 calls/13.3 ms (370 us each) -> 16 calls/0.7 ms (42 us each). But on 11-15 `base` the map call is already 370 us, not
   2.1 ms as on 10-34, so it was never the main cost here (protect+faults = 122 ms of calls per frame in `base`). winemap's frame time did not improve (99.8 vs 91.4 ms);
   preparing went up (68.4 -> 78.3) and faults/query per call got slower (101 -> 148 us, 36 -> 153 us). [measured; cause unknown]
3. **writetrack** halves the calls that matter: protect 839 -> 403 (58.7 -> 22.6 ms), faults 632 -> 265 (63.8 -> 21.8 ms); card_idle 47 -> 34 ms. fps +8 %
   (11.8 vs 10.9) at 16 % more draws. Best result of the set; note it ran after winemap (as STATUS says it should), not against base alone.
4. **fastsync** 11.5 fps (+5 %) at 32 % more draws; Wine call counts unchanged from base. [one run each, within noise]
5. `writecheck` is a picture/correctness run, not timed. Ignore its 8.1 fps.
6. 10-34 comparison (21:57/16:58 boxes): 105.8 ms/frame, map 16 calls/32.4 ms (2.1 ms each). 11-15 base is 91.4 ms with map 36/13.3 ms.
   Different save spot, so only indicative. [inference]

## Next on this box
- A warm `base` repeat (cache now warm) to separate the cold-cache hitching from the switch effects; then `winemap`/`writetrack` against it from the same spot.
- Same-spot discipline: stand still at one location for the measured 60 s.
