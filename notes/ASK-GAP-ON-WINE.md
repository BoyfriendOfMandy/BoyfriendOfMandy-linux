# The write-watch join gap on Wine: smaller is worse, and breaks the picture (2026-11-29)

One walk, one switch. Diag build `2314623`, GE-Proton 10-34, RTX 5060 Ti 16 GB, 1920×1080 series-s,
same save and spot as the base run, only `VICTORY_ASK_GAP_KB=512` against the default 8192. Both runs
about 4,500 draws a frame.

## What happened

| | base (gap 8 MiB) | gap 512 KiB |
|---|---|---|
| In-world frame time | steady **102.1 ms** (9.8 fps) | **129 ms to 5,942 ms**, 0.2-0.7 fps in most windows |
| Copies a frame | 50.5 ms, 42.6 MB | 51-4,104 ms, 40-197 MB (bursts) |
| Askings a frame | **337**, 76.4 ms | **490**, 105.5 ms |
| Megabytes asked a frame | 10,601 | 11,437 |
| Bytes copied (`moves`) | 21.6 ms | 28.7 ms |
| Picture | correct | **corrupted**: large flat and stale texture regions, hard-edged slabs where geometry should be |

**A 45 % rise in asks bought an 8 % rise in megabytes asked and a 38 % rise in ask time.** The cost
follows the calls, not the megabytes. So the default 8 MiB gap is not too wide; if anything it is too
narrow, and the direction to try is up, not down.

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
- **The one run still worth it** is the other direction: `VICTORY_ASK_GAP_KB=32768` (two or four asks a
  frame instead of 337), reading `watches`, `watch_ms` and `copy_ms`. If the cost is per call as this run
  says, that is worth 20-30 ms a frame at this spot.
- **`VICTORY_COPY_MODE=none` is also unusable for a walk:** with the copies skipped the title reaches no
  frame past its loading screens, so the bytes it reads back are load-bearing before login and the copy
  cost cannot be bounded by removing it. Measure it by making it cheaper (fewer calls, better
  granularity), not by switching it off.
