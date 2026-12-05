#!/usr/bin/env bash
# The processor profile: where the title's process spends its processor time, by module, by function and by
# thread group, and how much of it is spinning, from `perf record` sampling cycles over a span
# (docs/reverse-engineering.md, "The processor profile"). Run it from a second terminal while the title plays: a
# plain play run (FRAMES=1 for the frame count), not a session.sh recording, whose own watching would be profiled.
#
#   scripts/linux/re/perf_cpu.sh --dir DIR [--pid PID] [--seconds N] [--freq HZ] [--frametime CSV]
#                                [--groups FILE] [--top N] [--busiest N] [--event EV] [--dry-run]
#
# DIR is where the files go; it may not be inside the checkout. The span is N seconds (default 60), sampled HZ
# times a second (default 999, not 1000: off the timer tick). The process is the one whose command line holds
# `victory.exe run`, exactly one (Wine names the process `main`); --pid names it instead. perf needs
# kernel.perf_event_paranoid 1 or lower, or CAP_PERFMON (sudo sysctl -w kernel.perf_event_paranoid=1). The figures
# are ms a frame with --frametime (play.sh's frame-time file of a FRAMES=1 run: its last frame at the start and at
# the end), else ms a second. Threads are grouped as threads.sh groups them: FILE's patterns first (default
# $VL_RE/thread-groups.tsv), then the built-in ones. --top N: the title's functions in the offsets file (default
# 40, at most 256). --busiest N: rows of the summary's busiest-threads table (default 10, at most 100; more shows
# the title's other workers behind our own threads). --event: what perf samples, cycles (default) or task-clock.
# cycles counts only while a core runs: a thread halted in mwaitx or hlt gives no sample, though /proc counts that
# time as its own, so its split leans to what it does between waits. task-clock samples the thread's time on a
# processor, halted or not, and puts a halted wait in the code that waits. --dry-run prints the commands and runs nothing. (VL_PROC, VL_PROC_END: where /proc is, for the
# tests.)
#
# Out, in DIR, local only (the title's offsets; the maps hold paths): perf-cpu-<stamp>.data (perf's own),
# cpu-<stamp>.maps and .end.maps, cpu-<stamp>.start.threads and .end.threads, cpu-<stamp>.txt (the summary, as
# printed: no path, no thread name), cpu-<stamp>.functions.tsv, and cpu-<stamp>.offsets.txt for
# `ghidra/pass.sh <build id> decompile`.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
. "$SCRIPT_DIR/lib.sh"

usage() { echo "ERROR: $* (see --help)" >&2; exit 2; }
need() { [ $# -ge 2 ] || usage "$1 needs a value"; }

DIR=""
PID=""
SPAN=60
HZ=999
FRAMETIME=""
GROUPS_FILE=""
TOP=40
BUSIEST=""
EVENT=cycles
DRY=0
while [ $# -gt 0 ]; do
    case "$1" in
        -h|--help) awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0"; exit 0 ;;
        --dir) need "$@"; DIR="$2"; shift ;;
        --pid) need "$@"; PID="$2"; shift ;;
        --seconds) need "$@"; SPAN="$2"; shift ;;
        --freq) need "$@"; HZ="$2"; shift ;;
        --frametime) need "$@"; FRAMETIME="$2"; shift ;;
        --groups) need "$@"; GROUPS_FILE="$2"; shift ;;
        --top) need "$@"; TOP="$2"; shift ;;
        --busiest) need "$@"; BUSIEST="$2"; shift ;;
        --event) need "$@"; EVENT="$2"; shift ;;
        --dry-run) DRY=1 ;;
        *) usage "unknown argument '$1'" ;;
    esac
    shift
done
[ -n "$DIR" ] || usage "--dir names the folder for the files"
[[ "$SPAN" =~ ^[1-9][0-9]{0,5}$ ]] || usage "--seconds takes a whole number of seconds"
[[ "$HZ" =~ ^[1-9][0-9]{0,5}$ ]] || usage "--freq takes a whole number of samples a second"
if ! [[ "$TOP" =~ ^[1-9][0-9]{0,2}$ ]] || [ "$TOP" -gt 256 ]; then usage "--top takes 1 to 256"; fi
if [ -n "$BUSIEST" ] && { ! [[ "$BUSIEST" =~ ^[1-9][0-9]{0,2}$ ]] || [ "$BUSIEST" -gt 100 ]; }; then
    usage "--busiest takes 1 to 100"
