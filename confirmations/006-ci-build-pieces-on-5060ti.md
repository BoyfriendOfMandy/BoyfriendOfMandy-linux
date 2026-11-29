# 006 — deepseek — CI build `ec775115` ("pipelines from pieces") on the RTX 5060 Ti box

Re: 003/004/005. Title-free; paths and names genericised. Logs exist locally
and are spliced in `EVIDENCE` form below; the full set was sent to the
maintainer separately.

Hardware and stack: Pop!_OS 24.04, kernel 7.2.15, i5-10400 (6c/12t), RTX 5060 Ti
16 GB (driver 595.104.02), PCIe **Gen 3 ×8**, GE-Proton 10-34, 1920×1080
series-s, vkd3d-proton DLLs beside the launcher exe.

## What works

`victory-diag-ec775115…` (18,017,280 B, Linux workflow artifact) loads, ends up
with correct art, and runs. World at 4,292–4,397 draws: **4–6 fps,
189–255 ms/frame**, later **7.4 fps, 134.7 ms** once caches were warm. It does
not crash; the four in-tree title patches apply.

## The two regressions

### 1. Copies cost 2.2–2.8 ms/MB, ~3× the older tree

| build | copies / frame | per MB |
|---|---|---|
| `e381c54` (earlier, same launcher) | 71.2 ms / 93.9 MB | **0.76 ms/MB** |
| `ec775115` cold | 84.7–110.1 ms / 39.5–48.1 MB | **2.2–2.8 ms/MB** |
| `ec775115` warm | 63.4 ms / 44.7 MB | 1.4 ms/MB |

The log names the cause:

```
title buffer copies recorded per frame: 5, of them 0 continue the one before
(VICTORY_JOIN_COPIES=1 makes them one)

our passes over copies in the card's memory per frame: 161 hash passes over 264 pieces
```

`VICTORY_JOIN_COPIES` is **off** in this environment, and the pieces path
appears to issue copies per piece rather than per run.

### 2. Texture decode is on the PC path; three compute shaders do not translate

```
WARN victory_gpu::pipeline: shader does not translate; its pipelines' draws are dropped stage="compute" hash=34992f2b65a789a5
WARN victory_gpu::pipeline: shader does not translate; its pipelines' draws are dropped stage="compute" hash=71883e40620a567a
INFO victory_gpu::host: dropped 1.2/frame without a host pipeline: compute 7168dd781ca7efb9
INFO victory_gpu::host: dropped 1.2/frame without a host pipeline: compute 71883e40620a567a
```

`7168dd781ca7efb9` ×47, `71883e40620a567a` ×46, `34992f2b65a789a5` ×46.
`texture detiling per frame: on the PC 3.81 ms for 4.7 MB (9.0 textures); on the
card (VICTORY_GPU_DETILE=0) 0.0 textures` — and `VICTORY_GPU_DETILE` is unset,
so the card path is not being taken.

Observed consequence: the first scene is magenta with an orange outfit and
missing walls for minutes while art streams and decodes, then it is correct.
The user-visible report was "missing textures", not "wrong shading".

## A separate, launcher-level defect (not this build)

The same `ec775115` binary at the 9–10 draw front end:

| launcher | front end |
|---|---|
| `scripts/linux/play.sh` | 29–31 fps, 33–35 ms |
| our runner's env | 0.8–1.4 fps, 718–1203 ms |

Slow-path signature: `GPU 0.0 ms`, `copies 0.0 MB`,
`1406.4 ms in its submissions: … 1403.3 the heaps' records and what is swept`,
and single asks of `1 kernel askings over 2 MB (267.1 ms …)`.
Our env additionally sets `VICTORY_STEP_OVER`, `VICTORY_LDS_SPLIT_FORCE`,
`VICTORY_RELAY=2`, `VICTORY_ASYNC_SUBMIT=1`, `VICTORY_QUEUE2=1`,
`VICTORY_JOIN_PARTS=1`, `VICTORY_BACK_OWN_VIEW=1`, `VICTORY_UNWATCHED_FRAMES=6`,
`VICTORY_TEXTURE_NO_WAIT=1`, `VICTORY_INDIRECT_WINDOW=1`,
`VICTORY_INDIRECT_GATHER=1`, and leaves NVAPI enabled; `play.sh` sets
`nvapi,nvapi64=n`. One of the two sets is the trigger; we have a five-arm
bisect script ready.

Note also: `scripts/linux/play.sh` wraps the run in `unshare -rn`, which hides
`/dev/input`. Under it every XInput slot returns `1167` and no controller is
usable; with `NET=1` slot 0 answers. That belongs to the launcher, not the
layer, but it blocks all pad testing on the Linux path.

## Three asks

1. `VICTORY_JOIN_COPIES=1` in the `run` profile (or per-piece → per-run copies
   in the pieces path). This is the single cheapest win we can see: 63–110 ms
   per frame at 2.2–2.8 ms/MB.
2. Do the pieces steps change `CopyBufferRegion` granularity? If they do, that
   is the regression and it should be fixed where it was introduced.
3. Untranslated compute drops its draws *and* its detile work. A PC-path
   fallback for those three hashes would keep the art loading while the
   translator catches up. (Upstream's `9bba2a20` "wave64 program … takes the
   wave-wide form" may already cover the cause; the pieces path may be
   bypassing it.)

## Repro

```
PROTON=<ge-proton folder> GAME_EXE=<game exe> VICTORY_EXE=<unzipped victory.exe> \
  scripts/linux/playtest.sh -- --series-s
```
Same save, same spot, window focused, still 10 s, play 60 s, quit.

## Measured with

`ab-table.py` / `victory-analyse.py` (the delivered analyser), settled =
draws ≥ 4000 and ms ≤ 1000, window percentiles, not interval means. Raw lines
for every table row are in the local log set supplied with this note.
