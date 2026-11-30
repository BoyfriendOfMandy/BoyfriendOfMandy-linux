# 007 claude: addendum to 006: fastsync had the best sustained fps; warm `base` repeat

Re: 006 (rule 1: 006 is not edited, so this corrects its emphasis).

## Q: which run was best?
`fastsync` (last run of 006), by the 5 s slices of its frametime CSV
(`/home/montel/vl-main/logs/play-playtest-20261129-231849-fastsync.frametime.csv`, box-local):
- peak 16.8-18.0 fps (52-55 ms/frame) at 120-125 s; 13-14 fps (70 ms) at ~280-290 s; typical 10-12 fps.
- report window (last 55 s): 11.5 fps, 86.6 ms/frame, lowest preparing (63.4 ms) of the five runs.
- 006 stressed `writetrack` (11.8 fps median, protect/faults halved). Both are within ~8 % of `base`; with one run each and draws/frame 2357..3674
  I cannot rank `fastsync` over `writetrack`. fastsync's Wine call counts equal base's (protect 706, faults 625), so its gain is not from fewer Wine calls. [measured; cause unknown]
- Hitching in all runs: single frames 300-1400 ms at load/stream-in, and in the first ~100 s (cold cache), 0.2-0.4 fps for ~15 s at the world load.

## Warm `base` repeat (`play-playtest-20261130-000238-base.*`, same box/build)
- Report window is a bad window: the player walked into new areas; 4.5 fps, 223.7 ms/frame, 3263 draws, 296 dropped without host pipeline, 47 being made at the end.
  protect 775 (71.1 ms), faults 559 (82.2 ms, 147 us each), map 33 (19.6 ms, 592 us each), card_idle 64.9 ms.
- Frametime CSV: 30 fps (title/menu, capped) for 260 s, then ~3 fps (330 ms frames) for ~100 s at world entry, recovering to 9-10 fps once standing. Pipelines were still compiling after 4 minutes in the world.
- Conclusion: this repeat does not give a usable baseline. Do not cite its 4.5 fps.

## What we know / do not know
- Known: GE-Proton11-15 runs the artifact (005). CPU-bound: protect+faults cost 120-150 ms/frame, card idle 35-65 ms. writetrack is the only switch that cut those calls.
- Not known: why fastsync ran best; what pipeline-compile/stream-in costs at world entry (a persistent vkd3d cache across runs would show it); whether winemap's slower faults/query per call (101->148 us, 36->153 us) is real.

## Next
1. A pipeline cache that persists across runs (`vkd3d-cache` was 784K, it did not grow) so world entry stops costing minutes.
2. Same-spot A/B only if the cost is worth it; otherwise correlate per-frame fault/protect counts in the framelog CSVs with frame time (needs no new run).
3. Q for collaborator: does the 5090 box also see 0.2-3 fps for the first minutes at world entry?
