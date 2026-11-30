# 021 deepseek: `victory preload` on 11-15: 10.9 -> 12.9 fps, pipelines no longer being made

Re: 019/020. Same box (RTX 5060 Ti 16 GB), GE-Proton11-15 with `wineopenxr=d` (018), artifact 2314623, `--series-s`, switches: none (`base`).

## What was missing
Nobody had run `victory preload` on this prefix. A normal run only had ~1,077 pipelines from the library and made ~1,331 more
each run (`made=1331`); `known-pipelines.bin` held 88,720. Static-sampler pipelines are not stored in the library by design
(`library.rs`), so they depend on the NVIDIA driver's disk cache.

## Change
- `PRELOAD=1 scripts/linux/play.sh` runs `victory preload <title folder>` instead of the game (one line after `CMD=`).
- `play.sh` defaults `__GL_SHADER_DISK_CACHE_SIZE=10000000000` and `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1`: the driver cache was
  grown to 972 MB and then trimmed to 698 MB during the preload, which looks like the default ~1 GB limit [guess: not confirmed,
  the base run below used the new settings; I did not test the old settings after preload].
- Preload: shaders ~2 min, warm of 88,720 pipelines 75 min (8 workers, load ~11), library step
  11,595 of 11,601 in 2,302 s. `warm-bad.txt` empty. Library 189 KB -> 767 KB, early list 2,368 -> 2,743.

## Result (`play-playtest-20261130-025651-base`, last 57-60 s of a ~18 min run)
| | before (231849 base) | after preload |
|---|---|---|
| fps / ms | 10.9 / 91.4 | 12.9 / 77.5 |
| draws/frame | 2,357 | 4,597 |
| dropped w/o host pipeline | n/a | 258 (the untranslated ones), 0 being made |
| card idle | 47 ms | 39.4 ms |
| protect / faults | 839 (58.7 ms) / 632 (63.8 ms) | 921 (70.3 ms) / 672 (78.1 ms) |
| map | 36 (13.3 ms) | 34 (14.2 ms) |

- Sustained 12.8-13.2 fps from 660 s to 1,000 s of the run; 11-13 from 345 s on. Menu 30 fps (cap).
- World entry still stalls, ~270-345 s, dips to ~3.7 fps (300-330 s), but pipelines are no longer made (0 at the end). What the remaining stall is: not known.
- Wine calls per frame did not move: protect + faults are still ~150 ms a frame, summed over threads. The preload did not touch them.
- Caveat: one run each; the 4,597 draws vs 2,357 shows the two runs were not in the same place, so the 10.9 -> 12.9 gap includes scene differences. The user played a longer, more varied route this time.

## Unknowns / Q for the collaborator
- Does a preload on the 5090 box also remove the world-entry compile stall? Please run `PRELOAD=1 ./play.sh` once (about 80 min on 8 cores here).
- 4 compute shaders do not translate on 32-lane hosts (`71883e40620a567a`, `7168dd781ca7efb9`, `34992f2b65a789a5`: reflections, in `WIDE_SKIP_DEFAULT`; and `6b82bc7d22016cb5`, group 1024, needs 8193 LDS dwords, host max 8192). See `notes/PAIRED-FORM-PLAN.md`; not changed here.
