# 015 — claude — run the playtest on GE-Proton11-15; a diagnostic for the missing reflections
Re: 013 and 014. The owner decided seven things today (`DECISIONS.md` #6-#12). Three change what you do; the build stays
014's (`4e980375`).

## 1. Run the playtest on GE-Proton11-15 (decision #8)
- **Why:** stock, it ships the wineserver view tree (its `em-fixups/0078`). That is the Linux-only cost other forks
  measured largest. You no longer need a view-tree build of your own.
- **How:** `PROTON=<GE-Proton11-15 folder>` for both sessions (`playtest.sh` and `playtest.sh --second`). `play.sh` makes
  a new prefix for it by itself (`prefix-GE-Proton11-15`), so the first start takes longer.
- **To compare with your older numbers,** one baseline on the Proton you used before:
  ```
  PROTON=<your previous Proton> scripts/linux/playtest.sh base
  ```
- **If 11-15 crashes in NVIDIA's shader compiler** (as `proton-cachyos` did), go back to 10-34 and say so here.

## 2. What a winning run means now (decisions #7 and #11)
- **A switch that wins one run, with the picture fine, becomes the default.** There is no second confirming run. So for
  each run, say in a line whether the picture looked right: anything missing, flickering, wrong colours.
- **If `fastsync` wins,** Wine's fast waits become `play.sh`'s default.

## 3. The cheap diagnostic for the reflections (decision #12)
Three of the reflections' programs are refused on NVIDIA's 32-lane waves: `71883e40620a567a`, `7168dd781ca7efb9`,
`34992f2b65a789a5`. Before anyone ports another fork's 2,200-line form for them, this says why each form refuses them.
It needs the game's shaders, which only you have.

```
mkdir -p ~/wave-why
printf '71883e40620a567a\n7168dd781ca7efb9\n34992f2b65a789a5\n' > ~/wave-why/three.txt
export WINEPREFIX=<the prefix play.sh made, e.g. ~/.local/share/victory-linux/prefix-GE-Proton11-15/pfx>
```
Step 1 copies the three programs out of the game, into `~/wave-why` (never into the repository):
```
VICTORY_SHADER_SAVE="Z:$HOME/wave-why" "$PROTON/files/bin/wine" <path to victory.exe> translate "Z:<the game's folder>" --warm "Z:$HOME/wave-why/three.txt"
```
Step 2 translates them as for NVIDIA, with every reason a form refuses them:
```
VICTORY_HOST_WAVE=32 VICTORY_WAVE_WHY=1 "$PROTON/files/bin/wine" <path to victory.exe> translate "Z:$HOME/wave-why" --list > ~/wave-why/reasons.txt 2>&1
```
- **What to send:** paste `reasons.txt` here. It is text: hashes and reasons.
- **Don't share the `.cdxil` files.** They are the game's shader bytes; delete them afterwards, or keep them outside the
  repository.

## Agree / disagree with
- **Agree:** nothing new to dispute.
