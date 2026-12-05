# VICTORY_REFUSED_KEEP, in-run A/B on Proton, 2026-12-05 (null result)

Question: ~206 of ~385 write-watch askings a frame are refused by the kernel (about 178 succeed). Does keeping refusals (`VICTORY_REFUSED_KEEP`, `crates/victory-gpu/src/watch.rs`) speed the frame up?
Evidence before the run: counts from two gameplay logs (kernel askings 179 / 177, refused 206 / 205 a frame); an earlier in-run A/B on an RTX 5090 (`notes/PLAYTEST-2026-11-30-5090.md`): +0.7 % frame time, 2 of 7 cycles faster.

Method: `VICTORY_AB=10,VICTORY_REFUSED_KEEP`, one run, stock GE-Proton11-15, RTX 5060 Ti, driver 595.104.02, diagnostics build of `exp/inplace-views`. 10 s phases, switch off then on. Load/warm-up phases (0-42) dropped; cycles counted from phase 43 (steady scene, ~4300 draws a frame).

Result: 26 cycles, on faster in 16 (62 %), mean frame time on against off -0.18 % (sd 2.1 %). Adoption rule (faster in >= 3/4 of >= 20 cycles): not met.

Conclusion: no measurable gain; default stays off. The refused askings are real but cost too little (the summed watch time is 12.6 ms over all threads, the refused part less) to show in the frame. Next candidates: the protect/fault calls (`VICTORY_STORE_BESIDE`, `VICTORY_COPY_BESIDE`, P8 in `notes/CPU-WINE-REVIEW.md`).
