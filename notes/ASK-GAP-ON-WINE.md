# The write-watch join gap on Wine: measured at three sizes, the default wins (2026-11-29)

Two walks, one switch each. Diag build `2314623`, GE-Proton 10-34, RTX 5060 Ti 16 GB, 1920×1080
series-s, same save and spot as the base run (`f6aecbd`'s report: 102.1 ms a frame, 9.8 fps, 4,509 draws,
askings 337 / 76.4 ms, copies 50.5 ms / 42.6 MB), only `VICTORY_ASK_GAP_KB` against the default 8192.

## Downward: 512 KiB loses on frames and picture

| | base (gap 8 MiB) | gap 512 KiB |
|---|---|---|
| In-world frame time | steady **102.1 ms** (9.8 fps) | **129 ms to 5,942 ms**, 0.2-0.7 fps in most windows |
| Copies a frame | 50.5 ms, 42.6 MB | 51-4,104 ms, 40-197 MB (bursts) |
| Askings a frame | **337**, 76.4 ms | **490**, 105.5 ms |
| Megabytes asked a frame | 10,601 | 11,437 |
| Bytes copied (`moves`) | 21.6 ms | 28.7 ms |
| Picture | correct | **corrupted**: large flat and stale texture regions, hard-edged slabs where geometry should be |

**A 45 % rise in asks bought an 8 % rise in megabytes asked and a 38 % rise in ask time.** The cost
follows the calls, not the megabytes — true of this end of the range, and the reason the other end was
tried next (it loses differently: more megabytes asked, not more calls).

The seconds-long frames are not in the copying: one 4,081.9 ms frame spent 76.8 ms in copies. They are in
the lists' steps, where the askings live — single asks taking tens to hundreds of milliseconds.

## Why splitting the join is wrong here, from source

`kernel_written` (`crates/victory-gpu/src/watch.rs:472-518`) asks with `WRITE_WATCH_FLAG_RESET`: the call
hands back the pages written in the range **and clears them**. The join (`ahead_gap`,
`crates/victory-gpu/src/watch.rs:528-560`) exists so that one asking covers all of a submission's ranges
(`VICTORY_ASK_ONCE`, on), and the layer's bookkeeping is built around that one answer. With the gap cut to
512 KiB the same submission asks many times over many small ranges: each call takes Wine's
`virtual_mutex` and walks its regions (`CPU-WINE-REVIEW.md` §1.2: `PAGEMAP_SCAN`, 256 regions a call), and
anything the reset takes out of a range that the layer then does not copy is simply lost.

The corrupted picture is the second way to find that out. Whatever the exact miss is, a gap below the
spread of one submission's ranges is not a safe setting on this Wine.

## What to do

- **Leave `VICTORY_ASK_GAP_KB` at 8192.** Do not make it a launcher default at 512 or 2048.
- **Do not run `askgap512` or `askgap2048`** from `scripts/linux/playtest.sh:65-66` again; they are
  measured now, and they lose on both frames and picture.
- **The one run still worth it** was the other direction, `VICTORY_ASK_GAP_KB=32768`, and it loses too:
  measured, see below. The gap is closed as a lever at both ends.
- **`VICTORY_COPY_MODE=none` is also unusable for a walk:** with the copies skipped the title reaches no
  frame past its loading screens, so the bytes it reads back are load-bearing before login and the copy
  cost cannot be bounded by removing it. Measure it by making it cheaper (fewer calls, better
  granularity), not by switching it off.

## Upward too: 32 MiB makes the typical frame faster and wrecks the tail (run `20261129-1902-askgap32k`)

Same build, same save, `VICTORY_ASK_GAP_KB=32768`:

| | base 8192 | gap 32768 |
|---|---|---|
| frame lines, p50 | 98.0 ms | **55.5 ms** |
| p90 | 263.6 ms | **1,359 ms** |
| frames over 500 ms | 15 of 198 | **28 of 153** |
| median of the last 60 (the report's figure) | 102.1 ms, 9.8 fps | 291.1 ms, **3.5 fps** |
| askings a frame | 212 over 1,123 MB, 24.9 ms | **176 over 2,872 MB, 12.8 ms**, 235 refused |
| refreshed pages a frame | 10,282 in 42 flushes | **5,979 in 35 flushes** |
| copies | steady 50.5 ms / 42.6 MB | 34-2,056 ms / 33-79 MB, bursting |
| one bad frame | — | 4,330.2 ms: 2,820.6 ms on the GPU, 2,914.1 ms copying back 0.4 MB |

What the person at the keyboard said, unprompted: **textures loaded worse than the 10 fps build and took
much longer to finish** while standing still. The last 60 frames of the run are exactly that stall.

The counter line that explains it: **the megabytes asked a frame went 1,123 → 2,872 (+156 %) while the
askings fell 212 → 176.** The wider union asks about the holes between a submission's ranges, and under
Wine that walk is not free even though the call's own time looks small (24.9 → 12.8 ms). Where the union
crosses memory that is not one watchable reservation the call is refused (235 refusals against 214) and
`ask_run` (`crates/victory-gpu/src/watch.rs:1006-1020`) halves the run and retries, so the answer comes
back split; the refresh then knows **40 % fewer written pages a frame**, and regions it no longer knows are
dirty stay stale — the slow-filling texture state. The wide answer also serialises: the 4.3 s frame spent
2.8 s on the GPU and 2.9 s copying back 0.4 MB, one coarse answer holding the pipeline behind it.

## Verdict

8 MiB is a local optimum, measured at both ends: down costs calls and loses writes, up costs megabytes
asked and the tail. **Leave `VICTORY_ASK_GAP_KB` at 8192**, and take `askgap512`, `askgap2048` and any
`askgap32k` out of `scripts/linux/playtest.sh`'s table — the knob has three sizes measured and the default
wins at the level the walk feels.

Where the tail comes from is now the question, not the gap: 28 frames of 153 over 500 ms. `CPU-WINE-REVIEW.md`
P4's copy and fill switches (`VICTORY_FILL_TITLE=1`, `VICTORY_PLACED_FILLS=1`) are the next runs, and each
should be judged on p90 and on how the textures finish, not on the median alone.
