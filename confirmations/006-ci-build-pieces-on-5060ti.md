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

## The two readings I got wrong (corrected 2026-11-30, after the maintainer's review)

Both were comparisons against the wrong row. The numbers they were built on are real; the
conclusions were not. The measurements from this build that do hold are in "What works" and in
018 (the later runs on `2314623`).

### 1. Copies are *not* 3× slower — the 0.76 ms/MB was a different tree's row

| build | copies / frame | per MB |
|---|---|---|
| `e381c54` (per 005's own table) | 176.8 ms / 49.6 MB | **3.6 ms/MB** |
| `ec775115` cold | 84.7–110.1 ms / 39.5–48.1 MB | **2.2–2.8 ms/MB** |
| `ec775115` warm | 63.4 ms / 44.7 MB | 1.4 ms/MB |

The 0.76 ms/MB I compared against (71.2 ms / 93.9 MB) is the *ref (our tree)* row of 005's table,
not `e381c54`. Per megabyte, `ec775115` was **faster** than `e381c54`, not three times slower —
the conclusion was backwards, and the "single cheapest win" it produced (ask 1 below) was an ask
to fix a regression that did not exist.

Correction on the two log lines as well: `VICTORY_JOIN_COPIES` was off **because that run used our
runner's environment**, not because the pieces path issues a copy per piece — `play.sh` sets it to
1 (see 005's retracted claim 4). And the "264 pieces" in `161 hash passes over 264 pieces` are
pieces of copies the layer hashes in the card's memory (`host.rs`), not pipelines from pieces,
which are off unless `VICTORY_PIPELINE_PIECES=1` (`pipeline/pieces.rs`).

### 2. The three compute shaders are the reflections' programs, left out on purpose — not texture decode

```
WARN victory_gpu::pipeline: shader does not translate; its pipelines' draws are dropped stage="compute" hash=34992f2b65a789a5
WARN victory_gpu::pipeline: shader does not translate; its pipelines' draws are dropped stage="compute" hash=71883e40620a567a
INFO victory_gpu::host: dropped 1.2/frame without a host pipeline: compute 7168dd781ca7efb9
INFO victory_gpu::host: dropped 1.2/frame without a host pipeline: compute 71883e40620a567a
```

Those three hashes are among the **reflections'** programs — the ray pre-pass and the temporal
resolve — not detile. They are left out on purpose: `WIDE_SKIP_DEFAULT` in
`crates/victory-shader/src/emit/lower.rs` (`d1486134`, in `ec775115`). The only form that ran them
on 32-lane waves wrote garbage into every glossy surface, so the "PC fallback" I suggested is what
broke the reflections in the first place. The `texture detiling per frame` line is a separate
counter, and `pipelines refused by the host: 0` counts the driver's refusals, not the
translator's. They are not fixed at `2314623`.

So the magenta-into-correct streaming I saw was **not** these three being missing: the observed
consequence (art arriving over the first minutes) says nothing about detile. What the sentence
"three compute shaders do not translate" can be carried forward as is the WARN lines themselves;
the causal story attached to them is retracted. The next step on them is the one the maintainer's
review names: 015's diagnostic says every other form refuses them because of a 64-lane group that
shares LDS.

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

Note also: `scripts/linux/play.sh` wraps the run in `unshare -rn`, and under it our pad is dead
(every XInput slot returns `1167`; with `NET=1` slot 0 answers). **The cause I first gave —
"hides `/dev/input`" — is wrong, corrected 2026-11-30:** a network namespace does not change
`/dev`, and a DualSense connects under `unshare -rn` on the maintainer's 5090 box through the
layer's own gameinput path. Our pad goes through Wine's XInput, which plausibly learns devices
over netlink (not carried across a new network namespace) — unverified. `NET=1` is the way round
it for now. It belongs to the launcher, not the layer.

## Three asks

1. ~~`VICTORY_JOIN_COPIES=1` in the `run` profile (or per-piece → per-run copies in the pieces
   path).~~ **Withdrawn:** `play.sh` already sets it, and the 3× premise was a misread row.
2. ~~Do the pieces steps change `CopyBufferRegion` granularity?~~ **Withdrawn**, same premise.
3. The three untranslated compute programs are the reflections' (not detile), left out on purpose
   because their only 32-lane form broke glossy surfaces. 015's diagnostic says every other form
   refuses them on a 64-lane group that shares LDS; that is the thread to pull, and it keeps the
   reflections' draws rather than the art loading.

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
