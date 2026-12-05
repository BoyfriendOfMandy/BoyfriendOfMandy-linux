#!/usr/bin/env bash
# Build GE-Proton's unix ntdll.so with ntdll-vprot-range.patch.txt and install it
# into a copy of an installed GE-Proton, named <tag>-vq. See docs/linux-proton.md,
# "Slow VirtualQuery on large sparse reservations".
#
# What it does, in order (each step is skipped when its result is already there):
#   1. gets proton-ge-custom at the tag (or uses --src), with the wine and
#      wine-staging submodules;
#   2. runs GE's own wine prepare steps: the "(2) WINE PATCHING" section of
#      patches/protonprep-valve-staging.sh, then the two generators GE's
#      Makefile runs on the wine source (make_vulkan, make_specfiles);
#   3. applies the patch to wine;
#   4. configures wine with GE's flags and builds only dlls/ntdll/ntdll.so;
#   5. copies the installed GE-Proton to <tag>-vq, replaces only
#      files/lib/wine/x86_64-unix/ntdll.so there, and renames the tool in
#      compatibilitytool.vdf. The original GE-Proton is only read.
#
# Needs: git, patch, make, gcc, autoconf/autoreconf, bison, flex, perl, python3,
# objcopy, and the mingw-w64 cross compilers (x86_64- and i686-w64-mingw32-gcc).
set -euo pipefail

TAG=GE-Proton11-16
WORKDIR=
SRC=
PROTON=
DEST_ROOT=
NAME=
JOBS=$(nproc 2>/dev/null || echo 4)
SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
PATCH="$SCRIPT_DIR/ntdll-vprot-range.patch.txt"
BUILD_ONLY=0
GE_REPO=https://github.com/GloriousEggroll/proton-ge-custom.git

usage() {
    cat <<EOF
usage: $(basename "$0") [options]

  --tag TAG         GE-Proton release tag (default: $TAG)
  --workdir DIR     where the checkout, build and logs go (default: ./ge-vq-build)
  --src DIR         use this proton-ge-custom checkout, already at TAG, instead of
                    cloning one into the workdir (its wine tree gets reset and patched)
  --proton DIR      the installed GE-Proton to copy (default: TAG or TAG-x86_64 under
                    \$STEAM_COMPAT_TOOLS, or ~/.local/share/Steam/compatibilitytools.d)
  --dest-root DIR   where the new Proton dir is made (default: next to --proton)
  --name NAME       name of the new Proton dir and tool (default: TAG-vq)
  --patch FILE      patch to apply (default: $PATCH)
  --jobs N          parallel make jobs (default: $JOBS)
  --build-only      stop after building ntdll.so (no Proton copy)
  -h, --help        this text
EOF
}

die() { echo "build-ntdll-vq: error: $*" >&2; exit 1; }
log() { echo "build-ntdll-vq: $*"; }

while [ $# -gt 0 ]; do
    case "$1" in
        --tag) TAG=${2:?}; shift 2 ;;
        --workdir) WORKDIR=${2:?}; shift 2 ;;
        --src) SRC=${2:?}; shift 2 ;;
        --proton) PROTON=${2:?}; shift 2 ;;
        --dest-root) DEST_ROOT=${2:?}; shift 2 ;;
        --name) NAME=${2:?}; shift 2 ;;
        --patch) PATCH=${2:?}; shift 2 ;;
        --jobs) JOBS=${2:?}; shift 2 ;;
        --build-only) BUILD_ONLY=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; die "unknown option: $1" ;;
    esac
done

