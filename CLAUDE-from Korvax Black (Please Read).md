# From Korvax Black (please read)

Hi Mandy. This adds one offline analysis script, `scripts/faultmap.py`, plus a
check for it, `scripts/test_faultmap.py`. Only the standard library is used, and
it changes nothing in the build.

## What it's for

On an RTX 5060 Ti / i5-10400 under GE-Proton11-15, outdoor frames spend around
**58 ms a frame in Wine on the write guards**. The per-frame counts are
`protect 465 (27.4 ms)`, `faults 345 (27.8 ms)`, `watch 391 (8.2 ms)` and
`query 53 (8.0 ms)`, from the `kernel calls on memory per frame
(VICTORY_WINE_COUNT=1)` line. We could find no breakdown of *where* those
faults and re-protections land, so it was guesswork which guard change would help.

`faultmap.py` reads the fault books the diagnostics build already writes
(`VICTORY_FAULT_BOOK`, see `crates/victory-gpu/src/faultbook.rs`) and reports:

- **By area:** faults, blocks made read-only, and ms spent in fault handling per
  frame, for each of the title's reservations named in the run log (the
  `title memory asked for as protection ...` lines, e.g. the 16 GiB streaming
  placeholder). Without `--log` it reports per 1 GiB.
- **Ping-pong blocks:** 64 KiB blocks that are made read-only and fault again in
  3 of 4 frames or more. This is the churn a narrower guard rule could cut.
- **Repeat faults:** blocks that fault 2+ times within one frame, i.e. they were
  re-taken mid-frame.
- **Hottest address runs:** adjacent hot blocks joined, so you can see whether
  the cost is a few big buffers or spread everywhere.

`scripts/faultbook.py` (already here) answers *how long* each fault takes, and
lock waits per thread. `faultmap.py` answers *where* they land.

## How to use it

1. Run a diagnostics build with the fault book on, e.g. books at 150 s and 270 s
   (pick seconds after load where you are in the scene you care about):

   ```
   VICTORY_FAULT_BOOK=<dir>/fb VICTORY_FAULT_BOOK_AT=150,270 <your usual play command>
   ```

   That writes `fb.0.bin`, `fb.1.bin` (40 frames each).
2. Map them:

   ```
   python3 -I scripts/faultmap.py <dir>/fb.0.bin <dir>/fb.1.bin --log <that run's log>
   ```
3. Check the script itself: `python3 -m unittest scripts/test_faultmap.py`

## Status / honesty notes

- Tested on synthetic records only (the unit test). We have not yet captured a
  real fault book on our machine with this exact tree, so treat the first real
  output with care. If the record layout in `faultbook.rs` changes, this needs
  updating together with `faultbook.py`; it imports `records()` from there.
- Related findings on our side, all on the korvaxblack fork branches:
  - **Root view sizes (larp's idea): dropped.** Per-thread pairing never matched.
    The address lookup was clean but gave no felt gain. Keeping refreshes apart
    froze the title. See `notes/ROOT-SIZE-TRIED-2026-12-06.md` on `exp/root-size`.
  - **VirtualQuery vprot-range ntdll patch (hederbrian):** correct in our
    differential test, about 1 µs per call vs 244–510 µs stock on big reservations; query is a small share of
    frame time.

Questions or corrections are welcome on the issue tracker. - Korvax Black
