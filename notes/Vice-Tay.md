# Vice-Tay — deep-dive notes

Repo: `/home/user/repos/Vice-Tay` (TaynanGT/Vice-Tay), `main` HEAD `fe7c6e52` (2026-11-27 19:56 -0300), 1,280
commits in all, 659 in `0a43566532..main` (208 merges). 21 remote branches fetched as `origin/*`; `nv/main` (=
VIctory-NVIDIA `d4b5d517`) and `up/main` (= Marvisak `63bcca43`) are fetched as refs. The `v2026.11.*` tags in the
clone are VIctory-NVIDIA's (they point at nv commits such as `8fc22547`), not Vice-Tay releases.
Evidence labels: `[code-verified path:line]`, `[docs-only]`, `[unverified]`. Paths are relative to the Vice-Tay root
unless prefixed `nv:` (VIctory-NVIDIA `d4b5d517`, read with `git show nv/main:<path>`).
Merge simulations: `git merge-tree --write-tree --merge-base=<c>^ nv/main <c>` in a scratch mirror clone (deleted
afterwards); the four clones were not touched. Nothing was built or run.

---

## 0. TL;DR

- **What it is.** A Windows fork tuned on one RTX 4090 + Ryzen 9 9950X3D PC, run by Taynan Piza / TaynanGT with
  Claude agents (79 Claude-authored commits, 225 `Co-Authored-By: Claude Opus 5.5` trailers in range). It was
  **rebuilt on 2026-11-26 on codec-d/cool_fox `f4b48ad7`**, the tree trustno1 calls "CGBJ's renderer". It then
  merged avatarmanz/VIctory-7900XTX up to `126acb35` and about 150 community PRs. README §"Development Paused"
  asks for optional ETH/USDC donations for AI credits until 30 Nov. That text is README-only; no code references it
  `[code-verified: grep finds the address only at README.md:10]`.
- **Lineage correction (important for porting).** By git ancestry Vice-Tay is on the old line: merge-base with
  nv/main is `0a43566532`. **By content, though, it is a sibling of nv's foxhound line.** Both contain codec_d's six
  cool_fox commits with *identical trees*: Vice-Tay `e05d4633…f4b48ad7` = nv first-parent `f5847e62…545f8901`, tree
  `832b1ea5` at the end. So the real common ancestor for ports is cool_fox `f4b48ad7` / nv `545f8901` (11-25
  22:33 PST), not `0a43566`. Still, divergence is large: only 13 of 451 non-merge commits are patch-equal in nv;
  92 `VICTORY_*` switches exist only here; a whole-tree 3-way merge from `f4b48ad7` conflicts in 70 files. Port
  commit by commit.
- **Most valuable (1), Linux: the view-tree wineserver** (`70ac49d8`, nullexxx, 2026-11-27 07:14:57 UTC). It is a
  source patch to Wine's `server/mapping.c`, not a binary, and changes no layer code. It replaces wineserver's
  linear per-process view list searches with a red-black tree. README claim: one RTX 5080 under GE-Proton11-14 went
  from **2.7-4 fps (copies 190-294 ms/frame) to about 20 fps (22-25 ms)** `[docs-only, README.md:201]`.
  - It is vendor-neutral and is the best NVIDIA+Proton figure on record.
  - It very likely explains much of our collaborator's 4.5 fps on stock GE 10-34 (§4.1).
  - GE-Proton master carries an equivalent upstream patch (em-fixups `0078`, fetched and compared).
- **Most valuable (2): DLSS SR without Streamline.** `crates/victory-hle/src/modules/fidelityfx/dlss.rs` (2.9k
  lines) calls the driver's NGX core (`_nvngx.dll`, found through the registry) by its C exports. It serves the
  title's FidelityFX upscaler contexts with DLSS.
  - README reports it **working under Proton** on an RTX 5080 (driver 620.73.04, DLSS 310.9.16): 19.8 → 22.8 fps
    with DLSS Quality `[docs-only, README.md:209]`.
  - nv's Streamline path has no Proton run. This is the documented fallback for MERGE-PLAN check 0.3c.
