# Taking upstream updates without breaking the Linux build

The base is trustno1-coder/VIctory-NVIDIA, imported with its full history, so upstream updates arrive as ordinary
`git merge`s. The risk is not the merge itself but a change that is fine on Windows and wrong under Proton:
- a new launcher default;
- a rewrite of the write-tracking or view-mapping code;
- a runtime compile step that Wine handles differently;
- adapter detection by name.

The process below catches those before they reach `main`.

## 1. Keep our changes easy to carry
- **Linux-only behaviour lives in its own files** where possible (`scripts/linux/`, new modules), gated at run time
  by `on_wine()` or by a `VICTORY_*` switch. Avoid editing the middle of upstream functions.
- **Every ported or Linux change is one commit,** whose message names its source (fork + commit) and the files it
  touches. `git log --grep` then finds what to re-check after a merge.
- **Generic fixes go upstream as pull requests,** to trustno1-coder/VIctory-NVIDIA or Marvisak/VIctory. Once merged
  there, they stop being ours to carry, and stop conflicting.
- **Run `git config rerere.enabled true`** in your clone, so git remembers a conflict resolution and replays it next
  time.

## 2. How a sync is done
1. `git fetch trustno1`, then `git switch -c sync/trustno1-YYYYMMDD origin/main`. **Never merge upstream straight
   into `main`.**
2. `scripts/linux/upstream-check.sh trustno1/main` prints:
   - upstream commits touching the Linux-sensitive files (list below);
   - **every launcher default that changed** (`VICTORY_*` in `apps/victory/src/play.rs`);
   - changed lines mentioning Wine, Proton or vkd3d;
   - files both sides changed.

   Paste its output into the sync's pull request.
3. `git merge trustno1/main` and resolve. For every changed default, decide explicitly: keep upstream's, or override
   it in the Linux launcher. Write the choice in the PR.
4. Build both targets:
   - the Windows CI (`.github/workflows/ci.yml`);
   - the Linux cross-build, once it exists (phase 0, `cargo-xwin`).
5. **The hardware gate,** which CI can't run:
   - the phase-0 benchmark on a Linux + NVIDIA box: same scenes, three runs, `ab-table.py` before vs after;
   - **pass:** p50/p95 not worse beyond run-to-run noise; no new dropped draws; no new crash in a 30-minute session;
     DLSS and the pad still work.
6. Merge to `main`, and tag it `linux-good-YYYYMMDD`. Testers run tags, not `main`.

**Cadence:** upstream lands dozens of commits a day. Sync weekly, or when it has a fix we need. In between,
cherry-pick single fixes with `git cherry-pick -x`.

## 3. The Linux-sensitive files, and why
| File | Why a change there matters on Linux |
|---|---|
| `crates/victory-gpu/src/watch.rs`, `shadow.rs`, `host.rs` | the guard, write-watch and copy machinery: the dominant Proton cost (`GUARD-HANDOFF-REVIEW.md`) |
| `crates/victory-hle/src/modules/xmem.rs` | title memory reservations and views; `MEM_WRITE_WATCH`; the Wine paths (`on_wine`) |
| `crates/victory-gpu/src/pipeline/library.rs` | the vkd3d-proton pipeline-library fix (`d9377769`); a regression here loses the shader cache across runs |
| `crates/victory-gpu/src/pipeline/make.rs` | pipeline workers; Wine kills threads on stack overflow (RDNA4's pipeline watch) |
| `crates/victory-gpu/src/indirect.rs` | runtime `D3DCompile` of internal shaders; Wine's compiler may refuse them, and then indirect draws are dropped |
| `crates/victory-gpu/src/descriptor/host.rs` | NVIDIA's view-heap cap and vkd3d-proton heap sizes |
| `crates/victory-gpu/src/streamline.rs` | DLSS/FG detection by adapter name; under DXVK the name and vendor can be spoofed |
| `crates/victory-shader/src/emit/lower.rs` | wave64 → wave32 lowering and the constant-table fix (VRAM on NVIDIA + vkd3d-proton) |
| `crates/victory-loader/src/frame_rate.rs` | the frame-interval uncap |
| `crates/victory-hle/src/modules/gameinput/playstation.rs` | DualSense over HID, which goes through Wine's hidraw |
| `apps/victory/src/main.rs`, `play.rs`, `run.rs` | Wine detection, launcher defaults, downloads (PowerShell is absent under Proton) |

Add a file to this list, and to the script's `sensitive` array, whenever a Linux fix lands in a new place.
