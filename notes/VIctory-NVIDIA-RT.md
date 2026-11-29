# VIctory-NVIDIA-RT — deep-dive notes (delta review against VIctory-RTX3090.md)

Clone: `/home/user/repos/VIctory-NVIDIA-RT` (github.com/Kemerd/VIctory-NVIDIA-RT). Refs fetched: `origin/*` (Kemerd's
six branches), `rtx/main` (= Cyphco/VIctory-RTX3090 HEAD `5c2301ab`), `nv/main` (= trustno1 VIctory-NVIDIA HEAD
`d4b5d517`). Hashes are in this clone unless marked **NV** (they then also resolve in `/home/user/repos/VIctory-NVIDIA`).
Hashes on Kemerd's `main` are the **rewritten** ones that RTX3090 also carries. Hashes on `rt-native-builder-calls`
are the **original** ones, which share NV history. Paths are given as `<ref>:path:line` when the ref matters;
otherwise they are on `origin/main`.

Nothing was built or run. The `git merge-tree` simulations in §1.5 ran in a throwaway `git clone --shared` under the
scratchpad, which only writes there. Claim tags: `[code-verified file:line]`, `[git-verified]` (checked on git objects),
`[docs-only]`, `[inferred]`, `[unverified]`.

This is a **delta** note. Where a section would only repeat `VIctory-RTX3090.md`, it says "see RTX §N" and gives
only corrections or additions.

## 0. TL;DR

1. **Kemerd's repository holds no code that is missing from both RTX3090 and NV.** All checks are by content, not
   by subject [git-verified, §1.2]:
   - `main`, `agility-win10`, `crash-logs` and `pipeline-pieces` are ancestors of RTX3090, with the same hashes.
   - `neural-rr`'s single commit `d5b73040` changes exactly the same 1,398 lines as RTX3090's `1de3cfb4`, Cyphco's
     cherry-pick from 11-28.
   - `rt-native-builder-calls` is the **pre-rewrite copy of Kemerd's own work** up to 11-27 13:49 PST. 67 of its 68
     non-merge commits match Kemerd `main` commits once the title-name scrub is normalised away. The 68th is a
     squash, and its content equals the corresponding `main` commits.
2. **Lineage correction: Kemerd rewrote the history, not Cyphco.** Kemerd's `main` already has the scrubbed root
   `d44f4689`, and RTX3090 inherits every one of its hashes. Cyphco's `5c2301ab` ("scrub title naming") only edits
   `.gitignore` and the five `PLAY-RTX3090*.cmd` launchers. The rewrite happened between 13:49 and 16:07 PST on
   11-27 [inferred from committer times, §1.3].
3. **`rt-native-builder-calls` is not a separate native-RT line.** Its name comes from its first commit, "Ray
   tracing through the title's builder calls" (= `main` `2c40dba9`, the software `VICTORY_RT_NATIVE` path, RTX
   §3A #15). It has no DXR code. It looks like the source of Kemerd's never-merged trustno1 PR #18 [inferred, §1.4].
4. **Its one real value is as a merge source.** It is the only copy of Kemerd's whole package that shares NV
   history: it branched at NV `a0fb040c` and merged NV `0f0ada19`. A simulated `git merge-tree nv/main
   rt-native-builder-calls` gives:
   - 22 conflicted files and 66 conflict regions;
   - for comparison, Kemerd `main` merged through its scrubbed fork point gives 45 files and 221 regions.

   So the pieces, submit, sampler-table, Reflex and wide-output ports are **3-way merges, not hand ports**. The
   merger must still remove semantic duplicates (§1.5).
5. **RT verdict unchanged: skip for the first merge.**
   - Kemerd's builder-call RT (the title's own BVH builder on the card plus the title's software walk) is the
     predecessor of RTX3090's native DXR, not an improvement on it.
   - Its runs: 66-79 ms a frame after warm-up (memo run rt-5), "5-8 fps" (README).
   - The best measured title-RT number in any tree is **NV PR #88: 22-28 fps (30 cap), RTX 4090, prison area,
     builder on** [docs-only, NV `30b979e`]. That is NV's own `VICTORY_BVH_BUILDER`, also in RTX3090. Neither
     RTX §4.2 nor MERGE-PLAN mentions it.
   - On Linux, any title RT multiplies the write-watch and `VirtualAlloc2` traffic that Proton already pays for.
   - Revisit only after Phase 2. If RT is revisited, the title-builder path is the more faithful candidate (§4.2).
6. **No cheaper RT stand-in is needed from Kemerd: NV already has one, and it is on by default.** NV sets
   `VICTORY_BVH_MISS=1` by default (nv `apps/victory/src/play.rs:107`, NV `0721b91`, 11-27); NV's `VICTORY_BVH_NO_HIT`
   also exists. Kemerd and RTX3090 have neither. So in those trees the title's ray walks read unbuilt memory through
   the by-address module, and RTX §3A #6's "near no-op without RT" is wrong *for those trees* (§3 B). **Do not carry
   the fast set's `MEMORY_*`, `MEMORY_FAULT_PAGES=40000` or `MEMORY_BUFFER_FAULTS=1` into the Linux launcher.**
7. **Two small fixes in shared files are missing from NV HEAD and both apply cleanly to it** [git-verified with
   `git apply --check -3`]. Neither the RTX §9 TAKE list nor MERGE-PLAN has them:
   - Hinton `e0850f13`'s FidelityFX jitter-phase-count guard (a title divide-by-zero crash);
   - swarm `7526692f`'s `CalculateLOD` coordinate fix for array textures (a DXIL validation failure, i.e. a refused
     shader).
8. **DLSS Ray Reconstruction (`neural-rr`): keep SKIP, but the reason needs sharpening.**
   - The title resolves and denoises its rays itself before the upscale, so RR could only be a guided upscaler.
   - The G-buffer meaning is guessed, RR has never been seen running, it needs extra NVIDIA DLLs, and it costs about
     26 MB of VRAM plus GPU time nobody has measured.
   - Native DXR would not change this.
   - Side finding: "the title passes zero jitter in run 17" (`neural-rr:docs/dlss.md:379`). If that is true, it
     limits DLSS SR too. It is a cheap phase-0 check.
9. **The README's 11.8 → 21.9 fps has no log or method anywhere in Kemerd's branches.**
   - The table was written at 02:40 on 11-27.
   - Its main switches were "Compiled only; not run in the game yet" at 00:17.
   - `SEND_THREAD=1` without frame generation's proxy swap chain removed the device until 04:44. So the "fast" column
     almost certainly ran with FG "ready" (Streamline proxy).
   - Both columns ran on a tree without `BVH_MISS`.
   - Kemerd's real in-tree measurements are other numbers that RTX3090 also carries but its note did not cite (§4.5).
10. **Security: nothing new** beyond RTX §8. Release binaries are unsigned and live on GitHub, not in the clone.
    `AGENTS.md` is benign. Minidumps carry thread stacks. `rt-native-builder-calls` still names the title in 14
    files (NV itself names it in 10).

## 1. Identity and lineage

### 1.1 The refs

