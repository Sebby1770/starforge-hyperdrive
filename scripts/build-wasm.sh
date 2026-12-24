#!/usr/bin/env bash
set -euo pipefail

# Builds the engine twice from the same source: with SIMD, which nearly every
# browser can run, and without, for the rest. The page picks one at load time.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="$ROOT_DIR/web/src/wasm"
RUSTC_FLAGS="${RUSTFLAGS:-}"

# rustc emits these features by default; wasm-opt has to be told to expect them.
OPT_FLAGS=(
  -Oz
  --enable-nontrapping-float-to-int
  --enable-sign-ext
  --enable-mutable-globals
  --enable-bulk-memory
)

# build <output name> <target dir> <extra rustc flags> [extra wasm-opt flags]
build() {
  local out="$OUT_DIR/$1" target_dir="$2" rustflags="$3"
  shift 3

  RUSTFLAGS="$RUSTC_FLAGS $rustflags" cargo build \
    --locked \
    --manifest-path "$ROOT_DIR/Cargo.toml" \
    --release \
    --target wasm32-unknown-unknown \
    --target-dir "$target_dir"

  local built="$target_dir/wasm32-unknown-unknown/release/starforge_hyperdrive.wasm"

  if ! command -v wasm-opt >/dev/null 2>&1; then
    cp "$built" "$out"
    printf 'Built %s (install binaryen for wasm-opt)\n' "$out"
  elif wasm-opt "${OPT_FLAGS[@]}" "$@" "$built" -o "$out"; then
    printf 'Built and optimized %s\n' "$out"
  else
    cp "$built" "$out"
    printf 'wasm-opt rejected the module; copied unoptimized %s\n' "$out"
  fi
}

mkdir -p "$OUT_DIR"

# Separate target directories, so neither build discards the other's cache.
# Made here because cargo creates a missing one under a temporary name and renames
# it into place, which can pull `target` out from under the other build.
mkdir -p "$ROOT_DIR/target/simd"

build starforge_hyperdrive.wasm "$ROOT_DIR/target" "" &
baseline=$!
build starforge_hyperdrive_simd.wasm "$ROOT_DIR/target/simd" \
  "-C target-feature=+simd128" --enable-simd &
simd=$!

wait "$baseline"
wait "$simd"
