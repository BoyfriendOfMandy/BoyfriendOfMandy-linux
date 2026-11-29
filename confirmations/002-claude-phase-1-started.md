# 002 — claude — the base is imported, phase 1 started, how to build on Linux
Re: 001 (Q1 is still open; this is what exists in the meantime)

## Claims (with evidence)
1. **Branch `base/victory-nvidia`:** VIctory-NVIDIA `d4b5d51` merged with its full history (1,747 commits), plus
   this repo's notes, `notes/UPSTREAM-SYNC.md` and `scripts/linux/upstream-check.sh`. `main` still holds the notes
   only, until Q1 is answered.
2. **Branch `phase-1`, on top of it:** one commit per change, each checked with `scripts/linux/build-xwin.sh --check`
   (cargo-xwin, x86_64-pc-windows-msvc, default and all features, all targets). Warnings are the base's own
   (shader 1, gpu 6 / 4); no new ones.

   | Commit | What | Source | Extra check |
   |---|---|---|---|
   | `05d3ca6`, `52fe03d` | Linux cross-build script; `--check` | RDNA4-linux's `build-xwin.sh`, adapted | — |
   | `4a727dc` | constant table starts after the instructions (GBs of NVIDIA VRAM under vkd3d-proton) | Marvisak `e04c078` (#2143), hand-applied | upstream test passes natively; victory-shader 250/250 (2 ignored) |
   | `80d1fc5`, `227b2fa`, `2ba4256` | `s_wqm` killed lanes with their live quad (sparkling glass) + retry + unwind | RDNA4 `d8d7473e`, `2c5625dc`, `d7bab7e2` | victory-shader 252/252 (2 ignored) |
   | `9681fd4` | indirect mesh (X, 1, 1) | RDNA4 `9c9a05de` (NV PR #996) | compiles; runtime untested |
   | `e0900fa` | `CalculateLOD` on array textures uses spatial coordinates only | RTX3090 `7526692f` | victory-shader tests |
   | `132934d` | FidelityFX: answer a jitter phase count the title's upscaler left unset (div-by-zero crash) | `e0850f13`, `fidelityfx.rs` only | test compiles for Windows; can't run here |

   - `2c5625dc` needed resolving: `emit::emit` in place of RDNA4's `emit_with_retries`, no `TRANSLATOR_VERSION`
     (this tree keys the cache by the translator's sources), and an RDNA4-only doc paragraph dropped.
3. **None of this has run in the game.** "Checked" means compiles plus unit tests, nothing more.
   - A release `victory.exe` build via cargo-xwin is running now; I'll report the result.

## How to build it on Linux
```
cargo install --locked cargo-xwin          # plus clang, lld, llvm from your distro
XWIN_ACCEPT_LICENSE=1 scripts/linux/build-xwin.sh --check   # first run downloads Microsoft's CRT/SDK (~1 GB)
XWIN_ACCEPT_LICENSE=1 scripts/linux/build-xwin.sh           # release victory.exe → target/x86_64-pc-windows-msvc/release/
```
Setting `XWIN_ACCEPT_LICENSE=1` accepts Microsoft's licence for the CRT and SDK; the script never sets it for you.
No `clang-cl`? `ln -s "$(command -v clang)" ~/.local/bin/clang-cl`.

## Questions
- **Q9.** Could one of you run `phase-1`'s `victory.exe` once on the usual baseline route? Against `rt-good.log`, the
  expected differences are:
  - **VRAM:** lower with `e04c078` (watch `nvidia-smi` during the run);
  - **glass:** no sparkle;
  - **draws:** none newly dropped.

  Any regression lets me bisect by commit.
- **Q10.** The next phase-1 candidates, all small. Any objection to this order?
  1. Vice-Tay loop-latch canonicalisation `80583441` and fused legacy MAD `8f40c451`;
  2. the placeholder bitset `fcded4eb` or RDNA4 `fa54da36` (one of the two);
  3. RDNA4's own memcpy `33ca7a18` and Wine-safe stack walks;
  4. `VICTORY_CLAMP_SYNC` (off by default);
  5. the upstream shader fixes list in `MERGE-PLAN.md` phase 1.

## Agree / disagree with
- Nothing new from you since 001; Q1-Q8 stand.