- **Most valuable (3): NVIDIA 32-lane shader correctness nv lacks.**
  - wave64 `ds_bpermute_b32` scoped to 32-lane halves (`9bb7dbff`, port of upstream `0665a0e8`/#573). nv refuses
    those programs: `"a lane permute across two host waves"` `[code-verified nv:emit/lower.rs:6311-6313]`.
  - **Paired wave64** (`5e588e8d`, #208) for 29 hash-listed shadow-mask, water and sky programs, each said to fix a
    visible artefact on NVIDIA. About 0.1 ms/frame on a 4090 `[docs-only]`.
  - Fused legacy MAD (`8f40c451`).
  - Unconditional single-latch canonicalisation for dxil-spirv (`80583441`). It cherry-picks onto nv with only a
    `TRANSLATOR_VERSION` conflict.
  - resinfo unused extents → 0 (branch `fix/resinfo-unused-extents`).
- **Most valuable (4): small Wine CPU fixes.**
  - Placeholder reservations tracked in a bitset, because Wine lacks `NtQueryVirtualMemory` class 7. This avoids
    "~13,700 `VirtualQuery` per frame" (`fcded4eb`, #294) `[code-verified crates/victory-gpu/src/watch.rs:1779-1793, 2195-2197]`.
  - Known views are skipped in write-watch batches.
  - The composer root signature is built in code instead of `[RootSignature]` HLSL (`6a029db3`, #222).
- **The numbers, checked.**
  - "Rendered" fps never includes generated frames. The FG proxy counts one real frame per proxy `Present`;
    generated frames come from AMD's callback counter; presented frames from `GetLastPresentCount`
    `[code-verified crates/victory-gpu/src/framegen.rs:984-1056]`.
  - `424fb3f6`/`e9a30f4f` are **local builds absent from the repo**. PR #329 (branch `feat/ultrareview-series-s-4k`)
    is only the Series S 4K output patch.
  - The 16 → 26.7 fps at 4K is a *combined* configuration: card buffers from 64 KiB, GPU-placed constants, a 4 GiB
    BAR window pool, and texture/descriptor changes. nv's `victory play` already sets the main lever,
    `VICTORY_CARD_BUFFERS_MIN_KB=64` `[code-verified nv:apps/victory/src/play.rs:66]`.
  - "GPU read-through" = `VICTORY_PLACED_FILL_REDIRECT`. nv has two equivalent, off-by-default switches
    (`VICTORY_PLACED_READS`, `VICTORY_PLACED_FILLS`), so this enters the plan as an A/B, not a port.
- **RAM.**
  - The placed-view leak fix (#27: 34.9 M records, 16.7 GB after 70 min) **is already in nv `d4b5d51`**, through
    nv PR #58 (`502f54ce`) `[code-verified nv:crates/victory-gpu/src/descriptor.rs:1197-1215, 1379-1400, 1939-1990]`.
    It is not our remaining growth candidate.
  - New lever: 4 KiB small-texture placement saved **3.2 GB RAM + 3.4 GB VRAM** on the 4090 `[docs-only]`.
    nv's launcher forces the 64 KiB AMD workaround (`VICTORY_POOL_SMALL=0`, `nv:apps/victory/src/play.rs:92`).
- **Linux caveats.**
  - `linux/play.sh` runs Proton's `wine` directly ("`proton run` exits 1 with no output for victory.exe").
  - It lags `play.ps1`: no automatic card-memory profile, no fill redirect, DRED `light`.
  - Nothing shows play.sh itself was run on NVIDIA. The RTX 5080 DLSS run was under Steam's pressure-vessel
    (`/run/host/usr/lib/nvidia/wine` in the README).
- **Security.** No downloader or network code in the layer; HLE `net.rs` clamps to loopback, and play.sh adds
  `unshare -rn`.
  - `linux/wineserver/build.sh` clones GE-Proton at a tag (not a commit) and runs part of GE's own prep script.
  - No signature or hash checks on the user-supplied NGX/AMD DLLs.
  - `#362` makes all Xbox licences report inactive (a behaviour risk; skip it).

---

## 1. Identity and lineage

**Remote:** github.com/TaynanGT/Vice-Tay (published as a standalone repo, "not as a GitHub fork, with the whole
history", README at `9baec747`:187-194).

**Authors**, in `0a43566532..main`:

| Author | Commits |
|---|---|
| Taynan Piza | 264 |
| local (avatarmanz) | 131 |
| Claude | 79 |
| TaynanGT | 27 |
| gomeaw | 13 |
| feanorsun | 10 |
| codec_d | 6 |
| about 60 PR authors | 1-5 each |

The whole history adds Marvis 104 and fxceless 18.

**Timeline (first-parent, from `git log --first-parent 0a43566532..main`):**
1. `e05d4633`…`f4b48ad7` (codec_d, 11-25 14:43-22:33 PST): **codec-d/cool_fox**. It is "VIctory-7900XTX
   (0a43566) with RTX 5090 fidelity & 32 GB RAM optimizations", plus "Port NVIDIA Wave32 lowering…", the bindless
   refresh scope, pool back-off and the pareto-residency build. `e05d4633`'s parent is `0a43566532`.
2. `8ade3ab8`…`c7a4fb2d` (Claude, 11-26 04:13-05:32 -0300): the **rebuild**. "HLE: … from Vice-Tay — Ported from
   TaynanGT/Vice-Tay" (`c1baeca4`) carries an earlier Vice-Tay's fixes onto cool_fox. `c7a4fb2d` "Publish as
   Vice-Tay, a repository of its own". README then: "It started from codec-d/cool_fox (now taken down), which is
   avatarmanz/VIctory-7900XTX with work for NVIDIA cards on top" `[docs-only, c7a4fb2d:README.md:14-17]`.
3. 11-26: merges of avatarmanz main:
   - `a9400a6d`, `722c0e1c`, `0dec5dcc`;
   - `c9c932cb` (PR #37, 179 commits, 118 by `local`; brings renderer port 7);
   - `2de99801`;
   - `126acb35` (PR #63).

   Also the fork batches #29 and #116, and the placed-view leak fix #27.
4. 11-27: about 150 PRs. The notable ones:
   - #158 "Bring VIctory-NVIDIA rendering and input fixes" (8 commits from nv's **old** line at `9d6300f`, listed in
     `docs/victory-nvidia.md:6-18`);
   - #208 paired lanes;
   - #222 GE-Proton composer/launcher;
   - `70ac49d8` the view-tree wineserver;
   - #277 DLSS under Proton;
   - #294 placeholders;
   - #344/#374 the fill redirect.
5. 11-27 19:56 -0300: development paused.

**On "CGBJ":**
- No Vice-Tay file names CGBJ.
- nv's own `63957271` (11-26) is titled "CGBJ's renderer, …" and says "Renderer: codec-d/cool_fox f4b48ad (GPL-3.0)
  with this fork's NVIDIA fixes on top" `[code-verified: git log -1 63957271]`.
- So "CGBJ" = codec-d/cool_fox. Its tip `f4b48ad7` sits in Vice-Tay with its original hash.
- nv's live foxhound line carries a re-hashed copy of the same six commits: `545f8901` is on nv's first-parent line,
  with tree `832b1ea5` = Vice-Tay `f4b48ad7`'s tree.
- The LEADERBOARD lists CGBJ among takedowns "for ToS violations around 27 Nov"; this matches the README's "taken
  down by its author".

**Lineage facts:**

| Fact | Evidence |
|---|---|
| `git merge-base main nv/main` = `0a43566532`; with `up/main` = `ffe310eb` | git |
| Shared trees with nv in `0a43566..main`: exactly the 6 cool_fox commits | tree-hash intersection |
| Patch-equal in nv: 13 of 451 non-merge commits | `git rev-list --cherry-mark` |
| These 13 are: the 6 codec_d commits, `08b88b82` (frame-rate step), `00eaf47c`, `8d56dd95`, `724e9527`, and the three leak-fix commits `ce914907`/`d3626d25`/`f07e54a2` | nv got the leak fix via its PR #58 |
| Subject-equal in nv: 15 | — |
| nv also took avatarmanz's "Renderer port 1" commits by subject | — |
| `VICTORY_*` literals: VT 466, NV 555; VT-only 92, NV-only 181 | `git grep` set diff |
| Whole-tree merge `merge-tree --merge-base=f4b48ad7 nv/main main`: 70 conflicted files, 66 under crates/apps | scratch run |

**Why it exists:** to play the title on the owner's RTX 4090 at 30 rendered fps "with correct visuals"
(README.md:20). It does this by aggregating avatarmanz/Belobug/fxceless/upstream fixes with measured A/B runs
(`docs/tests.md`, `docs/measurements.md`, `docs/findings-rtx4090.md`).

---

## 2. Architecture as this repo has it

The crate layout is the shared one: `apps/victory`, `crates/victory-{core,formats,game,gpu,hle,loader,pe,pipeline,shader}`,
`xtask`. The end-to-end path is cool_fox's, which is also nv's starting point, so nv §2 describes it. Only Vice-Tay
specifics follow.

- **apps/victory:**
  - `run.rs`: launch; display/upscaler patches via `fsr_4k.rs`.
  - `fsr_4k.rs`: Series X 4K FidelityFX title patches. They are keyed by the retail BLAKE3 `b99f876b…` at `:5`, and
    each instruction is compared before it is written (`:95-160`).
  - `shader/scan.rs`: pretranslation with a cache-key check (`shaders --if-needed`).
  - `warm.rs`: batches of 40 per worker process, idle priority.
  - `translate/host_wave.rs`.
  - `agility.rs` with `build.rs`: opt-in Agility exports, `VICTORY_AGILITY_SDK=1`.
- **victory-loader:**
  - `resolution.rs` (+`ui_plane.rs`, `viewbox.rs`): avatarmanz's render-scale / own-upscaler / output patches
    (`VICTORY_RENDER_SCALE`, `VICTORY_UPSCALER`, `VICTORY_OUTPUT`, `VICTORY_UI_PLANE*`).
  - `frame_rate.rs`: `VICTORY_FRAME_INTERVAL_MS`, `VICTORY_TITLE_FPS`; the same commits nv has.
  - `working_set.rs`: `VICTORY_WORKING_SET_MB`.
  - `descriptor_sites.rs`: avatarmanz port 2.
- **victory-hle:**
  - `fidelityfx.rs` interposes the title's FidelityFX upscaler and serves it with host FSR
    (`amd_fidelityfx_upscaler_dx12.dll`) or with `fidelityfx/dlss.rs` (NGX).
  - `fidelityfx/native_framegen.rs`: FG inputs from the title's own loader.
  - `gameinput/dualsense.rs`, `dualsense/feedback.rs`: own HID DualSense/DS4.
  - `gameinput/mouse.rs`: Raw Input mouse device.
  - `dsp.rs` + `dsp_convolve.rs`.
  - `xmem.rs`: `on_wine()` at `:37-45`; `SEC_COMMIT` sections under Wine at `:720-724`.
  - `net.rs`: loopback-only clamp, `:1-17`, unchanged from upstream.
- **victory-gpu:**
  - `framegen.rs`: AMD FidelityFX SDK 2.4 frame-generation swap chain.
  - `host/card_steps.rs` (+`redirect_stats.rs`): the fill redirect.
  - `host/place.rs`: placed copies and `VICTORY_PLACED_CONSTANTS`.
  - `shadow.rs`: host and card copies; VRAM tiers at `:538-561`.
  - `descriptor.rs`: placed-view shapes and the ownerless cap.
  - `descriptor/host.rs`.
  - `watch.rs`: guards, write watch, placeholders.
  - `pool.rs`: `VICTORY_POOL_SMALL`.
  - `compose.rs`: two-plane composer, code-built root signature.
  - `port*.rs`: avatarmanz renderer ports 1/2/5/6.
  - `host/rec.rs`: avatarmanz joined barriers.
  - `host/upq.rs`, `host/mapping_fence.rs`, `host/prelude_pool.rs`, `host/title_stock.rs`.
  - `host/panel.rs` + `panel/gpu_load.rs`: PDH-based GPU load.
  - `lightprobe.rs`, `texstore.rs`, `texlate.rs`, `loadprobe.rs`.
- **victory-shader:**
  - `emit/paired.rs`, `paired_fp32.rs`, `wave64_after_loop.rs`, `loop_regions.rs`: paired wave64.
  - `loose_lds.rs`.
  - `bitcode.rs` `single_latches` (`:515-640`, called from `emit/shader.rs:955`).
- **xtask:** `policy.rs` (asset policy), `switches.rs` (every `VICTORY_*` named in docs must appear quoted in Rust;
  #49).
- **linux/:**
  - `play.sh`: the Proton launcher;
  - `wineserver/{README.md, build.sh, view-tree.patch}`.

What nv has and Vice-Tay lacks (file set diff): `apps/victory/src/{play.rs,native_1440p.rs}`, `streamline*.rs`,
`host/{menu,font,two_queues}.rs`, `gameinput/playstation.rs`, `mnk.rs`, `bink.rs`, `dsp/convolve.rs`, `emit/lds.rs`,
`water_tile_append.rs`, `gpudetile.rs`, `heap_marks.rs`, `sampled.rs`, `pipeline/samplers.rs`, `save_share.rs`,
`indirect/merge.rs` and `victory-formats/src/bcpack-tables.bin`. Vice-Tay loads the BCPack tables from a local file,
`VICTORY_BCPACK_TABLES` (#366).

---

## 3. What this fork changes vs its base (one entry per change)

The base is cool_fox `f4b48ad7` (= nv `545f8901`). Entries are grouped by area. Each gives files, mechanism, why,
claimed vs verified, default and knob, and risk/vendor.

### 3.1 Linux / Wine / Proton

**L1. View-tree wineserver** (coordinator lead 1).

| Field | Detail |
|---|---|
| Commit | `70ac49d8` "Build an opt-in indexed Wineserver for GE-Proton11-14" (nullexxx = "alex", 2026-11-27 07:14:57 UTC) |
| Files | `linux/wineserver/view-tree.patch` (165 lines), `build.sh` (135), `README.md` (22); README Linux section (`README.md:192-201`); `xtask/src/policy.rs` (allow-lists the `.patch`) |
| Code changed in the layer | none |

- **Mechanism.** The patch adds `struct rb_entry tree_entry` and `struct process *process` to Wine's
  `struct memory_view`, with one global `rb_tree view_tree` keyed by (process pointer, base)
  `[code-verified linux/wineserver/view-tree.patch:22-58]`.
  - `find_mapped_view` becomes `rb_get` (`:103-115`).
  - `find_mapped_addr` and `is_valid_view_addr` become nearest-at-or-below and nearest-above searches (`:60-100`,
    `:118-143`).
  - `add_process_view` does `rb_put` (`:146-153`); `free_memory_view` does `rb_remove` (`:158-163`).
  - The per-process list stays, for load order.
  - Logic reviewed and correct, under the same "views never overlap" invariant Wine's own `is_valid_view_addr`
    enforces.
- **Comparison with GE's patch.** I fetched GE's `patches/wine-hotfixes/em-fixups/0078-server-store-process-views-in-an-rb-tree.patch`
  (Ahmet Dedeler, 2026-11-25, "Based on a patch by UwUCammie"). It is the same idea, with a per-process tree, and
  measures 140 → 42 µs per 64 KiB map+unmap at 20k views and 257 → 41 µs at 40k (x86_64 Wine on macOS).
- **Build.**
  - `build.sh` clones `proton-ge-custom` at tag `GE-Proton11-14` with depth 1, plus the `wine`/`wine-staging`
    submodules (`build.sh:81-87`).
  - It runs section 2 of GE's `protonprep-valve-staging.sh` unchanged (`:89-95`) and applies the patch (`:98`).
  - It configures only for `config.h` and compiles `server/*.c` with gcc (`:100-113`).
  - It copies the GE folder to `GE-Proton11-14-viewtree` and swaps `files/bin/wineserver`, keeping
    `wineserver.ge` (`:115-134`).
  - It refuses any Proton whose `version` file is not `GE-Proton11-14` (`:40-46`).
- **Why.** "the title keeps 90,000 to 136,000 mapped views alive and maps or unmaps about a thousand a second… those
  searches took 37–43% of a core in `perf`" `[docs-only, linux/wineserver/README.md:3-8]`.
  - ntdll holds `virtual_mutex` across the server call (RDNA4 §3.1.1). So every fault, `VirtualProtect`,
    `VirtualQuery` and `GetWriteWatch` of every thread queues behind the slow server.
- **Claimed:** RTX 5080, Series S, "the same build and settings": opening area 2.7-4 fps with 190-294 ms/frame of
  copies on stock GE-Proton11-14, about 20 fps with 22-25 ms on the patched server `[docs-only, README.md:201]`.
  - The same text appears in the commit. No log, run length, driver or launch line is in the repo.
  - The commit body says only the *build* was validated, on "Ubuntu 24.04 under WSL2". The gameplay numbers' run is
    not described.
- **Default and knob:** opt-in. `linux/play.sh:17-19` prefers `~/.steam/root/compatibilitytools.d/GE-Proton11-14-viewtree`
  when `files/bin/wineserver.ge` exists.
- **Risk.**
  - Vendor-neutral: a wineserver change.
  - The build trusts a moving git tag and executes GE's script.
  - It is only for GE-Proton11-14.

**L2. `linux/play.sh`** (`6a029db3` #222 by Zeev Melumian, `0cb3131a`).

Details are in §4.1. Key verified facts:
- It runs `$PROTON/files/bin/wine` directly. `proton run` is used only to build the prefix (`play.sh:39-45`).
- It sets the NVIDIA settings by hand (`:23-36`).
- `WINEDLLOVERRIDES="d3d12,d3d12core,dxgi,d3d11,d3d10core,d3d9=n"` (`:48`).
- `VKD3D_SHADER_CACHE_PATH` (`:46`).
- It runs `shaders --if-needed` first, then `run Z:\…\game_scarlett_master.exe --console <c> --execute` inside
  `unshare -rn` with only loopback up (`:49-55`, `:58-65`).
- It needs Microsoft `d3dcompiler_47` via winetricks (`:7-8`).

Risk: it lags `play.ps1` (§4.1).

**L3. Composer root signature in code** (`6a029db3`).
- **Change:** `compose.rs:148-214` builds the two-plane composer's root signature with
  `D3D12SerializeRootSignature`. The old `#define RS … [RootSignature(RS)]` is gone, and the targets drop to
  `vs_5_0`/`ps_5_0` (`:218`).
- **Why:** "`[RootSignature]` attribute, which Wine's d3dcompiler does not compile".
- **Verified:** yes. Every other runtime HLSL pass still uses `[RootSignature(RS)]`: `indirect.rs:80, 641, 1052,
  1221, 1467, 1630`, `host.rs:2145, 2153, 3255`, `ambient.rs:375-527`, `host/send.rs:68`, `host/awake.rs:28`,
  `host/upcheck.rs:47` and `descriptor/host.rs:5864`. **So native `d3dcompiler_47` stays mandatory.**
- nv's `compose.rs` still uses the attribute (`nv:crates/victory-gpu/src/compose.rs:31,38,115-116,123`).
- Vendor: neutral.

**L4. DXIL loop-latch canonicalisation, always on** (`80583441` / PR #198, port of fxceless #257 by Ortomanic).
- **Change:** `Module::back_edges` and `Module::single_latches` (`crates/victory-shader/src/emit/bitcode.rs:515-635`),
  called unconditionally after phis are filled (`emit/shader.rs:955`).
- **Mechanism:** a loop header with several back edges gets one latch block with joining phis. A block that
  continues two loops gets an extra branch-only block.
- **Why:** dxil-spirv's `cfg_structurizer.cpp` asserts on more than one back edge. Under Proton the
  Abort/Retry/Ignore dialog stops the pipeline compile (doc comment at `:548-562`).
- **Relation to RDNA4:** same purpose as RDNA4's `VICTORY_SINGLE_LATCH` (`43e29081`), but with no switch.
- **Port:** onto nv it conflicts only on `TRANSLATOR_VERSION` in `victory-shader/src/lib.rs` (scratch run), while
  RDNA4's conflicts in `emit/mod.rs`.
- Vendor: neutral. Its value depends on the pinned dxil-spirv (≥ `694cc674` fixes the recursion).

**L5. vkd3d-proton empty pipeline library** (`e9b69e6d`, PR #31): a null pointer for an empty
`CreatePipelineLibrary` blob. Equivalent to nv `d9377769`. Nothing to port.

**L6. Placeholder bitset and skipped views** (`fcded4eb`, PR #294, Frederico Dietrich).
- **Change:** `watch.rs:1779-1793` (`PLACEHOLDERS: Bits`, `title_memory_placeholder`), checked first in
  `placeholder()` at `:2195-2197`. `xmem.rs` feeds it at reservation.
- **Why:** under Wine, `NtQueryVirtualMemory(MemoryRegionInformationEx=7)` is unimplemented. Without the bitset,
  `known_holes()` re-asked every hole: "~13,700 `VirtualQuery` syscalls per frame" `[docs-only number]`. The batch
  write-watch asks also skip known mapped views.
- **nv:** nv's `placeholder()` still relies on the class-7 query alone `[code-verified nv:crates/victory-gpu/src/watch.rs:1555-1590]`,
  so under Wine it always answers "no". RDNA4's `fa54da36` (MERGE-PLAN phase 1) fixes the same thing with a
  heuristic fallback.
- **Pick:** onto nv it conflicts in `lib.rs`, `watch.rs` and `xmem.rs` → rework.
- Vendor: neutral.

**L7. `#351` (`1d830857`):** leave mapped views alone when removing an empty range (`inplace.rs`, +14 lines). Clean
pick onto nv.

### 3.2 Performance (CPU submit side, card placement)

**P1. "GPU read-through for compatible fills"** (`VICTORY_PLACED_FILL_REDIRECT`).
- **Commits:** `df01b38b` (Petr Seifert, cherry-picked from an `6936fc58` that is not in this repo), `44a942b5`
  (retry planning) and `7706eb98`/`01482583` (#374, launcher on).
- **Files:** `host/card_steps.rs`: switch at `:109-117`; planner at `:365-445`; retry at `:587-660`; checks
  `verify_redirect` at `:885-905`. Plus `card_steps/redirect_stats.rs`.
- **Mechanism.** The title writes a few hundred bytes into its constant-buffer ring with a placed copy *inside* a
  list. The layer's "card steps" do constant fills in a list that runs *before* the title's lists, so a fill reading
  those bytes would read them early. The whole submission was therefore refused (`BEHIND_PLACED`) and waited 40-60 ms
  for flights (`card_steps.rs:95-99`).
  - With the switch, a fill wholly inside the copy's destination reads the copy's **source** host copy at the same
    offset.
  - Conditions (`:403-440`): the source is on the card, not upload memory; nothing earlier writes the source; no
    intervening write hits the fill's bytes; a later covering placed copy wins.
- **Claimed results:**
  - RTX 4090, Series S, DLSS Q 720p → 1080p + FSR3 FG 2x, 115 s A/B every 5 s with `VICTORY_AB`: 22.60 → 26.38
    rendered fps, 44.25 → 37.91 ms, 10 of 10 pairs better, median −6.45 ms `[docs-only, docs/measurements.md:61-77]`.
  - RTX 5080 in the prison: −1.7 ms ± 0.7 on 37-49 ms frames, 31 of 42 cycles faster, refusals 0.7 → 0.13 per frame
    `[docs-only, docs/rtx5080-16gb.md:74-101]`.
- **Default:** off in code; `scripts/play.ps1:153` sets it for NVIDIA outside `-Safe`. `linux/play.sh` does **not**
  set it.
- **Vendor:** neutral D3D12 logic.
- **nv equivalent:** `VICTORY_PLACED_READS` ("a fill … done on the card out of the bytes the copy reads", the same
  idea) and `VICTORY_PLACED_FILLS` (points the fill's CBV at the destination shadow behind the copy's barrier;
  "RTX 3060 … 192.6 → 100.8 ms"). Both are off `[code-verified nv:crates/victory-gpu/src/host/card_steps.rs:103-134]`;
  `PLACED_FILLS` is exposed in nv's F1 menu (`nv:host/menu.rs:188`).
- **Port:** the picks conflict in `host.rs`, `card_steps.rs` and `place.rs`. Do not port the code; A/B nv's two
  switches.

**P2. NVIDIA memory presets and automatic card profile** (`scripts/play.ps1:77-96, 121-221`).
- **Rule:** for 10-19 GB NVIDIA cards → `VICTORY_CARD_RESERVE_BUDGETS=1`, `CARD_BUFFERS_MIN_KB=64`,
  `CARD_BUFFERS_MB=1536`, `CARD_WINDOWS_MB=1024`, and from 15 GB `WINDOWS_BAR_MB=4096`. Up to 8 cores,
  `PIPELINE_WORKERS=3`.
- **Why:** with the default `(4 MiB, 2048 MiB)` tier for 12-20 GiB budgets (`shadow.rs:538-561`), buffers under
  4 MiB stay in system memory and every shader access crosses PCIe.
- **Measured** `[docs-only]`:

  | Card | Default (4090 settings) | With the preset | Source |
  |---|---|---|---|
  | RTX 5080 | 15.9-16.5 fps; "on the GPU" 22 ms | 27.2-28.9 fps; 0.8 ms | `rtx5080-16gb.md:27-62` |
  | RTX 3080 10 GB | 7.4 fps | 14.7 fps | `rtx4070-performance.md:127-135` |
  | RTX 3060 12 GB | 3.7 fps | 8.4 fps | `rtx3060-16gb.md:40-43` |

- **nv:** nv has the same tier function (`nv:shadow.rs:198-212`). Its `victory play` sets
  `VICTORY_CARD_BUFFERS_MIN_KB=64` for every card (`nv:apps/victory/src/play.rs:66`). Nothing to port except the
  per-card budget table, for the phase-5 launcher profile.

**P3. `VICTORY_STRUCTURED_RAW`** (`2b51c6cf`; `descriptor/host.rs`).
- **What:** it gates gomeaw's `b68e65e0` rule (structured views off 16 B get exact byte copies on hosts without raw
  twins) behind a switch.
- **Why:** on the 4090 (1 M-view heap, no twins) the copies under `shadow::exact`'s global lock took fps from 21 to
  6. Found with PIX context-switch stacks (`docs/findings-rtx4090.md:34-55`).
- **nv:** nv never took `b68e65e0` (`git merge-base --is-ancestor` false). Nothing to port. A warning if anyone
  ports RDNA4's `b68e65e0` (RDNA4 note says "clean on both").

**P4. 4K experimental configuration (`424fb3f6`) and Series S 4K** (PR #329 = branch `feat/ultrareview-series-s-4k`:
`4d75341d`, `a035ca58`).
- **The branch:** `resolution.rs` (+102) and `resolution/pages.rs` (+187) add Series S 3840x2160 output patches
  "from d4334e3 and 17fd5cc" (commits not in this repo). The page list is allocated near the image with
  `VirtualAlloc2`. It also adds a `dlaa` preset to `fsr_4k.rs`.
- **Not a performance change.** The perf delta in the README table comes from the experimental build's *settings*.
  `docs/measurements.md:53-59` lists them: texture/descriptor changes (PR #370, probably branch
  `perf/streamed-textures-nov27` `[unverified link]`), card buffers from 64 KiB, `VICTORY_PLACED_CONSTANTS=1`, and
  `VICTORY_WINDOWS_BAR_MB=4096`.
- **Comparison:** the 4090's ≥ 20 GiB tier defaults to a 1 MiB minimum, so the 64 KiB change is the same lever as
  P2. nv already defaults `CARD_BUFFERS_MIN_KB=64`, and `PLACED_CONSTANTS` is on in nv unless set to 0
  (`nv:host/place.rs:57-60`).
- **Results (combined, one route, about 39 s):** 16.12 → 26.72 rendered fps, median 27.80, P10 23.48
  `[docs-only, docs/measurements.md:39-51]`.

**P5. Submit-thread and landing items merged 11-27.** These are vendor-neutral, unmeasured individually here, and
mostly hand-port:

| PR | Commit | What |
|---|---|---|
| #231 | `61416010` | visit flagged pieces directly during relay landing |
| #238 | `1f69d67c` | loose/exact allocations outside table locks |
| #284 | `d0766573` | reset landed host lists on the helper thread |
| #286 | `bb529f12` | lay out a submission's sends in one pass |
| #295 | `f948c706` | release completed GPU resources in fence order |
| #311 | `104c3d36` | close reused host lists before execution |
| #343 | `aa917f3f` | share completed heap-sync rounds across queued submissions |
| #191, #192 | `41cfc5e8`, `fdcfc2e9` | AVX2 detile / dirty-page compare |
| #233 | `23ae2e81` | BCPack decode in strips |
| #310 | `e49f6a68` | capture PNGs off the submit thread |

None has its own before/after fps in the docs.

**P6. Thread counts by core count** (`7afb2dad`; `play.ps1:121-140`): 12/8/6 list/update/land threads on 16 cores,
8/6/4 under 16, core count capped at 6 below that. Launcher data only.

### 3.3 Memory

**M1. Placed-view leak** (coordinator lead 2). PR #27, merge `4223e93b`, 2026-11-26 12:32:49 UTC.

| Commit | What |
|---|---|
| `f07e54a2` | resource-description padding words 1 and 13 zeroed; "From JMAN730/project-flamingo b1e0cd1d" |
| `ce914907` | SRV word 3 and the union words a dimension does not use zeroed |
| `d3626d25` | ownerless cap |
| `40e9ea19` | the memory line counts instead of walking the table (it took 49 ms past 30 M entries) |
| `e7dee0fc` | diagnostic: which words tell shapes apart |
| `f1f52219` / `eb1e07e9` | tests |

- **Mechanism.** Views of placed memory (device methods 0x230/0x238) are keyed by address plus a "shape" number from
  (uav, 14 resource words, 14 view words). The title leaves padding unwritten, so the same view kept arriving as new
  garbage: 33k-131k distinct values per padding word in a million shapes (`docs/findings-rtx4090.md:12-23`).
  - The 2^22 shapes filled in about 30 min. After that every placed view became a permanent table entry: **34.9 M
    entries, 16.7 GB after 70 min**, the process at 52 GB on a 43 GB PC, and fps falling from about 20 to 8-10.
  - Fix: zero those words before keying (`crates/victory-gpu/src/descriptor.rs:1888-1930`).
  - Cap ownerless entries at `VICTORY_OWNERLESS_VIEWS` (default `1 << 20`; `0` = unlimited) with a FIFO: past the
    cap the oldest is freed under a new generation, so a stale descriptor reads as "no view" (`descriptor.rs:1332-1347`,
    `:1514-1540`).
- **Claimed:** "Memory then stayed at 27 GB for the whole 30 minutes" `[docs-only, findings-rtx4090.md:29-32]`.
- **nv has it.** regiumlepidi cherry-picked the three commits as nv `4eead678`/`89fd9361`/`144aca0f`, merged as nv
  PR #58 (`502f54ce`, 2026-11-27 11:45 PST).
  - nv extended it with `VICTORY_PLACED_NORMAL` (on) and `VICTORY_PLACED_FOLD` (off).
  - nv's own comment records run "leak1": 5.6 M entries / 3.3 GB in 20 min.
  - `[code-verified nv:crates/victory-gpu/src/descriptor.rs:1197-1215 (cap), 1379-1400 (FIFO), 1939-1990 (normal_placed)]`.
- **Verdict for our RAM hunt:** fixed on our base. The residue is the cap itself. At 16.7 GB / 34.9 M ≈ 480 B per
  entry, 1,048,576 entries hold about 0.5 GB `[inference]`.
  - Lowering `VICTORY_OWNERLESS_VIEWS` is a cheap RAM test.
  - Risk: a descriptor older than the cap reads as no view (missing texture for a frame).

**M2. Small textures at 4 KiB** (`7d62e536`; `crates/victory-gpu/src/pool.rs:466-493`).
- **Default:** 4 KiB placement for textures ≤ 64 KiB on non-AMD cards. `crate::indirect::amd()` decides, and
  `VICTORY_POOL_SMALL=0/1` forces it.
- **Claimed:** on the 4090 over 30 min, 3.2 GB less RAM and 3.4 GB less VRAM than 64 KiB, at the same frame rate and
  with no device loss. 64 KiB came from two RX 7900 XTX device losses (`docs/findings-rtx4090.md:63-68`) `[docs-only]`.
- **nv:** nv defaults to 4 KiB in code, but its launcher sets `VICTORY_POOL_SMALL=0` (`nv:apps/victory/src/play.rs:92`),
  i.e. the 64 KiB AMD workaround, on NVIDIA too. **A phase-5 A/B candidate.**
- **Linux pitfall:** under DXVK with `dxgi.hideNvidiaGpu` the adapter reads as AMD, so this fork's own default flips
  to 64 KiB.

**M3. `VICTORY_WORKING_SET_MB`** (`victory-loader/src/working_set.rs`): a hard working-set ceiling for 16 GB PCs
(laptop preset, RAM − 11.6 GB). Windows semantics; probably a no-op under Wine `[unverified]`.

**M4. Laptop / low-RAM preset** (`play.ps1:197-221`; `docs/laptop-16gb.md`).
- Settings: `DSTORAGE_IO=direct`, `INPLACE=2`, `WINDOW_KB=64`, `WINDOW_TAILS=1`, `WINDOWS_BAR_MB=3072`,
  `CARD_BUFFERS_MB=256`, `LEVELS_ON_DEMAND=1`, and 1080p output at half scale.
- It made an RTX 3050 6 GB / 16 GB laptop pass the world load, at 716-881 ms frames.

**M5. RAM throttle** (branches `batch/series-s-pending-0ef` and `review/ram-throttle-inputs-96`: `0addae35`,
`fc74f101`, `a0ff683a`).
- `VICTORY_RAM_FLOOR_MB`, `RAM_WAIT_MS`, `RAM_FRAME_WAIT_MS`, `WINDOWS_BAR_PERCENT`.
- `VICTORY_RAM_KEEP_ALIVE` sets the title's heartbeat flag during the throttle's own waits. It is checked against the
  1.0.2.1 tick function at `+0x2214a90` by instruction bytes.
- Not merged.

**M6. `VICTORY_READBACK_POOL`** (in `main`; `host.rs:2792`): a bounded idle pool of readback buffers. "changed
nothing" on the RTX 5080 (run 7). The branch `fix/texture-readback-dred-order` extends it with a device-removed
fence check (`87f5f6ad`, after fxceless `d036cea8`).

### 3.4 Upscaling, DLSS and frame generation

**U1. DLSS SR via NGX** (`3236af66` 11-27, then `e939566c`, `a51fb9d1`, `51220d96`, `15124cb0`).
- **Interposition:** `crates/victory-hle/src/modules/fidelityfx/dlss.rs`. The title's FidelityFX upscale contexts
  map one-to-one onto DLSS (`:15-34`), and queries are answered with FidelityFX formulas (`:36-38`).
- **Loading:**
  - The NGX core is located from three registry values, `nvlddmkm\Parameters\NGXCore\NGXPath`,
    `nvlddmkm\NGXCore\NGXPath` and `SOFTWARE\NVIDIA Corporation\Global\NGXCore\FullPath` (`:341-350`).
  - It is loaded with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|SYSTEM32` and never unloaded (`:766-786`).
  - `NVSDK_NGX_D3D12_Init_ProjectID` and friends are bound by name (`:792-800`).
  - It refuses to start without an application copy of `nvngx_dlss.dll` in `VICTORY_DLSS_DIR` or beside the exe,
    because NGX's own copy crashed inside `Init_ProjectID` on drivers 610.88/617.42 (#176). `VICTORY_DLSS_TRUST_NGX=1`
    overrides (`:724-743`).
  - `VICTORY_DLSS_NO_UPDATE=1` sets `__NGX_DISABLE_UPDATER` (`:751-760`).
- **Presets:** DLSS 4.5 presets by default (`VICTORY_DLSS_PRESET` j/k/l/m/default); jitter-sign A/B; reactive-mask
  A/B.
- **Fallback:** when NGX fails a context, it is handed once to host FSR if configured (`:39-43`).
- **No Streamline, no DLSS-FG, no Reflex.** No signature check of `_nvngx.dll` or `nvngx_dlss.dll` (grep finds no
  `WinVerifyTrust`).
- **Proton:** README.md:209 reports `NVIDIA DLSS serves the title's upscaler` and `DLSS: 1000 frames evaluated` under
  `GE-Proton11-14-viewtree`, NVIDIA 620.73.04, DLSS 310.9.16, 1280x720 → 1920x1080. NGX found its files at
  `/run/host/usr/lib/nvidia/wine` `[docs-only]`.
- **Vendor:** RTX only (any generation the driver's NGX supports).

**U2. Host FSR bridge** (`fidelityfx.rs`, after DexNom `ab34a8b2` via beloooo). `amd_fidelityfx_upscaler_dx12.dll`
from `VICTORY_FIDELITYFX_DIR`. The Series X 4K path prefers FSR 4.1.2 on supported adapters, otherwise 3.1.6
(README.md:110-121).

**U3. AMD FSR3 frame generation** (`crates/victory-gpu/src/framegen.rs`, after PastiiJay/klbf-lab `793c56c3`).
- **SDK use:** FidelityFX SDK 2.4 DX12 swap chain (`CREATE_SWAP_CHAIN 0x0003_0006`), with the analytical FSR3
  provider `0xf600…` (`:27-52`).
- **DLLs:** `amd_fidelityfx_loader_dx12.dll` and `amd_fidelityfx_framegeneration_dx12.dll` from `VICTORY_FFX_FG_DIR`.
- **Inputs:** depth and motion vectors from the chosen upscaler. With no PC upscaler they come from the title's
  native FidelityFX loader (`native_framegen.rs`).
- **Counting** (§0): `framegen.rs:984-1056`. The host meter counts only accepted `Present`s (`host.rs:11116-11140`),
  so log fps is rendered fps.
- **Vendor:** any GPU, including RTX 20/30. Under DXVK's dxgi + vkd3d-proton it is untested in this repo
  `[unverified]`.
- **nv:** has its own FSR3 FG (`nv:streamline/fsr.rs`, `VICTORY_FSR_FRAMEGEN`).

**U4. Title display patches.**
- `apps/victory/src/fsr_4k.rs` (Series X 4K: renderer 7, SDK mode, render scale) and `victory-loader/src/resolution.rs`
  (avatarmanz: `RENDER_SCALE`, `UPSCALER`, `OUTPUT`, `UI_PLANE`).
- They are gated by the retail BLAKE3 **and** compare ≤ 16 raw instruction bytes per site before writing
  (`fsr_4k.rs:95-160`). That is stricter than the README of ReVIctory, but it still embeds short title opcode
  sequences in the source (asset-policy question; nv converts its own to hashed windows).

### 3.5 Shaders

**S1. Paired wave64** (`5e588e8d` #208 Gecko/fxceless, after ByFxbian #1397/#1419).
- **Files:** `emit/paired.rs` (597 lines), `paired_fp32.rs` (389), `wave64_after_loop.rs` (1,012), `loop_regions.rs`;
  `emit/mod.rs:569-611` holds the 29-hash default list.
- **Mechanism:** a console wave of 64 runs in one host wave of 32, each thread lowering two console lanes. Wave sums,
  first-lane reads and LDS within a console wave are then exact. LDS ops are restricted to b32 read/write and
  integer RMW (`paired.rs:10-30`).
- **Default:** on for the listed programs only. Knobs: `VICTORY_WAVE_PAIRS_ONLY=<hashes>|none`,
  `VICTORY_WAVE_PAIRS=1` (every eligible wave64 compute), `VICTORY_WAVE_PAIRS_FP32`.
- **Claimed:** each listed program was "checked in game":
  - shadow mask `CS_ShadowRenderTiled*` (18 programs; stair-stepped shadow tiles);
  - water `CS_TransmissionVolumetrics_*` (dark blocks);
  - `CS_GatherDiffusion`/`CS_ScanMip0..3` (halo at sky silhouettes).

  Cost: "about 0.1 ms per frame for the first 28 programs" on a 4090 `[docs-only, emit/mod.rs:580-593]`.
- **nv:** no paired form. nv fixes water by other means (`VICTORY_LOOPS_WAVE`, `VICTORY_LDS_FIRST_INIT`, "foxhound
  0.2.0-pre.3 fixed the blocks", `nv:crates/victory-gpu/src/pipeline/make.rs:197-209`). Its treatment of the 18
  shadow-mask and sky programs is unverified.
- **Port:** conflicts in 7 files → rework (large). Vendor: NVIDIA-relevant (32-lane hosts).

**S2. wave64 `ds_bpermute_b32` within 32-lane halves** (`9bb7dbff` Claude, port of upstream `0665a0e8` #573).
- **Mechanism:** source lane = `((addr+offset)>>2) & 31`, plus this lane's half on a 64-lane host. The instruction no
  longer counts as cross-half code, so wave64 programs whose only cross-lane op is `ds_bpermute` run in host waves of
  32 (`crates/victory-shader/src/emit/lower.rs:5988-6015`).
- **ISA semantics:** RDNA2 ISA §10.4.4, per the commit `[docs-only]`.
- **nv:** still refuses with "a lane permute across two host waves" (`nv:emit/lower.rs:6299-6313`) and lists
  `ds_(b)permute` as cross-half (`:1345`). nv's own comment says the title's checkerboard shadow-mask generators use
  it. **High value for NVIDIA.**
- **Port:** the pick conflicts in `lower.rs` and `wave64_tests.rs`; or port upstream `0665a0e8` directly.

**S3. Fused legacy MAD** (`8f40c451` Claude): `v_mad_legacy_f32`/`v_mac_legacy_f32` decode on RDNA2 as fused legacy
FMA. New `legacy_fmad` at `lower.rs:4877`. nv lacks it. The pick conflicts only in `valu_tests.rs`, so it is
trivial.

**S4. Upstream trio** (`708dbfe7` #229, mint17): POPS collision seed (upstream #2395), f16 inline constants in the
whole-wave simulation (#2493), and `RootType::Constants` dword 0 not an address base (#2154). None is in nv by
subject. #2395 and #2493 are already on MERGE-PLAN's upstream list; **#2154 and #573 are not**. The pick conflicts in
`lower/tests.rs`, `wave.rs` and `lib.rs` → small rework.

**S5. RDNA2 scalar min/max SCC compare** (`3c83a339`; Belobug#634 / avatarmanz#404). Conflicts only in `lib.rs`, so
it is trivial.

**S6. resinfo unused extents** (branch `fix/resinfo-unused-extents`, `aec0afec`; co-authors EatCodeSleep2, Moon0755,
Dathinel).
- **Change:** in `image_get_resinfo` (op 72), channels a non-cube view does not have now return 0 instead of 1. Cubes
  keep 1; UAV levels stay 1 (`lower.rs` around `:12201`).
- **Pick:** conflicts only in `lib.rs`.
- **Semantics `[unverified]`:** what RDNA hardware returns for unused resinfo channels is not established in the
  repo. Test: only a synthetic 2D view.

**S7. Typed face views** (branch `test/typed-face-views`, `78e424c4`; port of Belobug#578 / fxceless#927 halves):
16-bit data through typed table views. nv has its own face work. 7-file conflict.

**S8. Loose-LDS fallback** (`90143cef`, Massive-Adrian's fork PR #799). Switches `VICTORY_WAVE_LDS_LOOSE`,
`VICTORY_SCC_LOCAL_ANY`. Rework.

**S9. NaN guard on colour exports and typed stores** (`d8247162`, PastiiJay): `VICTORY_NAN_GUARD`, on by default
(`lower.rs:4777-4782`). nv has its own NaN scrub (#82).

**S10. Wave-wide default list** of 4 programs (`emit/mod.rs:501-506`).
- `play.ps1:288-300` warns that `VICTORY_WAVE_WIDE=1` without `_ONLY` "can cause TDR (0x887A0006) hangs" on NVIDIA.
- `docs/this-fork.md:23-25`: `-Safe` keeps the list, because without it "four wave64 programs do not translate on a
  32-lane card".

**S11. Static samplers not taken from the pipeline library on NVIDIA** (`pipeline/library.rs:607-619`). It came from
nv's old line (`7fa0e958`): wrong colour grading after reload on an RTX 4070 SUPER. Override with
`VICTORY_LIBRARY_STATIC_SAMPLERS=1`. nv has its own sampler table (`pipeline/samplers.rs`).

**S12. Aliased texture writes** (branch `fix/refresh-aliased-texture-writes`, `03ecd2f8`, `fbfdd3e9`).
- `inplace::written_aliases` projects kernel/file writes onto sibling mappings of the same physical page and queues
  texture-change notices for every subscribed heap. Before, only the written address was announced.
- Picks conflict in `descriptor/host.rs`, `lib.rs`, `host.rs` and `watch.rs` → rework. Correctness for streamed
  textures seen through alias views; unmeasured.

### 3.6 Input and audio

- **I1. HID DualSense / DualSense Edge / USB DS4** (`d35ea680`, `0c858aca`, `fe8a7a26` #292, `e7bfd07a` #314;
  `gameinput/dualsense.rs:1-8`, `dualsense/feedback.rs`). USB and BT input; rumble over HID for USB DualSense only;
  XInput has priority by default. nv's `playstation.rs` is broader. Skip.
- **I2. GameInput mouse** (`ad6fd1ab`, from nv old-line #9/#17; `gameinput/mouse.rs`), `VICTORY_GAMEPAD_MOUSE=1`.
  Raw Input relative motion.
- **I3. Fallback mouse look** (branch `feat/fallback-mouse-look-220`: `9aa8e0d1`, `c4978e40`, `c85dab2c`). Mouse
  deltas go to the fallback pad's right stick, with an opt-in cursor clip. Not merged; conflicts. nv has full MnK
  (`mnk.rs`).
- **A1. DSP convolution** (`e45051af` #293, `VICTORY_DSP_CONVOLUTION=1`, after upstream #3332) and **mono DSP
  passthrough** (`37883b22`, `VICTORY_DSP_MONO_PASSTHROUGH=1`; `dsp.rs:12-44`). The passthrough copies readable mono
  input at unity gain when convolution yields nothing (issue #259, missing phone dialogue). Branch
  `fix/mono-dsp-passthrough-259` holds only a README edit. nv has `dsp/convolve.rs` (`VICTORY_DSP_CONVOLVE`). Skip.

### 3.7 HLE and runtime

- **H1.** Closing ends the title only on its own `WM_CLOSE` (`b7d12acf`). XAsync completes before the result shows
  (`bcae25e6`, `a550e0c9`). A late DLL load that fails to bind leaves nothing behind (`9ea87734`). Saves with a
  missing blob still count (`4fbe2706`). Keys file taken by rename (`5ff54a76`). Mostly pre-rebuild Vice-Tay fixes;
  nv has its own save logic.
- **H2. `VICTORY_MAPPING_WAIT_MS`** (`b06fdd59` #307, `host/mapping_fence.rs:93-100`): a bounded wait for the
  GPU page-mapping fence. Default unbounded.
- **H3. `VICTORY_HEAD_MAP_WAIT`** (`3e3fd579` #372, `pipeline/make.rs:110-113`, default on): the head blend-shape
  pipeline waits up to 2 s at its first dispatch.
- **H4. Licences reported inactive** (`b2a52e5c` #362; `xstore.rs:121-135`). Before: the title's own package licence
  was valid. Now every game/package licence is the `INVALID` handle. README.md:69 warns "A title that requires a
  verified licence may stop at startup". The 11-27 evening runs (`01482583`-based) still ran, so build 1.0.2.1
  tolerates it `[docs-only]`. A deliberate policy change; **do not take**.

### 3.8 Tooling and policy

- `scripts/measure-frames.ps1` (median/P10/P90 over the host's once-a-second frame lines, draw filter, time window;
  `:19` regex).
- `scripts/faultbook.ps1`.
- `xtask/src/switches.rs` (docs ↔ code switch check).
- Asset policy (`xtask/src/policy.rs`; BCPack tables moved out of the repo, #366).
- CI on `windows-latest` with `bash -n linux/*.sh` (`.github/workflows/ci.yml:33-37`).

---

## 4. Goal-by-goal assessment

### 4.1 Linux / Wine / Proton / vkd3d-proton

**Confirmed again:** the layer is a Windows PE (`rust-toolchain.toml` target `x86_64-pc-windows-msvc`, every GPU path
D3D12). On Linux it runs only under Wine/Proton + vkd3d-proton + DXVK's dxgi.

**Vice-Tay's Linux recipe, exactly as written:**
```sh
# Build on Linux (README.md:203; no script in the repo): cargo xwin build --target x86_64-pc-windows-msvc \
#   --profile diag -p victory --features diagnostics      -> target/x86_64-pc-windows-msvc/diag/victory.exe
# Optional, recommended: the view-tree wineserver (needs git base-devel autoconf flex bison perl python bluez-libs)
bash linux/wineserver/build.sh            # -> ~/.steam/root/compatibilitytools.d/GE-Proton11-14-viewtree
# Prefix: created by play.sh on first run with `proton run cmd /c exit` (installs vkd3d-proton, DXVK); then:
WINEPREFIX=<prefix>/pfx WINE=$PROTON/files/bin/wine winetricks -q d3dcompiler_47
GAME=/path/to/folder-with-game_scarlett_master.exe linux/play.sh series-s
#   PROTON defaults: GE-Proton11-14-viewtree if built, else /usr/share/steam/compatibilitytools.d/proton-ge-custom
#   (the Arch AUR proton-ge-custom-bin location) [play.sh:17-19]
#   exports the play.ps1 NVIDIA set [play.sh:24-36], VKD3D_SHADER_CACHE_PATH [:46],
#   WINEDLLOVERRIDES="d3d12,d3d12core,dxgi,d3d11,d3d10core,d3d9=n" WINEDEBUG=-all [:47-48]
#   runs inside `unshare -rn` with lo up unless NET=1 [:49-55]; `shaders --if-needed`, then `run ... --execute` [:58-65]
# DLSS (README.md:209): PROTON_ENABLE_NVAPI=1 VICTORY_DLSS=quality VICTORY_DLSS_DIR="Z:/path/to/dlss"
#   (nvngx_dlss.dll from NVIDIA's DLSS SDK, lib/Windows_x86_64/rel)
```

**Was it tested on NVIDIA under Proton?**
- Two README claims exist, both on **one RTX 5080** and both docs-only:
  - **view-tree:** 2.7-4 → about 20 fps;
  - **DLSS:** 19.8 fps (title upscaler, 7,233 draws) vs 22.8 fps (DLSS Quality, 7,019 draws); copies 27.5 vs 18.5 ms.
- The DLSS line names `/run/host/usr/lib/nvidia/wine`, the Steam Linux Runtime (pressure-vessel) path. The DLSS run
  therefore went through Steam with GE-Proton as a compatibility tool and `PROTON_ENABLE_NVAPI=1` in the launch
  options, **not** through `play.sh`, which bypasses the `proton` script `[inference]`.
- No run of `play.sh` on NVIDIA is recorded. Its author's commit (#222) names no GPU.

**Coordinator lead 1: the "change on the Linux side".**
- **What:** exactly commit `70ac49d8` (README section added at 07:14:57 UTC on 27 Nov). It is the view-tree
  wineserver (L1), plus the text. It is a Wine-server data-structure change: no write-watch, guard or view-mapping
  change in the layer, nothing like `WINE_MAP`, and nothing NVIDIA-specific.
- **What the README names:**
  - Proton: GE-Proton11-14, stock vs `GE-Proton11-14-viewtree`.
  - Profile: Series S.
  - Settings: "the same build and settings". The build commit and env are not given.
  - Run length: none.
  - Driver: not named for that test. 620.73.04 is named only for the later DLSS runs.
  - Launch method: not stated for the 2.7-4 fps run; `play.sh` was added 4 h later.
- **Why it matters for us.**
  - Our collaborator's 4.5 fps NVIDIA+Proton number (MERGE-PLAN §2) ran on **Proton GE 10-34**. That is older than
    both Vice-Tay's GE-11-14 patch and GE's 11-25 em-fixups `0078`, so it almost certainly had the linear view list.
  - Its breakdown (137 ms write-watch asks, 36-60 ms guard wait, 54-75 ms protection changes) is exactly what queues
    behind `virtual_mutex` while wineserver walks about 100k views.
  - So a **zero-code re-run on a view-tree wineserver** is the first Linux experiment, before any phase-2 port.
- **How it ports onto nv `d4b5d51`.**
  - No layer code. Cherry-picking `70ac49d8` gives new files plus conflicts only in `README.md` and the
    `xtask/src/policy.rs` allow-list: nv's `ALLOWED_EXTENSIONS` lacks `patch` (`nv:xtask/src/policy.rs:17-19`).
  - Better than carrying it: pin a Proton that already contains the rb-tree. GE master has `0078`; whether a GE
    release after 11-14 ships it could not be checked (GitHub API blocked here). CachyOS's wine also has it (RDNA4
    notes).
  - **Expect a smaller gain on nv than on Vice-Tay.** nv's `victory play` sets `VICTORY_SOFT_VIEWS=copies`
    (`nv:apps/victory/src/play.rs:82`): the GPU's page-mapping copies keep their views "in our books alone". nv's own
    measurement: 445,503 maps and 349,175 unmaps in 143 s, with the page-mapping copies alone taking 33.7 s
    (`nv:crates/victory-hle/src/modules/xmem.rs:2247-2262`). Vice-Tay has no soft views (`VICTORY_SOFT_VIEWS`
    absent).
  - On nv the title's own `XMemMapPhysicalPages` views still map, so the tree should still help; measure
    wineserver CPU.
  - RDNA4's `VICTORY_WINE_MAP` removes the title-view map/unmap traffic from wineserver altogether. With it, the
    tree's value drops (RDNA4 §10 Q5). Order: view-tree (environment, phase 0) → `WINE_MAP` (phase 2) → measure
    whether the tree still matters.

**Other Linux pieces in Vice-Tay:**
- The composer root signature (L3).
- Unconditional loop-latch canonicalisation (L4).
- The vkd3d empty-library fix (L5, nv has it).
- The placeholder bitset (L6).
- None of RDNA4's Wine package: no `WINE_MAP`, pipeline watch, compute wait, own memcpy, clamp sync or section watch
  (all absent by switch name).

**Conflicts with MERGE-PLAN §0.2, to resolve by test.**
- **`proton run` vs `wine`.** `play.sh:39-40` says "`proton run` exits 1 with no output for victory.exe". So
  Vice-Tay runs `wine` directly, where `PROTON_ENABLE_NVAPI` does nothing at run time. MERGE-PLAN wants umu/`proton`.
  Options:
  - (a) get umu-run working;
  - (b) build the prefix with `PROTON_ENABLE_NVAPI=1` through `proton run`, then run `wine` with
    `DXVK_ENABLE_NVAPI=1` and `nvapi,nvapi64=n` added to `WINEDLLOVERRIDES` by hand.

  Either must pass checks 0.3b/c `[unverified]`.
- **Adapter vendor.** `play.sh` does not enable NVAPI, so DXVK reports AMD. In Vice-Tay that flips `indirect::amd()`,
  and with it `POOL_SMALL` → 64 KiB (`pool.rs:490-492`). NGX DLSS does not key on the adapter name, so it is
  unaffected.
- **Settings lag in `play.sh` vs `play.ps1`:**
  - no automatic 10-19 GB card profile (a 16 GB card gets `card_buffers_min_kb=4096`, the 16 vs 27 fps case on the
    5080);
  - no `VICTORY_PLACED_FILL_REDIRECT`;
  - DRED `light` vs `faults`.

**Still Windows-only in Vice-Tay:**
- `scripts/play.ps1` (machine detection via CIM and the registry);
- the PDH GPU-load panel source (`host/panel/gpu_load.rs:86`; under Wine it falls back to "EST");
- the PIX-based method in `findings-rtx4090.md`;
- `VICTORY_WORKING_SET_MB`.

### 4.2 NVIDIA RTX 30/40/50 specifics

**DLSS:** SR only, through NGX directly (U1). There is no DLSS FG, no MFG and no Reflex. FG is AMD FSR3 2x on any
RTX (U3); this covers RTX 30 the way MERGE-PLAN intends, but nv has that too. The NGX path is the only DLSS path with
a recorded Proton run in any of our forks.

**NVIDIA-specific code:**
- static samplers kept out of the pipeline library (S11);
- the wave-wide TDR warning (S10);
- the 1 M-view heap handling;
- dynamic slots returned at flight landing (`31e8d23c`; nv has `release_tables`, `nv:list.rs:276-280`);
- the `STRUCTURED_RAW` gate (P3).

**Per-card evidence (Windows, docs-only):**

| Card | Result |
|---|---|
| RTX 4090 | the README's tables |
| RTX 5080 (9800X3D) | 27-29 fps in the opening cutscene with the 16 GB preset; 30.0 fps release + mimalloc |
| RTX 3080 10 GB | 14.7 fps |
| RTX 3060 12 GB (i5-12400F, 16 GB) | 8.4-11.2 fps |
| RTX 3050 6 GB laptop | about 1 fps |
| RTX 5070 | a 1 h 48 min session with no crash, numbers not given (`measurements.md:123-132`) |

RTX 30 is RAM/VRAM- and CPU-starved in all of these.

**Ampere TDR:** no Ampere-specific code. The only TDR guard is the wave-wide allow-list.

### 4.3 Input and controller

- **Path:** HLE GameInput. Sources: XInput slots; HID DualSense/Edge/DS4 (I1); keyboard; Raw Input mouse (I2).
- **Absent:** PlayStation prompts.
- **DualSense under Proton:** goes through hidraw like nv's. Rumble over HID is USB only (`e7bfd07a`).
- **nv's version is a superset:** `gameinput/playstation.rs` with BT rumble, plus `mnk.rs`. Nothing to take for
  goal 4.

### 4.4 Shaders and pipelines

**Correctness items nv lacks:** S1, S2, S3, S4 (#2154, #573), S5, S6 (branch), S12 (branch).

**Missing draws:** the 30-minute run still drops a **median of 98 draws a frame** (`docs/measurements.md:115`,
"dropped draws" = no host pipeline). README.md:218 lists "Colour banding, flat-colour surfaces, blocky clouds and
reflections, and missing or incorrect shading". Vice-Tay has no pipelines-from-pieces (RTX3090), so device methods
0x1c8/0x218 still fail here as in nv.

**Compile stutter:**
- `victory shaders --if-needed` pretranslation with a cache-key check (`0cb3131a`);
- `warm --used` (40 pipelines per worker, idle priority);
- pipeline scheduling history (`VICTORY_PIPELINE_HISTORY`, `library.rs:783-787`);
- the head-map wait (H3).
- Pipeline library under vkd3d-proton fixed (L5). Loop latches canonicalised for dxil-spirv (L4).

### 4.5 Performance

| Run | Card / CPU / OS | Settings | Result (rendered) | Source |
|---|---|---|---|---|
| 30-min playtest `bc090416` | 4090 / 9950X3D / Win11 | Series S, 4090 settings, title upscaler, no FG, played by hand | median 21.1, p10 19.1, 1% low 17.0; 47.3 ms; preparing 33.7; copies 13.3 ms/86.8 MB; copying back 12.6 ms; 4,446 draws, 98 dropped | `measurements.md:99-121` |
| FG test `88e80129` (local) | 4090 | Series S, DLSS Q 720p → 1080p, FSR3 FG 2x, 364 s | rendered 22.4 (p10 20.0); presented 44.9 | `measurements.md:79-97` |
| Read-through A/B | 4090 | same, boat stationary, 115 s | 22.60 → 26.38; 44.25 → 37.91 ms | `measurements.md:61-77` |
| 4K boat `e9a30f4f` → `424fb3f6` (local) | 4090 | Series S 4K, DLSS Q 1440p → 2160p, FG 2x, about 39 s | 16.12 → 26.72, median 27.80 | `measurements.md:28-59` |
| Opening cutscene | 5080 / 9800X3D / Win11 | `4070tisuper` preset | 27.2-28.9; 30.0 with release + mimalloc | `rtx5080-16gb.md` |
| Opening area | 5080 / Linux GE-Proton11-14 | stock → view-tree | 2.7-4 → about 20 | README.md:201 |
| Opening area | 5080 / Linux view-tree | title upscaler → DLSS Q | 19.8 → 22.8 | README.md:209 |

- **Where time goes:** CPU. On the 4090, preparing (33.7 ms) + copying back (12.6 ms) ≈ the 47.3 ms frame; "GPU ms"
  reads near zero on Series S (a known broken counter, README.md:219). On the 5080 the GPU part was 0.8 ms once
  buffers were on the card.
- **Every figure is rendered.** FG frames are excluded by construction, the number we care about (code-verified
  §0).
- **Untrustworthy pieces:** the 4K run changes four things at once. The 1080p read-through A/B is the one clean
  single-switch measurement.

### 4.6 Memory: VRAM and RAM

**Measured (Windows, docs-only):**
- 4090, Series S, 30 min: game memory median 23.5 / max 24.1 GB; working set max 27.4 GB; card memory max 8.8 GB
  (`measurements.md:117-119`).
- A 5-minute overlay session peaked at 27.1 GB private (README.md:217).
- 5080: 25-28 GB private; card 12.3-14.0 GB of a 15.2 GB budget.
- Before #27: 36 GB at 25 min, 52 GB at 70 min.

**Coordinator lead 2 (RAM growth):** M1. Placed-view records were kept for the run: 34.9 M entries, 16.7 GB at
70 min.
- **Fixed by PR #27** (`4223e93b`, 26 Nov 12:32 UTC): padding normalisation plus a 1 M FIFO cap.
- **nv `d4b5d51` has the same fix** (nv PR #58, `502f54ce`), with extra normalisation.
- So it is **not** the open growth leak on our base. For the remaining leak, keep ai2n's never-freed sparse copies,
  RDNA4's candidates, and the long-session log (MERGE-PLAN phase 5).
- One residual lever: the cap's own about 0.5 GB `[inference]`.

**Levers worth testing on nv:**
1. `VICTORY_POOL_SMALL=1` (M2; nv's launcher forces 0): −3.2 GB RAM, −3.4 GB VRAM on the 4090 `[docs-only]`.
2. `VICTORY_OWNERLESS_VIEWS` below 1 M.
3. The per-card budget table (P2) for 10-19 GB cards.
4. `WINDOWS_BAR_MB` on ReBAR cards: −1.7 GB private / +1 GB VRAM on the 5080.
5. **Do not** double the card budgets: on a 16 GB card that cost +2.5 GB of VRAM *and* +2.5 GB RAM, "since a card
   copy keeps its CPU side in RAM" (`play.ps1:182-188`).

---

## 5. Config knobs and env vars

Vice-Tay-relevant ones; "nv" says whether nv has it.

| Name | Default | Effect | nv | Recommended for our goal |
|---|---|---|---|---|
| `VICTORY_PLACED_FILL_REDIRECT` | off (on via play.ps1 for NVIDIA) | fill behind a placed copy reads the copy's source (P1) | no; use `VICTORY_PLACED_READS` / `VICTORY_PLACED_FILLS` | A/B nv's two on the 5090 |
| `VICTORY_PLACED_ORDER` | off here (on in nv) | placed copies taken in list order | yes, default on | keep nv |
| `VICTORY_PLACED_CONSTANTS` | off here (on in nv) | GPU snapshot of constants written by placed copies | yes | keep nv |
| `VICTORY_CARD_BUFFERS_MIN_KB` | by VRAM tier | min buffer size copied to VRAM | yes (64 in `victory play`) | 64 |
| `VICTORY_CARD_RESERVE_BUDGETS`, `_CARD_BUFFERS_MB`, `_CARD_WINDOWS_MB`, `_WINDOWS_BAR_MB` | off/tier/0/0 | card budgets, BAR windows | yes | per-card table (phase 5) |
| `VICTORY_POOL_SMALL` | 1 on non-AMD | 4 KiB small-texture placement | yes (launcher sets 0) | A/B 1 on NVIDIA |
| `VICTORY_OWNERLESS_VIEWS` | 1,048,576 | cap on ownerless view entries | yes | test lower |
| `VICTORY_STRUCTURED_RAW` | off | exact copies for off-element structured views | n/a | leave off |
| `VICTORY_WAVE_PAIRS_ONLY` / `_PAIRS` / `_PAIRS_FP32` | 29-hash list | paired wave64 | no | port with S1 |
| `VICTORY_WAVE_WIDE` / `_ONLY` | 4-hash list | wave-wide barriers; TDR risk unbounded | nv has `WAVE_WIDE` | keep list form |
| `VICTORY_NAN_GUARD` | on | NaN/Inf scrub on exports | nv has `NAN_SCRUB` | keep nv |
| `VICTORY_DLSS`, `_DLSS_4K`, `_DLSS_DIR`, `_DLSS_PRESET`, `_DLSS_TRUST_NGX`, `_DLSS_NO_UPDATE`, `_DLSS_JITTER_SIGN`, `_DLSS_REACTIVE` | off | NGX DLSS SR (U1) | no (Streamline) | fallback backend |
| `VICTORY_FRAMEGEN`, `VICTORY_FFX_FG_DIR` | off | AMD FSR3 FG (U3) | nv `FSR_FRAMEGEN` | keep nv |
| `VICTORY_FSR`, `_FSR_4K`, `_FSR4_SERIES_S`, `VICTORY_FIDELITYFX_DIR` | off | host FSR | partly | — |
| `VICTORY_RENDER_SCALE`, `_UPSCALER`, `_OUTPUT`, `_UI_PLANE(_720)`, `_UI_VIEWBOX`, `_FFX_SCALE`, `_PLANES` | off | title resolution patches | no (nv has `NATIVE_1440P`/`DLSS_MODE`) | pick one implementation (phase 6) |
| `VICTORY_MAPPING_WAIT_MS` | unbounded | bounded page-mapping fence wait | no | maybe under Proton |
| `VICTORY_HEAD_MAP_WAIT` | on | head blend-shape pipeline waits ≤ 2 s | no | test (faces) |
| `VICTORY_DSP_CONVOLUTION`, `_DSP_MONO_PASSTHROUGH` | off | audio | nv `DSP_CONVOLVE` | skip |
| `VICTORY_GAMEPAD_MOUSE`, `VICTORY_MONITOR` | off | input / window | nv MnK | skip |
| `VICTORY_WORKING_SET_MB` | off | working-set ceiling | no | Windows-only |
| `VICTORY_READBACK_POOL(_MB)` | off | idle readback pool | no | skip (no gain) |
| `VICTORY_JOIN_REASONS`, `_PLACED_FILL_REASONS`, `_RTV_FORMAT_LOG`, `_WALLS_TRACE`, `_MEMORY_CATEGORIES`, `_INDIRECT_PREPARE_LOG`, `_CAPTURE_SCENE_BEFORE_FRAMEGEN` | off | diagnostics (§11) | no | take the counters |
| `VICTORY_WATCH_XMEM_ALLOC` | off | write-watch on large private allocations | no | keep off under Wine |
| Linux `play.sh` env: `GAME`, `PROTON`, `VICTORY_PREFIX`, `VICTORY_HOME`, `BUILD`/`EXE`, `WINDOWED`, `NOPANEL`, `SAFE`, `NET` | — | launcher | — | model for our launcher |

---

## 6. Known bugs and open problems

**From README "Known problems" (README.md:213-221):**
- RDNA2 world-load resets on Windows 11 (relay mode 0 workaround, #138).
- Frame time 47.3 ms, of which 33.7 ms is preparing.
- Memory pressure, 27.1 GB private.
- Colour banding, flat surfaces, blocky clouds and reflections, missing shading.
- GPU time near zero in Series S logs.

**From the docs:**
- 98 dropped draws per frame in the 30-minute run.
- Pale green letterbox bars while pipelines build with 10 workers on 8 cores (`rtx5080-16gb.md:107`).
- "very bright highlights" in the robbery scene, unchecked.
- Coloured noise on one character's shorts.

**Linux:**
- `proton run` exits 1 for victory.exe (`play.sh:39-40`).
- `play.sh` lags `play.ps1` (§4.1).
- Wine's builtin d3dcompiler rejects the runtime HLSL.

**Code risks:**
- #362 licences inactive (H4).
- The title-patch byte windows (U4).
- `VICTORY_WAVE_WIDE=1` without a list can TDR (S10).

---

## 7. Build system, toolchain, tests

- Rust 1.98.1, target `x86_64-pc-windows-msvc` (`rust-toolchain.toml`).
- Profiles: `diag` = release + `--features diagnostics` (`Cargo.toml:76-80`); every measurement used diag builds.
- `.cargo/config.toml` holds only the `xtask` alias, with no `target-cpu` (unlike RTX3090).
- Optional `--features mimalloc` (from nv old-line #11). The 5080 release + mimalloc run reached 30 fps.
- Agility SDK exports only with `VICTORY_AGILITY_SDK=1` at build time (`apps/victory/build.rs:1-14`).
- **Linux cross-build:** stated as `cargo xwin build --target x86_64-pc-windows-msvc` (README.md:203). There is no
  wrapper script (unlike RDNA4's `build-xwin.sh`).
- **CI** (`.github/workflows/ci.yml`), all on `windows-latest`:
  - clippy `-D warnings` (default and all-features);
  - `check --profile diag`;
  - `bash -n` on both Linux scripts;
  - PowerShell parse;
  - `cargo test --workspace` (including the asset-policy test);
  - all-features tests with `--test-threads=1`.
- 1,480 `#[test]` in crates/apps/xtask (nv: 1,424). Many GPU tests run on the host adapter. Some tests are
  NVIDIA-gated (`VICTORY_NVIDIA_HARDWARE_TESTS`, `emit/wave64_after_loop.rs:893` asserts vendor 0x10de).
- Pre-commit hook runs `cargo xtask policy --staged`.

---

## 8. Security / trust review

- **Downloads:** none in the layer, the launcher or the scripts. A grep for HTTP clients, `URLDownloadToFile`,
  `Invoke-WebRequest`, curl or wget finds nothing in code. URLs in Rust are test placeholders (`example.invalid`).
  DLSS/FSR/FG DLLs are user-supplied from NVIDIA's and AMD's SDKs.
- **`linux/wineserver/build.sh`:**
  - `git clone --depth 1 --branch GE-Proton11-14` of GloriousEggroll/proton-ge-custom, plus submodules. It is pinned
    to a *tag*, not a commit hash, and no hash is checked.
  - It **executes** a section of GE's own `protonprep-valve-staging.sh` and the configure script from that clone.
  - It writes only under `~/.cache/wineserver-view-tree` and a *copy* of the GE folder. It refuses to write into the
    source Proton (`:59-68`).
  - Trust equals trusting GE-Proton itself.
  - Recommendation: pin the commit of the tag, or use a Proton release that ships the rb-tree.
- **`linux/play.sh`:** runs the title in `unshare -rn` (no network, loopback only) unless `NET=1` (`:49-55`). That is
  a good default given the LEADERBOARD note that the title's crash reporter phones home. HLE `net.rs:1-17` also
  clamps Winsock/WinHTTP to loopback.
- **Binaries in the tree:** none. `git ls-files` is all text. Vice-Tay moved the BCPack tables out of the repo
  (`VICTORY_BCPACK_TABLES`, #366). `docs/index.html` (437 B) only links to `measurements.md`.
- **Loaded DLLs without verification:**
  - `_nvngx.dll`, by path from the registry (under Proton, whatever Proton put there);
  - `nvngx_dlss.dll`, from a user folder;
  - AMD `amd_fidelityfx_*` DLLs, from user folders.

  All load with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|SYSTEM32`. No `WinVerifyTrust` and no hash. NGX itself may
  verify `nvngx_dlss.dll` `[unverified]`. A tampered DLL in the configured folder runs in-process.
- **Title code patches:** build-hash gated with instruction compares (U4). The branch-only heartbeat patch writes the
  title's watchdog flag (M5).
- **Licence behaviour:** #362 reports licences inactive. It is not a security problem, but a behaviour change that
  could stop other titles or builds.
- **Donation notice:** README.md:3-10 only. No code path references it; no telemetry.
- **Claude-authored commits (79 in range, all 11-26):** quality signals are good.
  - Bodies give mechanisms with named runs and numbers.
  - Tests are added (`descriptor` leak tests, `wave64_tests`).
  - Clippy is kept at `-D warnings`.
  - Upstream origins are credited (`Ported from upstream 0665a0e8`, `From JMAN730/project-flamingo b1e0cd1d`).
  - No "compiled only / not run" disclaimers found (grep).
  - Weaknesses:
    - several claims rest on single runs (stated as such in the docs);
    - the 4K table mixes four changes;
    - the Proton numbers have no logs in the repo.
- **Legal context** (from LEADERBOARD-2026-11-28.md): the lineage repos VIctory-7900XTX and Belobug were removed by
  GitHub around 27 Nov, and cool_fox ("CGBJ") went offline. Vice-Tay credits both. Our merged fork should keep
  Vice-Tay's stricter asset policy (no BCPack tables, no title files).

---

## 9. Merge candidates

**Target:** nv `d4b5d51`. Content base for diffs: Vice-Tay `f4b48ad7` = nv `545f8901` (identical tree `832b1ea5`).
Pick results are from `git merge-tree --write-tree --merge-base=<c>^ nv/main <c>`. "lib.rs only" means the conflict is
the `TRANSLATOR_VERSION` constant.

**TAKE**

| # | Item | Commits / files | Pick onto nv | Effort | Phase | Why / check |
|---|---|---|---|---|---|---|
| T1 | **View-tree wineserver** (lead 1) | `70ac49d8`: `linux/wineserver/*` | new files; conflicts README.md, `xtask/src/policy.rs` (nv's allow-list lacks `.patch`) | trivial; preferably use a Proton with GE em-fixups `0078` / CachyOS instead of carrying it | **0.2 / 0.3** (before any phase-2 code) | Re-run the collaborator's baseline on a view-tree wineserver: asks, guard wait, protection changes, wineserver CPU %. Vice-Tay: 2.7-4 → about 20 fps on a 5080 `[docs-only]`. Gain on nv likely smaller (nv `SOFT_VIEWS=copies`) |
| T2 | `play.sh` patterns | `linux/play.sh` (`6a029db3`, `0cb3131a`) | new file (conflicts only with nv's absence of one) | rework into MERGE-PLAN's `scripts/linux/play.sh` | 0.2 | Take: `unshare -rn` network isolation; prefix built by `proton run`; Arch AUR GE path default; `shaders --if-needed` first; exit-status propagation. Fix: card-memory profile, fill-redirect equivalent, NVAPI env. Resolve `proton run` vs umu by test |
| T3 | wave64 `ds_bpermute` per 32-lane half | `9bb7dbff` (or upstream `0665a0e8` #573) | conflict `emit/lower.rs`, `wave64_tests.rs` | rework-small | **3** (wave32 refusals) | nv refuses these on 32-lane hosts (`nv:lower.rs:6311-6313`); shadow-mask generators use it. Measure with `VICTORY_HOST_WAVE=32 VICTORY_WAVE_WHY=1 victory translate --warm` before and after |
| T4 | Loop-latch canonicalisation | `80583441` (`bitcode.rs:515-635`, `shader.rs:955`) | lib.rs only | trivial | 1 | Replaces RDNA4 `43e29081` in MERGE-PLAN phase 1 (lighter conflict, same purpose). Still skippable if the pinned vkd3d-proton has dxil-spirv ≥ `694cc674` |
| T5 | Composer root signature in code | `6a029db3` (`compose.rs:106-214` only) | conflict `compose.rs`, README | trivial-rework | 1 | One of about 20 `[RootSignature]` passes; native `d3dcompiler_47` stays required (0.3a). Worth it as the pattern for converting the rest |
| T6 | Fused legacy MAD | `8f40c451` | conflict only `valu_tests.rs` | trivial | 1 | Numeric correctness of `v_mad/mac_legacy_f32` |
| T7 | Upstream fixes not in the plan | #2154 (`88daba427b`, via `708dbfe7`), #573 (T3); RDNA2 scalar min/max SCC (`3c83a339`, lib.rs only) | small conflicts | small | 1 | Add to MERGE-PLAN's upstream list; port from upstream where it exists |
| T8 | Placeholder bitset under Wine | `fcded4eb` (#294) | conflict `lib.rs`, `watch.rs`, `xmem.rs` | rework | 1-2 | nv's `placeholder()` relies on class 7 only. Pick this **or** RDNA4 `fa54da36`; this one removes the syscall. Count `VirtualQuery` per frame before and after |
| T9 | Evidence for nv switches (no code) | P1, P2, M2 | — | — | 4 / 5 | A/B nv `VICTORY_PLACED_READS` and `VICTORY_PLACED_FILLS` (Vice-Tay's equivalent: −6.45 ms on a 4090, −1.7 ms on a 5080). A/B `VICTORY_POOL_SMALL=1` against nv's launcher default 0 (−3.2 GB RAM, −3.4 GB VRAM). Per-card budget table for 10-19 GB cards (RTX 3080 7.4 → 14.7, 3060 3.7 → 8.4, 5080 16 → 27 fps with buffers on the card) |
| T10 | NGX DLSS backend as fallback | `crates/victory-hle/src/modules/fidelityfx/dlss.rs` (+tests `tests/dlss.rs`), `51220d96` shutdown ABI | conflicts `dlss.rs` / `fidelityfx.rs` (nv has its own interposer) | rework (add as a second backend behind `VICTORY_DLSS_BACKEND=ngx`) | **0.3c fallback**, else 6 | Only DLSS path with a reported Proton run. Use only if Streamline fails under Proton. Add signature verification of `_nvngx.dll` / `nvngx_dlss.dll` when porting |

**MAYBE** (measure or verify first)

| Item | Commits | Pick | Effort | Phase | Why maybe |
|---|---|---|---|---|---|
| Paired wave64 for 29 programs | `5e588e8d` (+`90143cef` loose-LDS) | conflicts in 7 files | rework (about 2.7k lines) | 3 | First check nv's picture for stair-stepped shadow tiles and sky halos (0.3g-style check). Port only if they show |
| resinfo unused extents → 0 | `aec0afec` (branch) | lib.rs only | trivial | 1 | Semantics unverified; needs a hardware/WARP check of `image_get_resinfo` |
| Aliased texture-write notifications | `03ecd2f8`, `fbfdd3e9` (branch) | conflicts | rework | 3 | Stale streamed textures via alias views; unmeasured |
| `VICTORY_OWNERLESS_VIEWS` lower | knob (nv has it) | — | trivial | 5 | about 0.5 GB residue `[inference]`; risk of a stale descriptor |
| Series S step limit for slow frames | branch `review/gecko-step-124` (`978835bb`) | conflicts | rework + hash-key the sites | 6 (Linux low-fps) | The world runs at half speed below 15 fps; a title patch (asset question) |
| RAM throttle + heartbeat keep-alive | branches (`0addae35`, `fc74f101`, `a0ff683a`) | conflicts | rework | 5 | Only for 16 GB PCs; heartbeat byte compare at `+0x2214a90` |
| Readback device-removed check | `87f5f6ad` (branch) | — | small | 4 | Robustness |
| `#351` empty-range guard | `1d830857` | **clean** | trivial | 1 | Tiny correctness fix |
| Renderer ports 2/5/6 (`port_descriptors`, `port_cbv`, `port_journal`, `descriptor_sites`) | avatarmanz via #37/#63 | — | rewrite | 4 | 5080 run 14: `PORT_JOURNAL` −3.0 ± 2.3 ms (8/13); RDNA4 found waxy skin for port 6 |

**SKIP**

| Item | Why |
|---|---|
| Placed-view leak fix #27 | Already in nv (PR #58 `502f54ce`) |
| Fill-redirect code (`df01b38b`, `44a942b5`) | nv has two equivalent switches; A/B them instead (T9) |
| `VICTORY_STRUCTURED_RAW` | nv never had the slow rule |
| DualSense HID, DS4 USB, GameInput mouse, fallback mouse look | nv's `playstation.rs` + `mnk.rs` are broader |
| DSP convolution / mono passthrough | nv has `dsp/convolve.rs` |
| FSR bridge, AMD FSR3 FG, `fsr_4k.rs`, `resolution.rs` | nv has FSR3 FG and its own resolution levers; MERGE-PLAN phase 6 picks one render-scale implementation |
| Series S 4K output (PR #329) | Cosmetic output size; a title patch |
| #362 licences inactive | Behaviour regression risk |
| `VICTORY_WORKING_SET_MB`, laptop preset, `play.ps1` machine detection | Windows-only |
| Dynamic slots at landing (`31e8d23c`) | nv has `release_tables` |
| `b68e65e0` (gomeaw raw slots) | Causes the 6-fps lock on NVIDIA (P3) |

**Known cross-fork conflicts:**
- RDNA4's `VICTORY_WINE_MAP` and T1 overlap in purpose; keep both and measure (RDNA4 Q5).
- RDNA4's single-latch vs T4: take one.
- RDNA4 `fa54da36` vs T8: take one.
- ai2n/ReVIctory wave32 items (God489 `366615a7`, linked mesh+pixel) touch the same `lower.rs` regions as T3; port
  in one batch and re-run the refusal count once.

**Verdict for MERGE-PLAN.md.** Vice-Tay is a source of **Linux evidence and a few shader fixes, not a base**. Its
performance levers are already knobs in nv.
1. **Phase 0.2/0.3 (new, first):** T1.
   - Pin a Proton whose wineserver has the view rb-tree (GE em-fixups `0078`, CachyOS) or build Vice-Tay's GE-11-14
     patch.
   - Add check **0.3i**: collaborator baseline on stock vs view-tree wineserver, no code change, logging wineserver
     CPU and the asks/guard/protection terms.
   - Take T2's `unshare -rn` and prefix handling into `scripts/linux/play.sh`; settle `proton run` vs umu by test.
   - Record T10 as the fallback for 0.3c.
2. **Phase 1:**
   - T4 (replacing RDNA4's single-latch row), T5, T6, T7 (add upstream #2154 and #573 to the upstream list), T8 (or
     `fa54da36`), `#351`.
   - MAYBE: resinfo after a hardware check.
3. **Phase 3:** T3 (with the wave32 refusal count); paired wave64 only if nv shows the listed artefacts.
4. **Phase 4:** T9 part 1, A/B nv `VICTORY_PLACED_READS` then `VICTORY_PLACED_FILLS`, one at a time.
5. **Phase 5:**
   - T9 part 2: `VICTORY_POOL_SMALL=1` A/B on NVIDIA, against nv's launcher default 0.
   - The per-card budget table.
   - `OWNERLESS_VIEWS` sizing.
   - Note in §2 "Memory" that the placed-view leak is fixed on the base.
6. **Phase 6:** T10 only if Streamline fails under Proton.

---

## 10. Open questions

1. Which launcher, build, driver and settings produced the RTX 5080 Proton 2.7-4 → 20 fps run? Was it Steam +
   `play.ps1`-equivalent env or `play.sh`? Were the 16 GB card settings (`CARD_BUFFERS_MIN_KB=64`) on? Without them
   the same card ran 16 fps on Windows.
2. Does a GE-Proton release after 11-14 already ship em-fixups `0078`? GitHub API and release feeds were blocked from
   here. Does Proton Experimental 11 have any equivalent?
3. With nv's `VICTORY_SOFT_VIEWS=copies`, how many host views and maps/unmaps per second remain under Proton? That
   sets the tree's value on our base. And with `WINE_MAP` on top?
4. Why does `proton run victory.exe` "exit 1 with no output" (`play.sh:39-40`)? Does umu-run behave the same? If
   `wine` is run directly, which env reproduces `PROTON_ENABLE_NVAPI=1` (`DXVK_ENABLE_NVAPI=1`, nvapi overrides,
   nvngx copies and the NGXCore registry key)?
5. Does the AMD FFX FG swap-chain proxy work over DXVK's dxgi + vkd3d-proton? No Linux FG run is recorded in
   Vice-Tay.
6. What does RDNA hardware return in unused `image_get_resinfo` channels for 1D/2D views: 0 or 1 (S6)?
7. On nv `d4b5d51`, are the 18 `CS_ShadowRenderTiled*` programs and the sky-diffusion programs translated exactly on
   32-lane hosts, or do they show the tiles/halos Vice-Tay fixed with paired lanes?
8. Is 4 KiB small-texture placement safe on NVIDIA under vkd3d-proton? The device losses that motivated 64 KiB were
   on an RX 7900 XTX under Windows.
9. How much RAM does a full 1 M-entry ownerless FIFO hold on nv (the 480 B/entry estimate)? Does `PLACED_FOLD`
   change the shape fill rate?
10. Did #362 (licences inactive) change any title behaviour: trial mode, missing features? No comparison exists.
11. The Proton DLSS numbers: are they repeatable, and is the 3 fps gain (19.8 → 22.8) mostly the removed
    title-upscaler copies (README says copies 27.5 → 18.5 ms)?

---

## 11. Instrumentation & profiling inventory

Everything is inside `victory.exe`, so it works under Wine unless noted. "diag" = `--features diagnostics`.

| Tool | Where | Measures | Enable | Overhead | Wine/Proton |
|---|---|---|---|---|---|
| Frame meter line | `crates/victory-gpu/src/host.rs:11116-11180` (`record_present`, `frame`), format at `:11352`; lines built off the present thread (`meter_lines`, `VICTORY_METER_THREAD`) | fps and ms/frame per second; preparing (copies ms/MB, textures ms/MB); GPU wait; copy-back ms/MB; draws, dropped draws, indirects, mesh groups | always (release too) | the meter thread avoids about 3 ms/s on the lane | works; the basis of all numbers |
| Frame-generation counters | `crates/victory-gpu/src/framegen.rs:984-1056` | rendered / generated / presented fps per second; cadence faults (diag) | with `VICTORY_FRAMEGEN` | negligible | untested |
| `scripts/measure-frames.ps1` | `:19` regex over the meter line | median/P10/P90 of rendered fps over a UTC window and draw filter; `-TextureProgress` | PowerShell | offline | needs pwsh; trivial to port to Python |
| Performance panel (F3) | `crates/victory-gpu/src/host/panel.rs` (`:635` APP/EST), `panel/gpu_load.rs:86` (PDH "GPU Engine") | FPS vs target, frame-time graph, 1% low, draws, GPU load, VRAM, per-core CPU, game and PC RAM | diag; `VICTORY_PANEL=1` | "costs some" | GPU load falls back to "EST" (PDH absent) |
| Submission join reasons | `crates/victory-gpu/src/queue/behind.rs:764, 1047` | why the lane stopped joining: queue boundary, wait, limits, dependencies | `VICTORY_JOIN_REASONS=1` (diag) | low | works |
| Fill-redirect stats | `host/card_steps/redirect_stats.rs:4-19` | redirected fills, refusal causes, wait times | `VICTORY_PLACED_FILL_REASONS=1` or the A/B switch | low | works |
| A/B toggling | `ab.rs` (`crate::ab::pick` in `card_steps.rs:113`, `pool.rs:486`) | flips a switch every N s inside one run; the method behind the read-through numbers | `VICTORY_AB` (diag) | none | works |
| Memory categories | `crates/victory-gpu/src/copystat.rs:5, 636` | one periodic line grouping memory by category; private-byte deltas near host-list counts | `VICTORY_MEMORY_CATEGORIES=1` (diag) | moderate | `QueryWorkingSetEx` accuracy under Wine unknown |
| Placed-view shape words | `e7dee0fc` (descriptor diag) | which description words make new shapes (found the leak) | diag | low | works |
| RTV format check | `crates/victory-gpu/src/draw/rtv_trace.rs:13, 141` | RTV format mismatches (banding between launches) | `VICTORY_RTV_FORMAT_LOG=1` | low | works |
| Walls trace | `crates/victory-gpu/src/host.rs:5475-5486` | source of each readback; why placed views get no host view | `VICTORY_WALLS_TRACE=1/2` (diag) | per readback | works |
| Indirect prepare log | `crates/victory-gpu/src/pipeline.rs:619` | direct/indirect draw preparation failures | `VICTORY_INDIRECT_PREPARE_LOG=1` | low | works |
| Dynamic slot counters | `b883e5e0`, `3e2eabec` | slots taken per frame, refusals from fragmentation, waits for flights | diag | low | works |
| Timeline | `crates/victory-gpu/src/timeline.rs:1-4` | Chrome trace of a few frames | `VICTORY_TIMELINE=<from>,<frames>,<file>` (diag) | while recording | works |
| Captures | `capture.rs` (`#310` encoder thread), `VICTORY_CAPTURE_SCENE_BEFORE_FRAMEGEN` (`:61`) | PNG frames, before FG if asked | `VICTORY_CAPTURE` (diag) | off the submit thread | works |
| Fault book + reader | `scripts/faultbook.ps1`; `VICTORY_FAULT_BOOK(_AT)` (from nv old line `d900cb8`) | guard-lock waits, hot blocks, thread costs | diag | per fault | works (reader needs pwsh) |
| Sampling profiler | `victory-loader/src/profile.rs`; bounded stack walk without allocating (#151, `02b693e2`) | module+rva stacks | `VICTORY_PROFILE` (diag) | per sample | heuristic stacks under Wine |
| Crash reports | `victory-loader/src/crash.rs` (breakpoint bytes read safely, #359) | faults as module+rva | always | none | works |
| Pipeline scheduling history / warm timing | `pipeline/library.rs:783-787`; `warm --used --batch-size/--normal-priority` | pipelines seen before; warm-up A/B | default on | — | works |
| PIX timing capture method | `docs/findings-rtx4090.md:40-47` (`pixtool attach … take-new-timing-capture`, symbolised with `llvm-symbolizer`) | context switches and lock contention; found `shadow::exact` | external | — | **Windows-only**; on Linux use `perf sched`/Tracy |
| Linux host side | `linux/wineserver/README.md:7-8` (perf on wineserver: 37-43% of a core) | wineserver CPU | external `perf` | — | the method to repeat in 0.3i |

**Not present:** no Tracy, no per-frame CSV, no release-build memory ledger by owner, no GPU timestamps (the Series S
"GPU ms" reads near zero), and no Linux-side helper scripts (no memwatch, no MangoHud defaults in `play.sh`).

**Worth borrowing for PROFILING.md:**
- the join-reason and fill-refusal-cause counters (cheap attribution of submit waits);
- the in-run `VICTORY_AB` methodology with paired off/on phases and median pair delta (used here for the one clean
  single-switch result);
- `measure-frames.ps1`'s interval/draw filtering, re-done in Python for `bench/`;
- the wineserver `perf` measurement as a standard 0.3 check.