case "$TAG" in GE-Proton*) ;; *) die "--tag must be a GE-Proton tag, like GE-Proton11-16" ;; esac
NAME=${NAME:-$TAG-vq}
case "$NAME" in */*|.|..|'') die "--name must be a plain directory name" ;; esac
WORKDIR=${WORKDIR:-$PWD/ge-vq-build}
mkdir -p "$WORKDIR"
WORKDIR=$(cd "$WORKDIR" && pwd)
[ -f "$PATCH" ] || die "patch not found: $PATCH"
PATCH=$(cd "$(dirname "$PATCH")" && pwd)/$(basename "$PATCH")

for tool in git patch make gcc autoreconf bison flex perl python3 objcopy sha256sum \
            x86_64-w64-mingw32-gcc i686-w64-mingw32-gcc; do
    command -v "$tool" >/dev/null 2>&1 || die "missing tool: $tool"
done

# Find the installed GE-Proton first, so a wrong path fails before the long steps.
if [ "$BUILD_ONLY" = 0 ]; then
    if [ -z "$PROTON" ]; then
        tools_dir=${STEAM_COMPAT_TOOLS:-$HOME/.local/share/Steam/compatibilitytools.d}
        for cand in "$tools_dir/$TAG" "$tools_dir/$TAG-x86_64"; do
            [ -d "$cand" ] && { PROTON=$cand; break; }
        done
        [ -n "$PROTON" ] || die "no $TAG or $TAG-x86_64 in $tools_dir; pass --proton DIR"
    fi
    PROTON=$(cd "$PROTON" && pwd)
    STOCK_NTDLL="$PROTON/files/lib/wine/x86_64-unix/ntdll.so"
    [ -f "$STOCK_NTDLL" ] && [ -f "$PROTON/compatibilitytool.vdf" ] && [ -f "$PROTON/version" ] \
        || die "$PROTON does not look like a GE-Proton dir (files/lib/wine/x86_64-unix/ntdll.so, compatibilitytool.vdf, version)"
    # The unix ntdll.so must match the PE side of the same release.
    grep -qw -- "$TAG" "$PROTON/version" \
        || die "$PROTON/version says '$(cat "$PROTON/version")', not $TAG"
    DEST_ROOT=${DEST_ROOT:-$(dirname "$PROTON")}
    mkdir -p "$DEST_ROOT"
    DEST_ROOT=$(cd "$DEST_ROOT" && pwd)
    DEST="$DEST_ROOT/$NAME"
    [ "$DEST" != "$PROTON" ] || die "the new Proton dir would be the original one"
    if [ -e "$DEST" ] && [ ! -f "$DEST/.ntdll-vq" ]; then
        die "$DEST exists and was not made by this script; remove it or pick another --name"
    fi
fi

# 1. Source.
if [ -z "$SRC" ]; then
    SRC="$WORKDIR/proton-ge-custom"
    if [ ! -d "$SRC/.git" ]; then
        log "cloning proton-ge-custom $TAG"
        git -c advice.detachedHead=false clone --quiet --branch "$TAG" --depth 1 "$GE_REPO" "$SRC" \
            || die "git clone of $TAG failed"
    fi
fi
SRC=$(cd "$SRC" && pwd)
[ -f "$SRC/patches/protonprep-valve-staging.sh" ] \
    || die "$SRC is not a proton-ge-custom checkout (no patches/protonprep-valve-staging.sh)"
head_tag=$(git -C "$SRC" describe --tags --exact-match HEAD 2>/dev/null || true)
[ "$head_tag" = "$TAG" ] || die "$SRC is at '${head_tag:-an untagged commit}', not $TAG"

# Only the submodules the wine prepare section uses; the rest (ffmpeg, dxvk, ...) are not needed.
for sub in wine wine-staging; do
    want=$(git -C "$SRC" ls-tree HEAD "$sub" | awk '{print $3}')
    [ -n "$want" ] || die "$TAG has no $sub submodule"
    have=$(git -C "$SRC/$sub" rev-parse HEAD 2>/dev/null || true)
    if [ "$have" != "$want" ]; then
        log "fetching submodule $sub (${want:0:8})"
        # wine needs its history: the prepare section reverts an older commit.
        git -C "$SRC" submodule update --init --filter=blob:none -- "$sub" \
            || git -C "$SRC" submodule update --init -- "$sub" \
            || die "submodule update of $sub failed"
    fi
done
WINE_SHA=$(git -C "$SRC/wine" rev-parse HEAD)

# 2. GE's wine prepare section, cut out of their script so it runs exactly as in their build.
PREP_SRC="$SRC/patches/protonprep-valve-staging.sh"
PREP="$WORKDIR/prep-wine.sh"
grep -q '^### (1) PREP SECTION ###' "$PREP_SRC" \
    && grep -q '^### (2) WINE PATCHING ###' "$PREP_SRC" \
    && grep -q '^### END WINE PATCHING ###' "$PREP_SRC" \
    || die "the section markers in $PREP_SRC changed; this script needs updating for $TAG"
{
    awk '/^### \(1\) PREP SECTION ###/ { exit } { print }' "$PREP_SRC"
    awk '/^### \(2\) WINE PATCHING ###/ { on = 1 } on { print } /^### END WINE PATCHING ###/ { exit }' "$PREP_SRC"
} > "$PREP.new"
mv "$PREP.new" "$PREP"

STAMP="$WORKDIR/.prepared"
stamp_want="$TAG $WINE_SHA $(sha256sum "$PREP" | cut -c1-16) $(sha256sum "$PATCH" | cut -c1-16)"
patch_applied() { patch -d "$SRC/wine" -s -R -p1 --dry-run -f < "$PATCH" >/dev/null 2>&1; }

if [ -f "$STAMP" ] && [ "$(cat "$STAMP")" = "$stamp_want" ] && patch_applied; then
    log "wine tree already prepared and patched ($TAG, wine ${WINE_SHA:0:8})"
else
    rm -f "$STAMP" "$WORKDIR/build64/.configured"
    log "running GE's wine prepare section (log: $WORKDIR/prep-wine.log)"
    # The section starts with 'git reset --hard; git clean -xdf' in wine, so it can be rerun.
    (cd "$SRC" && bash "$PREP") > "$WORKDIR/prep-wine.log" 2>&1 \
        || die "GE's wine prepare section failed; see $WORKDIR/prep-wine.log"
    rejects=$(find "$SRC/wine" -name '*.rej' | head -5)
    [ -z "$rejects" ] || die "GE's wine patches left rejects (see $WORKDIR/prep-wine.log): $rejects"
    if grep -qE 'Hunk #[0-9]+ FAILED|^error: patch failed' "$WORKDIR/prep-wine.log"; then
        die "a GE wine patch failed; see $WORKDIR/prep-wine.log"
    fi

    log "generating the wine sources GE's Makefile generates (make_vulkan, make_specfiles)"
    (cd "$SRC/wine" \
        && XDG_CACHE_HOME="$WORKDIR/xdgcache" dlls/winevulkan/make_vulkan -x vk.xml -X video.xml \
        && tools/make_specfiles) > "$WORKDIR/gen.log" 2>&1 \
        || die "generating sources failed; see $WORKDIR/gen.log"

    # 3. The patch.
    log "applying $(basename "$PATCH")"
    patch -d "$SRC/wine" -s -N -p1 --dry-run < "$PATCH" >/dev/null \
        || die "$(basename "$PATCH") does not apply to $TAG's wine; it needs a rebase"
    patch -d "$SRC/wine" -s -N -p1 < "$PATCH"
    echo "$stamp_want" > "$STAMP"
fi

# 4. Configure (GE's CFLAGS for x86_64 unix code, see their Makefile.in) and build ntdll.so only.
BUILD="$WORKDIR/build64"
mkdir -p "$BUILD"
CFLAGS_GE="-O2 -fwrapv -fno-strict-aliasing -ggdb -ffunction-sections -fdata-sections -fno-omit-frame-pointer -ffile-prefix-map=$WORKDIR=/work -ffile-prefix-map=$SRC=/ge -mcmodel=small -march=nocona -mtune=core-avx2 -mfpmath=sse"
CROSSCFLAGS_GE="-O2 -fwrapv -fno-strict-aliasing"
case "$WORKDIR$SRC" in *[[:space:]]*) die "--workdir and --src paths must not contain spaces (they go into CFLAGS)" ;; esac
CONF_ARGS=(--enable-win64 --enable-archs=x86_64,i386 --disable-tests --without-ffmpeg --without-unwind)
conf_want="$stamp_want | $CFLAGS_GE | ${CONF_ARGS[*]}"
if [ -f "$BUILD/.configured" ] && [ "$(cat "$BUILD/.configured")" = "$conf_want" ]; then
    log "build dir already configured"
else
    log "configuring wine (log: $WORKDIR/configure.log)"
    (cd "$BUILD" && "$SRC/wine/configure" -C "CFLAGS=$CFLAGS_GE" "CROSSCFLAGS=$CROSSCFLAGS_GE" "${CONF_ARGS[@]}") \
        > "$WORKDIR/configure.log" 2>&1 \
        || die "configure failed; see the end of $WORKDIR/configure.log (missing -dev packages?)"
    echo "$conf_want" > "$BUILD/.configured"
fi

log "building dlls/ntdll/ntdll.so (log: $WORKDIR/make.log)"
make -C "$BUILD" -j"$JOBS" dlls/ntdll/ntdll.so > "$WORKDIR/make.log" 2>&1 \
    || die "make failed; see the end of $WORKDIR/make.log"
# GE installs its unix libraries with the debug info stripped.
objcopy --strip-debug "$BUILD/dlls/ntdll/ntdll.so" "$WORKDIR/ntdll-vq.so"
log "built $WORKDIR/ntdll-vq.so sha256 $(sha256sum "$WORKDIR/ntdll-vq.so" | cut -d' ' -f1)"

[ "$BUILD_ONLY" = 0 ] || exit 0

# 5. The Proton copy. The original is only read; the copy gets the new ntdll.so and name.
if [ ! -e "$DEST" ]; then
    log "copying $PROTON to $DEST"
    cp -a --reflink=auto "$PROTON" "$DEST.tmp.$$" || { rm -rf "$DEST.tmp.$$"; die "copy failed"; }
    touch "$DEST.tmp.$$/.ntdll-vq"
    mv "$DEST.tmp.$$" "$DEST"
fi
DEST_NTDLL="$DEST/files/lib/wine/x86_64-unix/ntdll.so"
[ -f "$DEST/ntdll.so.orig.sha256" ] || sha256sum "$STOCK_NTDLL" | cut -d' ' -f1 > "$DEST/ntdll.so.orig.sha256"
rm -f "$DEST_NTDLL"
install -m 555 "$WORKDIR/ntdll-vq.so" "$DEST_NTDLL"

# Rename the tool (the internal name and display_name are both the old dir name in GE's vdf).
old_name=$(sed -n 's/^[[:space:]]*"\([^"]*\)"[[:space:]]*\/\/ Internal name of this tool.*/\1/p' "$PROTON/compatibilitytool.vdf")
[ -n "$old_name" ] || die "cannot find the tool name in $PROTON/compatibilitytool.vdf"
sed -e "s|^\([[:space:]]*\)\"$old_name\"\([[:space:]]*// Internal name\)|\1\"$NAME\"\2|" \
    -e "s|^\([[:space:]]*\"display_name\"[[:space:]]*\)\"[^\"]*\"|\1\"$NAME\"|" \
    "$PROTON/compatibilitytool.vdf" > "$DEST/compatibilitytool.vdf"
grep -q "\"$NAME\"[[:space:]]*// Internal name" "$DEST/compatibilitytool.vdf" \
    && grep -q "\"display_name\"[[:space:]]*\"$NAME\"" "$DEST/compatibilitytool.vdf" \
    || die "renaming the tool in $DEST/compatibilitytool.vdf failed"

log "done: $DEST"
log "  original ntdll.so sha256 $(cat "$DEST/ntdll.so.orig.sha256") (untouched in $PROTON)"
log "  new      ntdll.so sha256 $(sha256sum "$DEST_NTDLL" | cut -d' ' -f1)"
log "restart Steam and pick '$NAME' as the compatibility tool, or point PROTONPATH at $DEST"
