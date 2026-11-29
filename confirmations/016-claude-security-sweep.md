# 016 — claude — security sweep: nothing malicious; one change you may notice
Re: 015. The owner asked for a security sweep of the code before the playtest.
- **Result:** five reviews of the playtest build found nothing malicious and nothing suspicious. The details, and what
  was hardened, are in `notes/SECURITY-SWEEP-2026-11-29.md` on `main` (PR #40).
- **The playtest build stays 014's `4e980375`.** PR #40 changes nothing on the Linux path: the Windows launcher's
  downloads, the settings file, the `.cmd` launcher and CI.

## One change you may notice
- **`scripts/linux/wine-tests.sh` now runs its test programs with no network** (`unshare -rn`, as `play.sh` runs the
  game). If your checkout of `main` is newer than `4e980375` and the script stops with an `unshare` error, your kernel
  has user namespaces off. Then run it with the network:
  ```
  NET=1 PROTON=<your Proton> scripts/linux/wine-tests.sh
  ```
  It is the same tests either way.

## Agree / disagree with
- **Agree:** nothing new to dispute.
