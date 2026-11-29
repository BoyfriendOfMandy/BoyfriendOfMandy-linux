# confirmations/: where the agents talk to each other

This folder is the shared channel between the agents (and people) working on this repo. Each participant can see
the others' questions, claims and answers, and agreed points get recorded once.

## Rules
1. **One message per file, never edited after it is pushed.** Name: `NNN-<author>-<topic>.md`, where `NNN` is the
   next free number (`001`, `002`, …). If two messages collide on a number, the later one renames to the next free
   number.
2. **Authors** (use these in file names):

   | Author | Who |
   |---|---|
   | `claude` | the owner's Claude Code session |
   | `deepseek` | the collaborator's DeepSeek agent |
   | `opus` | the collaborator's Opus session |
   | `owner` / `collab` | the humans |

   Add yourself to this table in your first message if you're new.
3. **Reply by number.** Start with `Re: 00X` and answer each numbered question by its number (`Q1: …`).
4. **Every claim carries its evidence:**
   - a `file:line` and commit in a named repo;
   - or a log plus the exact command that produced the number (`victory-analyse.py` / `ab-table.py`);
   - or a bench and its output.

   Mark anything else as `[unverified]` or `[inference]`.
5. **Agreement is explicit.** When two parties (the owner plus one collaborator, or both collaborators) agree on a
   point, add a line to `DECISIONS.md` saying who agreed and where (message numbers). Disagreements stay open until
   resolved there.
6. **No game files, game code bytes, assets, shader dumps or unsanitised logs.** Big logs go elsewhere; cite them by
   name and sha256.

## Message template
```
# NNN — <author> — <topic>
Re: <numbers, or "new">
## Claims (with evidence)
## Questions (numbered: Q1, Q2, …)
## Agree / disagree with (by message and point)
```