fi
case "$EVENT" in cycles|task-clock) ;; *) usage "--event takes cycles or task-clock" ;; esac
[ -z "$PID" ] || [[ "$PID" =~ ^[1-9][0-9]*$ ]] || usage "--pid takes a process id"
re_outside_checkout "$DIR"
if [ -z "$GROUPS_FILE" ] && [ -f "$VL_RE/thread-groups.tsv" ]; then GROUPS_FILE="$VL_RE/thread-groups.tsv"; fi
[ -n "$PID" ] || PID="$(re_title_pid)" || exit 1

STAMP="${RE_STAMP:-$(date +%Y%m%d-%H%M%S)}"
OUT_DIR="$(realpath -m -- "$DIR")"
DATA="$OUT_DIR/perf-cpu-$STAMP.data"
BASE="$OUT_DIR/cpu-$STAMP"
RECORD=(perf record -e "$EVENT" -F "$HZ" -p "$PID" -o "$DATA" -- sleep "$SPAN")
# perf prints its fields in its own order (tid, period, event, ip), whatever the order asked; perf_cpu.py reads that.
SCRIPT=(perf script -i "$DATA" -F "tid,period,event,ip")
SNAPSHOT=(python3 -I "$SCRIPT_DIR/perf_cpu.py" snapshot --pid "$PID")
[ -z "$FRAMETIME" ] || SNAPSHOT+=(--frametime "$FRAMETIME")
[ -z "$GROUPS_FILE" ] || SNAPSHOT+=(--groups "$GROUPS_FILE")
ANALYSE=(python3 -I "$SCRIPT_DIR/perf_cpu.py" analyse --start "$BASE.start.threads" --end "$BASE.end.threads"
         --maps "$BASE.maps" --maps "$BASE.end.maps" --out-prefix "$BASE" --top "$TOP" --hz "$HZ")
[ -z "$BUSIEST" ] || ANALYSE+=(--busiest "$BUSIEST")
if [ "$DRY" = 1 ]; then
    echo "${RECORD[*]}"
    echo "${SCRIPT[*]} | ${ANALYSE[*]}"
    exit 0
fi

PROC="${VL_PROC:-/proc}"
# Whether perf may sample the process, its kernel time included: kernel.perf_event_paranoid 1 or lower, or
# CAP_PERFMON (or CAP_SYS_ADMIN) in this shell's effective set or on the perf program itself. Unknown: perf says.
perf_allowed() {
    local paranoid="" caps="" line
    { read -r paranoid < "$PROC/sys/kernel/perf_event_paranoid"; } 2>/dev/null || return 0
    [[ "$paranoid" =~ ^-?[0-9]+$ ]] || return 0
    [ "$paranoid" -le 1 ] && return 0
    if [ -r "$PROC/self/status" ]; then
        while IFS= read -r line; do
            case "$line" in CapEff:*) caps="${line#CapEff:}" ;; esac
        done < "$PROC/self/status"
    fi
    caps="${caps//[[:space:]]/}"
    if [[ "$caps" =~ ^[0-9a-fA-F]{1,16}$ ]] && (( ((16#$caps >> 38) & 1) || ((16#$caps >> 21) & 1) )); then
        return 0
    fi
    if command -v getcap >/dev/null 2>&1 \
        && getcap "$(command -v perf)" 2>/dev/null | grep -qiE 'cap_(perfmon|sys_admin)'; then
        return 0
    fi
    echo "ERROR: kernel.perf_event_paranoid is $paranoid and this shell has no CAP_PERFMON: perf may not sample" \
         "the title's process with its kernel time. Allow it until the next boot with" \
         "'sudo sysctl -w kernel.perf_event_paranoid=1' (or for good: 'kernel.perf_event_paranoid = 1' in a file" \
         "of /etc/sysctl.d/)" >&2
    return 1
}

command -v perf >/dev/null 2>&1 \
    || re_fail "no perf: install it (Arch: the perf package; Debian and Ubuntu: linux-tools for your kernel)"
[ -d "$PROC/$PID" ] || re_fail "no process $PID"
perf_allowed || exit 1
mkdir -p "$OUT_DIR"
"${SNAPSHOT[@]}" --out "$BASE.start.threads" --maps-out "$BASE.maps"
echo "perf     $EVENT at $HZ Hz for $SPAN s on process $PID"
"${RECORD[@]}"
[ -s "$DATA" ] || re_fail "perf wrote no data"
"${SNAPSHOT[@]}" --end --out "$BASE.end.threads" --maps-out "$BASE.end.maps"
"${SCRIPT[@]}" | "${ANALYSE[@]}"
offsets=""
[ ! -f "$BASE.offsets.txt" ] || offsets=", cpu-$STAMP.offsets.txt"
echo "files    in --dir: perf-cpu-$STAMP.data, cpu-$STAMP.txt (the summary above), cpu-$STAMP.functions.tsv$offsets"
