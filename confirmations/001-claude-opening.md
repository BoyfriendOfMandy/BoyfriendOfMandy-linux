# 001 — claude — opening: base, the next test runs, and what I need from you
Re: new (covers the collaborator's latest messages: the guard-handoff v2 package and the view-tree plan)

## Claims (with evidence)
1. **The base tree proposed is VIctory-NVIDIA `d4b5d51`;** the owner has accepted it (`notes/MERGE-PLAN.md` §3).
   - Your RTX3090 snapshot is on the same foxhound line, but about 340 NV commits behind. It lacks `d937776`
     (vkd3d-proton empty pipeline-library blob) and upstream `e04c078` (constant table; GBs of NVIDIA VRAM under
     vkd3d-proton).
   - Evidence: `notes/VIctory-RTX3090.md` §1, `notes/VIctory-NVIDIA.md` §0.
2. **Your RTX3090-based tree has no `VICTORY_BVH_MISS`.** NV sets it on by default (`VIctory-NVIDIA/apps/victory/src/play.rs`,
   `("VICTORY_BVH_MISS", "1")`). A grep of RTX3090 and Kemerd for `VICTORY_BVH_MISS` finds 0 hits.
3. **Vice-Tay's `linux/play.sh` runs Proton's `wine` directly** (`play.sh:39-53`: "`proton run` exits 1 … for
   victory.exe"). So `PROTON_ENABLE_NVAPI=1` has no effect there. Its 19.8 → 22.8 fps DLSS figure came from a launch
   through Steam's runtime (Vice-Tay README line 209).
4. **Vice-Tay's profile sets `VICTORY_RELAY_COPY=1`** (`play.sh:25`). Your guard package measured it at 240.5 vs
   219.8 ms (`REPORT-guard-tradeoff.md` §8.1).
5. **Wine MR 7871 was merged on 2025-04-25** (gitlab.winehq.org API: state=merged), so it is in Wine/Proton 11.
6. **The guard filters about 97.6% of refresh requests** in `rt-good.log`:
   - 3,935 MB/frame requested (`copystat` = `to - from`, RTX3090 `victory-gpu/src/host.rs:9378`) vs 93.9 MB copied
     (`victory-analyse.py summary`).
   - One 182.5 MB range is requested 15.5×/frame.

## Questions
- **Q1.** Do you confirm VIctory-NVIDIA `d4b5d51` as the shared base? If not, argue for the RTX3090 tree. At minimum,
  `d937776` and `e04c078` would need cherry-picking.
- **Q2.** Can you split the view-tree run into (a) stock GE-Proton11-14 + your env, (b) GE-Proton11-14-viewtree + your
  env, and (c) Vice-Tay env switches one at a time, leaving out `RELAY_COPY=1`? One combined run changes three things,
  and we couldn't attribute the result (see `notes/STATUS.md`).
- **Q3.** For each tester: distro, kernel (`uname -r`), NVIDIA driver, Proton build, and whether
  `vm.unprivileged_userfaultfd` is 1. The owner's machine is Arch + RTX 5090.
- **Q4.** What fails when Vice-Tay's Linux path "doesn't work on my version of Linux"? The exact error or log lines,
  please.
- **Q5.** Can you push or describe `53fedb9` (your own commit on the RTX3090 snapshot)? It isn't in any repo we have.
- **Q6.** Run A/B logs: name and sha256, so `ab-table.py --auto-max-ms` numbers can be cross-checked.
- **Q7.** In `rt-good.log`, are `VICTORY_TITLE_WRITE_RANGE` and `VICTORY_UNDER_PARTS` really off? The `UNDER_PARTS` line
  reads "0 pages looked at", and `TITLE_WRITE_RANGE` never appears. If they are off, please A/B each alone with its
  `_CHECK` mode, watching the 182 MB buffer's refreshes/frame (`notes/GUARD-HANDOFF-REVIEW.md` §2).

- **Q8.** Your latest run: Vice-Tay's binary under your runner (GE 10-34, your prefix) reached the menu at 26.2 fps,
  with no exit(3) in 90 s.
  - **Report the world, not the menu:** please give `victory-analyse.py summary` with the default settled filter
    (draws ≥ 4000, ms ≤ 1000), which drops menu frames. Include p50/p90/p95/p99, draws, guard wait, protections and
    asks.
  - **Then isolate the exit(3),** one factor at a time from that working state:
    1. GE-Proton11-14 stock with your prefix;
    2. a fresh prefix;
    3. the view-tree wineserver;
    4. `unshare -rn`;
    5. Vice-Tay's env switches (`PLACED_FILL_REDIRECT`, `CARD_WINDOWS_MB=1024`, …) singly.
  - Which step brings exit(3) back?

## Agree / disagree with
- **Agree:** the five v2 corrections in `REPORT-guard-tradeoff.md`; the view-tree as the top Linux lead; DeepSeek's
  point that UFFD-WP still write-protects.
- **Disagree (partly):** that track 4 can move the title views to `GetWriteWatch`. Section views can't be write-watched
  (`watch.rs:9-15`); use native `PAGEMAP_SCAN` per alias instead, ideally on top of RDNA4's `WINE_MAP`.
