#!/usr/bin/env bash
# FlashPoint build environment. Source it from anywhere inside a checkout:
#     source scripts/env.sh
# Idempotent, bash and zsh. Sets the toolchain PATH, per-worktree target and
# temp dirs, and refuses to continue when the disk is nearly full.
# Exports nothing secret and never sets CARGO_HOME (~/.cargo is shared).

_fp_root=$(git -c safe.directory='*' rev-parse --show-toplevel 2>/dev/null) || _fp_root=$PWD
_fp_runtime=/opt/flashpoint

# Move $1 to the front of PATH (dropping any later copies).
_fp_path_front() {
    _fp_rest=":$PATH:"
    while case "$_fp_rest" in *":$1:"*) true ;; *) false ;; esac; do
        _fp_rest="${_fp_rest%%":$1:"*}:${_fp_rest#*":$1:"}"
    done
    _fp_rest=${_fp_rest#:}
    _fp_rest=${_fp_rest%:}
    PATH="$1${_fp_rest:+:$_fp_rest}"
}

if [ -d "$_fp_runtime" ]; then
    # Linux server: pinned runtime. bin/ (npm 11.6.2 wrapper) must precede
    # node-24.21.0/bin, whose bundled npm is a different version.
    for _fp_dir in "$_fp_runtime/agave/3.1.10/bin" "$_fp_runtime/anchor/1.1.2/bin" \
        "$_fp_runtime/node-24.21.0/bin" "$_fp_runtime/bin" "$_fp_runtime/rust/1.89.0/bin"; do
        _fp_path_front "$_fp_dir"
    done
    export PLAYWRIGHT_BROWSERS_PATH="$_fp_runtime/playwright-1.63.0-linux-x64-r2/browsers"
    export FP_SBF_TOOLS="$_fp_runtime/platform-tools/v1.52"
else
    # Mac: rustup (honours rust-toolchain.toml) and the Solana install.
    for _fp_dir in "$HOME/.local/share/solana/install/active_release/bin" "$HOME/.cargo/bin"; do
        _fp_path_front "$_fp_dir"
    done
    if [ -z "${FP_SBF_TOOLS:-}" ] && [ -d "$HOME/.cache/solana/v1.52/platform-tools" ]; then
        export FP_SBF_TOOLS="$HOME/.cache/solana/v1.52/platform-tools"
    fi
fi
export PATH
unset -f _fp_path_front
unset _fp_dir _fp_rest _fp_runtime

case "$(rustc -V 2>/dev/null)" in
    'rustc 1.89.0'|'rustc 1.89.0 '*) ;;
    *)
        printf 'env.sh: expected rustc 1.89.0, got "%s" (%s)\n' "$(rustc -V 2>&1)" "$(command -v rustc)" >&2
        unset _fp_root
        return 1 2>/dev/null || exit 1
        ;;
esac

# Default the target dir to this checkout. A value this file defaulted for
# another checkout is replaced; an explicit user value is kept.
_fp_auto=
case "${CARGO_TARGET_DIR:-}" in
    ''|"${FP_ENV_TARGET_DIR:-}") CARGO_TARGET_DIR="$_fp_root/target" _fp_auto=1 ;;
esac
# One reusable temp dir per worktree and user (the user must own it and keep
# it private, see below); scripts/plan sweep prunes old entries.
export TMPDIR="$_fp_root/.local/tmp/$(id -u)"
export TMP="$TMPDIR"
unset _fp_root
if ! mkdir -p "$CARGO_TARGET_DIR" "$TMPDIR"; then
    printf 'env.sh: cannot create %s or %s\n' "$CARGO_TARGET_DIR" "$TMPDIR" >&2
    unset _fp_auto
    return 1 2>/dev/null || exit 1
fi
# Absolute and physical: build-sbf.sh and the e2e specs need an absolute path.
if ! CARGO_TARGET_DIR=$(CDPATH='' cd -- "$CARGO_TARGET_DIR" && pwd -P); then
    printf 'env.sh: cannot resolve the target dir\n' >&2
    unset _fp_auto
    return 1 2>/dev/null || exit 1
fi
[ -z "$_fp_auto" ] || FP_ENV_TARGET_DIR=$CARGO_TARGET_DIR
unset _fp_auto
export CARGO_TARGET_DIR FP_ENV_TARGET_DIR
export SBF_OUT_DIR="$CARGO_TARGET_DIR/deploy"
# Keeper/harness tests refuse scratch dirs that are group- or world-writable
# or owned by another user, so keep TMPDIR private, drop the shared trees'
# inherited default ACL, and never create group/other-writable files.
if ! chmod 700 "$TMPDIR"; then
    printf 'env.sh: cannot make %s private\n' "$TMPDIR" >&2
    return 1 2>/dev/null || exit 1
fi
if command -v setfacl >/dev/null 2>&1; then setfacl -k "$TMPDIR" 2>/dev/null || true; fi
umask g-w,o-w

# Disk floor. FP_DISK_FLOOR_GIB=0 disables it (operator decision only).
_fp_floor=${FP_DISK_FLOOR_GIB:-15}
_fp_free=$(df -kP "$CARGO_TARGET_DIR" 2>/dev/null | awk 'NR == 2 { print $4 }')
case "$_fp_floor:$_fp_free" in
    :*|*:|*[!0-9:]*)
        printf 'env.sh: cannot check the disk floor (FP_DISK_FLOOR_GIB=%s, free KiB=%s)\n' "$_fp_floor" "$_fp_free" >&2
        unset _fp_floor _fp_free
        return 1 2>/dev/null || exit 1
        ;;
esac
if [ "$_fp_floor" -gt 0 ] && [ "$_fp_free" -lt $((_fp_floor * 1048576)) ]; then
    printf 'env.sh: %s GiB free on %s, below the %s GiB floor (FP_DISK_FLOOR_GIB).\n' \
        "$((_fp_free / 1048576))" "$CARGO_TARGET_DIR" "$_fp_floor" >&2
    printf 'env.sh: run scripts/plan sweep, then scripts/plan status to find idle worktrees to finish or drop.\n' >&2
    unset _fp_floor _fp_free
    return 1 2>/dev/null || exit 1
fi
unset _fp_floor _fp_free
