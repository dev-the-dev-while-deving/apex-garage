#!/usr/bin/env bash
# Builds the referee (crates/online) to WebAssembly for the server. Needs the same tools as web/build.sh.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$PWD/../web/.tools:$HOME/.cargo/bin:$PATH"
cargo build --manifest-path ../Cargo.toml --release --target wasm32-unknown-unknown -p apex-online
rm -rf pkg && mkdir -p pkg
wasm-bindgen --target web --out-dir pkg ../target/wasm32-unknown-unknown/release/apex_online.wasm
if command -v wasm-opt >/dev/null; then
  f="pkg/apex_online_bg.wasm"
  if wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals \
      --enable-reference-types --enable-multivalue "$f" -o "$f.opt"; then
    echo "wasm-opt: $(basename "$f") $(wc -c < "$f" | tr -d ' ') -> $(wc -c < "$f.opt" | tr -d ' ') bytes"
    mv "$f.opt" "$f"
  else
    echo "wasm-opt failed on $(basename "$f"); shipping it unoptimised" >&2
    rm -f "$f.opt"
  fi
fi
echo "referee: $(du -h pkg/apex_online_bg.wasm | cut -f1)"
