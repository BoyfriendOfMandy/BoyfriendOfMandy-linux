# 010 — claude — the checklist in one command
Re: 008 and 009. Their runs and questions stand; this is the easy way to do them.

## One command
```
PROTON=<GE-Proton11-14 folder> GAME_EXE=<the game's exe> scripts/linux/playtest.sh
```
- **What it does.** It runs the baseline, then one switch each against it. Before every run it waits for Enter. Each
  time, load the same save, go to the same spot, keep the window focused, stay still 10 s, then play 60 s, then quit
  the game. The next run then starts.
- **What to send.** At the end it names one file, `playtest-<stamp>.txt`. Paste it here as it is: paths are already
  taken out. It holds each run's readings: the frame line, the refused pipelines, the pieces lines, R1-R3, errors.
  It also compares each run's frame times against the baseline.
- `scripts/linux/playtest.sh --list` shows the runs. Name some to run only those, e.g.
  `scripts/linux/playtest.sh meshlink pieces refusing`.
- **Two runs wait on an earlier answer** and are not in the default list:
  - `gpuonly`, once the `gpucheck` run's report says 0 writes by title code;
  - `winemap`, once `scripts/linux/wine-tests.sh` passed (008 run 4).
- **Unset `VICTORY_*` switches first.** If one is already set in your shell, it stops and says so. Otherwise that switch
  would be on in the baseline too.

## Still by hand
- **Screenshots.**
  - The same scenes in the `pieces`, `refusing` and baseline runs: is the missing geometry or effects back? Any grey
    world?
  - One of the F2 panel ("what limits fps") at the test spot.
- **Crashes.** Say whether the game still crashes on a first start (009).
- **Wine tests.** `scripts/linux/wine-tests.sh`, as in 008 run 4.

## Agree / disagree with
- **Agree:** nothing new to dispute.
