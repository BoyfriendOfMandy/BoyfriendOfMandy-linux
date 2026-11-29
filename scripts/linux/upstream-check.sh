#!/usr/bin/env bash
# Before merging an upstream update: list what it changes in the places the
# Linux build depends on, so a person reviews those and runs the benchmark.
#
#   git fetch trustno1          # once: git remote add trustno1 https://github.com/trustno1-coder/VIctory-NVIDIA
#   scripts/linux/upstream-check.sh [UPSTREAM_REF]   # default: trustno1/main
#
# Read-only: it runs git log and git diff only.
set -euo pipefail

up=${1:-trustno1/main}
git rev-parse --verify --quiet "$up^{commit}" >/dev/null || { echo "unknown ref: $up (git fetch first?)"; exit 1; }
base=$(git merge-base HEAD "$up")
echo "upstream $up: $(git rev-list --count "$base..$up") commits since the last merge ($(git rev-parse --short "$base"))"

# Files where the Linux/Proton behaviour lives (notes/UPSTREAM-SYNC.md says why each one).
sensitive=(
  crates/victory-gpu/src/watch.rs
  crates/victory-gpu/src/shadow.rs
  crates/victory-gpu/src/host.rs
  crates/victory-hle/src/modules/xmem.rs
  crates/victory-gpu/src/pipeline/library.rs
  crates/victory-gpu/src/pipeline/make.rs
  crates/victory-gpu/src/indirect.rs
  crates/victory-gpu/src/descriptor/host.rs
  crates/victory-gpu/src/streamline.rs
  crates/victory-shader/src/emit/lower.rs
  crates/victory-loader/src/frame_rate.rs
  crates/victory-hle/src/modules/gameinput/playstation.rs
  apps/victory/src/main.rs
  apps/victory/src/play.rs
  apps/victory/src/run.rs
)

echo
echo "== Upstream commits touching Linux-sensitive files"
git log --oneline --no-merges "$base..$up" -- "${sensitive[@]}" || true

echo
echo "== Launcher default changes (VICTORY_* in play.rs): every line here changes behaviour for every user"
git diff "$base" "$up" -- apps/victory/src/play.rs | grep -E '^[+-][^+-].*\("VICTORY_' || echo "(none)"

echo
echo "== Changed lines that mention Wine, Proton or vkd3d"
git diff "$base" "$up" | grep -iE '^[+-][^+-].*(on_wine|wine|proton|vkd3d)' | head -60 || echo "(none)"

echo
echo "== Files both sides changed since the last merge (likely conflicts)"
comm -12 <(git diff --name-only "$base" HEAD | sort) <(git diff --name-only "$base" "$up" | sort) || true