| Ref | Tip | Date (PST) | vs `rtx/main` | vs `nv/main` | What it is |
|---|---|---|---|---|---|
| `origin/main` | `2f0bc2d9` | 11-27 16:07 | ancestor (0 ahead / 131 behind) | no merge-base | Kemerd's rewritten line; merges a scrubbed NV `64d4931b` (= `2be0a9f6`) |
| `origin/agility-win10` | `bc72d445` | 11-27 04:03 | ancestor (0/171) | none | = RTX `bc72d445` |
| `origin/crash-logs` | `5fbd9600` | 11-27 03:51 | ancestor (0/174) | none | = RTX `5fbd9600` |
| `origin/pipeline-pieces` | `807966e7` | 11-26 23:33 | ancestor (0/244) | none | = RTX `807966e7` |
| `origin/neural-rr` | `d5b73040` | 11-27 05:22 | +1 (merge-base `f8b1433d`) | none | same content as RTX `1de3cfb4` |
| `origin/rt-native-builder-calls` | `9a9d5158` | 11-27 13:49 | **no merge-base** | merge-base NV `0f0ada19` (tag `v2026.11.27.6`); 85 ahead (68 non-merge + 17 merges), 325 behind | the original, unscrubbed copy of Kemerd's work |

Commit counts: `origin/main` 1,446; `rt-native` 1,507; `nv/main` 1,747; `rtx/main` 1,577. RTX3090 adds 131 commits
(129 non-merge) on top of Kemerd's `main`. Cyphco is the committer of 114 of them; the authors are Cyphco (47),
eleboucher (16) and the cherry-picked PR authors [git-verified].

**Tags.**
- `pr18-test-1..5` and `rt-test-6..11` point at rewritten `main` commits; `v2026.11.26` too.
- `v2026.11.26` is the rewritten copy of NV's own tag: NV `48ad7859` became `62d35d62`, same author, time and
  subject. A `filter-repo`-style tool rewrites tags this way.
- `v2026.11.27` through `v2026.11.28.03` point at unscrubbed NV hashes. They were fetched from NV after the rewrite
  [git-verified].

### 1.2 How "nothing unique" was established (by content)

1. **Ancestry.** `git rev-list --count rtx/main..origin/<b>` is 0 for `main`, `agility-win10`, `crash-logs` and
   `pipeline-pieces`.
2. **`neural-rr`.** The `--stable` patch-ids differ (`39ac3900…` vs `8254adaf…`). That is only because the context
   lines differ: the commit was cherry-picked onto a newer base.
   - The sorted sets of `+`/`−` lines of `d5b73040` and RTX `1de3cfb4` are identical (1,398 lines).
   - `streamline/guides.rs`, `streamline/targets.rs` and `docs/dlss.md` are byte-identical at RTX HEAD.
   - RTX `1de3cfb4` has author Hinton (11-27 05:22 PST) and committer Cyphco (11-28 13:39 CET). RTX §3A #16 lists it
     as Kemerd's, which is correct, but it reached RTX3090 through Cyphco's cherry-pick of this branch.
3. **`rt-native-builder-calls`, commit by commit.** Each of the 68 non-merge commits in `nv/main..rt-native` was
   matched to Kemerd `main` on (author time, author email, subject). Then the sorted `+`/`−` line sets were compared
   after applying the scrub map of §1.3.
   - **67 of 68 are identical.**
   - The 68th, `e0703c13` ("Launcher, crash fixes, crash reports, Windows 10, key rebinding and 21:9", Hinton 05:19),
     has no counterpart. It is a squash of Hinton's launcher, crash, Win10, keybind and 21:9 commits onto `3c33c717`
     (= `main` `77153e48`). Its tree equals the individual chain's `8ebaa4e2` (= `main` `f8b1433d`) except
     `README.md` and the `PLAY.cmd` title line.
4. **`rt-native-builder-calls`, tip tree.** `git diff 9a9d5158 0549d44c` touches 15 files, and every code
   difference is the scrub map. The rest is:
   - `README.md`: `main` adds Kemerd's fork section plus three paragraphs; `rt-native` has only the upstream README.
     Its only "own" line is the unscrubbed "the setting".
   - `PLAY.cmd` calls itself "VIctory-NVIDIA" instead of "VIctory-NVIDIA-RT".

   Nothing on `rt-native` is absent from `main`.
5. **Against NV HEAD.** None of the 15 files Kemerd added exists in NV HEAD:
   - `AGENTS.md`, `PLAY.cmd`, `docs/broadside-format.md`;
   - `aspect.rs`, `hdr.rs`, `keybinds.rs`, `loading.rs`;
   - `host/{lean,send_thread,sets}.rs`, `pipeline/pieces.rs`, `streamline/{reflex,targets}.rs`;
   - `victory-hle/.../bvh_builder.rs`, `victory-shader/.../native/pieces.rs`.

   No Kemerd or Hinton authored commit is in NV's log [git-verified].

**Result:** the set of commits and code in Kemerd's repo that is in neither RTX3090 nor NV is **empty**. Kemerd's
contributions are exactly RTX §3A items 1-18, plus the `neural-rr` commit that RTX already carries.

### 1.3 Who rewrote the history (correction to RTX §0 and §1)

- Kemerd `origin/main`'s root is `d44f4689` (scrubbed), the same as RTX3090. `rt-native`'s root is `f4504f64`, the
  same as NV.
- The root trees differ in **7** files (RTX §1 said six): `README.md`, `victory-core/src/config.rs`,
  `victory-formats/src/lib.rs`, `victory-game/Cargo.toml`, `victory-game/src/lib.rs`, `docs/architecture.md`,
  `victory.example.toml`.
- Files naming the title (`git grep -i 'grand theft auto|gta ?vi|gta6|leonida'`): `origin/main` 0, `rtx/main` 0,
  `neural-rr` 0, `rt-native` 14, `nv/main` 10, NV `a0fb040c` 12.
- **Cyphco's `5c2301ab`** changes `.gitignore` (adds `/local.cmd`) and the five `PLAY-RTX3090*.cmd` files (game path
  from `local.cmd` / `VICTORY_GAME_EXE`). It rewrites nothing [git-verified].
- **When.** The unscrubbed `da309b85` and the scrubbed `0549d44c` share the committer time 2026-11-27 13:40:49 PST,
  and the last unscrubbed commit (`9a9d5158`) is at 13:49. The scrubbed merge `2f0bc2d9` (16:07) has as its second
  parent `2be0a9f6`, a scrubbed copy of NV `64d4931b`, and its message says "the game is not named in the tree".
  So Kemerd rewrote his own history and a fetched copy of NV's between 13:49 and 16:07, then merged the scrubbed NV
  [inferred from committer times and the message].
- **Replacement map**, from diffing NV `64d4931b` against `2be0a9f6` and the `rt-native` tip against `0549d44c`:

  | Original | Replacement |
  |---|---|
  | "the title", "the title" | "Unspecified Xbox Game" |
  | "the title" | "Game" |
  | `the title.Xbox.v1.0.2.1` | `Game` |
  | `the title.exe` | `game.exe` |
  | **env vars `the title_NO_TUNE`, `the title_FRAMEGEN_X`** | **`PLAY_NO_TUNE`, `PLAY_FRAMEGEN_X`** (`scripts/play-framegen.ps1`) |
  | "the setting", "leonida" (incl. `Downloads/leonida/…` in `docs/bug-journal.md`) | "another project" |
  | file `scripts/play-gta6-framegen.ps1` | `scripts/play-framegen.ps1` |

  The env-var rename means NV instructions using `the title_*` do nothing on Kemerd or RTX trees.
