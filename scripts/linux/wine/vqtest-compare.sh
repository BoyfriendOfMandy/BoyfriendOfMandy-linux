#!/usr/bin/env bash
# Compare VirtualQuery results and cost between two Proton builds with vqtest
# (vqtest.c.txt next to this script). Typical use: the stock GE-Proton against the
# <tag>-vq copy made by build-ntdll-vq.sh. Every result of a randomized run of
# reserve/commit/protect/decommit/placeholder/section/write-watch operations is
# written to a dump per seed; the dumps of the two builds must be identical.
#
#   vqtest-compare.sh [--seeds "1 2 3 4"] [--steps 3000] [--workdir DIR] PROTON_A PROTON_B
#
# Needs x86_64-w64-mingw32-gcc. Each Proton gets its own fresh Wine prefix in the
# workdir; nothing outside the workdir is written.
set -euo pipefail

SEEDS="1 2 3 4"
STEPS=3000
WORKDIR=
SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

die() { echo "vqtest-compare: error: $*" >&2; exit 1; }

while [ $# -gt 0 ]; do
    case "$1" in
        --seeds) SEEDS=${2:?}; shift 2 ;;
        --steps) STEPS=${2:?}; shift 2 ;;
        --workdir) WORKDIR=${2:?}; shift 2 ;;
        -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
        -*) die "unknown option: $1" ;;
        *) break ;;
    esac
done
[ $# -eq 2 ] || die "need two Proton dirs (see --help)"
command -v x86_64-w64-mingw32-gcc >/dev/null || die "missing x86_64-w64-mingw32-gcc"

WORKDIR=${WORKDIR:-$PWD/vqtest-work}
mkdir -p "$WORKDIR"
WORKDIR=$(cd "$WORKDIR" && pwd)
case "$WORKDIR" in *[[:space:]]*) die "--workdir must not contain spaces" ;; esac

x86_64-w64-mingw32-gcc -O2 -x c -o "$WORKDIR/vqtest.exe" "$SCRIPT_DIR/vqtest.c.txt" \
    || die "building vqtest.exe failed"

winpath() { echo "Z:$1" | tr '/' '\\'; }

run_one() {  # label proton_dir
    local label=$1 proton=$2 wine s
    wine="$proton/files/bin/wine"
    [ -x "$wine" ] || die "$proton has no files/bin/wine"
    export WINEPREFIX="$WORKDIR/pfx-$label" WINEDEBUG=-all
    for s in $SEEDS; do
        timeout 900 "$wine" "$WORKDIR/vqtest.exe" check "$s" "$STEPS" "$(winpath "$WORKDIR/dump-$label-$s.txt")" 2>&1 \
            | tr -d '\r' | grep FINAL | sed "s/^/$label /" || true
    done
    timeout 300 "$wine" "$WORKDIR/vqtest.exe" bench 2>&1 | tr -d '\r' | grep 'us/call' | sed "s/^/$label bench /" || true
    "$proton/files/bin/wineserver" -k 2>/dev/null || true
}

A=$(cd "$1" && pwd)
B=$(cd "$2" && pwd)
run_one a "$A"
run_one b "$B"

bad=0
for s in $SEEDS; do
    if [ -s "$WORKDIR/dump-a-$s.txt" ] && cmp -s "$WORKDIR/dump-a-$s.txt" "$WORKDIR/dump-b-$s.txt"; then
        echo "seed $s: same ($(wc -l < "$WORKDIR/dump-a-$s.txt") lines)"
    else
        echo "seed $s: DIFFERENT or missing"
        bad=1
    fi
done
[ "$bad" = 0 ] && echo "RESULT: identical VirtualQuery results" || echo "RESULT: the builds differ"
exit "$bad"
