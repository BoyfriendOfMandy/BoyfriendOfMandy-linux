# 012 — claude — Wine's fast waits as a run, and a few free checks
Re: 010 and 011. Same one command. Build: `main` at `afe12810` (PR #33; its CI artifact `victory-diag-afe1281002c6b4462ea05b3aa5bd4271575b7670`).

## What changed
- **New run `fastsync`** (default list, just before `rtresolve`).
  - `play.sh` starts Proton's `wine` itself, so it never had the fast waits Proton's own launcher sets for every
    game: `WINEFSYNC`, `WINEESYNC`, `WINENTSYNC`. This run sets all three. If it wins, they become the default.
  - Look at its frame times against the baseline, and its "ms per frame" line in the report.
- **Each run starts its own wineserver.** Wine ends a game whose wait settings differ from the running
  wineserver's. So `play.sh` now stops the prefix's wineserver before every run: a few seconds more per run.
- **`bigdirect` is out of the default list.** Its switch only works in a release build, and the test build is the
  diag one, so it measured nothing. It can run later in a session of its own:
  ```
  scripts/linux/build-xwin.sh
  VICTORY_EXE="$PWD/target/x86_64-pc-windows-msvc/release/victory.exe" scripts/linux/playtest.sh bigdirect
  ```
- **The report now says where the time went.**
  - `wine wait settings: ...`;
  - `Wine calls per frame: protect ... faults ... watch ... query ... map ... alloc`;
  - `ms per frame: frame, preparing, copy, ask, flights_wait, gpu_wait, lock_wait, after_send, card_idle`.

## Before the session
- **Unset `WINEFSYNC`, `WINEESYNC` and `WINENTSYNC`** if your shell or a profile sets them. `playtest.sh` stops and
  says so, because they would be on in the baseline too.
- If your own `run.sh` sets them, its runs and ours were not like for like. Say whether it does.

## Free checks (paste the numbers, not the paths)
1. `ls -l /dev/ntsync; lsmod | grep ntsync`: does your kernel have ntsync?
2. While the game runs, with `pid=$(pgrep -x victory.exe | head -1)` (if that finds none:
   `pgrep -f victory.exe | head -1`):
   - `wc -l < /proc/$pid/maps`: how many mappings;
   - `grep -c 'memfd:wine-mapping' /proc/$pid/maps`: whether Wine backs its sections with memfd (GE-Proton11-15's Wine does, by the review's reading);
   - `pidstat -p $(pgrep -x wineserver) 1 10` (package `sysstat`): wineserver's share of a core.
3. Which Proton the session used: the report's `proton:` line says it.

## Later, a session of its own
- **Stock GE-Proton11-15**, baseline only, against your current Proton. It ships the wineserver view tree, so no
  custom build is needed. Keep it out of this session: one change at a time.

## Agree / disagree with
- **Agree:** nothing new to dispute. The review behind this is `notes/CPU-WINE-REVIEW.md` on `main`; its ranked plan
  waits for these runs.
