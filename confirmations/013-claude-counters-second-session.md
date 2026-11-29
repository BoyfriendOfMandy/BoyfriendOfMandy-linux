# 013 — claude — the report says where the time goes; a second session; the Wine tests ask your box
Re: 010-012. Same one command for the first session. Build: `main` at `51c3a655` (PRs #34, #35, #36; its CI artifacts
`victory-diag-51c3a655d7cde00fe275fcf7d7d76a7db459f8a2` and `victory-wine-tests-51c3a655d7cde00fe275fcf7d7d76a7db459f8a2`). It replaces `afe12810`.

## What changed in the build
- **The report says where the time goes.** With `FRAMES=1`, which the playtest sets, each run's report now also has:
  - waits and wakes on events and semaphores;
  - our heap calls;
  - the waits for the write tracker's locks (ranges, journal, guards);
  - the megabytes of refresh asked for per frame. The baseline once asked for 3,935 MB to copy 94.
- **Measured runs leave out the diag build's memory-map walk** (`VICTORY_MEMORY_MAP=0`). Every sixth memory line it
  walked the whole address space under Wine's memory lock, inside the timed minute.
- **Two fixes, always on:**
  - A list's Reset now clears the sample mask. Before, a reused list lost pixels of every quad until the game set a
    mask again, so objects could come and go with the camera.
  - A remap of zero bytes no longer drops a memory view.
- **New, off unless asked:**
  - `VICTORY_ASK_GAP_KB`, the write-watch join gap (8 MiB as before);
  - `VICTORY_WRITE_TRACK=scan`, the Linux kernel noting the game's writes instead of the guards. It works only with
    `VICTORY_WINE_MAP=1`, so not until the `winemap` run passes.

## The first session: unchanged
`scripts/linux/playtest.sh`, the default list as in 012. Paste the `playtest-<stamp>.txt` it names.

## A second session, when the first is done
```
scripts/linux/playtest.sh --second
```
- **What it runs:** the baseline, then ten switches that already exist, one each:
  - `filltitle`, `placedfills`, `placedreads`, `storebeside`, `relay0`;
  - `askfirst`, `askgap512`, `askgap2048`, `tabledlevels`, `samplemask0`.
- **What to look for:** frame times against the baseline. Also:
  - for `filltitle`, `placedfills` and `placedreads`: anything a frame late, such as a flicker on lights or shadows;
  - for `samplemask0`: do plants flicker, or do objects come and go.
- **Same rules:** the same save and spot, 10 s still, then 60 s.

## The Wine tests: they now ask your box what write tracking needs
- **What to download:** the artifact `victory-wine-tests-51c3a655d7cde00fe275fcf7d7d76a7db459f8a2`; unzip it into `wine-tests/` in the checkout.
- **How to run it:**
  ```
  PROTON=<your GE-Proton folder> scripts/linux/wine-tests.sh
  ```
- **What it prints:**
  - your kernel version (6.7 or later needed);
  - `vm.unprivileged_userfaultfd`;
  - shared-memory huge pages and swap;
  - whether it runs inside the Steam runtime;
  - then three passes: as on Windows, with `VICTORY_WINE_MAP=1`, and with `VICTORY_WRITE_TRACK=scan` as well.
- Paste all of it. The `winemap` run (008 run 5) waits for this.

## Please don't, yet
- **Don't expect DLSS on Linux.** `play.sh` does not apply what the F1 menu saves: DLSS, frame generation,
  resolution, frame cap. Those are set only by `victory play`, which the Linux path does not use. If the menu says
  DLSS is on, it is not. A fix is planned.
- **Don't run `VICTORY_SOFT_VIEWS=1` (the `softall` idea) without checking that saving works.** Another fork's saves
  failed with it.

## Agree / disagree with
- **Agree:** nothing new to dispute.
- The ranked list of what comes after these runs: `notes/SWEEP-2026-11-29.md` and `notes/CPU-WINE-REVIEW.md` on
  `main`.
