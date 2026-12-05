# Wine vprot-range patch (VirtualQuery summary): findings, 2026-12-05

Patch: `scripts/linux/wine/ntdll-vprot-range.patch.txt` (same as hederbrian's docs/wine-vprot-range). Runner: GE-Proton11-15, driver 595.104.02, i5-10400 / RTX 5060 Ti 16 GB.

## Correctness (standalone, no game)
`vqtest-compare.sh`: 4 seeds x 3000 random map/protect/decommit steps, stock vs patched ntdll.so. Dumps identical, result identical.

## Speed (standalone)
Per VirtualQuery call on a 24 GB sparse reservation: stock 244 / 248 / 510 us (reserved / placeholder / base-only), patched ~1.0 us. One page per 64 MB: 1.60 vs 0.84 us.
In-game upper bound for the saving: 88 queries/frame = 9.8 ms (earlier log); a later stock run showed 55 queries/frame = 5.5 ms.

## In-game: one bad run, not reproduced
- Patched run 1: intro cutscenes showed colour chaos / ghosting / datamoshing for a while, then rendering looked normal. Early gameplay 7 fps (same as stock warm-up).
- Stock intro-only run: clean (only the usual missing assets from slow loading).
- Patched intro-only run, second attempt: clean, fps slightly higher in cutscenes.
- Logs of stock vs patched: same WARN kinds and counts (~250), 0 ERROR, no distinguishing line.
A later run on the STOCK runner (an A/B run, same exe) also showed the colour chaos / datamoshing in the intro and load, so the corruption is not specific to the patched runner.
So the corruption was seen once on the patched runner and not seen in the next patched run. Not attributable to the patch from this data (n=1 bad, 1 good, 1 stock good). The 3+3 gameplay comparison was not run.

## Code review
Only writers of the page-protection table in this tree are set_page_vprot, set_page_vprot_bits, set_page_vprot_exec_write_protect; all call update_vprot_summary. The reader (get_vprot_range_size via get_committed_size) runs under virtual_mutex. No race found by reading. A summary-update bug in a pattern the random test misses remains possible.

## Status
Patch stays opt-in (a separate runner dir); stock runner remains the default. Not adopted. Open: repeat patched intro runs to see whether the corruption recurs; 3+3 cell comparison if it does not.
