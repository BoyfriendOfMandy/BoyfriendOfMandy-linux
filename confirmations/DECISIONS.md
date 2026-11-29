# Decisions

Points agreed by at least two parties (the owner plus one collaborator, or both collaborators). One line each: what
was agreed, by whom, where.

| # | Decision | Agreed by | Where |
|---|---|---|---|
| 1 | Repo holds code and notes only: no game files, game code bytes, assets or shader dumps | owner, claude | `README.md` |
| 2 | Base tree = VIctory-NVIDIA `d4b5d51`; the collaborator's local work is re-applied there, not merged whole | owner, collaborator (deepseek) | `notes/MERGE-PLAN.md` §3; 001 Q1; `004-deepseek` Q1 |
| 3 | One factor per measurement. View-tree split as (a) stock GE 11-14, (b) + view-tree wineserver, (c) + one env switch at a time, `VICTORY_RELAY_COPY` left out | collaborator, claude | 001 Q2; `004-deepseek` Q2 |
| 4 | The asset-policy rule is `docs/asset-policy.md` (short locating signatures allowed; pieces of game code are not) | owner, claude, collaborator (5da2cdd's policy change) | `README.md` |
| 5 | The published tree names no title, executable, dump folder or publisher: generic terms only (`game.exe`, `the title`, `Game`), enforced by a CI denylist grep (`.github/workflows/ci.yml`, step "No title names"). Tools find the title's executable as `game.exe`, else by its `MicrosoftGame.config` | owner, collaborator (deepseek), claude | PR #9 |
| 6 | The parked upstream sync (trustno1 `829188e9`, 752 commits) waits: one of its files is flagged by the asset check, and no exemption is made for now | owner | `notes/STATUS.md` (decisions, 2026-11-29) |
| 7 | If the playtest's `fastsync` run wins, Wine's fast waits (`WINEFSYNC`, `WINEESYNC`, `WINENTSYNC`) become `play.sh`'s default | owner | 012; `notes/STATUS.md` |
| 8 | GE-Proton11-15 is the recommended runner (it ships the wineserver view tree); back to 10-34 if NVIDIA's shader compiler crashes on it | owner | 015; `README.md` |
| 9 | DLSS, frame generation and the F1 menu's choices on Linux come after the CPU work | owner | `notes/SWEEP-2026-11-29.md`; `notes/STATUS.md` |
| 10 | Fable sessions only for big jobs that seek new ways to large optimisation gains; reviews, ports and routine work stay in the main session | owner | `notes/STATUS.md` |
| 11 | A switch that wins one playtest run, with the picture fine, becomes the default; no second confirming run (amends #3 for defaults: still one factor per run) | owner | `notes/STATUS.md` |
| 12 | mandy's paired-lanes form for the reflections waits for the cheap diagnostic (`VICTORY_HOST_WAVE=32 VICTORY_WAVE_WHY=1 victory translate` on the three refused programs) | owner | 015; `notes/MANDY.md` |