- **RTX §6 also says** "`README.md:10` says `random_xbox_game.exe`, a scrub artifact". That is wrong: Hinton's
  README edit `d923b914` (unscrubbed twin `e7aadc40`, 05:26) introduced it before the rewrite.
- **Consequence for BRIEF and MERGE-PLAN.** "VIctory-RTX3090 has no shared git history with NVIDIA" is true, but the
  re-import is Kemerd's. Kemerd's repo still keeps a non-rewritten copy of the same work.

### 1.4 What `rt-native-builder-calls` is

- **Shape.**
  - First commit `685f4c08` (= `main` `2c40dba9`, 11-26 22:40, parent NV `a0fb040c`). Its subject gives the branch
    its name.
  - Then all of Kemerd's and Hinton's 11-26/27 work.
  - NV `0f0ada19` merged at `8f612803` (Hinton, 13:31).
  - The `pr2` branch merged at `af8b1d9c`: swarm's LOD fix `a47cb28e` (= `main` `7526692f`).
  - The three late pieces commits.
  - The final Hinton merge `9a9d5158` of the squash `e0703c13`.
- **Purpose** [inferred]:
  - The upstream README, the "VIctory-NVIDIA" launcher title and the squash are the shape of a PR to trustno1.
  - Kemerd's first fork README (`0e73c908`) says it carries "the work from pull request #18". The `pr18-test-*` tags
    agree.
  - NV never merged it [git-verified: no Kemerd or Hinton authors in NV; none of the new files in NV].
