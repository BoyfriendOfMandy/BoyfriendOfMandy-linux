# ReVIctory — deep-dive notes

Clone: `/home/user/repos/ReVIctory` (github.com/ReTerryDavis/ReVIctory), HEAD `2a9cb3f4` (2026-11-28 17:54 -0600),
398 commits. Read-only review: nothing was built or run. Merge simulations ran in a scratch mirror
(`git merge-tree`), never in the clone. Scope, per the user: ReVIctory is AMD + Windows, so it is read as a source
of **vendor-neutral** optimizations for NVIDIA RTX 30/40/50 under Proton. AMD-only and Windows-only items get one
line each.

## 0. TL;DR

**FSR, frame generation and "rendered vs displayed" (asked first):**

- **(a) The default launcher turns on no FSR and no frame generation.**
  - `scripts\play.ps1` with no flags sets `-Fast -Stream -SoftPages` and a 30 fps cap (`play.ps1:154-158`, `:163-175`,
    `:193-216`). It sets `VICTORY_FSR_4K` only with `-Fsr3`/`-Fsr4K` (`:183-187`), and `VICTORY_FSR_FRAMEGEN` only
    with `-FrameGen`, which requires one of those (`:188-191`).
  - The upscaler is then **the title's own**. The layer reports a 3840x2160 display (`crates/victory-gpu/src/dxgi.rs:231-247`).
    The title's Series X upscaler renders at a fixed 2/3 of that, 2560x1440 (`docs/title-patch-candidates.md:179-191`:
    `+0x28f1e70` sets scale 2/3; nothing changes it per frame) [code-verified for the 4K mode; docs-only for the title's 2/3].
  - **Caveat:** a launch without `VICTORY_FSR_4K` still uses the FSR profile the F1 menu saved last in
    `%LOCALAPPDATA%\revictory\overlay.txt` (`apps/victory/src/run.rs:104-110`, `fsr_4k.rs:30-35`).
    `play.ps1` points `VICTORY_FIDELITYFX_DIR` at the bundled DLLs by itself (`play.ps1:245-250`), so a saved
    choice takes effect silently. Frame generation is the same: `fsr_framegen=1` saved in the menu turns it on
    (`crates/victory-gpu/src/framegen.rs:353-370`).
  - One user session did run with a saved FSR profile: "the saved FSR profile (4K output) added 2.1 GB"
    (`docs/xbox-api-notes.md:544`, run `play-20261127-233336`). The logs of the README runs are not in the repo, so
    whether FSR was on in them **cannot be settled from the tree**.
- **(b) Every fps figure in the repo is the rendered (title) rate, not the displayed rate.**
  - The log's meter counts one frame per call of the host swap chain's `Present` (`host.rs:11485-11494`,
    `Meter::record_present` `:10721-10760`). FFX frame generation makes its frames inside its own swap chain, so
    they are never counted.
  - Only the F3 HUD's big number switches to presented frames, and only while frames are being generated, with
    "real N" below (`overlay/ui.rs:246-256`).
  - Frame generation did not exist before `9f3db076` (11-27 23:13). So `docs/findings.md` (7900 XTX, 11-23..25),
    the first table of `docs/ray-tracing-cost.md` (runs 11-27 17:53-18:31, uncapped) and every in-game number in
    commit messages before that date are rendered by construction.
  - `docs/card-time.md` gives card milliseconds from offline replays, not fps. Frame generation does not apply.
  - The README's "25-30 fps capped at 30" (written 11-28 04:08, `228f15f7`) matches the log runs
    `041402`/`041610` cited in `caaa1354` (27.8 / 29.0 fps median). Those are meter numbers, so rendered.
- **(c) The 2560x1440 → 3840x2160 is the title's own upscaler** (or FSR 3.1 Quality, if a profile was saved; FSR
  Quality has the same 2560x1440 input, `fsr_4k.rs` and `README.md` FSR table). Both give the same internal
  resolution, so **FSR Quality would not inflate the rendered fps**; FSR Balanced/Performance would. The other forks'
  headline numbers render far fewer pixels:
  - NV RTX 5080: 1440p DLSS Performance = 1280x720.
  - NV RTX 5070: 1440p DLSS Quality = ~1707x960.
  - NV RTX 5090 D: 4K DLSS Balanced ≈ 2227x1253.
  - Megafork RTX 5070: Series S, 540p.
  - RDNA4-linux: FSR 4.1.2 from 1080p.

  ReVIctory's number is at the **highest** internal resolution of all of them.
- **The rendered fps, stated plainly:**
  - Since 11-28 02:22 the launcher caps at 30, and the measured medians are **27.8-29.0 fps** (rendered, capped,
    driving, Windows, RX 9070 XT + Ryzen 9 9950X3D, diag build).
  - Before the cap, uncapped runs were 27.8-28.9 fps median, at 34.6-36.0 ms a frame
    (`ray-tracing-cost.md:27-29`). One run reached a **35.2 fps** median (`a43bc74b`, run `160853`).
  - So **"25-30 fps" is not FSR-inflated**, but it is AMD + Windows, and the cap hides any headroom.

**What the fork is and what to take:**

- **Not a step change on the CPU side.** On the same CPU (9950X3D), NV reports 35.2 fps median at 1440p DLSS
  Performance, with "preparing" 20-22 ms (NV note §4.5). ReVIctory's submitting thread is 20-25 ms preparing and
  29-30 ms total per frame (`ray-tracing-cost.md:31-35`, `caaa1354`), and the 9070 XT is 85-95% busy at 2560x1440.
  The 30 fps comes from three things: the fast X3D CPU, the 7900 XTX/Belobug machinery that NV shares, and about
  60 measured contention, streaming and GPU-overhead fixes of its own. No single change makes it fast.
- **Lineage (settled, corrects the brief).**
  - The single root `1e9d2a82` ("start from VIctory-Belobug-AMD") is a squash. Its tree `cae64bc6` is byte-identical
    to Belobug/VIctory-Belobug-AMD `4eb6cfdf` (11-26 17:27, branch a-publier).
  - That commit exists in the **VIctory-RDNA4-linux clone**, merged there at `cacc8250`. It descends from avatarmanz
    `0a43566532` (tree `e23ba0d` = NV `aebe5a06`) + 218 commits.
  - The beloooo/fxceless "root" commits the brief mentions are rewritten side-branch copies with the squash as
    their parent.
  - zeex64 wrote 389 commits in about 45 h with Claude Code agents. No subject of theirs appears in any other fork;
    the only exception is RTX3090's partial port `94484f9c`.
- **Best vendor-neutral items for our goal** (all absent from NV `d4b5d51` by name and mechanism unless stated):
  1. **`VICTORY_GPU_ONLY`.** The title's ~710 MB render-target aliasing pool is never guarded, asked, refreshed,
     snapshotted or landed (`watch.rs:1937-1980`, `xmem.rs:198-221`). It directly removes write-watch scans and
     `VirtualProtect` flips, the dominant Proton cost.
  2. **The translator-thread contention package.** About 15 switches, each found by profiling: per-thread
     slot lanes and chunks, list-held references, view and lookup caches, sharded locks, draw memos.
  3. **Submit-thread and GPU-overhead items with replay-measured savings:**
     - joined sends (`JOIN_SEND`);
     - clamp scan and wide clamp batches (1.3 ms card);
     - cache-only syncs dropped (`SYNC_CACHE_ONLY`);
     - precise enhanced barriers (≈750 → 120 full drains);
     - land-tell-first and the later thread;
     - plan-ahead folds.
  4. **`bigalloc`.** ≥1 MiB blocks come straight from `VirtualAlloc`, with a size-class cache. This takes them out
     of the process-heap lock and the address-space lock, which under Wine is `virtual_mutex`.
  5. **DirectStorage `WAKE=one`** (thundering herd: 8.4 of 44.7 s of worker CPU). Also memory levers:
     `PRELUDE_POOL` (NV has its own), `WINDOW_REUSE`, `COMMIT_VALVE`, and the VRAM policy, ledger and
     block repacking.
- **Do not take as is:**
  - The title code patches (`submit_merge.rs`, `stream_limits.rs`, `constant_ring.rs`, `stream_pump.rs`, ...)
    embed raw title bytes. NV converted its own to BLAKE3 hashes (`nv:frame_rate.rs:111-213`); these would need the
    same.
  - The soft page table overlaps NV's `VICTORY_SOFT_VIEWS=copies` (NV default).
  - Everything AMD-specific goes: the warm's 10-process driver-cache cap, the `amdxc64` crash handling, the
    `SIZE_FROM_TABLE` workaround that caused the "mouths don't move" bug, the FSR 4 path, and the bundled DLLs.
- **Security:** nothing hidden. `bin/fidelityfx-2.4.0` holds three AMD DLLs (85 MB):
  - Authenticode-signed by "Advanced Micro Devices" through Sectigo R36. The signature and the PE digest were
    verified offline; revocation was not checked.
  - Two of the three SHA-256 hashes equal NV's pinned FidelityFX SDK v2.4.0 hashes.
  - MIT licence.
  - No downloader and no network code. The only `powershell` use is a timestamp in `victory-play.cmd:78`.

---

## 1. Identity and lineage

**Facts (each from git objects in the clone or in the RDNA4/ai2n clones):**

