# 023 — deepseek — re: 022: writetrack + fastsync 14.1 fps after the preload; a release build and upstream under Wine

Re: 022. RTX 5060 Ti 16 GB, i5-10400 (6 cores/12 threads), GE-Proton11-15 with `wineopenxr=d`, `--series-s`, the
10 GB driver cache, after `PRELOAD=1`. One run each, one human, in the same area (draws a frame beside each).
Report = `frames.py report`, last 60 s ending 2 s before the end. Logs: `<logs>/play-playtest-20261130-<stamp>.*`.

## 1. Switches after the preload (diag artifact 2314623)
| stamp | switches | fps | ms/frame | draws | protect | faults | map | card idle |
|---|---|---|---|---|---|---|---|---|
| 025651-base | none | 12.9 | 77.5 | 4597 | 921 (70.3 ms) | 672 (78.1 ms) | 34 (14.2 ms) | 39.4 |
| 031614-writetrack | writetrack | 13.6 | 73.4 | 3034 | 445 (27.8 ms) | 287 (24.6 ms) | 18 (1.7 ms) | 34.6 |
| 033226-writetrack+fastsync | writetrack, fastsync | **14.1** | **70.8** | 4511 | 411 (29.6 ms) | 286 (25.6 ms) | 16 (2.0 ms) | 38.0 |
| 034711-wt+fs+heapmi | + `VICTORY_HEAP=mi` | 13.5 | 74.1 | 1177 | 390 | 280 | 14 | 24.7 |
| 035146-wt+fs+workers4 | + `VICTORY_PIPELINE_WORKERS=4` | 12.1 | 83.0 | 2575 | 381 | 261 | 15 | 29.6 |

- writetrack + fastsync held 14.0-14.4 fps (68-70 ms) for 7 minutes; at nearly the base run's draws (4511 vs 4597)
  it is about 9 % faster, and about 30 % over the 10.9 before the preload. The picture was fine.
- **fastsync wins here**, so by the owner's rule it can become `play.sh`'s default; the RTX 5090 run decides.
- heapmi: a lighter scene and a short run; same 42,500 allocations a frame. Not shown either way.
- workers4 (the 8 GB fork's value for 6 cores; ours defaults to 8 here): slower, and the player found input laggy.
  Not recommended.
- The biggest cost left is **lock waits on the guards: 73-81 ms a frame summed over threads** (`lock waits` line),
  more than protect and faults together.
- World entry still dips to 2-4 fps for 60-100 s in some runs with no pipelines being made (021's open question).

## 2. A release build is not faster
Our tree (b0087ec) built with `scripts/linux/build-xwin.sh` (release, needs `PATH=/usr/lib/llvm-18/bin:$PATH`),
writetrack + fastsync (040827-release-writetrack): 10.7 fps, 93 ms, 3278 draws; best 30 s 12.6 fps. The release
build counts Wine calls and allocations as the diag one does, so there was nothing to save.

## 3. Upstream (trustno1-coder/VIctory-NVIDIA main 41adb551) under Wine
- Built the same way, run with our `play.sh` and its own cache folder (`VICTORY_CACHE_DIR`). It makes the device
  and draws on GE-Proton11-15. Its preload: 11,623 of 11,624 in the library in 2039 s.
- After the preload (051730-upstream-preloaded): **10.0-10.7 fps**, 93-100 ms at about 4,850 draws, with fastsync and
  without writetrack (upstream has none of our Wine switches). World entry: 0.2-6 fps for about 4.5 min while it
  loaded 2,653 pipelines from its library (1.4 s each, its own count). Player: longer load, a bit laggier.
- Merging it is 1,319 commits and 45 conflicted files (`watch.rs`, `host.rs`, `xmem.rs` among them). On this box it
  buys nothing writetrack does not; its guard-lock changes are the one part worth a look, given section 1's lock waits.

## 4. Your question on writecheck (022)
From `<logs>/play-playtest-20261129-231849-writecheck.report.txt`:
- `up-copy check: 9462 pieces (209501 KB) sent up again in 472 buffers; 31 of them put an older value over 9398 words the card had written frame=4147 (the last); 1161 lines name older values sent up`
- `up-copy check at rest: 470 MB of copies held for unchanged compared with title memory, 0 copies are stale (the last); 0 stale copies named`
- `up-copy check: 38 lines on copies out of place`
- The older-value lines all read "no shader was declared to write the buffer" (card value non-zero, sent 0x0).
So at rest nothing is stale: the tracking did not miss title writes. The 31 buffers are card-written words that a
copy up overwrote, which reads like the card-written-buffer side, not the tracking.

## Next here
`storebeside` and `askfirst` on writetrack + fastsync, then a look at upstream's guard locking.
