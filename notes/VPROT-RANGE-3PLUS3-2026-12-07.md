# VirtualQuery vprot-range patch (hederbrian, docs/wine-vprot-range): 3+3, 2026-12-07

Runner: GE-Proton11-15, stock `ntdll.so` against the patched one (the patch in
`scripts/linux/wine/ntdll-vprot-range.patch.txt`, built by `build-ntdll-vq.sh`).
Same exe (diag, diagnostics + mimalloc, dfda1d92), same prefix, same settings
(`VICTORY_INPLACE=1 VICTORY_INPLACE_VIEWS=1 VICTORY_WINDOWS_BAR_MB=6144`),
RTX 5060 Ti, i5-10400, driver 595.104.02. Order stock, vq, stock, vq, stock, vq.
Route: 30 s still at the start, walk out until the guard shows, stay outside.

Window: the first 300 s of gameplay of each run (gameplay start = the first
5 s under 40 fps after loading), the same length for all six; run 4's flashback
cutscene (entered by accident) lies after its window.

| Run | Runner | fps | median ms | p95 | p99 | worst | frames >100 ms |
|---|---|---|---|---|---|---|---|
| 1 | stock | 13.14 | 71.8 | 133.2 | 192.4 | 2806 | 17.2% |
| 2 | vq | 14.35 | 68.0 | 117.4 | 144.7 | 2149 | 11.5% |
| 3 | stock | 13.89 | 67.9 | 124.5 | 179.3 | 3290 | 12.6% |
| 4 | vq | 13.54 | 70.6 | 124.2 | 160.4 | 1723 | 15.0% |
| 5 | stock | 13.60 | 69.1 | 120.7 | 180.9 | 2501 | 12.0% |
| 6 | vq | 13.16 | 71.6 | 128.7 | 171.8 | 2498 | 16.9% |

Means: stock 13.54 fps, vq 13.68 fps (+1%); the spread within each runner
(13.14-13.89, 13.16-14.35) is larger than the gap. **No frame-time gain shown.**
p99 is lower in all three vq runs (145-172 against 179-192 ms): a hint, not a
result.

Wine's own counters (`VICTORY_WINE_COUNT`, per frame, same windows):

| Run | query calls (ms) | protect (ms) | watch (ms) | faults (ms) |
|---|---|---|---|---|
| 1 stock | 64.6 (12.49) | 316 (19.1) | 375 (11.5) | 305 (16.8) |
| 2 vq | 63.2 (3.97) | 334 (16.4) | 378 (8.5) | 286 (15.9) |
| 3 stock | 67.2 (13.34) | 330 (18.2) | 377 (11.0) | 298 (15.4) |
| 4 vq | 57.7 (3.77) | 349 (17.7) | 385 (9.3) | 300 (16.1) |
| 5 stock | 86.7 (14.81) | 350 (21.4) | 379 (12.2) | 312 (18.3) |
| 6 vq | 59.4 (3.00) | 315 (16.3) | 377 (10.0) | 301 (14.3) |

The patch does what it says: query time falls from 12.5-14.8 to 3.0-4.0 ms a
frame (about -10 ms, summed over threads). The frame does not get shorter:
those calls are spread over title threads, not on the path the frame waits for.

Correctness: the seed test (`vqtest-compare.sh`) gave identical results; no
colour corruption in runs 2, 4 or 6 (the corruption seen on 5 Dec in a vq run
was later seen on the stock runner too). Opening cutscenes are cut short on both
runners, as before.

Verdict: harmless and cheaper in Wine, no measured fps gain on this PC. Fine to
keep as an option; not a fix for the frame time.
Logs: play-20261207-043804 / -044806 / -050713 / -051631 / -054038 / -060057.
