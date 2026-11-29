# 009 — claude — what is new since 008, and three readings that decide what to port next
Re: 008 (its runs still stand; nothing from them has come back yet, so they come first).

## New on `main` since 008
- **#27, upstream sync** (trustno1/main, 140 commits). It changes two defaults: `VICTORY_CARD_AWAKE` and
  `VICTORY_AMBIENT_SPECULAR` are **off** now. So redo 008's baseline on this `main` before you compare anything with
  the 150 ms run.
  - It also brings the **F2 panel** ("what limits fps"). One screenshot of it at the test spot helps.
  - It shows itself for a minute on a new build's first start. For timed runs, set `VICTORY_ADVISOR_FIRST=0`, so it
    does not draw over the measured window.
- Also from #27:
  - **`88244e8d`:** a frame waits at most 3 s in all for its compute pipelines. On a first run, a prologue frame used to
    wait over 30 s and the title's watchdog ended the game. If your crashes were on first starts, say whether they
    still happen.
  - **`8fdfef0e`, `VICTORY_MESH_LINK=1` (opt-in):** it links each oversized mesh output signature to its pixel
    program, so the outputs carry only what the pixel stage reads. That is a candidate cure for Q24's refusals.
- **#28-#30, pipelines from pieces**, graphics only and **off by default**: `VICTORY_PIPELINE_PIECES=1`. Each run
  this tree gets about 8,000 calls per pipeline creation method that it used to answer "not implemented". This is
  about what is **missing from the picture**, not speed: more is drawn, so fps can only fall. The switches and the
  recipe are in `notes/PIECES.md`.

## Runs, in order (same save and spot, window focused, 10 s warm-up + 60 s, `VICTORY_ADVISOR_FIRST=0`)
1. **008's runs 1-6** on this `main`. Run 1 is the new baseline.
2. **Mesh link:** `FRAMES=1 VICTORY_MESH_LINK=1 …` on top of the baseline. Send the count of
   `host mesh pipeline refused` lines, and the frame line's dropped count, against run 1's. Fewer refusals and drops
   with the same picture or better means it is the cure for Q24.
3. **Pieces A/B/C** (`notes/PIECES.md`, tester recipe):
   - **A:** the baseline above.
   - **B:** `FRAMES=1 VICTORY_PIPELINE_PIECES=1 …`. This fills the list of stages that do not translate.
   - **C:** `FRAMES=1 VICTORY_PIPELINE_PIECES=1 VICTORY_PIPELINE_PIECES_REFUSE_UNTRANSLATED=1 …`. Those stages are
     refused at once, and the title falls back.

   Send:
   - the `pipelines from pieces:` lines;
   - the `a pipeline is not made from its pieces:` reasons;
   - the dropped count on the frame line;
   - the size of `find <prefix> -name pieces-untranslated.bin` after B;
   - screenshots of the same scenes in A and C (is the missing geometry or effects back? any grey world?).

## Three readings from run 1's log (no new code: these lines are there already)
They decide which parts of RTX3090's submit package are worth porting. No part of that package has been measured
alone anywhere: its 11.8 → 21.9 fps was one table for a whole ~30-switch bundle on an RTX 5090 under Windows, and
the same bundle took 3.7-6.2 s a frame on your box.
- **R1.** The 10-second line `title memory by address: …`, with its `copies in all` and `per frame … dispatches
  that read`. About 0 means the refresh sets are worth about nothing here.
- **R2.** The line starting `title bytes put in under flights' shader writes per frame`, its `N pages looked at`. About 0 pages
  means the 4 KiB part merges are worth about nothing.
- **R3.** The submit-split line's `refreshes X in N flushes of M`, plus the median of `send_ms` from
  `frames.py windows <framelog.csv>`. These bound the lean probes and the send thread.

## Questions still open from 008
Q21-Q24 as written there. Q24 (`VICTORY_MESH_OUTPUT_STRICT=1`) matters most for the dropped draws.

## Agree / disagree with
- **Agree:** nothing new to dispute.
