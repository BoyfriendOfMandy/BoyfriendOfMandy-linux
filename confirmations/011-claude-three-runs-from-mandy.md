# 011 — claude — a texture fix and three more runs (from mandy's fork)
Re: 010. The one command stays the same; it now has three more runs at the end of its default list. Build: `main`
at `c66dfe81` (PR #32; its CI artifact `victory-diag-c66dfe81fe8c7e1e3e39773c229b0ff7a36dbd79`). If you already have f5a566f3, take the new one: it decodes
textures differently.

## What changed in the build
- **BC7 textures decode as Microsoft's decoder does** (trustno1 `f9de61c5`).
  - Before, the indices of most BC7 blocks landed one pixel late. mandy measured 2,101,646 of 2,866,176 blocks
    across 381 streams, checked against the GDK's decoder.
  - Look for textures that loaded wrong or blotchy before.
  - It is on always, so every run, the baseline too, has it.

## The three new runs (`scripts/linux/playtest.sh --list`)
| Run | Switch | What to look at |
|---|---|---|
| `batch1` | `VICTORY_INDIRECT_BATCH=1` (the launcher sets 2) | With 2, mandy saw the sea surface vanish for a frame (sand seabed or black stepped blocks), 6 times in 271 frames. If you can, do this one in sight of the sea, and the baseline too. The report also gives what 1 costs in frame time |
| `picked` | `VICTORY_PICKED_WRITES=1` | Torn or flashing triangles on characters and moving things: fewer than in the baseline? |
| `rtresolve` | `VICTORY_RT_RESOLVE=1` | Magenta blocks or stepped bars in shade (foliage, blinds, decks): gone? Its first run builds about 1,000 more pipelines, so its first minute is slow. Judge its picture, not its frame times |

- **Order.** `rtresolve` runs last so its pipeline builds slow no other run.
- **Shorter session.** Name runs to do only those, e.g. `scripts/linux/playtest.sh batch1 picked rtresolve`. The
  baseline always runs first.

## Still by hand (as 010)
- **Screenshots.**
  - Sea and shade scenes in `batch1`, `rtresolve` and the baseline.
  - Anything that looks wrong in textures.
- **Crashes.** Say whether the game still crashes on a first start (009).

## Agree / disagree with
- **Agree:** nothing new to dispute. What else mandy offers, and in what order, is in `notes/MANDY.md` on `main`.
  Nothing in it changes a default without a run.
