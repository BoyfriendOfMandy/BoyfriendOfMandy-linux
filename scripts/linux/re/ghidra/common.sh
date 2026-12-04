# Shared by import.sh and pass.sh (sourced, not run): the knowledge base, Ghidra's launchers, and the sandbox.

GHIDRA_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=../lib.sh
. "$GHIDRA_DIR/../lib.sh"

# The knowledge base must exist (kb-init.sh), and its project folder.
re_need_kb() {
    [ -f "$VL_RE/.victory-kb" ] || re_fail "no knowledge base at $VL_RE: run scripts/linux/re/kb-init.sh first"
    re_outside_checkout "$VL_RE"
    PROJECT_DIR="$VL_RE/ghidra"
    LOG_DIR="$PROJECT_DIR/logs"
    SCRIPTS_DIR="$PROJECT_DIR/scripts"
    mkdir -p "$LOG_DIR" "$SCRIPTS_DIR"
    # shellcheck disable=SC2034  # read by import.sh and pass.sh
    GHIDRA_LOCATION="$(re_ghidra_location "$PROJECT_DIR")" || exit 1
}

# Whether a path has an element that starts with a dot (as ~/.local does).
re_dotted() { case "/$1/" in */.*) return 0 ;; *) return 1 ;; esac; }

# The project location Ghidra is given for a project folder. Ghidra 12.2 refuses one with an element that starts
# with a dot ("Path element starting with '.' is not permitted"), as the knowledge base's default under
# ~/.local/share has, but takes a link to it that has none. So for a dotted folder: a link
# $XDG_RUNTIME_DIR/victory-re-ghidra (the user's own folder, mode 0700) where that is usable, else one in a private
# folder made for the run. The project's files stay where they are; the link is made again each run.
re_ghidra_location() {
    local real="$1" base link
    if ! re_dotted "$real"; then
        printf '%s\n' "$real"
        return 0
    fi
    base="${XDG_RUNTIME_DIR:-}"
    if [ -z "$base" ] || [ ! -d "$base" ] || [ ! -O "$base" ] || re_dotted "$base"; then
        base="$(mktemp -d "${TMPDIR:-/tmp}/victory-re.XXXXXX")" || re_fail "could not make a folder for Ghidra's project link"
    fi
    re_dotted "$base" && re_fail "no folder without a dot in its path for Ghidra's project link (set TMPDIR to one)"
    link="$base/victory-re-ghidra"
    if [ -e "$link" ] && [ ! -L "$link" ]; then
        re_fail "$link is there and is not a link; move it away"
    fi
    ln -sfn -- "$(realpath -- "$real")" "$link" || re_fail "could not make $link"
    printf '%s\n' "$link"
}

# Ghidra's own folder (GHIDRA_HOME, the folder that holds support/analyzeHeadless).
re_need_ghidra() {
    : "${GHIDRA_HOME:?set GHIDRA_HOME to your Ghidra folder (the one holding support/analyzeHeadless)}"
    [ -x "$GHIDRA_HOME/support/analyzeHeadless" ] || re_fail "no $GHIDRA_HOME/support/analyzeHeadless"
}

# The passes are run from a copy in the knowledge base, so whatever Ghidra's Python keeps beside a script (a
# compiled copy) lands there and not in the checkout.
re_sync_scripts() {
    local f
    for f in facts.py fpcore.py ghidra_glue.py fingerprint.py functions.py xrefs.py pointer_use.py wait_loop.py \
            dccore.py decompile.py; do
        cp -f "$GHIDRA_DIR/$f" "$SCRIPTS_DIR/$f"
    done
}

# Ghidra headless, inside a network namespace of its own (unshare -rn, as play.sh runs the title) where the kernel
# allows it. With PYTHON=1 the launcher that runs Python scripts: PyGhidra's (support/pyghidraRun --headless,
# Ghidra 11.3 and later) unless GHIDRA_PY=jython, else analyzeHeadless with its Jython.
# Ghidra's headless heap. analyzeHeadless takes 2 GB unless GHIDRA_HEADLESS_MAXMEM says otherwise, too small for
# the title's image of about 185 MB: the owner's first import crawled at 2 GB and went through in about 20 minutes
# at 24 GB (2026-12-04). Unless GHIDRA_HEADLESS_MAXMEM is set: half the PC's memory, at least 2 GB, at most 24 GB.
re_ghidra_heap() {
    local kb gb
    kb="$(awk '/^MemTotal:/ { print $2; exit }' "${VL_PROC:-/proc}/meminfo" 2>/dev/null || true)"
    if ! [[ "$kb" =~ ^[0-9]+$ ]]; then
        echo 2G
        return 0
    fi
    gb=$((kb / 1024 / 1024 / 2))
    if [ "$gb" -lt 2 ]; then gb=2; fi
    if [ "$gb" -gt 24 ]; then gb=24; fi
    echo "${gb}G"
}

re_headless() {
    local heap="${GHIDRA_HEADLESS_MAXMEM:-$(re_ghidra_heap)}"
    local -a launch=("$GHIDRA_HOME/support/analyzeHeadless")
    if [ "${PYTHON:-0}" = 1 ] && [ "${GHIDRA_PY:-pyghidra}" = pyghidra ] && [ -x "$GHIDRA_HOME/support/pyghidraRun" ]; then
        launch=("$GHIDRA_HOME/support/pyghidraRun" --headless)
    fi
    if unshare -rn true 2>/dev/null; then
        # In that namespace the user is root, so Java takes /root for user.home, and Ghidra looks there for its
        # settings (the saved JDK, PyGhidra's environment), finds none and asks on a terminal it cannot show. Java
        # is told the real home (a home with a space in it cannot be told this way).
        local java_opts="${JAVA_TOOL_OPTIONS:-}"
        case "$HOME" in
            *[[:space:]]*) echo "note     the home folder's path has a space: Ghidra may not find its settings" >&2 ;;
            *) java_opts="-Duser.home=$HOME${java_opts:+ $java_opts}" ;;
        esac
        GHIDRA_HEADLESS_MAXMEM="$heap" JAVA_TOOL_OPTIONS="$java_opts" unshare -rn "${launch[@]}" "$@"
    else
        echo "note     unshare -rn is not allowed here: Ghidra runs with the network" >&2
        GHIDRA_HEADLESS_MAXMEM="$heap" "${launch[@]}" "$@"
    fi
}

# A build id: 32 lower-case hex characters.
re_build_ok() { [[ "$1" =~ ^[0-9a-f]{32}$ ]]; }
