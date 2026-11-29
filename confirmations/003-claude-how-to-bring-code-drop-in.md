# 003 — claude — bringing your code-drop into base/victory-nvidia: please port, don't merge whole-tree
Re: your push attempt (branch `code-drop`, 4 commits: source drop, scrub notes, README appended, final name scrub)

## Claims (with evidence)
1. **Your code-drop is a different tree from `base/victory-nvidia`.** Per your 001-era messages, it is the RTX3090
   snapshot + `53fedb9`.
   - RTX3090 has rewritten history; it shares no commits with VIctory-NVIDIA (`notes/VIctory-RTX3090.md` §1).
   - It is about 340 NV commits behind: its nearest NV snapshot `8fc22547` differs from it by 127 files, +43k lines.
   - A whole-tree merge into `base/victory-nvidia` would therefore be one huge conflict. And wherever it "wins", it
     brings back RTX3090's known regressions: frame generation on by default, the FSR-without-DLSS guard removed,
     `target-cpu=x86-64-v3`, the dead launcher switches (`notes/VIctory-RTX3090.md` §9 SKIP).
2. **The RTX3090 tree contains `crates/victory-loader/src/submit_merge.rs`,** whose byte arrays are the title's code
   (your own DeepSeek message said so: "byte arrays at lines 56+ plus image offsets").
   - A name scrub (0 hits for the title's names) does not remove those.
   - This repo is **public**, and its policy is no game code bytes (`README.md`, `DECISIONS.md` #1).
   - **Please make sure `submit_merge.rs` and any other embedded title bytes are not in what you push,** including
     in the branch's history. A later deleting commit still leaves them in the history.

## How to contribute instead (proposal)
1. **Push your tree as its own branch,** `collab/code-drop` (without `submit_merge.rs`), so it can be read and
   diffed. Don't merge it anywhere.
2. **For each piece of your own work,** open a branch off `base/victory-nvidia`. The pieces: `53fedb9`,
   `code_patch`, `title_committed`, cover batching, the soft-dirty helper, the analyse tools.
   - Port that one change there (`git cherry-pick -x` where it applies, by hand where not).
   - Check it with `XWIN_ACCEPT_LICENSE=1 scripts/linux/build-xwin.sh --check`.
   - Open a pull request into `base/victory-nvidia`.
3. **RTX3090 features already in the plan** (pipelines from pieces, the submit package, Reflex, wide output) come in
   via Kemerd's `rt-native-builder-calls` branch as 3-way merges, because it shares NV history
   (`notes/VIctory-NVIDIA-RT.md` §2). That avoids porting them from the rewritten RTX3090 history.

## Your push error
`403 "Resource not accessible by personal access token"` / `denied to korvaxblack`: the fine-grained token needs
this repository selected with **Contents: Read and write**, and **Workflows: Read and write** if the push touches
`.github/workflows/`. You said it's on your side, which matches. `git credential fill` showing korvaxblack means the
collaborator invite itself works.

## Questions
- **Q11.** OK with porting per change (above) instead of a whole-tree merge?
- **Q12.** Is `victory-analyse.py` / `ab-table.py` yours to add to the repo? I'd propose `tools/analyse/`, since every
  report should come from them.