- **Ray-tracing content.**
  - The software `VICTORY_RT_NATIVE` path (§2) and the memory-by-address package (RTX §3A #6).
  - The DLSS RR **loader** (`a814820b`); the RR draw path is only on `neural-rr`.
  - No DXR code at all: `native_rt*.rs`, `rt_bind.rs` and `emit/traverse.rs` exist only on `rtx/main`
    [git-verified].
- **Authors:** Kemerd 54, Hinton 30 (merges included), swarm 1.

### 1.5 Practical consequence for the merge: a real 3-way base

- **Kemerd's whole package as one diff against a real NV commit.** `git diff 0f0ada19
  origin/rt-native-builder-calls`:
  - 77 files, +20,516/−607;
  - 73 files, +19,534/−600 without `.md` and `.cmd`.

  This matches RTX §1's "+20,648/−627 over NV 64d4931".
- **Simulated whole-branch merge** (scratch clone): `git merge-tree --write-tree nv/main
  origin/rt-native-builder-calls` → **22 conflicted files, 66 conflict regions, 1,335 lines inside them.**

  | File | Regions |
  |---|---|
  | `host/menu.rs` | 11 |
  | `host.rs` | 8 (16, 9, 6, 30, 8, 8, 7, 7 lines) |
  | `pipeline/make.rs` | 6 (one of 107 lines) |
  | `texture.rs` | 5 |
  | `shadow.rs` | 5 (one of 76 lines) |
  | `queue.rs` | 4 |
  | `gameinput.rs`, `compose.rs`, `native_1440p.rs` | 3 each |
  | `play-foxhound.ps1`, `console_insn.rs`, `streamline.rs` (one of 54 lines), `draw.rs`, `run.rs` | 2 each |
  | `emit/mod.rs`, `emit/lower.rs` (6 lines), `dstorage.rs`, `pipeline/host.rs`, `pipeline.rs`, `lib.rs`, `card_steps.rs`, `play.rs` | 1 each |

  `memory.rs` merges without conflict.
- **For comparison:** Kemerd `main` merged with NV through the scrubbed fork point (`--merge-base=446fe559`) gives 45
  files and 221 regions. The scrub lines and Kemerd's 64d4931 merge add the noise.
- **Caveats.**
  - **A textual merge is not a semantic one.** `frame_rate.rs` auto-merges Kemerd's `interval_ms_of` beside NV's own
    `asked_interval_us`: two implementations of the same fix.
  - The eleboucher and Cyphco follow-ups (pieces blend/SRC1/FP16/semantic-index/SV_Position, translator ops) are not
    on `rt-native`. They must come from RTX3090.
  - `git cherry-pick` uses each commit's parent as its base, so RTX hashes can be cherry-picked 3-way too.
    MERGE-PLAN's "this is a manual port" (Phase 4) and "heavy conflicts with NV `lower.rs`" (Phase 3) overstate it:
    `lower.rs` has one 6-line conflict region in the whole-branch merge.
- **Per-commit sequential simulation** (all 68 commits onto NV HEAD, skipping conflicts): 19 clean, 49 conflicted.
  Almost all conflicts cascade from the first skipped commit (`685f4c08`). Merge per feature group, not per commit.
- **Single fixes that apply cleanly to NV HEAD on their own** (`git apply --cached --check -3` against an index of
  `nv/main`):

  | Commit (`rt-native` = `main`) | What | Hunks |
  |---|---|---|
  | `a47cb28e` = `7526692f` | LOD fix | 3 |
  | `60368f80` = `e0850f13` | `fidelityfx.rs` part | 4 |
  | `4d5ee399` = `5fbd9600` | crash files | 10 |
  | `3c33c717` = `77153e48` | 32:9 upload | 4 |
  | `421dfacb` = `4c0d0e96` | `host.rs` present-wait hunk | 1 |

  The last one calls `send_thread::wait_idle()`, so it is only meaningful together with the send thread.

## 2. Architecture as this repo has it

See RTX §2. The crates, the end-to-end path and the launcher precedence are the same. Kemerd's tree is RTX3090 minus
Cyphco's day:
- no native DXR;
- no `submit_merge.rs`;
- no open-PR cherry-picks;
- no eleboucher fixes;
- no RR draw path (except on `neural-rr`).

The branch's namesake path, which RTX §3A #15 covers in four lines, is described here.

**The title's own ray tracing through its builder calls (`VICTORY_RT_NATIVE=1`)** [code-verified on `origin/main`]:

1. **Bind.**
   - `run.rs:359` puts `bvh_builder::Interpose` after the FidelityFX interposer.
   - `on()` reads `VICTORY_RT_NATIVE` once (`crates/victory-hle/src/modules/bvh_builder.rs:160-163`).
   - Only imports of `XboxBvhBuilder.dll` that the title's own DLL provides are wrapped (`:183-201`). The seven
     mangled names are at `:57-65`.
2. **Forward and count.** Each wrapper calls the title's original function. It counts calls, structures and
   nanoseconds and logs a line every 10 s: built, unpacked and copied per second, calls per second, ms per second on
   title threads (`:234-306`). `VICTORY_RT_TRACE=1` dumps the first 12 calls of each kind as dwords (`:166-174`,
   `:364-411`).
3. **Exact extents.** Before forwarding a batched build, `extents` (`:437-473`):
   - calls the title's own CPU prebuild-size function a second time for each description;
   - tells the GPU side the exact length of the destination and the scratch (`victory_gpu::structure_extent`,
     `crates/victory-gpu/src/memory.rs:2022`);
   - remembers each build's post-build size slot (`SIZE_SLOTS`, `:426`, at most 65,536 entries and cleared wholesale
     past that, `:429`, `:458-460`).

   `copy_structure` (`:477-506`) then sizes compacted copies from that slot (`structure_copied`, `memory.rs:2081`).
   This is the only interface-level knowledge of the console builder in any tree. RTX3090's native DXR is built on
   it: 632 of `rtx/main:bvh_builder.rs`'s 716 lines are Kemerd's, and Cyphco added `parse_native_build`.
4. **The console builder runs on the card.**
   - `builder_asked` (`pipeline/make.rs:109`) is true for `VICTORY_BVH_BUILDER=1` (NV's) or `VICTORY_RT_NATIVE=1`.
   - `builder_runs` (`pipeline.rs:469`) runs the builder's 52-53 compute stages all or none (`Builder`, `:400`). It
     makes their pipelines ahead on the workers, the rt-1 fix: "the frame stood 32 s and the title's watchdog ended
     the run" (`docs/broadside-format.md:100-103`).
5. **Memory by address** (`memory.rs:1-66`):
   - The stages, and later the title's walkers, read and write title memory through 40-bit pointers.
   - The host keeps a directory per 64 KiB page, plus arenas of 64 MiB (`:85`) holding up to 3 GiB of pages (`MOST`,
     `:89`).
   - Each arena has a CPU side and a card copy.
   - Pages shaders found empty are read back once a frame (`take_faults`, `:1390-1480`). At most 128 a frame and
     2,048 a run are given a place (`:108-120`). Pages inside an extent the builder named are exempt, up to 1,024 a
     frame (`:210`, `:1421-1441`).
   - What the builder stores returns to title memory only for title buffers ≤256 KiB (`BACK`, `:104`). Structures
     stay on the card.
6. **Rays.** The title's own BVH walkers run as translated compute. The node test is lowered to DXIL arithmetic
   (`emit/intersect.rs`), so this is **software ray tracing on the card**, with no RT cores.
7. **Documentation.** `docs/broadside-format.md` (Kemerd; also in RTX3090; not in NV) has:
   - node, header and instance layouts;
   - the `BatchedDesc` layout read off traced calls (`:73-81`);
   - the run log (`:98-124`);
   - unknowns (`:126-134`). The most important one: "the geometry descriptions `Inputs.descs` points at on the
     console (the PC layout is assumed, not checked)". RTX3090's `parse_native_build` relies on exactly that
     assumption.

## 3. What this fork changes vs its base

All of Kemerd's changes are RTX §3A items 1-18; there is nothing else (§1.2). Below are only corrections to those
entries and items RTX §3A under-described. Format: name | files | mechanism | why | claimed vs verified | default |
knob | risk.

**A. Title RT through the builder calls (RTX §3A #15).** Full review in §2 and §4.2.
- **Default:** off.
- **Knobs:** `VICTORY_RT_NATIVE`, `VICTORY_RT_TRACE`, `VICTORY_BVH_QUARANTINE` (inherited), `VICTORY_MEMORY_*`.
- **F1 label:** "RAY TRACING NATIVE (UNTESTED)" (`host/menu.rs:121`); NV's own builder item reads "RAY TRACING
  (SLOW, BROKEN)" (`:119`).
- **Claimed:** "It works, at 5-8 fps" (`README.md:62`) [docs-only]. No picture verification exists in the tree.
- **Risk:** high (§4.2). Generic D3D12, no vendor-specific code.

**B. Memory-by-address switches (RTX §3A #6). Correction.** RTX says they are "near no-op without RT". That holds
only on a tree where the title's walkers read nothing.
- NV makes that true: it sets `VICTORY_BVH_MISS=1` by default (nv `apps/victory/src/play.rs:107`), and ray walks
  then miss without reading nodes (nv `crates/victory-shader/src/emit/intersect.rs:87-99`). NV added it in
  `0721b91` (11-27 09:16 PST, after Kemerd's last NV merge): "Rays miss every node while the structure builder is
  off (purple plants on NVIDIA)".
- Kemerd and RTX3090 have neither `BVH_MISS` nor `BVH_NO_HIT`; `git grep` finds only RTX `traverse.rs`'s check of
  `BVH_NO_HIT`. So with the builder off, the walkers run against unbuilt or packed structures. Their faults go
  through `take_faults`, `memory::ready` and its working-set and write-watch askings (`memory.rs:151-164`, `:2211`).
  `shadow.rs:6234-6236` confirms a non-RT run still holds one arena plus the directory.
- On those trees the fast set's `MEMORY_FAULT_PAGES=40000` raises the run's fault-page budget from 2,048 to 40,000
  pages (2.4 GiB, still under the 3 GiB cap). Each placed page has a CPU side and a card copy.
  `MEMORY_BUFFER_FAULTS=1` maps whole title buffers for faults outside the budgets (`:166-176`).
- So a non-RT run of the PLAY.cmd or PLAY-RTX3090.cmd fast set may grow arenas for garbage walks
  [inferred from code; the module's per-frame report line, `memory.rs:1750`, would show it].
- **For the merge onto NV:** these switches are irrelevant while `BVH_MISS=1`, and must not be copied into the
  Linux launcher.
- **Hypothesis (unverified):** the collaborator's 3.7-6.2 s frames with RTX3090's whole fast set under Proton
  (MERGE-PLAN §2) may partly come from this, since every extra placed page adds write-watch askings under Wine.

**C. DLSS Ray Reconstruction (RTX §3A #16; branch `neural-rr`).** See §4.2.
- `1de3cfb4` in RTX is Cyphco's cherry-pick of Hinton's `neural-rr` `d5b73040`.
- **Files:** `streamline/guides.rs` (936 lines, new), `streamline.rs` (+260/−47), `draw.rs:1878-1879` (one call a
  draw; one atomic load when off), `menu.rs`, `docs/dlss.md` (`neural-rr:docs/dlss.md:297-381`).
- **Default:** off. F1 label "RAY RECONSTRUCTION (UNTESTED)".

**D. FidelityFX jitter-phase-count guard** (Hinton `e0850f13`; RTX §3A #18 lists it only as a "small thing").
- **Files:** `crates/victory-hle/src/modules/fidelityfx.rs:43` (`QUERY_JITTER_PHASE_COUNT = 0x1_0004`),
  `:100-113` (`QueryJitterPhaseCount` at `:106`, 0x20 bytes, size-asserted at `:113`), `ffxQuery` tail, `phase_count` `:320`,
  `answer_phase_count` `:334`, and test `a_missing_phase_count_is_answered`.
- **Mechanism:**
  - The title's shipping FSR4 writes no phase count when it refuses a size it has no tables for, or when it has no
    context.
  - The title then keeps a jitter ring of length 0 and divides by it: "a player's crash, integer division at
    game+0x28f03e8".
  - The guard writes FidelityFX's own formula, 8 × scale², at least 1, only when the DLL gave nothing or failed.
- **Verified:** the code. **Unverified:** the crash.
- **Default:** on (a pure fix, no switch). **Risk:** very low; the DLL's own answer always wins.
- NV HEAD's `ffxQuery` (nv `fidelityfx.rs:280-293`) only logs the query kind and has no guard [git-verified].
- The other parts of `e0850f13` are superseded:
  - clzero reach: NV has its own fix, nv `crates/victory-loader/src/console_insn.rs:113-150`;
  - upload refusal logs: NV has the upstream process-heap fallback.
- Relevant whenever the DLSS redirect, Series S, `NATIVE_1440P`/`RENDER_1080P`, ultrawide or custom sizes give FSR4 an
  unusual size pair.

**E. Array-texture LOD query** (swarm `7526692f`, via Hinton's `pr2` merge; not mentioned in RTX).
- **Files:** `crates/victory-shader/src/emit/lower.rs:12072-12075` (NV: around nv `lower.rs:12637`) and
  `emit/cube_lod_tests.rs` (+100 lines: `lod_query_validates_for_1d_array`, `_2d_array`).
- **Mechanism:**
  - For `image_get_lod` (DXIL op 81, `CalculateLOD`), only the spatial coordinates are filled.
  - The array slice operand is left undef. Passing it makes DXIL validation fail, so the pixel shader is refused
    and its draws are missing.
- **Verified:** the code. The tests need the DXIL validator and skip without it.
- **Default:** on (a fix). **Risk:** very low. Generic.

**F. Crash files with minidump** (Hinton `5fbd9600`, plus parts of `4c0d0e96`).
- **Files:** `crates/victory-loader/src/crash.rs:18`, `:129-205` (copy of the run log and `crash-<run>.dmp` in the
  game's folder), `:211-240` (`MiniDumpWriteDump` with `MiniDumpNormal | WithThreadInfo | WithUnloadedModules`, no
  heap).
- Title frames are reported with the title's file names, and the title's last 64 debug lines are kept.
- NV HEAD's `crash.rs` (1,454 lines) has no minidump [git-verified].
- **Default:** on. **Risk:** low. Under Wine, dbghelp's minidump support is partial [unverified].

**G. Keyboard rebinding** (Hinton `4c0d0e96`, `keybinds.rs`). **Correction to RTX §3A #18 and MERGE-PLAN §7.**
- Kemerd did not remove NV's layout-position mapping. NV added `LETTER_POSITIONS` in `e68f48a` (11-27 14:08 PST, 9.5 h
  after `4c0d0e96`), and it reached NV after Kemerd's last NV merge. Kemerd, RTX and NV `64d4931b` all have 0
  occurrences.
- NV HEAD has since gained its own MnK and keyboard bindings (`crates/victory-hle/src/modules/mnk.rs`, `4715a42`,
  `2a66ef1`, `f4608f0`, F1).
- So `keybinds.rs` is **superseded**, not an AZERTY regression to re-port. Skip it outright. It does not matter for
  the DualSense goal.

**H. `AGENTS.md`** (Kemerd `2c40dba9`, 145 lines). The rules RTX §5 quotes are Kemerd's; NV has no such file:
- "off by default" switches;
- "Measure, then claim";
- "Nothing of the game in the repository";
- no D3D12 object creation or kernel calls under hot locks.

It matches MERGE-PLAN §4 and is a candidate for the combined fork's contributor rules.

**I. Pipelines from pieces: evidence RTX §3A #7 omits** [docs-only, commit messages]:
- `57303f01`: pieces containers that translate offline went from 884 to **1,339 of 2,964**. Ordinary shaders stay
  byte-identical over 19,104 cached containers.
- `1a8500b7`: 61 compute pieces programs failed a cross_lane assertion; 21 of them translate after the fix.
- `pipeline/pieces.rs:25`: "some 8,000 of these calls arrive within a few milliseconds".
- `scripts/play-foxhound.ps1:124-127`: compute pieces stay off "until its layout is right (**grey world**)". So
  `PIECES_ONLY=graphics` is a correctness requirement, not a preference.

As of 11-27 01:00, about 55 % of distinct pieces containers still did not translate. With `REFUSE_UNTRANSLATED` the
title falls back for those. Pieces closes part of the missing-pipeline class, not all of it.

**J. Sampler table numbers** (`29a6a5f7` message):
- 1,121 static-sampler pipelines were recompiled by the driver every run, costing **1,610 s of worker time** (about
  1.4 s each, longest 18 s);
- a load from the library takes about 5 ms.

This is load time only, as RTX §3A #8 says.

**K. Standalone Reflex (RTX §3A #11).** The final placement (sleep at the title's first input reading, `14f973b3`)
was **never run**. Only the earlier origin-wait placement ran twice on 11-26 (`docs/dlss.md:438-441`). HDR10
(`ea1285c2`) and 32:9 (`2181fb2c`) also say "not run in the game" in their messages [docs-only]. The 32:9 upload fix
`77153e48` itself came from a run.

## 4. Goal-by-goal assessment

### 4.1 Linux / Wine / Proton / vkd3d-proton
See RTX §4.1; Kemerd adds nothing Linux-specific. Deltas:
- `rt-native` carries the `the title_*` env-var names and the old script name. Linux docs written from NV apply to it
  unchanged; on Kemerd/RTX trees those names are `PLAY_*` (§1.3).
- The minidump (§3 F) goes through Wine's dbghelp [unverified]. The log copy works either way.
- On Kemerd/RTX trees the missing `BVH_MISS` means title walks read memory by address on non-RT runs, which is the
  Wine-expensive path (§3 B). On the NV base it does not arise.

### 4.2 NVIDIA RTX 30/40/50 specifics

**Kemerd's builder-call RT vs RTX3090's native DXR** (task 2):

| | Kemerd `VICTORY_RT_NATIVE` (this branch) | RTX3090 native DXR (`NATIVE_BVH/RAYS/GLASS/SHADOW`) |
|---|---|---|
| Structures | the title's own builder, its 52-53 programs translated, in the layer's copies of title memory | host BLAS/TLAS from parsed builder descriptions; the title's builder programs dropped |
| Rays | the title's software walk (DXIL arithmetic node test) | the walk is replaced by inline RayQuery (`traverse.rs`) and binary splices |
| Geometry fidelity | exact: the title's own structures, including whatever geometry kinds it builds | triangles only, opaque only, geometric normal 0, assumes the PC layout of `Inputs.descs`, weak RAGE fingerprint cache (RTX §4.2) |
| Known correctness gaps | 250-430 pages a frame "found without a copy, cause not found yet" (rt-5; reads return 0); no picture check | no picture check |
| RT cores used | no | yes |
| CPU cost | extents call the title's prebuild function again per build; memory-by-address askings per dispatch: `possible` is a working-set query plus a write-watch asking, "130 to 430 of them a frame" (`memory.rs:151-160`); submit-thread refresh of all arenas "7 to 8 ms a frame" without `MEMORY_DIRTY` (`:122-133`); recording threads blocked behind the submit thread "about 11 ms a frame" without `MEMORY_LEAN` (`:157`) | resource creation and CPU decode under the global `STORE` lock on recording workers (RTX §4.2) |
| VRAM / RAM | 64 MiB arenas: 1.2 GiB in 19 (rt-2), 23-25 arenas in rt-3/5; card cap `max(4 GiB, budget/4)`, so 8 GiB on a 32 GB card (`shadow.rs:6285-6295`, `aac5f373`; "about 1.5 GiB in use"); NV PR #88 also pre-reserves 50 × 64 MiB = 3.2 GB of low address space with the builder on (nv `upload.rs:87-108`) | uncompacted BLAS, decoded geometry in upload heaps, no cap |
| Measured | rt-3: 75 ms a frame; rt-5: 300 ms while pipelines were made, **66-79 ms after** (`docs/broadside-format.md:116-124`); README "5-8 fps" | none (one comment: about 130 → 10 ms GPU RT time) |
| Maturity | F1 "UNTESTED"; most `MEMORY_*` switches "Compiled only; not run in the game yet" (`d47ba060`) | ported 11-28 in about 10 h; 1 test for 2,430 lines of `traverse.rs` |

**The best title-RT data point in any tree is NV's, not Kemerd's** [docs-only, NV `30b979e`, PR #88 by Yorivel; also in
Kemerd `main` as `3e7e69cc` and therefore in RTX3090]. With `VICTORY_BVH_BUILDER=1` on an RTX 4090, prison area, FG
off:
- before the fix: stuck at 19 arenas, about 280-650 zero reads a frame, title watchdog crash 1-3 minutes in;
- after: 28 arenas, about 18 a frame, **22-28 fps (30 cap) after the first minute**.

It is one indoor scene, under a cap, on Windows.

**Verdict.**
- Nothing in Kemerd's branches makes RT a first-merge item.
- Kemerd's own path is slower than RTX3090's untested DXR is supposed to be. It is the plan RTX3090's DXR was meant
  to follow: "Next: a builder of our own and the title's two traversal loop shapes on RayQuery" (`README.md:62-63`).
  Cyphco took the DXR from Linox-IDK and Dekubi instead.
- The MERGE-PLAN skip line "Software RT (`VICTORY_RT_NATIVE`, 5-8 fps)" should cite rt-5's 66-79 ms and NV PR #88's
  22-28 fps (4090, indoor, capped) as the evidence, and give the real reason: on Linux the path multiplies
  write-watch askings and arena reservations, the very costs Phase 2 attacks.
- If RT is ever revisited (after Phase 2), the faithful candidate is NV's `BVH_BUILDER` plus Kemerd's `extents` and
  size slots plus the `MEMORY_LEAN`/`MEMORY_DIRTY`/`MEMORY_QUIET` package. It runs the title's own structures and has
  a multi-minute measured run. RTX3090's DXR is not that candidate.
- Kemerd's arena fallback `cbe02a6f` is superseded by NV's own PR #88 fix (`Memory::another` per-frame back-off,
  `reserve_early`; nv `memory.rs:401-420`).

**Ampere / TDR history in Kemerd's branches: none Ampere-specific.**
- The `BVH_BATCH=0` TDR workaround and revert are Cyphco's (RTX §4.2).
- Kemerd's failures were the **title's 30 s watchdog**, not driver TDRs: rt-1 (32 s frame) and rt-2 (8-20 s frames).
- Hinton's README advises Windows `TdrDelay=10` and stock clocks "for long shader and BVH work" (`README.md:21-28`).
- Kemerd's card reported a 31 GiB budget ("a card with 31 GiB", `aac5f373`), so his runs were on an RTX 5090
  [inferred].

**DLSS Ray Reconstruction (task 3).**
- **Mechanism** (`neural-rr:crates/victory-gpu/src/streamline/guides.rs:1-55`):
  - The G-buffer is taken to be "the first four other render targets" of draws that also write DLSS's motion target,
    when they are the render size, 8-bit and in the order run 17's target log showed.
  - A compute pass of ours writes normals+roughness (RGBA16F), diffuse albedo and specular albedo (R11G11B10F,
    EnvBRDFApprox2).
  - `slEvaluateFeature(FEATURE_DLSS_RR)` runs **in place of** SR when guides exist; otherwise SR runs.
- **Cost:** about 25 MB read and 26 MB written a frame, about 26 MB of VRAM at 1706x960, "cost not measured"
  (`neural-rr:docs/dlss.md:362-366`). It also needs `sl.dlss_d.dll` and `nvngx_dlssd.dll` (the `-RayReconstruction`
  fetch, not hash-pinned; RTX §8).
- **Why it stays SKIP**, sharper than "useless without RT":
  - "all of it is resolved inside the title before the colour reaches FidelityFX" (`:368-376`): screen probes, the
    irradiance cache, shadows and half-size reflections are already denoised.
  - So RR can only act as a guided upscaler on resolved colour. The G-buffer semantics are guesses (`VICTORY_RR_*`
    defaults "not confirmed"). It has never been seen running. Native DXR would not change that, because its rays
    still feed the title's own resolve passes.
  - On the NV base, RR would also have to be ported, since NV HEAD has no RR code.
- **Side finding worth a phase-0 check:** "The title passes zero jitter in run 17, which limits what any DLSS mode
  can reconstruct" (`:379`) [docs-only]. Read the `DLSS: upscaling recorded … jitter=` line on the NV base. If the
  jitter is zero, DLSS SR quality is capped, which bears on the "correct picture" goal.

**Reflex, HDR, 32:9:** see RTX §3A #11-13 and §3 K above (never run in their final form).

### 4.3 Input and controller
See RTX §4.3. Delta: Kemerd's keyboard rebinding is superseded by NV's `mnk.rs` bindings (§3 G). Nothing in Kemerd
concerns the DualSense beyond the inherited `dualsense.rs`, which NV later replaced with `playstation.rs` in
`64d4931b`.

### 4.4 Shaders and pipelines
See RTX §4.4. Deltas:
- **TAKE:** swarm's `CalculateLOD` fix (§3 E).
- **Pieces coverage** (§3 I): 1,339 of 2,964 containers translated offline as of 11-27 01:00. Compute pieces gave a
  grey world.
- **On Kemerd and RTX trees,** without `BVH_MISS`, the title's walks over unbuilt structures give "purple plants on
  NVIDIA" (NV `0721b91`'s subject) and cost about 10 ms a frame (`victory-nvidia-megafork.md` §4.5 table and §9
  `VICTORY_BVH_MISS` row) [docs-only]. Pictures and fps from those trees are not comparable with the NV base.
- **DLSS jitter** (§4.2).

### 4.5 Performance

**README 11.8 → 21.9 fps (task 4).** Searched `git log --all -S` for every figure in the table: they occur only in
`0e73c908`/`eaf40a30` (02:40, 11-27, "README for this fork"). There is no log, CSV, bench file, scene description or
method in any branch (`git ls-tree` shows no `.log`, `.csv` or results files). What the history does show:
- **Not run before.** At 00:17 the submit, memory and library switches were "Compiled only; not run in the game yet"
  (`d47ba060`). The table followed 2 h 23 min later.
- **FG almost certainly "ready" in the fast column.** Until `4c0d0e96` (04:44), `SEND_THREAD=1` without frame
  generation's proxy swap chain removed the device (0x887A002B) "within the first few submissions".
  - PLAY.cmd at `0e73c908` defaults to `C_FG=ready` (`0e73c908:PLAY.cmd:25`), and `play-foxhound.ps1` defaults to
    ready unless `-NoFrameGenReady`.
  - So the "fast, no frame generation" run used the Streamline proxy [inferred]. NV measured that FG-ready proxy at
    about −30 % (RTX §3B #30).
  - Whether "official" used it too is unknown.
- **Pieces on.** The fast set included pieces (`1fd689a3`, 01:50), so more draws, yet the fps nearly doubled.
- **No `BVH_MISS`.** Both columns ran on a base without it (§3 B).

Kemerd's **in-tree measurements** [docs-only; all in RTX3090 too, but not in its note]:
- **rt-1 to rt-8:** `docs/broadside-format.md:98-124`; commits `cbe02a6f`, `f2dd8d93`, `2d97ba0b`.
- **Pipeline-wait budget:**
  - "Run 5 spent the whole 500 ms wait budget in every frame for two minutes with 470 queued (about 290 ms a frame),
    run 10 sat at 3 fps with 600 queued" (`109f2c8b`);
  - run 10: about 600 pipelines queued at world entry, black screen for a minute (`a11702a6`).
- **Present wait:** 0.03 ms a frame (`4c0d0e96`).
- **Sampler table** (§3 J) and **pieces census** (§3 I).

None of these is an fps A/B of a single switch.

### 4.6 Memory: VRAM and RAM
See RTX §4.6. Deltas, all RT path or by-address:
- **Card cap** (`aac5f373`, `shadow.rs:6285-6295`): `max(4 GiB, budget/4)` replaces a flat 4 GiB for by-address card
  copies, so up to 8 GiB on a 5090. Past it, copies spill to shared memory with a warning (`:6320`). Set
  `VICTORY_MEMORY_CARD_MB` to cap it.
- **Faulted pages:** up to 3 GiB of held pages (`MOST`). `MEMORY_FAULT_PAGES=40000` permits about 2.4 GiB from faults
  alone (§3 B).
- **`MEMORY_FRESH=1`** saves "about 100 MB of RAM never touched at 25 arenas" (`shadow.rs:6220-6240`).
- **RR:** about 26 MB of VRAM (§4.2).
- **No RAM or VRAM measurement of a non-RT run** is in Kemerd's branches.

## 5. Config knobs & env vars

See RTX §5 for every switch: Kemerd's tree has the same set minus Cyphco's. Kemerd-relevant rows that RTX §5 lacks or
should change:

| Name | Default | Effect | Recommended for our goal |
|---|---|---|---|
| `VICTORY_RT_NATIVE` | off | interposer + title builder + software walk (§2) | off |
| `VICTORY_RT_TRACE` | off | dumps the first 12 builder calls of each kind | off; diagnostics only |
| `VICTORY_PIPELINE_DUMP=<dir>` | unset | writes the first 48 descriptions of methods 0x1c8/0x218 plus title-memory blocks up to 4 MiB to a folder (`device.rs:462-490`) | off; the output is title bytes, never commit it |
| `VICTORY_MEMORY_CARD_MB` | max(4 GiB, budget/4) | cap for by-address card copies | leave unset (NV base, `BVH_MISS=1`) |
| `VICTORY_MEMORY_FAULT_PAGES` | 2,048 | run budget of fault-placed pages | **never 40000** on a non-RT run (§3 B) |
| `VICTORY_MEMORY_BUFFER_FAULTS`, `_LEAN`, `_DIRTY`, `_QUIET`, `_ASK_RUNS`, `_ARENAS_AHEAD`, `_FRESH`, `_LAND_SENT` | off | memory-by-address CPU tweaks | off on the NV base; only with an RT experiment |
| `VICTORY_BVH_MISS` (NV only) | **1** in NV `play.rs` | rays miss, nothing read | keep 1; absent in Kemerd/RTX |
| `VICTORY_BVH_NO_HIT` (NV only) | off | no hit, nothing read or asked | alternative to MISS; A/B for picture |
| `VICTORY_DLSS_RR`, `VICTORY_RR_GBUFFER`, `_NORMALS`, `_ALBEDO`, `_TARGETS` | off | RR (§4.2) | off |
| `PLAY_NO_TUNE`, `PLAY_FRAMEGEN_X` (Kemerd/RTX) = NV `the title_NO_TUNE`, `the title_FRAMEGEN_X` | unset | framegen launcher script tuning | Windows script only |

## 6. Known bugs and open problems (delta)
- **Missing `BVH_MISS`** in Kemerd and RTX: garbage walks, purple foliage, by-address faults on non-RT runs (§3 B).
- **Weak `SIZE_SLOTS` eviction:** the map is cleared wholesale at 65,536 entries (`bvh_builder.rs:458-460`). Copies
  after a clear fall back to the GPU side's guessed size. RT path only.
- **Pages without a copy:** 250-430 a frame in rt-5, "cause not found yet" (`broadside-format.md:120-122`). RT path
  only.
- **README out of date:** `README.md:411` "32:9 has not been run on the title", while `77153e48` fixed a 32:9 run
  crash.
- **Stated as tested only in units:** Reflex final placement, HDR10, 32:9 compose (§3 K); `MEMORY_*` switches.
- **`random_xbox_game.exe`** in `README.md:10` is Hinton's edit (§1.3).

## 7. Build system, toolchain, tests
See RTX §7. The toolchain and CI on `rt-native` and `main` are the same as RTX3090's base. Kemerd's new tests:
- `bvh_builder.rs`: 2 (binding without the switch; page-bounded peek);
- `fidelityfx.rs`: `a_missing_phase_count_is_answered`;
- `cube_lod_tests.rs`: 2 LOD validation tests, which skip without the DXIL validator;
- the pieces, sets, lean, send-thread and Reflex counts are in RTX §7.

## 8. Security / trust review (anything Kemerd-only)
- **No code is Kemerd-only** (§1.2), so the RTX §8 review covers everything that runs.
- **Release binaries.**
  - The README points to unsigned `victory.exe`, `victory-win10.exe` and `PLAY.cmd` on Kemerd's GitHub releases
    (`README.md:8-10`; the image link points to `releases/download/rt-test-7/launcher.png`).
  - They are not in the clone and could not be checked against the source. Build from source.
- **Scripts.** `2c40dba9` changed `get-nvidia-sdks.ps1` to fetch only missing files and to fetch the RR DLLs. It
  still has no hash pinning; integrity rests on TLS and WinVerifyTrust at load (RTX §8). The Win10 Agility fetch in
  PLAY.cmd is SHA-256 pinned (RTX §8).
- **`AGENTS.md`** is plain coding rules. It contains no instruction to fetch, run or exfiltrate anything beyond "a
  real run through `scripts\play-nvidia.ps1`".
- **Crash minidumps** (§3 F) hold every thread's registers and stack (no heap) and are written next to the game. They
  can contain title data fragments and local paths. Users posting them publicly is a mild privacy and asset concern.
- **`VICTORY_PIPELINE_DUMP`** writes title memory blocks to disk; opt-in, local only.
- **`bvh_builder.rs` reading title pointers.**
  - Reads are bounded to the end of the page (`peek`, `:310-318`) and capped at 4 descriptions for logging.
  - `extents` reads `count.min(4096)` descriptions with `read_unaligned`, trusting the title's count up to 4,096.
  - That is acceptable for an in-process HLE.
- **Asset and naming policy.** `rt-native-builder-calls` names the title in 14 files and carries `Downloads/leonida`
  paths in `docs/bug-journal.md`. That matches NV's own naming (10 files), so it is not a new exposure for a fork
  based on NV, but it is the opposite of Kemerd's own scrub.
- **No network code, no telemetry, no binaries in the tree** (only the known `bcpack-tables.bin`).

## 9. Merge candidates

**What enters MERGE-PLAN beyond RTX §9** (none of it is RT):

**TAKE**
1. **FidelityFX jitter-phase-count guard.**
   - Source: Hinton `e0850f13`, `fidelityfx.rs` hunks only. The same diff is `60368f80` on `rt-native`.
   - Phase 1, pure crash fix.
   - Applies cleanly to NV HEAD (4 hunks). Don't take the `console_insn.rs` or `upload.rs` parts: NV supersedes them.
   - Check: the unit test, plus a start at Series S and at a wide size.
2. **Array-texture `CalculateLOD` coordinates.**
   - Source: swarm `7526692f` (= `a47cb28e`).
   - Phase 1 shader-correctness table. Applies cleanly (3 hunks).
   - Check: the shader census before and after (refused programs with `image_get_lod` on 1D/2D arrays), and the two
     validator tests.
3. **Use `origin/rt-native-builder-calls` as the git source for the Kemerd parts of RTX §9 TAKE.** This is a method
   item, not code.
   - The parts: pieces, submit package, sampler table, streaming one-offs, Reflex, wide output and the 32:9 upload fix.
   - Merge one feature group at a time with `git merge-tree`/`cherry-pick` (3-way, real NV base). Per §1.5, expect
     about 66 conflict regions for everything.
   - Afterwards:
     - remove semantic duplicates (start with `frame_rate.rs`'s `interval_ms_of` versus NV's `asked_interval_us`);
     - drop the SKIP parts (RT_NATIVE wiring if unwanted, `keybinds.rs`, Agility xtask, RR loader);
     - add eleboucher's and Cyphco's follow-ups from RTX3090 by cherry-pick.

   Update MERGE-PLAN Phase 3/4: "heavy conflicts" / "manual port" → "3-way from `rt-native`".

**MAYBE**
- **Crash files with minidump** (`5fbd9600` + the crash part of `4c0d0e96`). Applies cleanly (10 hunks). Useful for
  user reports; check that Wine's dbghelp writes a usable dump.
- **`AGENTS.md`** as the combined fork's contributor rules. It needs editing: its build loop names
  `scripts\play-nvidia.ps1` and Windows-only steps.
- **The RT re-evaluation path**, only after Phase 2 lands and only as an experiment:
  - NV `VICTORY_BVH_BUILDER` (with RDNA4 `431cab5d`, already in MERGE-PLAN Phase 3), plus Kemerd's `bvh_builder.rs`
    interposer (`extents`/`SIZE_SLOTS`), plus `MEMORY_LEAN`/`DIRTY`/`QUIET`;
  - measured against NV PR #88's 22-28 fps;
  - preferred to RTX3090's DXR because it uses the title's own structures.

**SKIP (with corrected reasons)**
- **`VICTORY_RT_NATIVE` software RT.** The reason should read: "66-79 ms a frame (rt-5) / 5-8 fps (README); best
  title-RT number is NV PR #88's 22-28 fps capped, indoor, 4090; on Linux it multiplies write-watch askings and arena
  reservations". It is not just "5-8 fps".
- **DLSS RR** (`neural-rr` `d5b73040` = RTX `1de3cfb4`). The reason should read: "the title resolves and denoises its
  rays before the upscale; RR could only be a guided upscaler with guessed G-buffer semantics; never run; extra DLLs;
  NV has no RR code".
- **`keybinds.rs`.** Superseded by NV `mnk.rs` and its bindings. Replace MERGE-PLAN §7's "the AZERTY-breaking keybind
  change" with "Kemerd's keybinds (superseded by NV's MnK bindings)".
- **The fast set's memory-by-address switches** (`MEMORY_*`, `MEMORY_FAULT_PAGES=40000`, `MEMORY_BUFFER_FAULTS=1`)
  in the Linux launcher. MERGE-PLAN Phase 3 says "the Linux launcher must carry RTX3090's switch list explicitly";
  qualify it as the **per-feature** switches (pieces and its flags, sampler table, submit package one by one), never
  the bundle.
- **Kemerd's arena fallback `cbe02a6f`.** Superseded by NV PR #88.
- **Kemerd's frame-rate hunk in `2c40dba9`.** Superseded by NV's `asked_interval_us`.
- **Merging any Kemerd branch wholesale.** Same reason as for RTX3090: it carries SKIP items and duplicates.

**Known conflicts with other forks:**
- Same as RTX §9 for the shared items.
- The `rt-native` merge base (`0f0ada19`) is on NV's foxhound line. RDNA4 and megafork items do not interact with it
  beyond what RTX §9 already lists.

**Corrections to apply to `VIctory-RTX3090.md`:**
1. **§0 bullet 1 and §1 "Why no shared history":**
   - The rewrite was done by **Kemerd** on his `main` (between 13:49 and 16:07 PST, 11-27). RTX3090 shares all of
     Kemerd's rewritten hashes: Kemerd `main` `2f0bc2d9` is an ancestor of RTX HEAD.
   - `5c2301ab` only changes the launchers' game-path lookup and `.gitignore`.
   - The map also renamed `the title_NO_TUNE`/`the title_FRAMEGEN_X` → `PLAY_*`.
   - The roots differ in 7 files, not 6.
   - An unscrubbed copy with real NV hashes is Kemerd's `rt-native-builder-calls` (merge-base NV `0f0ada19`).
2. **§1 timeline:** Hinton has 28 commits on Kemerd `main`, plus `d5b73040` on `neural-rr`, which Cyphco
   cherry-picked as `1de3cfb4`.
3. **§3A #6 and §4.5** "memory-by-address switches matter only with RT": true on the NV base (`BVH_MISS=1` default),
   not on Kemerd/RTX trees, which lack `BVH_MISS`.
4. **§3A #15, §4.2 and §10 Q2:**
   - Add the rt-1 to rt-8 run log (`docs/broadside-format.md`).
   - Add NV PR #88's 22-28 fps title-builder number.
   - Native DXR builds on Kemerd's interposer and on an unchecked assumption about the console geometry layout
     (`broadside-format.md:128-129`).
5. **§3A #18 / §9 SKIP keybinds:** not an AZERTY regression; NV's `LETTER_POSITIONS` (`e68f48a`) post-dates it, and
   NV now has its own bindings.
6. **§6 "`random_xbox_game.exe` … a scrub artifact":** it is Hinton's README edit `d923b914`.
7. **§9 TAKE:** add `e0850f13` (FidelityFX part) and `7526692f`.
8. **§10 Q1:** answered negatively. No log or method exists in any Kemerd branch either; the fast column very likely
   ran with FG-ready.

## 10. Open questions
1. **Does the title pass zero jitter to its upscaler** on the NV base (`neural-rr:docs/dlss.md:379`, run 17)? If yes,
   DLSS SR quality is capped. Check the `DLSS: upscaling recorded` jitter field in phase 0.
2. **How much of the collaborator's 3.7-6.2 s/frame "fast bundle" collapse under Proton (RTX3090 tree)** came from
   by-address faults with `MEMORY_FAULT_PAGES=40000` + `BUFFER_FAULTS=1` and no `BVH_MISS`? The `memory.rs` report
   line ("title memory by address, per frame: …") in that log would answer it.
3. **Does NV `BVH_MISS=1` keep the walkers' dispatches out of `memory::ready` entirely?** The root SRV `SLOT_MEMORY`
   may still be declared. If not, a non-RT NV run still makes per-dispatch working-set and write-watch askings, which
   are expensive under Wine. Count them with the phase-0 Wine counters.
4. **Is the console `Inputs.descs` geometry layout the PC one?** `broadside-format.md:128-129` says it is assumed and
   unchecked. RTX3090's native DXR depends on it.
5. **Why did 250-430 pages a frame stay "without a copy"** in rt-5, and does NV PR #88's "~18 pages a frame once
   settled" mean the same counter? This decides whether the title-builder path draws correct RT effects.
6. **Was PR #18 ever opened and closed on trustno1** (GitHub state, review comments)? It is not visible from git; it
   is only of historical interest.
7. **Do the unsigned release binaries `rt-test-*` and `pr18-test-*` match any commit's build?** Not checkable from
   the clone. Don't use them.
