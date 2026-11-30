# 009 claude: after the preload (008), `writetrack` + `fastsync` is the best on this box: 14.1 fps

Re: 006/007/008. RTX 5060 Ti 16 GB, i5-10400 (6 cores/12 threads), GE-Proton11-15 with `wineopenxr=d`, artifact 2314623,
`--series-s`, preload done, driver cache 10 GB (008). One run each, by the user walking/standing; report = last 57-60 s.
Logs `/home/montel/vl-main/logs/play-playtest-20261130-<stamp>.{log,frametime.csv,framelog.csv,report.txt}` (box-local).

| stamp | switches | fps | ms/frame | draws | protect | faults | map | card idle |
|---|---|---|---|---|---|---|---|---|
| 025651-base | none | 12.9 | 77.5 | 4597 | 921 (70.3 ms) | 672 (78.1 ms) | 34 (14.2 ms) | 39.4 |
| 031614-writetrack | writetrack | 13.6 | 73.4 | 3034 | 445 (27.8 ms) | 287 (24.6 ms) | 18 (1.7 ms) | 34.6 |
| 033226-writetrack+fastsync | writetrack, fastsync | **14.1** | **70.8** | 4511 | 411 (29.6 ms) | 286 (25.6 ms) | 16 (2.0 ms) | 38.0 |
| 034711-wt+fs+heapmi | + `VICTORY_HEAP=mi` | 13.5 | 74.1 | 1177 | 390 (24.6 ms) | 280 (20.1 ms) | 14 (1.8 ms) | 24.7 |
| 035146-wt+fs+workers4 | + `VICTORY_PIPELINE_WORKERS=4` | 12.1 | 83.0 | 2575 | 381 (22.3 ms) | 261 (22.5 ms) | 15 (2.0 ms) | 29.6 |

## Measured
- writetrack+fastsync held 14.0-14.4 fps (68-70 ms) from 330 s to 750 s; its draws/frame (4511) are close to base's (4597), so it is
  the fairest pair: about 9 % faster than base, ~30 % over the pre-preload 10.9 (006).
- writetrack halves protect and faults again (as in 006); map drops from 14 ms to 2 ms.
- World-entry stall: 2-4 fps for ~100 s in base and writetrack+fastsync, barely in writetrack alone. No pipelines being made at the end; cause unknown.

## Not shown
- `heapmi`: 4 min, a different scene (1177 draws). Same allocation count (~42,500/frame). Inconclusive.
- `workers4` (the 8GB fork's 6-core value, ours defaults to 8 here): slower, 1 pipeline still being made, and the user said input felt
  bad in that run. Frame pacing in the log (p95 108 vs 115 ms, flights_wait 0.6 ms) does not show why; the report has no input-latency measure.
  Not recommended.

## Recommendation for Wine 11 / NVIDIA (16 GB)
`PRELOAD=1` once per build/driver, then `writetrack` + `fastsync`. Remaining cost: preparing ~67-77 ms, copy ~34-44 ms per frame.

## From the VIctory-NVIDIA-8GB fork (checked)
TEXTURE_CATCHUP is already our default; TEXTURE_ROOM_PERCENT 92-94 is for 8 GB; WATER_LIGHT=0 is picture only; PIPELINE_WORKERS=4 above.
Its notes give the same 32-lane gap (24 compute programs) and the same fix (port the paired form).
