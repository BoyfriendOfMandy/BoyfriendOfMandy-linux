#!/usr/bin/env bash
# The card's time per shader program set against the form the translator gave it (tracker rows 6 and 50), in one
# command and with no game running: every shader of the title translated as a run on an NVIDIA card translates it,
# one census line a program, then joined with a gputiming run's card time per pipeline (census_join.py).
#
#   scripts/linux/re/census.sh <the title's folder> <the play log of a run with VICTORY_GPU_TIMING=1>
#
# The census, the translator's list and its own output name the title's files: they stay on this PC, in
# $VL_RE/census/ (outside the checkout). What it prints is the join without the programs' names
# (census_join.py --no-names): pipeline and program hashes, forms, instruction counts and card times. That is
# what may be sent.
#
# The switches that change what the translator writes are set as a run on this PC has them: those play.sh and
# the launcher set (test_re.py checks the list against both), the host's 32-lane waves and its NVIDIA forms.
#
# Environment: as victory.sh (PROTON required).
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/../../.." && pwd)"
# shellcheck source=lib.sh
. "$SCRIPT_DIR/lib.sh"

case "${1:-}" in -h|--help) awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0"; exit 0 ;; esac
if [ $# -ne 2 ]; then
    echo "usage: census.sh <the title's folder> <the play log of a gputiming run>" >&2
    exit 2
fi
TITLE="$(realpath -m -- "$1")"
RUN_LOG="$(realpath -m -- "$2")"
[ -d "$TITLE" ] || re_fail "no folder $1"
[ -f "$RUN_LOG" ] || re_fail "no file $2"
# (The play log's own line, the one census_join.py reads: "the card's time by command (timing run), all N kinds
# together: ... ms a frame". The report's "card time by command" is frames.py's wording, not the log's.)
grep -q 'kinds together: [0-9.]* ms a frame' "$RUN_LOG" || re_fail "$2 has no card time by command: the play log of a run with VICTORY_GPU_TIMING=1 (playtest.sh's gputiming row) is wanted"

OUT_DIR="$VL_RE/census"
re_outside_checkout "$OUT_DIR"
mkdir -p "$OUT_DIR"
STAMP="$(date +%Y%m%d-%H%M%S)"
CENSUS="$OUT_DIR/census-$STAMP.tsv"
LIST="$OUT_DIR/list-$STAMP.txt"
OWN="$OUT_DIR/translate-$STAMP.log"

# The translator as a run here sets it (census_switches in test_re.py keeps this in step with play.sh and the
# launcher): what play.sh and the launcher set that changes the translation, and what the run learns of the card.
export VICTORY_BVH_MISS=1 VICTORY_NAN_SCRUB=1 VICTORY_TWIN_BIAS=1 VICTORY_HOST_FLOAT=1
export VICTORY_HOST_WAVE=32 VICTORY_HOST_NVIDIA=1
# (A Windows program opens it: Wine's name for the path.)
VICTORY_SHADER_CENSUS="Z:$(printf '%s' "$CENSUS" | sed 's|/|\\|g')"
export VICTORY_SHADER_CENSUS

echo "translating every shader of the title (a few minutes; its own output goes to $OWN, not to be sent)"
if ! "$SCRIPT_DIR/victory.sh" translate "$TITLE" --list > "$LIST" 2> "$OWN"; then
    re_fail "the translation failed: its last lines are in $OWN (they name the title's files: do not send them)"
fi
[ -s "$CENSUS" ] || re_fail "the translation wrote no census lines (see $OWN; it names the title's files: do not send it)"
echo "census: $(wc -l < "$CENSUS") programs"
echo
python3 "$REPO_DIR/scripts/bench/census_join.py" "$CENSUS" "$RUN_LOG" --list "$LIST" --no-names
