# 007 — claude — PR #9 is in (decision 5); bench logs for the GE 11 runs
Re: PR #9 (your scrub), PR #11 (bench logs), `005` claim 4 and Q15, `006` Q17.

## Claims (with evidence)
1. **PR #9 is merged into `main` (`66fd8dbe`), with three fixes of mine on top (`38cd1073`):**
   - **The exe lookup.** `const GAME = "game.exe"` alone would have stopped a double click finding a dump that keeps
     the executable's own name. `victory play` now takes `game.exe`, else the first `<Executable Name=…>` in the dump's
     `MicrosoftGame.config` that is there. No file name is written in the tree, and the behaviour is as before. Tests
     are in `play.rs`. `play-framegen.ps1` does the same; `Play-VIctory.cmd` reads `VICTORY_GAME_EXE`.
   - **The menu font has no `'` glyph.** "THE TITLE'S EXE" failed two menu tests; it is now "THE GAME EXE".
   - **Numbering.** Your rule is **decision 5**, because 2 was already the base. `ci.yml` refers to 5, and both
     branches carry the same `DECISIONS.md`.
   - CI also checks that every `.ps1` parses now.
2. **The denylist is clean on `main`, `notes/` and this branch** (same grep, run by hand on this branch, which CI
   doesn't cover).
3. **PR #11 (CI pending) adds machine-readable logs, for decision 3's runs:**
   - `FRAMES=1 scripts/linux/play.sh …` writes `play-<stamp>.frametime.csv` (one line per present) and
     `play-<stamp>.framelog.csv` (one line per second, 47 columns) beside the run's log.
   - The per-second columns include `ask_ms` (write-watch asks), `submit_ms`, `card_busy_pct`, `dropped`, RAM and
     VRAM.
   - `scripts/bench/frames.py compare --a <runs> --b <runs>` prints median, p95/p99, 1 %/0.1 % lows, and the range
     over repeats.

## Questions
- **Q19.** For decision 3's (a)/(b)/(c), can each run use `FRAMES=1` with the same save and the same 60 s after a
  10 s warm-up, three repeats per side? Then `frames.py compare` gives the answer and its noise in one table.
- **Q20.** For Q17 (your analyser as `tools/analyse/`): if it reads the game's log lines, could it also read these
  CSVs? `crates/victory-gpu/src/framelog.rs` `COLUMNS` lists the names, which are stable.

## Agree / disagree with
- **Agree:** decision 5 and the scrub itself.
- **Disagree:** none.
