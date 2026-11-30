#!/usr/bin/env bash
# Build a program for SBF with the pinned platform-tools and install the stripped
# ELF at $SBF_OUT_DIR/<crate>.so. Prints its sha256.
#     scripts/build-sbf.sh [market|battle]     (default: market)
# Fixed target dir ($CARGO_TARGET_DIR/sbf), so repeated runs reuse one build.
set -euo pipefail
case "${1:-market}" in
    market) crate=flashpoint_market dir=programs/market ;;
    battle) crate=flashpoint_battle dir=programs/battle ;;
    *) echo "build-sbf: unknown program '$1' (market|battle)" >&2; exit 2 ;;
esac
cd "$(git -c safe.directory='*' rev-parse --show-toplevel)"
source scripts/env.sh

tools=${FP_SBF_TOOLS:-}
[[ -x "$tools/rust/bin/cargo" && -x "$tools/llvm/bin/llvm-objcopy" ]] || {
    echo "build-sbf: platform-tools v1.52 not found (FP_SBF_TOOLS='$tools')" >&2
    exit 1
}
target="$CARGO_TARGET_DIR/sbf"
out="$SBF_OUT_DIR/$crate.so"
log="$target/build-$crate.log"
mkdir -p "$target" "$SBF_OUT_DIR"
# Never leave an earlier ELF looking like the result of a failed build.
rm -f -- "$out"

(
    unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER RUSTC RUSTDOC CARGO
    export PATH="$tools/rust/bin:$tools/llvm/bin:/usr/bin:/bin"
    export RUSTC="$tools/rust/bin/rustc" CC="$tools/llvm/bin/clang" AR="$tools/llvm/bin/llvm-ar"
    export CARGO_TARGET_SBPF_SOLANA_SOLANA_RUSTFLAGS="-Zremap-cwd-prefix="
    cd "$dir"
    "$tools/rust/bin/cargo" build --release --target sbpf-solana-solana --target-dir "$target" --locked -p "$crate"
) 2>&1 | tee "$log"

if grep -F 'Stack offset' "$log"; then
    echo "build-sbf: refused, SBF stack offset diagnostic above" >&2
    exit 1
fi
"$tools/llvm/bin/llvm-objcopy" --strip-all "$target/sbpf-solana-solana/release/$crate.so" "$out.tmp"
mv -- "$out.tmp" "$out"
if command -v sha256sum >/dev/null; then sha256sum "$out"; else shasum -a 256 "$out"; fi