| Item | Value | Evidence |
|---|---|---|
| Root | `1e9d2a82` "ReVIctory: start from VIctory-Belobug-AMD", zeex64, 2026-11-28 05:03 -0600. Its message says it is the tree of Belobug `4eb6cfdf` (branch a-publier, 11-26) | `git rev-list --max-parents=0 HEAD` → only this one (the other root on `--all` is Marvisak's `f4504f64`, reachable through the `x/VIctory` ref) |
| Root tree | `cae64bc6fd76…` | Identical to the tree of `4eb6cfdf` ("Merge PR #324", beloooo, 11-26 17:27 -0500) in `/home/user/repos/VIctory-RDNA4-linux` (branch `rx9070xt-wine`) and in ai2n's `rdna4/main` |
| Belobug's base | `merge-base 4eb6cfdf 0a43566532` = `0a43566532` (avatarmanz/VIctory-7900XTX, 11-25 16:14); 218 commits on top: 118 by "local" (avatarmanz), 24 beloooo, the rest PR authors | RDNA4 clone |
| Common tree with NV | `0a43566532` tree `e23ba0d9` = NV `aebe5a06` (foxhound line start) | `git log -1 --format=%T` in both; `e23ba0d9` is reachable in this clone through `x/VIctory-NVIDIA` |
| History rewrite | The first zeex64 commits are dated 11-26 20:06 but have the 11-28 05:03 squash as parent. The line was rebased onto a squash root on 11-28, so `merge-base` with `x/VIctory` / `x/VIctory-NVIDIA` is empty | `git log --reverse --format='%h %ad %p'` |
| "beloooo"/"fxceless" roots of the brief | `bcca65bb` (beloooo, "RX 9070 XT fixes", 11-25) and `30b430fa` (fxceless) have the squash as their parent. They are rewritten copies of an older side branch (original `81ebb7bd` in RDNA4/ai2n), and their trees are older and smaller. pokces's merges (`296955f7`, `f355a402` → zeex64 `6a0138d6` "Merge PR #231") bring them in | `git show --stat bcca65bb` deletes ~2,000 lines vs the root |
| Authors | zeex64 389 (noreply id of GitHub user ReTerryDavis); pokces 3; VIREX 2 (Belobug PRs #437/#440); Gooshy, TinkerBell-90 (PRs #422/#442); beloooo 1; fxceless 1 | `git log --format=%an \| sort \| uniq -c` |
| Pace | 11-26 20:55 → 11-28 17:54, ~45 h, 343 non-merge commits; merges from `worktree-agent-*` branches; commit trailer "Co-Authored-By: Claude Opus 5.5"; README: "made with Claude Code" | log |
| Sizes | `e23ba0d`→root: 122 files +20.7k/−1.8k. Root→HEAD: 188 files **+72.7k/−6.4k**. For scale, `e23ba0d`→NV: 189 files +63.9k/−2.9k | `git diff --shortstat` |
| Uniqueness | Of 343 non-merge subjects, only the rewritten beloooo one occurs in RDNA4/ai2n; 0 in NV and RTX3090 | subject match |

**Line of descent:**
- Marvisak/VIctory → fxceless victory-gta6 → avatarmanz VIctory-7900XTX `0a43566532` (`e23ba0d`) → Belobug
  a-publier `4eb6cfdf` → squash `1e9d2a82` → zeex64.
- `docs/README-fxceless.md` and `docs/findings.md` (7900 XTX, i9-12900K) are inherited through that line.

**Consequences for merging:**
- **RDNA4-linux and ReVIctory share Belobug `4eb6cfdf` as an ancestor tree.** zeex64's commits would port to RDNA4
  with few conflicts.
- Onto NV `d4b5d51` (foxhound, also from `e23ba0d`) they conflict almost everywhere. A whole-branch
  `merge-tree --merge-base=aebe5a06 d4b5d517 main` conflicts in ~75 files.
- Per commit, only `190778f6` and `5f7a4421` of 58 perf commits pick cleanly (§9).
- Many conflicts come from Belobug's 218 commits, which NV lacks: renderer ports 2/6/7 and `host/rec.rs`
  (`JOIN_BARRIERS`).

**RTX3090 `94484f9c` (Cyphco, 11-28 22:36) took:**
- from `ae74b12b`, only the `draw.rs` and `shadow.rs` hunks: `HeapRanges::has`, the sparse `forget_part`, skipping
  no-op `None` updates in `heap_buffer_pass`, borrowing the `Arc<Shadow>`, `LOOSE` read locks, the read-lock
  precheck in `let_go_idle`, and building windows outside `LOOSE.write()`;
- from `f49e421d`, `VICTORY_DSTORAGE_ORDER`/`_WAKE`. RTX3090 made them **default on unconditionally**; ReVIctory
  turns them on only on the soft-pages path (`dstorage.rs:928-951`);
- from `59143e23` + `caaa1354`, `submit_merge.rs`.

It **did not take:**
- `ae74b12b`'s `watch.rs` part. That part caused the `ERROR_NOACCESS` (998) file-read failures fixed later in
  `49994932`, so RTX3090 avoided that bug.
- `a1bd1c0b`, `45819b96`, `3a4aeb18`, `77ffd1ec` or any soft-page item.
- Nor `GPU_ONLY`, `PRECISE_BARRIERS`, `JOIN_SEND`, `CLAMP_SCAN`, the translator-contention package, `bigalloc`, the
  VRAM policy or the memory levers.

**Why it exists** (`README.md:1-9`): "targets AMD RDNA 4 (RX 9070 XT) and aims for a steady 30 fps first".
Belobug's fork was the RX 9070 XT line of the 7900 XTX work.

## 2. Architecture as this repo has it (brief; same crate layout as the other notes)

The crates are as in NV §2: core, pe, loader, hle, gpu, shader, formats, pipeline, game, `apps/victory`, xtask.
`docs/architecture.md:1-99` gives the end-to-end path, the same as NV's: PE load and bind → HLE answers imports →
D3D12.X objects to host D3D12 → shaders translated at pipeline creation into a versioned cache → present.
`cfg(windows)`, `x86_64-pc-windows-msvc` only (`rust-toolchain.toml`).

**What is different here:**

- **victory-gpu** (145.6k lines, vs NV ~140k):
  - New modules (absent from NV and from the Belobug root):
    - `soft.rs` (2,515): the GPU half of the soft page table;
    - `list/groups.rs` (1,689): precise barriers;
    - `list/syncs.rs` (295): sync flags;
    - `host/joints.rs` (181): joined sends;
    - `host/preludes.rs` (294): prelude pool;
    - `host/send_stage.rs`: send stage, off;
    - `bigalloc.rs` (351): global allocator;
    - `commit.rs` (265): commit valve;
    - `vram.rs` (779): VRAM policy;
    - `ledger.rs` (381): VRAM by maker;
    - `others.rs`: other programs' VRAM;
    - `flash.rs`, `watchdraw.rs`: diagnostics;
    - `live.rs` + `overlay/*` (~4.5k): egui HUD and F1 menu;
    - `framegen.rs` (1,915): FSR 3.1 frame generation.
  - `host/rec.rs` (493, barrier holding) comes from the Belobug root and is absent in NV.
- **victory-hle:**
  - `modules/xmem.rs` +1.5k: soft pages, async alias, GPU-only detection;
  - `xmem/soft.rs`, `xmem/legacy.rs`: the "11:55" streaming path;
  - `dstorage.rs` +0.8k;
  - `bink.rs`;
  - `dsp/convolve.rs`;
  - `title_cheats.rs`, `title_settings.rs`, `title_stream.rs`: probes and cheats.
- **victory-loader:** title code patches.
  - Inherited from the root: `frame_rate.rs`, `resolution.rs`, `descriptor_sites.rs`, `write_sites.rs`.
  - Added here: `constant_ring.rs`, `stream_limits.rs`, `stream_pump.rs`, `submit_merge.rs`, `title_quality.rs`,
    `settings_hook.rs`, `queue_hook.rs`, `minidump.rs`.
  - Every one of them embeds the title's code bytes as compare windows; for example `stream_limits.rs:63-80`
    (`RING.bytes`).
- **victory-shader:** `emit/valu.rs` split out of `lower.rs`, plus tests:
  - `emit/isa_tests.rs` (3,658 lines): generated single-instruction tests against the RDNA2 ISA, run on the
    hardware adapter or WARP, lowered both for a non-RDNA host and for RDNA (`isa_tests.rs:1-30`);
  - `emit/gs_tests.rs`, `emit/cube*.rs`;
  - `gfx10/signature.rs`.

## 3. What this fork changes vs its base (Belobug `4eb6cfdf`), grouped

Notation:
- **Default** is the code default. **Launcher** is what `play.ps1` sets with no flags.
- **NV** says whether NV `d4b5d51` has the name or the mechanism.
- Every "measured" number is from a commit message or doc of a Windows + 9070 XT + 9950X3D run unless said otherwise.
  It is `[docs-only]` unless code is cited.

### 3A. Translating ("list") threads: contention (all vendor-neutral CPU)

| Change | Files / where read | Mechanism | Measured | Default / launcher | NV |
|---|---|---|---|---|---|
| 12 list threads | `list/thin.rs:587` (`VICTORY_THIN_THREADS`, default 8) | More THIN translators | In-game average 60 → 49 ms (`32268a5a`) | 8 / **12** (-Fast) | same knob, default 8; launcher doesn't set it |
| Kept views | `descriptor.rs` (`190778f6`) | Each thread caches looked-up views, validated by a lock-free generation array | — | on | absent; **clean pick** |
| Texture-upload lock split | `texture.rs:678-680` (`HOST_WRITTEN` in 64 RwLocks), FRAME/`bound` read-before-write (`18322650`) | Stops every draw writing one shared line | — | always | absent |
| `VICTORY_DRAW_MEMO` | `draw.rs:6035` | Skip `readable`, IA sets, root views and root args a list already did while its epoch stamp holds | Translators 5-6 µs/call (`a2ab1544`) | on | absent |
| `VICTORY_THIN_URGENT` | `list/thin.rs:175` | Submitted lists jump the translate queue | counted | on | absent |
| `VICTORY_DYNAMIC_LANES`, `_CHUNKS` | `descriptor/host.rs:2731`, `:2749` | Per-thread dynamic-slot cursor; 1,024-slot chunks per lane | "a tenth" / "5% waiting + 3%" of translator time (`1d9baf5f`, `802946fb`) | on | absent (NV has its own dynamic-slot rework for the 1M cap) |
| `VICTORY_LIST_HOLDS` | `descriptor/host.rs:8518` | One reference per resource per list instead of a lock, a ref and a retire per entry | "a fifth of their time" (`a93db22d`) | on | absent |
| `VICTORY_LIST_VIEWS_OWNED` | `:8963` | A recording's views follow it between threads | "a tenth" (`2df9105b`) | on | absent |
| `VICTORY_FOUND_SCOPED`, `_RECENT_FIND`, `_FOUND_HELD` | `shadow.rs:5783`, `:7289`, `:5902` | Lookup invalidation per 16 MiB; last-8-buffers stretch cache; lent copies, no `Weak::upgrade` churn | "a sixth", "a sixth", 17.7% in `shadow::lookup` (`cd24a9c9`, `3a8696db`, `edc321aa`) | on | absent |
| `VICTORY_ENTRY_QUICK` | `draw.rs:4588` | Table entries found done skip `view_at` | 4.2% (`7814b301`) | on | absent |
| `VICTORY_MIRROR_CACHE`, `_NULL_COPY` | `descriptor/host.rs:9277`, `:6955` | Per-thread made-view cache (32,768, reset every 240 frames); null views copied, not created | a seventh (`caebae24`, `979b6958`) | on | absent |
| `VICTORY_TEXTURE_SHARDS`, `_PLACED_SHARDS` | `descriptor/host.rs:2043`, `resource.rs:3688` | 16-shard texture queue, 32-shard placed-texture map | 3.6%, 0.8% of wall time (`9d657535`, `a50e9c32`) | on | absent |
| `VICTORY_SWEEP_ASIDE`, `VICTORY_LATER` | `host.rs:715`, `:813` | Idle sweep and retired-object release on a "victory-later" thread | a tenth of the submit thread (`93e16e07`, `ad97ae75`) | on | absent |
| `VICTORY_TABLE_TEMPLATES` | `descriptor/host.rs:8731` | Tables differing only in CBVs made from a template | — | on / **launcher 0** (workaround: trees vanish for a frame, `play.ps1:168-171`, `2a9cb3f4`) | absent |

Risk is low to medium: concurrency and lifetime logic, each with a switch, many with tests. They are
vendor-neutral, and under Wine they should help at least as much, because Wine's heap and futex paths are slower
[unverified].

### 3B. The submitting thread and our own card time

| Change | Files | Mechanism | Measured | Default / launcher | NV |
|---|---|---|---|---|---|
| `VICTORY_PLAN_AHEAD`, `_LONGEST_FIRST`, `_SNAP_PIECES` | `host.rs:9232`, `:9607`, `shadow.rs:1943` | Per-list folds are made by wide threads while the submit thread plans and waits; refreshes go longest first; snapshots are cut into 64 KiB-1 MiB pieces | ~1.6 + 2.4 + 1.4 ms (`193c2f33`) | on | absent |
| `VICTORY_QUICK_CLEAN` | `watch.rs:143` | "Nothing new" is answered from `NEWEST` 256 KiB buckets instead of walking the journal under three locks | ~3 ms CPU/frame, ~1 ms on the submit thread (`54671d1d`) | on | `NEWEST` exists in NV, not this shortcut |
| `VICTORY_LAND_TELL_FIRST` | `host.rs:4523` | The title's fences and values are set before the landed lists are released | The title's render thread spun on a relay fence 72% of wall time (`e95d8c92`) | on | absent |
| `VICTORY_LAND_HELPER` | `host.rs:3847` | The submit thread leaves list resets to the helper | unmeasured | off | absent |
| `VICTORY_HEAP_TEXTURES_ASIDE`, `_COMING_AT_SUBMIT` | `host/aside.rs:107`, `host.rs:13252` | The heap's texture pass runs on its own thread in 32 ms pieces; heap refreshes are taken at submit, not at close | First-visit frames 72-182 ms → 35-37 (36 ms removed); 10-12 ms/frame of close waits (`6d6cbb4f`, `47726f06`) | on | NV has `HEAP_PASS_ASIDE` (buffers) only |
| `VICTORY_JOIN_SEND` | `host.rs:3571`, `host/joints.rs` | Joined parts go in one `ExecuteCommandLists`, with our own full-wait list between them | Replay: card idle 0.58 → 0.26-0.33 ms, 0.3-0.8 ms of frame (`a2da39a3`, `card-time.md:198-208`) | off / **on** (-SoftPages) | absent |
| `VICTORY_CLAMP_SCAN`, `_INDIRECT_BATCH_WIDE` | `indirect/batch.rs:83-84`, HLSL at `:195-310` (groupshared, `numthreads(64)`/`JOBS`, no wave intrinsics) | The batched argument clamp is one group with a prefix sum; 1,024-job tables from 8 copies | Replay: 1.26 ms of card (`card-time.md:195-197`) | off / **on** (-SoftPages) | absent; NV's clamps are the base's |
| `VICTORY_SYNC_CACHE_ONLY` (+`BATCH_PFP` off) | `list/syncs.rs:187`, `:100-104` | The title's 0xc280/0xc380/0xc3c0 syncs (GCR cache ops only) become nothing; partial flushes stay full waits | ~0.45 µs per extra null UAV barrier (`5a3a631a`) | on | absent; NV has `VICTORY_GROUP_WAITS` for groups only |
| `VICTORY_PRECISE_BARRIERS` | `list/groups.rs:46-50` (1,689 lines), `host/rec.rs`, `list.rs` | Title barrier groups (the PC's enhanced-barrier layout) become host enhanced barriers or UAV barriers. Anything not understood drains as before. `valid()` drops sync/access combinations the runtime refuses | Full drains ~750 → ~120 a frame (`08e471ea`, `play.ps1:41-42`); AMD's D3D12 runtime refused 825/1,377 globals before `7f70dd4d` | off / **on** (-Fast) | NV: `VICTORY_GROUP_WAITS` (`nv:list.rs:2332-2360`), a cheaper subset; NV has no `host/rec.rs` |
| `VICTORY_JOIN_BARRIERS_MORE` | `host/rec.rs:61-65` | Fold A→B→C into A→C; hold barriers across a draw's state | Replay 1.34 ms (`card-time.md:342`), not in game | off | absent (needs `JOIN_BARRIERS`, root) |
| `VICTORY_JOIN_BORROW` | `queue/behind.rs:1089-1094` | A memory-value wait that ends a pass pulls in the other queue's writer part | unmeasured | off | absent |
| `VICTORY_TITLE_SUBMIT_MERGE` | `victory-loader/src/submit_merge.rs:275` | A 7-byte title patch puts the cache-flush list in the same `ExecuteCommandListsX` | **27.8 → 29.0 fps median, submit thread −3 ms** (`caaa1354`) | off / **on** (-Fast) | absent (RTX3090 has it); **embeds 184+25 title bytes** |
| `VICTORY_SEND_STAGE` | `host/send_stage.rs:50` | Send stage on its own thread | unmeasured | off | absent |
| 11-28 "user's changes" `ae74b12b`, `a1bd1c0b`, `45819b96` | `draw.rs`, `shadow.rs`, `watch.rs`, `rec.rs`, `inplace.rs` | Heap-slot bitset and dense array, `LOOSE` read locks, coalesced arrival ranges, one-pass census, `Rec` with lists cast once and 64 barriers without allocation | none recorded | always | RTX3090 took part; NV absent. **`ae74b12b`'s `watch.rs` part caused `ERROR_NOACCESS` read failures and `a1bd1c0b` could lose writes; both fixed in `49994932`** |

### 3C. Write tracking, page mapping and streaming (the Linux-relevant core)

| Change | Files | Mechanism | Measured | Default / launcher | NV |
|---|---|---|---|---|---|
| **`VICTORY_GPU_ONLY`** | `xmem.rs:198-221` (detects protection 0x2404, kind 0x20402000, flags 0x23), `watch.rs:1937-1980` | The render-target aliasing pool (~710 MB) gets no guard, no kernel asking, no refresh, snapshot, compare, fetch or landing | "the most copied of all ranges" (`d5de284e`); no ms figure | off / **on** (-Fast) | absent. NV `WC_NO_BACK` covers only the landing of write-combined copies |
| `VICTORY_SOFT_PAGES=1` + `SOFT_QUIET/KNOWN/BITS/GUARD_QUICK/GUARD_FREE` | `soft.rs:39-53`, `:198`; `watch.rs:232`, `:3719`, `:3748`, `:3768`; `xmem/soft.rs` | Page-mapping copies are kept in a runtime table and mapped only on a fault; askings skip "quiet" table pages 64 to a word; lock-free first look | Askings over table pages were 35-50% of refresh time; synthetic asking 121 → 11 µs; refreshes 14-18 ms of 36-44 ms, 99.4% "nothing" (`1875b3da`, `ee65da86`, `77ffd1ec`) | off / **1** (-SoftPages) | **NV equivalent: `VICTORY_SOFT_VIEWS=copies`, launcher default** (`nv:xmem.rs:2270-2330`, `nv:play.rs:82`). The quiet-bit ideas are new |
| Two streaming paths | `docs/streaming-paths.md`; `xmem/legacy.rs`, `texback/legacy.rs` | With soft pages off, the 11-27 11:55 code runs | the user's judgment | soft on | n/a |
| `VICTORY_ASYNC_ALIAS`, `_ALIAS_GROUP=8` | `xmem.rs:1523`, `:1962-1968` | `CopyPageMappingsBatchX` is done by our thread in groups of 8; status entries wait for prior copies | ~2 ms a call, 0.7 s/s on the render thread before (`ffd8a82c`); 27.9 → 35.2 fps median (`a43bc74b`) | off / **on** (-Fast); group 8 | NV `SOFT_VIEWS=copies` removes those calls instead |
| `bigalloc` (`VICTORY_BIG_DIRECT`, `_BIG_KEEP`) | `bigalloc.rs:1-60`, `:288` (`#[global_allocator]` in release; diag routes the counting allocator through it) | ≥1 MiB from `VirtualAlloc`; freed blocks kept by size class (≤256 MB, ≤128 blocks) | Heap lock 4-5% of translators, 12% of submit; `VirtualAlloc`/`Free` 8.7 of 60 s in freezes (`be01a442`, `c0c63532`) | on | absent; NV release uses `System` |
| `5f7a4421` | `host.rs:334` (`mapped`) | New card-memory waits no longer serialised behind one lock | 289-561 ms per 200 waits in hitches | always | absent; **clean pick** |
| `3a43ef33` | `host.rs`, `xmem.rs` | List upload buffers don't wait for mapping | counters | always | absent |
| `49994932` | `watch.rs`, `hle` | Kernel writes (`ReadFile` into guarded blocks) open guards by `PROTECTED` bits; races fixed | fixes 998 errors | always | N/A unless `ae74b12b`'s watch part is ported |
| DirectStorage `ORDER=oldest`, `WAKE=one` | `dstorage.rs:928-951` | Oldest batch and costliest read first; wake one worker per read | Wake-ups 8.4 of 44.7 s of worker CPU (`f49e421d`) | on with soft pages | absent (RTX3090: on always) |
| DirectStorage `PRIORITY=below`, `WORKERS` | `dstorage.rs:898-912` | Workers below normal priority | zlib took the title's CPUs | off / **below** (-Fast) | NV has both names |
| Title streaming limits | `stream_limits.rs:223`, `:238`; `stream_pump.rs:151` | Batch ring 16 → 32, texture job caps ×2, pump retires first | Probe-based (`title-patch-candidates.md:28-116`) | off / **on** (-Stream, -Fast) | absent; **embed title bytes** |
| `VICTORY_TITLE_CBV_ALIGN=256`, `_RING_PAGES=64`, `CBV_DIRECT` | `constant_ring.rs:317`, `:340`; `draw.rs:7151` | The title's CBV alignment patched 16 → 256, so tables bind the title's slots | Ended props popping; ~16,000 tables/frame direct (`caebae24`) | off / **on** (-Fast) | absent; **embed title bytes** |

### 3D. Memory (RAM and VRAM)

| Change | Files | Mechanism | Measured | Default | NV |
|---|---|---|---|---|---|
| `VICTORY_PRELUDE_POOL` | `host/preludes.rs:38` | One allocator per submission for preludes; reused after the fence | 2.1-2.3 GB commit (`3a4aeb18`) | on | **NV has the name** (`nv:host.rs:1451`, from `64d4931b`); compare implementations |
| `VICTORY_WINDOW_REUSE` | `shadow.rs:6698` | A longer window from the same start reuses the key and drops shorter ones | 0.3-0.9 GB | on | absent |
| `VICTORY_COMMIT_VALVE`, `_LOW_MB`, `_FLOOR_MB`, `_IDLE_BY_COMMIT` | `commit.rs:43-69`, `host.rs:191` | Caches shrink under 8 GiB commit left; everything remakeable goes under 4 GiB | prevents `ERROR_NO_SYSTEM_RESOURCES` | on | absent |
| VRAM policy | `vram.rs:1-70`, `:451` (tick), `:58-67` (target 90%) | Live budget, budget-change event, drain order, high residency priority for targets | 94% → 90% (`5f74c2d4`) | on, 90% | NV has its own budget and eviction (`VRAM_BUDGET_MB`, `SLOT_EVICT`) |
| Texture blocks | `pool.rs:50` (32 MiB), `vram.rs:139`, `:157` | 32 MiB blocks, evacuate and repack sparse blocks from 80% | holes 1.56 GB of 3.97 GB | on | absent |
| Residency under pressure | `9c7c6eaf`: `resource.rs`, `descriptor/host.rs:969`, `draw.rs:1018` | Fewer levels, then evict, then a gray stand-in; never another texture's bytes | fixed wrong-texture roads | on | absent |
| `VICTORY_VRAM_LEDGER` | `ledger.rs:1-80`, `:286` | VRAM and shared memory by maker (call site), via `SetPrivateDataInterface` release | — | on | absent (NV gap §11) |
| `VICTORY_UP_QUEUE_KEEP_MB` | `host/upq.rs:69` | Bounds upload-queue buffers (grew to 2.3 GB with RT) | — | 256 | absent |

### 3E. Shaders and picture (vendor-neutral unless said)

| Change | Commit / switch | NV |
|---|---|---|
| Mesh programs over D3D12's 32 KiB output limit (71 ped fire/spatter) split into 4 host groups; indirect too | `6c1670ac`, `09ca6280`; `VICTORY_MESH_SPLIT` (`lower.rs:589`, on) | absent. NV emits them over the limit by default (`nv:emit/lower.rs:5850-5860`; refused only with `VICTORY_MESH_OUTPUT_STRICT=1`). "AMD took the over-limit pipelines, the DXIL validator does not" (`6c1670ac`). ai2n prunes outputs instead |
| Float-to-int saturation in DXIL; `v_cvt_*` saturate; `s_min/s_max` SCC | `a8927560`, `9c999264` | check |
| f16 MODE rounding; compute quad gradients | `9d68d0d4`; `F16_MODE` on, `CS_DERIVATIVES` off | absent |
| GS translated as DXIL GS (195 `GS_VoxelizeGeneric`) | `d9c46a84` | NV counts them as unused |
| `v_writelane_b32` outside EXEC; cube arrays; f32 denorm option; QuadReadAcrossX test; border modes 7/8; bank-rotated layouts; sampler heap type 4; pipeline subobjects 25-29; 32-bit wait mask | `701f39d5`, `f60e7a70`, `b7818013`, `19958274`, `653cc442`, `fb3bea9a`, `394f0b5f`, `7cb177af`, `b843acda` | each to check |
| Early depth where the title asks | `32d3fb81`; `VICTORY_EARLY_DEPTH` (`shader.rs:81`, on) | NV has the name (launcher 1) |
| Terrain indirect mesh (n,0,0) → n | `f1654756`; `MESH_ONE_DIM` | **duplicate** of NV#996 = RDNA4 `9c9a05de` (already in MERGE-PLAN phase 1) |
| `LEGACY_MUL=data` (`v_mul_legacy` zero tests only where a factor may be non-finite) | `48186c67`; off | −1.46 ms card (−5%) in replay; picture risk |
| Faces: `TABLE_SIZES` | `54a27de5` | Fixes the mouths bug that **this fork's own** AMD workaround `SIZE_FROM_TABLE` (`c5564721`, `shader.rs:67`) caused. N/A to NV |
| Lighting and reflection stand-ins | `8236863b`, `de114c98`, `f7126d95`, `2e6f4c5f`; `AMBIENT_KEYS`, `REFLECT_STANDIN`, `REFLECT_SKYLIT` | NV has its own `AMBIENT*` |
| ISA test generator and opcode census | `a501c1c5`, `isa_tests.rs` | **TAKE as test infrastructure** |

### 3F. Launcher, overlay, other

- **Launchers.** `play.ps1` presets (§5) and `scripts/portable/*.cmd` (Windows-only).
- **Overlay.** egui HUD and menu on the swap chain (`ff83aaa6`, `d2d6b18d`); the menu blocks title input.
  - The frame-pacing buttons are 30/40/60/uncapped (`overlay/ui.rs:1390-1396`). **They change only our clock**
    (`frame.rs:93-130`); the title's own limiter and simulation step keep the rate patched at load
    (`frame_rate.rs:36-45`; menu text `live.rs:392`).
  - So the default 30 fps launch cannot be uncapped from the menu. Uncapping needs `VICTORY_FRAME_INTERVAL_MS=0`
    at launch.
- **FSR.** FSR 3.1 frame generation (`framegen.rs`; HUD-less copy `ebac1219`); FSR 3.1 is the default version
  (`f9049a5f`).
- **Other.** Bink skip and sound, DSP convolution (NV has its own), cheats (`title_cheats.rs`), own minidumps,
  `%LOCALAPPDATA%\revictory` folders. None of it is relevant to our goals except the minidumps (§11).
- **Inherited from the Belobug root and turned on by `-Fast`** (covered in the RDNA4 note, same commits):
  - renderer ports 1, 2, 6, 7 (`PORT_CONSTANTS`, `PORT_DESCRIPTORS`, `PORT_GUARD`, `PORT_JOURNAL`);
  - `UP_QUEUE`;
  - `JOIN_BARRIERS`;
  - `CARD_BUFFERS_MIN_MB=1`.

  RDNA4 saw waxy skin with ports 6 and 7 under Wine/RADV. ReVIctory plays with them on Windows and reports no such
  issue.

## 4. Goal-by-goal assessment

### 4.1 Linux / Wine / Proton / vkd3d-proton (brief)
- **No Linux or Wine work at all.** 13 mentions of "wine" in the code, all inherited; no Linux launcher. CI is
  `windows-latest` only (`.github/workflows/ci.yml:21`, `:35`, `:46`, `:57`).
- **What carries anyway.** Everything in 3A-3D is plain Win32/D3D12 and runs under Proton like the base.
  - The items that cut Wine's dominant cost (write-watch askings, guard faults, protection changes; MERGE-PLAN §2
    collaborator numbers 137 ms + 36-60 + 54-75 ms per frame) are `GPU_ONLY`, the soft-page quiet bits (if
    ported onto NV's soft views), `QUICK_CLEAN`, `bigalloc` (Wine's `virtual_mutex` and heap lock) and
    `DSTORAGE_WAKE=one` (futex herd) [all unverified on Wine].
- **Needs checking under Proton:**
  - Enhanced barriers in vkd3d-proton, for `PRECISE_BARRIERS` [unverified].
  - DXVK's `RegisterVideoMemoryBudgetChangeNotificationEvent`. The policy falls back to once a second
    (`vram.rs:22-24`).
  - `SetPrivateDataInterface` release callbacks, for the ledger.
  - Runtime `D3DCompile`, for `CLAMP_SCAN`'s HLSL (`indirect/batch.rs:195+`). It needs `d3dcompiler_47` like
    NV's clamps (NV §0(b)).
- **Windows/AMD-specific, not portable:**
  - "the card's own memory counts against the commit on this driver" (`3a4aeb18`; the valve's thresholds assume
    it);
  - the warm's 10-process driver-cache rule (`warm.rs:142-160`);
  - the `.cmd`/PowerShell launchers.

### 4.2 NVIDIA RTX 30/40/50 specifics (brief)
- **Nothing NVIDIA-specific here.** No DLSS, Reflex, Streamline or NVAPI (`grep` finds none). The vendor checks are
  for AMD: `indirect::amd()` (`indirect.rs:288-299`) and `set_host_rdna` (`host.rs:1247-1258`). Under DXVK an NVIDIA
  card can report as AMD unless NVAPI is on (RDNA4 note §4.2); the same trap applies.
- **Wave32 is untested.**
  - "Every shader translates" was counted with **host waves of 64** on RDNA4 (`docs/shader-status.md:3-6`). No
    wave32 lowering was added beyond the common base; NV's ladder and LDS prover are more complete.
  - The ISA tests do lower "as for another host" (`isa_tests.rs:9-12`), so they can be run on an RTX card.
- **Requirements:** mesh shaders at SM 6.6 (`host.rs:4635-4665`). RTX 30+ has both; vkd3d-proton on NVIDIA exposes
  them [unverified for the pinned versions].
- **GPU-side savings carry.** `MESH_SPLIT`, `PRECISE_BARRIERS`, `CLAMP_SCAN`, `JOIN_SEND` and `SYNC_CACHE_ONLY`
  reduce work any GPU does. They matter only once the RTX frame is GPU-bound, which on NV it is not (CPU-bound,
  NV §4.5).

### 4.3 Input & controller (brief)
- Belobug's XInput-based GameInput plus `VICTORY_KBM_GTA` (PR #295).
- The overlay swallows input while the menu is open (`32067822`).
- No HID DualSense and no prompts. NV is far ahead; nothing to take.

### 4.4 Shaders & pipelines

**Claims:**
- "Every shader the title uses translates": `[docs-only]`, AMD wave64 host, `shader-status.md:28-45`. 26,180
  programs; 19,112 created in runs; all validate and make a pipeline with a stand-in partner.
  - What changed it on RDNA4: the mesh split (71 programs over 32 KiB of outputs) and the GS translation (195).
  - The pipeline failures left are the AMD driver's `amdxc64.dll` crashes (4-14 per 10,000), retried alone
    (`warm.rs:308-312`).
- **Faces ("mouths don't move").**
  - Root cause found and fixed in code (`54a27de5`, `VICTORY_TABLE_SIZES`, `descriptor/host.rs:5347`, on).
  - `c5564721` (an AMD compiler-crash workaround, `VICTORY_SIZE_FROM_TABLE`, `emit/shader.rs:67`, on) made shaders
    read raw-buffer sizes from a host table that was empty for dynamic slots. `CS_PedStandardSkinning_11` then saw
    0 blendshapes.
  - Shown on a captured frame, "not yet in a run" (`findings.md:67-71`). The README still lists it as open (stale).
  - **NV does not have `SIZE_FROM_TABLE`**, so neither the bug nor the fix applies there.
- **Lighting stand-in.**
  - `VICTORY_AMBIENT` (root; NV has the same knob) is an estimate after the title's probe resolve, replacing the
    traced indirect light when the BVH builder is off.
  - ReVIctory adds: a reflection stand-in (default on, `ambient.rs:217`), skylit-only outdoor reflections
    (`live.rs:159`), "the title's light decides" and slow rises (`8236863b`, `de114c98`), and F6-F9 live keys.
  - Picture tuning, not correctness.
- **Texture swaps and gray.**
  - The residency design never shows another texture's bytes; a slot shows a neutral gray until its own texture
    is ready (`9c7c6eaf`; `docs/xbox-api-notes.md`, residency section).
  - The README's "rarely the wrong texture or gray for a moment" is that stand-in.
- **Vanishing trees/props for a frame.** Open. Table templates are off as a workaround (`play.ps1:168-171`); a
  flash watch logs lost vegetation (`b07d0609`).

**Pipelines and stutter:**
- `-Warm` (`victory warm --used`) and `-WarmAll` (every recorded pipeline, `VICTORY_PIPELINE_BOOK=1`): same
  concept as NV's warm.
- ReVIctory's changes:
  - at most 8 processes with threads inside (`warm.rs:142-160`; AMD's cache keeps only 10 processes per exe);
  - retries for pipelines that crashed the compiler (`VICTORY_WARM_RETRIES=2`).
- In game, `-Fast` sets `VICTORY_PIPELINE_WAIT_MS=50` (code default 500, `live.rs:201-202`; NV default 500). A draw
  whose pipeline is not made yet is skipped for a frame or two: less stutter, briefly missing draws.

### 4.5 Performance

**Measured** (all `[docs-only]`, Windows 11, RX 9070 XT 16 GB, Ryzen 9 9950X3D 16C/32T, 64 GB, Series X profile at
2560x1440 → 3840x2160 with the title's upscaler unless noted, diag build):

| When / run | Settings | Rendered fps / frame | Where the time is | Source |
|---|---|---|---|---|
| 11-26 21:12 | -Fast, THIN 8 → 12 | 60 → 49 ms average | — | `32268a5a` |
| 11-27 01:00 | ± `PICKED_WRITES=2` | busy median 34 vs 46-51 ms | — | `2bf253ce` |
| 11-27 160407 / 160853, uncapped | `ALIAS_GROUP` 64 → 8 | **27.9 → 35.2 fps median** | render thread waiting on the page lock 36-50 → 5-10 ms/s | `a43bc74b` |
| 11-27 175338 / 182610, uncapped, no RT | -Fast | **27.8-28.9 fps**, 34.6-36.0 ms | card busy 24-30 ms (69-82%); preparing 20-25 ms (write-watch 4.5-5.2, list steps 12-15); uploads 40-44 MB | `ray-tracing-cost.md:23-41` |
| Same, RT on | `-RayTracing` | 19.2 fps (within budget), 8.4 fps (over budget) | card 46 / 107 ms | same |
| 11-28 012521 | soft pages before the quick look | 20-22 fps | submit 41 of 45 ms; card 71% | `1875b3da` |
| 11-28 032748, cap 30 | -Fast -Stream -SoftPages | 33.3 ms (cap) | card ~28 ms (85%); write-watch 4.7 ms; list steps 12.8 ms | `ray-tracing-cost.md:221-235` |
| 11-28 041610 / 041402, cap 30 | ± `TITLE_SUBMIT_MERGE` | **27.8 → 29.0 fps median** | submit thread 32-33 → 29-30 ms | `caaa1354`, `title-patch-candidates.md:483-487` |
| 11-28 124847, driving | HEAD-ish | ~23-28 fps (36-44 ms submit) | refreshes 14-18 ms, 99.4% "nothing" | `77ffd1ec` |
| Replay of capture-2 (dorm) | `--awake`, 9 loops | card 33.9 ms (lists 29.3) | ours ~5.5 ms: clamps 2.0, gaps 1.8, barrier calls 0.85, compare 0.64 | `card-time.md:28-36`, `:179-182` |

**Reading:**
- The 30 fps on this rig is a balance. The submitting thread takes 25-35 ms and the card 28-30 ms at 2560x1440 →
  4K, and the cap at 33.3 ms hides the rest.
- On the same CPU, NV's RTX 5080 at 1440p DLSS Performance reports 35.2 fps uncapped, with preparing at 20-22 ms.
- So the ReVIctory CPU side is in the same class as NV's. Its per-item fixes are what to mine, not "the fork".
- The 30 fps cap is the title's own frame interval (rate 30 at settings +0x210 → 33,333 µs `SetFrameIntervalX`,
  `frame_rate.rs:7-35`). The launcher keeps it on purpose (`17da5c9a`: "a steady 30"). The patch to raise it is
  the same as NV's (hash-based there).
- **Generic vs AMD-specific.**
  - Generic: all of 3A, 3B (`PRECISE_BARRIERS` needs enhanced barriers), 3C except the title-byte patches, and 3D
    except the commit-counts-VRAM assumption.
  - AMD-specific: the RDNA flags (`set_host_rdna`, the `amd()` wide-indirect cap of 1<<20, `indirect.rs:285-286`),
    `SIZE_FROM_TABLE`, the warm's process cap and crash retries, FSR 4.
  - X3D-specific (Ryzen with one efficiency class): `cores.rs:99-160` picks the V-cache CCD for the lane thread.
    It is relevant if the user's CPU is a dual-CCD X3D part.

### 4.6 Memory: VRAM & RAM

**Real footprints** (`3a4aeb18` body, Windows; `[docs-only]`):

| | |
|---|---|
| Process private | 29.1-32.9 GB. One run ran out of commit with 216 MB left, and the title's reads failed with `ERROR_NO_SYSTEM_RESOURCES` |
| Of it, card memory counted as commit | 10.0 GB (AMD Windows driver behaviour) |
| PC memory the card uses | 12.5 GB: windows of title memory 5.4 GB, texture staging 0.6 GB, list scratch 0.4 GB, **4.3 GB command memory** (1 MB per allocator × 2,149 host lists and 2,088 preludes) |
| The rest | 10.4 GB: title heaps 4.8 GB, process heap 3.3 GB (ours 2.3), the driver |

This is why the README asks for 64 GB of RAM, 32 GB at the very least, and says "each copy commits about 30 GB"
(`README.md:67`, `:129-130`).

**VRAM** (`xbox-api-notes.md:531-545`), run `233336`, 11,858 MB used of 11,875:
- targets, depth and card-written textures 4.6 GB;
- texture blocks 2.9 GB;
- card copies of buffers 0.76 GB;
- RT arenas 0.08 GB;
- the rest 3.5 GB (driver, 4,200 pipelines, heaps, swap chain, upscaler);
- FSR at 4K adds 2.1 GB.

The policy holds use at 90% of the live budget (`vram.rs:58-67`). The README's 80-88% is the observed figure.

**Levers, by value for our goal:**
- `PRELUDE_POOL`: −2.1-2.3 GB. NV has a same-named switch; compare the two implementations.
- `WINDOW_REUSE`: −0.3-0.9 GB.
- `COMMIT_VALVE`: a safety valve; it does not lower the steady state.
- 32 MiB blocks with evacuation and repack (VRAM).
- `VRAM_TARGET_PERCENT`.
- `UP_QUEUE_KEEP_MB=256`.
- The ledger, to find the rest.

On a 32 GB RTX 5090 VRAM is not the issue. On 8-12 GB RTX 30/40 cards the policy, the repack and the ledger
matter. RAM under Linux: RDNA4 saw 14-16 GB resident; the Windows commit figure is not comparable.

## 5. Config knobs & env vars

**Every variable `scripts/play.ps1` sets**, with line, origin and NV status. Origin is "root" (Belobug/avatarmanz)
or "new" (zeex64).

| Variable | Set by | Value | Origin | NV | Recommendation for us |
|---|---|---|---|---|---|
| `VICTORY_TEXTURE_NO_WAIT` | base (`:164`) | 1 | root | NV launcher 1 | keep NV |
| `VICTORY_RELAY` | base | 2 | root | NV 2 | keep NV |
| `VICTORY_WIDE_BACK` | base | 1 | root | NV 1 | keep |
| `VICTORY_CARD_REHASH_RUNS` | base | 1 | root | NV 1 | keep |
| `VICTORY_JOIN_COPIES` | base (`:165`) | 1 | root | NV 1 | keep |
| `VICTORY_INDIRECT_WINDOW` | base | 1 | root | NV 1 | keep |
| `VICTORY_RELAY_COPY` | base | 1 | root | NV 1 | keep |
| `VICTORY_CARD_STEPS` | base | 2 | root | NV 2 | keep |
| `VICTORY_INDIRECT_BATCH` | base (`:166`) | 2 | root | NV 2 | keep |
| `VICTORY_MAP_THREADS` | base | 1 | root | NV 1 | keep |
| `VICTORY_TITLE_PRIORITIES` | base | 0 | root | name in NV | keep NV |
| `VICTORY_CARD_AWAKE` | base | 1 | root | NV 1 | A/B on the Linux driver (NV §10 Q10) |
| `VICTORY_SHOW_AFTER` | base (`:167`) | 1 | root | NV 1 | keep |
| `VICTORY_AMBIENT` | base | 0.8 | root | NV 0.8 | keep NV |
| `VICTORY_TABLE_TEMPLATES` | base (`:171`) | 0 | new | absent | n/a |
| `VICTORY_FRAME_INTERVAL_MS` | base (`:174`) | 33.333 | root | NV has it | profile choice |
| `VICTORY_D3D12_DRED` | diag (`:176`; `faults` with -Fast, `:210`) | light / faults | root | NV | diag only |
| `VICTORY_UNDER_WIDE`, `VICTORY_LAND_ECHO` | -Safe (`:178`) | 0, 0 | root | NV has them | — |
| `VICTORY_THIN` | not -Safe (`:180`) | 1 | root | NV 1 | keep |
| `VICTORY_JOIN_PARTS` | not -Safe | 8 | root | NV 8 | keep; A/B 16 (`title-patch-candidates.md:461-465`) |
| `VICTORY_UPLOAD_AHEAD` | not -Safe | 1 | root | NV 1 | keep |
| `VICTORY_BVH_BUILDER` | -RayTracing (`:182`) | 1 | root | NV | skip (RT) |
| `VICTORY_FSR_4K`, `VICTORY_FSR_VERSION` | -Fsr3/-Fsr4K (`:187`) | profile, 3/4 | root / new | NV uses Streamline | skip |
| `VICTORY_FSR_FRAMEGEN` | -FrameGen (`:190`) | 1 | new | NV has its own | skip (NV's) |
| `VICTORY_BORDERLESS` | -Borderless (`:192`) | 1 | new | absent | optional |
| `VICTORY_PORT_GUARD`, `VICTORY_PORT_JOURNAL` | -Fast (`:194`) | 1 | root (ports 6, 7) | absent | MAYBE; RDNA4 waxy skin under Wine |
| `VICTORY_PORT_DESCRIPTORS`, `VICTORY_PORT_CONSTANTS` | -Fast (`:195`) | 1 | root (ports 2, 1) | port 1 name only | MAYBE (port 2 embeds title bytes) |
| `VICTORY_CARD_BUFFERS_MIN_MB` | -Fast (`:196`) | 1 | root | NV uses `_MIN_KB=64` | keep NV |
| `VICTORY_UP_QUEUE` | -Fast | 1 | root | absent | MAYBE |
| `VICTORY_JOIN_BARRIERS` | -Fast (`:197`) | 1 | root (`host/rec.rs`) | absent | needed by `PRECISE_BARRIERS`, `JOIN_BARRIERS_MORE` |
| `VICTORY_WIDE_SPIN` | -Fast | 200 | root | NV default 0 | A/B |
| `VICTORY_THIN_THREADS` | -Fast (`:198`) | 12 | root knob | default 8 | A/B (core count) |
| `VICTORY_PLACED_ORDER` | -Fast | 1 | root | **NV default on** (`nv:card_steps.rs:101`) | already on |
| `VICTORY_GPU_ONLY` | -Fast (`:199`) | 1 | new | absent | **TAKE** (phase 2) |
| `VICTORY_ASYNC_ALIAS` | -Fast | 1 | new | absent; NV `SOFT_VIEWS` | MAYBE |
| `VICTORY_PIPELINE_WAIT_MS` | -Fast (`:200`) | 50 | root knob | 500 | A/B (stutter vs missing draws) |
| `VICTORY_PIPELINE_BOOK` | -Fast | 1 | root | NV 1 | keep |
| `VICTORY_DSTORAGE_PRIORITY` | -Fast (`:201`) | below | new | NV has it | A/B under Wine (priority mapping) |
| `VICTORY_PICKED_WRITES` | -Fast | 2 | root | NV off | A/B, and check correctness (lands more) |
| `VICTORY_PRECISE_BARRIERS` | -Fast (`:202`) | 1 | new | absent | MAYBE→TAKE after vkd3d check |
| `VICTORY_TITLE_CBV_ALIGN`, `VICTORY_TITLE_RING_PAGES` | -Fast (`:203`) | 256, 64 | new | absent | MAYBE (convert to hashes) |
| `VICTORY_TITLE_PUMP_RETIRE` | -Fast (`:204`) | 1 | new | absent | MAYBE (hashes) |
| `VICTORY_TITLE_SUBMIT_MERGE` | -Fast (`:207`) | 1 | new | absent | MAYBE (hashes) |
| `VICTORY_INDIRECT_BATCH_WIDE`, `VICTORY_CLAMP_SCAN`, `VICTORY_JOIN_SEND` | -Fast with -SoftPages (`:209`) | 1 | new | absent | **TAKE** (phase 4, A/B) |
| `VICTORY_PORT_CBV` | -Cbv (`:212`) | 1 | root (port 5) | absent | skip |
| `VICTORY_TITLE_STREAM_RING`, `VICTORY_TITLE_TEX_JOB_CAPS` | -Stream (`:213`) | 32, 2 | new | absent | MAYBE (hashes) |
| `VICTORY_SOFT_PAGES` | -SoftPages (`:215`) | 1 | new | NV `SOFT_VIEWS` | skip as is; port ideas |
| `VICTORY_POOL_BLOCK_MB`, `VICTORY_POOL_EVACUATE` | -Memory (`:216`) | 32, 1 | new | absent | already code defaults |
| `VICTORY_LOG_FILE` | -Log (`:219`) | path | new | NV | keep NV |
| `VICTORY_DSTORAGE_LOG` | -StreamLog (`:225`) | path | root | NV | keep |
| `VICTORY_FIDELITYFX_DIR` | auto (`:245-250`) | `bin\fidelityfx-2.4.0` | root var | NV fetch | skip the bundle |
| `VICTORY_WARM_PROCESSES` | doc only (`:108`) | — | new | absent | AMD |

`-Safe` turns off `-Fast`, `-Stream` and `-SoftPages`. The portable `victory-settings.cmd:19-80` mirrors the
`-Fast -Stream` set, and `victory-play.cmd:59-64` adds the soft-pages trio.

**Notable code defaults that are on without the launcher** (all new; `toggled!` = on unless `0`, `switch.rs:19-41`):
`DRAW_MEMO`, `DYNAMIC_LANES`/`_CHUNKS`, `LIST_HOLDS`, `LIST_VIEWS_OWNED`, `FOUND_SCOPED`/`_HELD`, `RECENT_FIND`,
`ENTRY_QUICK`, `MIRROR_CACHE`, `NULL_COPY`, `TEXTURE_SHARDS`, `PLACED_SHARDS`, `THIN_URGENT`, `LATER`,
`SWEEP_ASIDE`, `LAND_TELL_FIRST`, `PLAN_AHEAD`, `LONGEST_FIRST`, `SNAP_PIECES`, `QUICK_CLEAN`, `SYNC_CACHE_ONLY`,
`HEAP_TEXTURES_ASIDE`, `COMING_AT_SUBMIT`, `BIG_DIRECT`/`_KEEP`, `PRELUDE_POOL`, `WINDOW_REUSE`, `COMMIT_VALVE`,
`IDLE_BY_COMMIT`, `VRAM_POLICY` (90%), `VRAM_LEDGER`, `POOL_EVACUATE`/`_REPACK`/`_FULLEST`, `EVICT_FOR_ROOM`,
`MESH_SPLIT`, `F16_MODE`, `CUBE_ARRAYS`, `EARLY_DEPTH`, `SIZE_FROM_TABLE` (AMD), `TABLE_SIZES`, the
`SOFT_QUIET/KNOWN/BITS/GUARD_QUICK/GUARD_FREE` family (only matters with soft pages), and `REFLECT_STANDIN`.
In diagnostics builds `VICTORY_AB=<s>,NAME` flips most of them live (`ab.rs:26`).

## 6. Known bugs and open problems
- **Frame rate.** Not a steady 30 in the busiest areas. Since the cap, no uncapped figure of HEAD exists
  (README Known issues).
- **Wrong texture or gray** for a moment during swaps: by design (stand-in).
- **Interiors lit by lamps** are slightly dim (stand-in).
- **First run of a build stutters** until pipelines are made.
- **Mouths:** the fix is in code (`54a27de5`), but the README still says open. Not confirmed in a run.
- **Trees and props vanish for a frame:** cause unknown. Templates off as a workaround (`2a9cb3f4`);
  `VICTORY_FLASH_WATCH` was added to find it (`flash.rs:74`).
- **The soft-pages path regressed several times, each time fixed in a later commit:**
  - black screens and broken characters (`c55f0ea4`);
  - missing meshes (`c7aed3f9`);
  - mass revert at 11-28 00:45-00:49 (`5468ca39` … `40eb83ac`), restored at `2fe2a4b3`;
  - lost writes (`1306540f`, `a6449044`, `77ffd1ec`, `49994932`).
  - Treat the write-tracking changes as high-risk. Each came with a stress test (`watch.rs` tests, for example
    `no_write_through_views_that_come_and_go_is_lost`).
- **The 11-28 lock/scan "user's changes"** (`ae74b12b`, `a1bd1c0b`): a loading hang (RwLock deadlock, fixed inside
  `a1bd1c0b`), file reads failing with error 998, and possible lost writes (fixed in `49994932`).
- **`PRECISE_BARRIERS`** made host lists fail to close (`E_INVALIDARG`) until `7f70dd4d`. The validity table is
  tuned to the AMD Windows runtime's measured answers.
- **RT** halves fps; VRAM overrun drops it to 8 fps.
- **Code markers:** 166 `shortcut:` comments (the codebase's TODO convention) and 1 TODO/FIXME.

## 7. Build system, toolchain, tests
- **Toolchain:** Rust 1.98.1, target `x86_64-pc-windows-msvc` only (`rust-toolchain.toml`). `.cargo/config.toml`
  holds only the xtask alias: **no `target-cpu`**, unlike RTX3090.
- **Profiles:** `diag` (release with lto off and 16 codegen units, plus `--features diagnostics`;
  `Cargo.toml:82-87`) is the build every measurement uses. With it come:
  - the counting allocator (`copystat.rs:502`);
  - light DRED;
  - the extra log lines.

  `release` is "slightly faster" (README). Any figure here therefore carries diag overhead.
- **New dependency:** `egui =0.33.3` (MIT/Apache).
- **Tests:** 1,487 `#[test]` vs NV 1,424. Among them:
  - the ISA generator;
  - soft-page and guard stress tests;
  - `tests/allocator_memory.rs` (measures commit cost of allocators and card memory, `7086eaea`);
  - DirectStorage order and wake tests;
  - submit-merge stub harness tests.
- **CI:** clippy and tests on `windows-latest` (`ci.yml:20-66`). No cross-compile from Linux, though RDNA4's
  cargo-xwin route should apply.
- **Hooks:** `.githooks/pre-commit` runs `cargo xtask policy --staged` (asset policy). `xtask/src/switches.rs`
  checks that documented switches are read.

## 8. Security / trust review
- **`bin/fidelityfx-2.4.0`** (added `36770da0`, licence `88d63332`; the policy exception is
  `docs/asset-policy.md:26-40`):

  | File | Bytes | SHA-256 | Version resource | Authenticode |
  |---|---:|---|---|---|
  | `amd_fidelityfx_loader_dx12.dll` | 39,184 | `e2191d3c0828be45eb8affd4e3ec0378f2293adc345b772a7170edcf3b021ecb` | FidelityFX Loader 2.3.0.4555 | present |
  | `amd_fidelityfx_upscaler_dx12.dll` | 57,664,272 | `aad4fccccb29084a655f9a4f9f613bd22c8c03fb4a0f8840148cc6543b4ccace` | FidelityFX Upscaler 4.1.2.4555 (FSR 3.1 and FSR 4.1.2 providers) | present |
  | `amd_fidelityfx_framegeneration_dx12.dll` | 29,679,376 | `e6843252f58b0341a0d80f6a20bc0d840643ee95bc48c22cac08745344577bb6` | FidelityFX Frame Generation 4.0.2.4555 | present |
  | `LICENSE.txt` | 1,088 | `30ff9c2b…` | AMD MIT licence | — |

  - **The signature was checked offline,** with Python `cryptography` in isolated mode; the DLLs were never loaded.
    - The PE security directory holds one `WIN_CERTIFICATE` of type PKCS#7 SignedData, 11,536 bytes, at EOF.
    - The Authenticode SHA-256 of each file equals the digest in its `SpcIndirectDataContent`.
    - The `messageDigest` attribute matches.
    - The SignerInfo RSA signature over the signed attributes verifies with the leaf key: "CN=Advanced Micro
      Devices, O=Advanced Micro Devices, ST=California, C=US", serial `0xa5ad09b4…425f`, valid 2024-04-26..2027-04-26.
    - The chain verifies: Sectigo Public Code Signing CA R36 → Sectigo Public Code Signing Root R46 (cross-signed
      by Comodo "AAA Certificate Services").
    - The RFC 3161 timestamps are by DigiCert, 2026-10-23 11:00 UTC; the PE link timestamps are 2026-10-23.
    - Not done: revocation and the Windows trust-store policy.
  - **The loader and frame-generation hashes equal the SHA-256 that NV pins** for FidelityFX SDK v2.4.0
    `Kits/FidelityFX` (`nv:scripts/get-amd-fsr.ps1:15-18`). The 57 MB upscaler is not pinned anywhere else; its
    AMD signature is the only provenance.
  - **Licence:** MIT, notice included; redistribution is allowed. It contradicts our "no binaries in the repo"
    rule, so use NV's hash-pinned fetch instead.
- **Downloads and processes:** there is no network code beyond HLE stubs, which clamp the title to loopback
  (`hle/modules/net.rs:12`). Processes spawned:
  - `warm` children of `victory.exe` itself (`warm.rs:318-334`);
  - the audio-capture child when `VICTORY_AUDIO_CAPTURE` is set (`audio/capture.rs:69-74`);
  - test children.
  - `dxc` runs only in tests (`pipeline/host.rs:1210-1245`).
  - The only PowerShell use outside `play.ps1` itself is `victory-play.cmd:78`, which prints a date stamp.
  - No PowerShell or HTTP fetch in the code.
- **Title code and bytes:** the loader patches embed exact title instruction bytes as compare windows:
  `submit_merge.rs` (39 hex rows), `resolution.rs` (29), `descriptor_sites.rs` (23), `stream_limits.rs` (15),
  `constant_ring.rs` (16), `frame_rate.rs` (13), `title_quality.rs`, `settings_hook.rs`, `stream_pump.rs`,
  `queue_hook.rs`.
  - `fsr_4k.rs:5-7` holds the retail build hash and 16 bytes of the title's SDR mode record.
  - These are short code snippets, not assets, but they break MERGE-PLAN rule 1 as it is worded. NV's
    `frame_rate.rs` shows the fix: length + BLAKE3 hash per site (`nv:frame_rate.rs:111-213`).
- **Cheats** (`title_cheats.rs`) call the game's own functions after a code compare. They are single-player; skip
  them.
- **Nothing suspicious was found:** no obfuscation, no telemetry.

## 9. Merge candidates

**Effort onto NV `d4b5d51`.**
- The lineage differs below the Belobug root, and NV rewrote `draw.rs`, `descriptor/host.rs`, `host.rs`, `shadow.rs`,
  `watch.rs`, `xmem.rs` and `resource.rs` by ±1.5-4k lines each. So "trivial" means a clean `merge-tree` pick or a
  launcher value, "rework" means hand-port of the same design, and "rewrite" means a prerequisite is missing in NV.
- Per-commit `merge-tree --merge-base=<c>^ d4b5d517 <c>` over 58 perf commits: **clean only for `190778f6` and
  `5f7a4421`**. Every other commit conflicts in the files above (listed in the scratch run).

**TAKE (vendor-neutral; each behind its switch, default off until measured on the 5090 + Proton):**

| # | Item | Commits | Phase | Effort | Why / check |
|---|---|---|---|---|---|
| T1 | `VICTORY_GPU_ONLY` | `d5de284e` (+ hle detection `xmem.rs:198-221`, `watch.rs:1937-1980`) | **2** | rework | Removes ~710 MB from guards, askings and refreshes, the exact costs that dominate Proton. Phase-0 counters before/after. Check the title never CPU-touches the pool (lost-write risk) |
| T2 | `bigalloc` | `be01a442`, `c0c63532` | **2** | small rework (Cargo.toml, `copystat` allocator hook) | Wine's heap lock and `virtual_mutex`. Measure `NtAllocateVirtualMemory` counts |
| T3 | DirectStorage `WAKE=one` (and `ORDER=oldest` opt-in) | `f49e421d` (dstorage.rs only) | **2** | rework | The futex herd under Wine. RTX3090's port made both default on unconditionally; keep them opt-in |
| T4 | Translator-contention package: kept views, `HOST_WRITTEN` shards, `DRAW_MEMO`, `THIN_URGENT`, `DYNAMIC_LANES/CHUNKS`, `LIST_HOLDS`, `LIST_VIEWS_OWNED`, `FOUND_SCOPED`, `RECENT_FIND`, `FOUND_HELD`, `ENTRY_QUICK`, `MIRROR_CACHE`, `NULL_COPY`, `TEXTURE_SHARDS`, `PLACED_SHARDS`, `SWEEP_ASIDE`, `LATER` | `190778f6` (clean), `18322650` (texture.rs part), `a2ab1544`, `538cd179`, `1d9baf5f`, `802946fb`, `a93db22d`, `2df9105b`, `cd24a9c9`, `3a8696db`, `edc321aa`, `7814b301`, `caebae24` (mirror part), `979b6958`, `9d657535`, `a50e9c32`, `93e16e07`, `ad97ae75` | **4** | rework (`draw.rs`, `descriptor/host.rs`, `shadow.rs` heavy) | Each was profile-driven with its own switch. Port in this order; measure the translators' line per item |
| T5 | Submit-thread package: `PLAN_AHEAD`/`LONGEST_FIRST`/`SNAP_PIECES`, `QUICK_CLEAN`, `LAND_TELL_FIRST`, `HEAP_TEXTURES_ASIDE` + `COMING_AT_SUBMIT`, `5f7a4421` (clean) | `193c2f33`, `54671d1d` (QUICK_CLEAN part, not `INPLACE_TELL`), `e95d8c92`, `6d6cbb4f`, `47726f06`, `5f7a4421` | **4** | rework | First-visit stalls (36 ms) and fence latency matter for p95 |
| T6 | Our card time: `JOIN_SEND`, `CLAMP_SCAN` + `INDIRECT_BATCH_WIDE`, `SYNC_CACHE_ONLY` | `a2da39a3`, `5a3a631a` | **4** | rework | ~2 ms GPU, fewer `ExecuteCommandLists` into vkd3d-proton. `CLAMP_SCAN` needs runtime `D3DCompile` (NV §0(b) check). Reconcile `SYNC_CACHE_ONLY` with NV's `GROUP_WAITS` |
| T7 | `MESH_SPLIT` (71 over-limit mesh programs) | `6c1670ac`, `09ca6280` | **3** | rework (`lower.rs`, `draw.rs`) | NV by default **emits** such programs with lowered maxima, still over 32 KiB, and refuses them only with `VICTORY_MESH_OUTPUT_STRICT=1` (`nv:emit/lower.rs:5850-5860`: "drivers take them"). That is the AMD behaviour; NVIDIA and vkd3d-proton acceptance is unknown. The alternative is ai2n's linked mesh+pixel output pruning (`0540ff1b`+`21340e72`, ai2n note §9). **Pick one**: the split always fits but does 4x the vertex work; pruning is cheaper where it fits. Raises `TRANSLATOR_VERSION` |
| T8 | ISA test generator | `a501c1c5`, `0240dc3a`, `isa_tests.rs` | **1** (test infra) | rework (emit API) | Runs translated single instructions on the hardware adapter or WARP; for the RTX card under Wine. It finds semantic bugs vendor-neutrally |
| T9 | VRAM ledger | `58d74b7d` (ledger part), `aa92c9a3`, `64de9e12` | **0** (harness) | rework (hooks at NV's allocation sites) | Fills the "VRAM by category" gap (NV §11, PROFILING gap 4) in release builds. It overlaps ai2n's `memstat.rs` (same `SetPrivateDataInterface` trick); take one. ReVIctory's names the maker by call site and splits local from shared memory |
| T10 | Memory: `WINDOW_REUSE`, `COMMIT_VALVE` (re-tune for NVIDIA/Linux), `UP_QUEUE_KEEP_MB` | `3a4aeb18` (windows + valve parts), `dc0accb4` | **5** | rework | −0.3-0.9 GB plus a safety valve. Compare `PRELUDE_POOL` with NV's same-named one before touching it |

**MAYBE (measure or verify first):**

| Item | Commits | Phase | Effort | Reason |
|---|---|---|---|---|
| `PRECISE_BARRIERS` (+ `JOIN_BARRIERS`/`host/rec.rs`, `JOIN_BARRIERS_MORE`) | `08e471ea`, `7f70dd4d`, `7be73c1a`; root `rec.rs` | 4 | **rewrite** (NV has no `rec.rs`) | 750 → 120 drains. Needs vkd3d-proton enhanced barriers. Its validity table was tuned to AMD's runtime. Run its GPU tests (913 pairs) on the RTX card under Proton |
| Soft-page quiet bits / lock-free guarded look | `77ffd1ec`, `1875b3da`, `ee65da86` | 2 | rewrite onto NV `SOFT_VIEWS` | Only if phase-0 shows askings over NV's soft views dominate |
| Title patches: `SUBMIT_MERGE`, `STREAM_RING`/`TEX_JOB_CAPS`, `PUMP_RETIRE`, `CBV_ALIGN`/`RING_PAGES` + `CBV_DIRECT` | `59143e23`+`caaa1354`, `287fecd9`, `1126c68f`, `ed7ebbe7`, `8fa87b75` | 4 | rework: convert compare windows to length + BLAKE3 like NV | +1.2 fps (merge); streaming p95; props popping. The asset rule is the blocker, not the code |
| Launcher values | `play.ps1:198-201` | 4 | trivial | One switch per run on the 5090 + Proton: `PICKED_WRITES=2` (34 vs 46-51 ms busy here; correctness tradeoff), `THIN_THREADS=12` (scale to cores), `PIPELINE_WAIT_MS=50` (stutter vs a frame of missing draws), `WIDE_SPIN=200` |
| `JOIN_BORROW`, `LAND_HELPER` | `6e3fd92c`, `6cb3539e` | 4 | rework | Unmeasured here. Their counter lines are worth having anyway (phase 0) |
| `LEGACY_MUL=data` | `48186c67` | 4/GPU | rework | −5% card time; picture risk; off |
| Shader semantics fixes | `a8927560`, `9c999264`, `9d68d0d4`, `701f39d5`, `f60e7a70`, `653cc442`, `fb3bea9a`, `394f0b5f`, `7cb177af`, `b843acda`, `d9c46a84` | 1/3 | hand-port each | Check each against NV first (some may be solved there). Each raises the translator version |
| Residency-under-pressure rules (gray stand-in, fewer levels, small textures on a full card) and 32 MiB blocks with evacuate/repack | `9c7c6eaf`, `5f74c2d4`, `fda1a956` | 5 | rework (NV `resource.rs`/`pool.rs` ±1.5k) | For 8-12 GB RTX 30/40. Compare with NV's `SLOT_EVICT`/`BUDGET_PACK` |
| Renderer ports 6/7 (root) | see RDNA4 note | 4 | rewrite | Port 6 targets guard waits. Waxy skin under Wine on RDNA4 is unexplained |
| Diagnostic counter lines | "what ended the parts" and "waits that ended a pass" (`3e00cfbe`, `6e3fd92c`), title streaming probe (`1126c68f`; byte-verified sites) | 0 | rework | Cheap attribution; the probe needs hash-based sites |

**SKIP (one line each):**
- `SOFT_PAGES` streaming path as a whole: NV's `SOFT_VIEWS=copies` already covers it.
- `ASYNC_ALIAS`/`ALIAS_GROUP`: moot with NV's soft views.
- The "11:55" legacy path (`xmem/legacy.rs`, `texback/legacy.rs`): a fallback for this fork's own rework.
- `MESH_ONE_DIM` (`f1654756`): duplicate of NV#996 (RDNA4 `9c9a05de`).
- `SIZE_FROM_TABLE` + `TABLE_SIZES`: AMD compiler workaround and its fix. N/A to NV.
- Warm process cap, `WARM_RETRIES`, `WARM_FAULTS`: AMD driver cache and `amdxc64` crashes.
- FSR 4 / `-Fsr4K`, `bin/fidelityfx-2.4.0`: AMD-only or a bundled binary. NV fetches FG DLLs hash-pinned.
- FSR3 frame-generation implementation (`framegen.rs`): NV has its own FSR3 FG and DLSS FG.
- egui overlay and F1 menu: NV has F1/F3. Not needed.
- Cheats, Bink, DSP convolution, title settings edit: off-goal, or NV has its own.
- RT (`-RayTracing`, `BVH_*`, `RT_STAMPS`): MERGE-PLAN skips RT.
- `PORT_CBV`/`-Cbv` (port 5): no gain shown.
- Portable `.cmd`, `play.ps1`: Windows-only.
- RDNA flags (`set_host_rdna`, wide indirect for AMD), X3D lane-core pick (`cores.rs`): hardware-specific. Revisit
  the latter only if the user's CPU is a dual-CCD X3D.
- `ae74b12b`/`a1bd1c0b` `watch.rs` parts: introduced the bugs fixed in `49994932`. Take only together with that fix,
  if at all.

**Verdict for MERGE-PLAN.md:**
- **Phase 0:** T9, the VRAM ledger, joins the harness. Add the "what ended joined parts / waits that ended a pass /
  refresh-flush split" counters.
- **Phase 1:** T8, the ISA test generator, as infrastructure. Shader fixes only after checking them against NV.
- **Phase 2:** T1 `GPU_ONLY` is first, with the highest Linux value. T2 `bigalloc`, and T3 `DSTORAGE_WAKE=one`
  (`ORDER` opt-in). The soft-page quiet bits stay MAYBE.
- **Phase 3:** T7, the mesh split, after a validation count on NV.
- **Phase 4:** T4, then T5, then T6, one switch per measurement. Then MAYBE `PRECISE_BARRIERS` and the
  hash-converted title patches (`SUBMIT_MERGE` first).
- **Phase 5:** T10, plus the residency rules for small-VRAM cards.

Expected value, honestly: on the same CPU, NV already reaches ReVIctory's CPU-side level. These items are
incremental; each is worth 0.5-5 ms on Windows. The Linux-specific upside is concentrated in T1-T3, where
Wine multiplies the costs they remove.

**Known conflicts with other forks:**
- RDNA4-linux shares the Belobug root, so its items and these overlap in `xmem.rs`/`watch.rs`. Its `WINE_MAP`
  touches the same title-view paths as soft pages and `GPU_ONLY` detection: port `GPU_ONLY` after `WINE_MAP`.
- RTX3090 already has part of `ae74b12b` (the draw.rs/shadow.rs hunks), DirectStorage order and wake, and the
  submit merge. If RTX3090 items are ported first, skip those hunks here.

## 10. Open questions
1. Did the README's runs (11-28 041402/041610) use a saved FSR profile? FSR Quality has the same input size, so this
   matters only for Balanced/Performance or for frame generation, and the logs (not in the repo) would settle it.
2. What is HEAD's uncapped rate? Every figure since 11-28 02:22 is capped at 30.
3. Does the title ever write the render-target aliasing pool from the CPU or through a kernel call? `GPU_ONLY`
   assumes never. One logged run with a write probe on the pool would settle it.
4. Does vkd3d-proton expose `EnhancedBarriersSupported` on NVIDIA, and does it accept the barriers `groups.rs`
   plans (AMD's runtime refused 825 of 1,377 before `7f70dd4d`)? Run the 913-pair GPU test under Proton.
5. Do the 71 over-32 KiB mesh programs, which NV emits by default with lowered maxima, draw correctly on NVIDIA
   (Windows driver, and vkd3d-proton/dxil-spirv with `VK_EXT_mesh_shader`'s output-memory limit)? If yes, neither
   `MESH_SPLIT` nor ai2n's pruning is needed. Correction to the ai2n note: NV refuses them only with
   `VICTORY_MESH_OUTPUT_STRICT=1`.
6. Are ports 6 and 7 "waxy skin" only a Wine/RADV effect? ReVIctory plays them on Windows. Is the waxy skin related
   to the blendshape bug (`54a27de5`)? RDNA4 lacks `SIZE_FROM_TABLE`, so probably not.
7. Under Wine, does `bigalloc`'s `VirtualAlloc` path contend on `virtual_mutex` less than Wine's own heap
   large-block path? Measure `NtAllocateVirtualMemory` and `NtFreeVirtualMemory` counts.
8. Does DXVK implement `RegisterVideoMemoryBudgetChangeNotificationEvent`? Without it the VRAM policy reacts once a
   second.
9. With NV's line and relay, does `SUBMIT_MERGE` still save 3 ms? ReVIctory's join limits (`JOIN_PARTS` 8,
   `JOIN_LISTS` 48) are NV's too.
10. `PICKED_WRITES=2` "smoother" (34 vs 46-51 ms busy): is that a speed effect or an artefact of fewer stale
    refreshes? It adds landing work.

## 11. Instrumentation & profiling inventory

| Tool | Where (file:line) | Measures | Enable | Overhead | Wine/Proton |
|---|---|---|---|---|---|
| Frame meter, frame-rate line | `crates/victory-gpu/src/host.rs:10688-10760` (`Meter`, counted at `:11494` after `swap_chain.Present` `:11485`); lines on their own thread (`VICTORY_METER_THREAD`, `:10654-10660`) | Rendered fps, ms, draws per frame; every 1 s, more every 5 s | always (release) | small (lines off the present thread) | works |
| Card clock | `host.rs:964-1050` (`CARD_CLOCK_US`, `card_clock_watch` `:1011`, `card_clock_line` `:1041`) | GPU idle, idle behind the submit thread, "title had not submitted" | always | one thread plus fences | works; timeline semaphores [unverified precision] |
| Preparing split | `host.rs:1053` (`PREPARING`), `:906` labels | Submit-thread phases: refreshes, card steps, write-watch asks, copies, landing | always | atomics | works |
| Thin (translators) line | `list/thin.rs:656` (`line`) | Translators' time, resource making, lock waits by lock, longest list, lateness | always | atomics | works |
| Memo line, "copies by kind" | `draw.rs` memo counters (`7814b301`), `54671d1d` | Tables made, fresh, templated, memo hits; bytes and ms copied per copy kind | always | small | works |
| HUD (F3) and Performance tab (F1) | `overlay/ui.rs:187-240` (`Stats`), `:246-256` (`shown_rate`), `overlay/feed.rs:31-140`; on with `VICTORY_OVERLAY` (`overlay.rs:33`), panel `VICTORY_PANEL` (`overlay.rs:87`) | fps, frame ms, p90, 1% low, longest, card busy, submit ms, copies, draws, dropped, VRAM local/budget/dedicated/shared, commit and RAM, per-core CPU, texture queue, pipelines by source, FG presented vs real | F3/F1 | egui meshes on the swap chain; "costs some" (`findings.md:84-86`) | likely works: DXGI budget via DXVK, psapi via Wine [unverified] |
| VRAM policy line | `vram.rs:451` (`tick`), budget event `vram.rs:22-24` | Budget, use, categories, holes, blocks freed, evictions, every 5 s | on (`VICTORY_VRAM_POLICY`) | small | budget via DXVK `VK_EXT_memory_budget`; change event [unverified] |
| VRAM ledger | `ledger.rs:1-80`, `:286` (line), `SetPrivateDataInterface` `:169-176` | VRAM and shared memory by maker (call site or name); 20 top makers and 20 largest objects every 5 s | on (`VICTORY_VRAM_LEDGER`) | per-object private data | vkd3d-proton private data [unverified release callback] |
| Other programs' VRAM | `others.rs:33` (`VICTORY_VRAM_OTHERS`) | What other processes hold of the card | on | small | likely Windows-only APIs [unverified] |
| Commit line and valve | `commit.rs:232` (`line`); memory split in `copystat.rs` (diag) | Private = card + PC-for-card + rest; allocator command memory; valve state | release (valve), diag (split) | small | Wine commit accounting differs |
| Card spans | `host/spans.rs:76` (`VICTORY_CARD_SPANS=1`) | Card working time per title queue, per submission (timestamps, no serialising) | opt-in | timestamp queries | works if vkd3d timestamps do [unverified] |
| RT stamps | `host/rtstamps.rs:30` (`VICTORY_RT_STAMPS=1`, 1,024 pairs per list) | Card time of builder and structure-reading dispatches | opt-in | moderate | as above |
| GPU per-list timing | `host.rs:2160-2167` (`VICTORY_GPU_TIMING`, diag) | Each list run alone and timed; slow lists logged with commands | diag | **high: serialises** | — |
| DRED | `host.rs:2082-2090` (`VICTORY_D3D12_DRED`=1/light/faults, diag) | Breadcrumbs, fault address | diag (launcher: light / faults) | light/faults small | use `VKD3D_CONFIG=breadcrumbs` |
| Timeline (Chrome trace) | `timeline/record.rs:467` (`VICTORY_TIMELINE`) | Spans, waits, wakers; for example "the host's Present" at `host.rs:11484` | opt-in | moderate while recording | PE import wrapping [unverified] |
| Sampling profiler, stacks | `victory-loader/src/profile.rs:107` (`VICTORY_PROFILE=<from>,<to>,<ms>,<file>`), `stacks.rs:27` | Busiest threads' stacks as module+rva (PDB from the same build) | opt-in | suspends threads | Suspend/GetThreadContext work; symbols are module+rva |
| Frame record/replay | `replay/record.rs:61` (`VICTORY_RECORD`, overlay Tools `ui.rs:1453`), `apps/victory/src/replay.rs`, `docs/replay.md`, `docs/card-time.md:10-26` | One frame's GPU work offline: `--awake`, `--loops`, `--timing detailed`, `--compare`, edits (`--skip-clamps`, `--join-parts`, `--merge-barriers`, `--clamp-scan`, `--skip-shader`, `--retranslate`), `--pixel x,y` | diag; ~7 GB capture | capture pause | vendor-tagged captures; needs `--awake` (clocks) |
| A/B live toggling | `ab.rs:26` (`VICTORY_AB=<s>,NAME[,…]`) | Flips switches every s seconds in one run | diag | none | works |
| Write-tracking self-checks | `watch.rs:3783` (`VICTORY_SOFT_QUIET_CHECK`), `shadow.rs:4685` (`VICTORY_REFRESH_CHECK`), `host/upcheck.rs:33` (`VICTORY_UPCOPY_CHECK`) | Skipped pages that were wrong; why a stale page refreshed; stale up-copies | opt-in | high (checks) | works |
| Flash watch, pop watch, watched and stale draws | `flash.rs:74` (`VICTORY_FLASH_WATCH`), `popwatch.rs:46`, `watchdraw.rs:40` (`VICTORY_WATCH_DRAW`), `:828` (`VICTORY_STALE_DRAW`), `descriptor/host.rs:618` (`VICTORY_WATCH_FLAP`) | Work dropped for one frame, texture pops, a program's bindings and stale buffer reads, slots that flap | diag | moderate | works |
| Fault book, PNG capture, memory map | `faultbook.rs:87`, `capture.rs:15`, `copystat.rs:649` (`VICTORY_MEMORY_MAP`) | Write faults by site; frames; address-space walk | diag | moderate (the map walk stalls) | `VirtualQuery` emulated [unverified] |
| DirectStorage log and 5 s line | `hle/modules/dstorage.rs:759` (`VICTORY_DSTORAGE_LOG`), `:779` | Every request with times; requests/s, enqueue → status, `read_ms_mean`, longest request | log opt-in; line always | small | works |
| Title probes | `hle/src/title_stream.rs:348` (`VICTORY_TITLE_STREAM_PROBE`, on), `title_settings.rs:80` (`_SETTINGS_PROBE`, on) | The title's own streaming globals (ring in flight, job lists waiting or held) and its live quality levels | on (read-only) | small | works; byte-verified title sites (asset rule) |
| Shader and translation diagnostics | `emit/bitcode/census.rs:63` (`VICTORY_SHADER_CENSUS`), `emit/mod.rs:556` (`VICTORY_WAVE_WHY`), `victory shader-info --ops/--disasm`, `isa_tests.rs` | Opcode census, why a program keeps a wave size, ISA conformance | command or env | — | tests need a D3D12 device (WARP or hardware) |
| Pipeline source log, warm | `pipeline/library.rs:110` (`VICTORY_PIPELINE_CACHED_MS`), `94bea2ad`; `apps/victory/src/warm.rs:130-160`; `pipeline/known.rs:671` (`VICTORY_WARM_FAULTS`) | Library, library-recompiled, driver-cache or fresh, by time; warm per-pipeline times; compiler crash sites | always / commands | — | driver-cache semantics differ (NVIDIA/vkd3d) |
| Crash, hang and last words | `victory-loader/src/minidump.rs:63` (`VICTORY_DUMP`), `:193` (`VICTORY_HANG_DUMP`, 20 s without a frame), `victory-core/src/last_words.rs:157-163` (`VICTORY_RESERVE_MB`), `crash.rs` | Full-thread minidumps on crash or hang; OOM and stack-overflow lines written without allocating | always | none | Wine minidumps are limited [unverified] |
| Logging | `victory-core/src/logging.rs:48` (`VICTORY_LOG_FILE`) | Everything above | `-Log` | low | works |
| Allocator and commit test | `crates/victory-gpu/tests/allocator_memory.rs` | Commit cost of command allocators and card memory | `cargo test` | — | needs D3D12 |

**Gaps:**
- (1) Nothing attributes Wine's Unix side; same as the other forks.
- (2) The HUD and the frame lines are rich, but no machine-readable per-frame CSV exists.
- (3) `GPU_TIMING` serialises. `CARD_SPANS` and `RT_STAMPS` are the non-serialising alternatives; generalise them
  per pass (PROFILING item 2).
- (4) RAM by category exists only in diag (the copystat split). The ledger covers VRAM and shared memory in
  release.
- (5) No counter of `VirtualProtect`/`GetWriteWatch` calls and time per thread in release. The "asking the write
  watch" ms exists, but not calls and faults.
- (6) All numbers come from diag builds with the counting allocator; there is no release-build baseline.
- (7) No benchmark harness. Measurements are named runs and replays; scenes are not fixed.
