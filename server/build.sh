#!/usr/bin/env bash
# Builds the referee (crates/online) to WebAssembly for the server. Needs the same tools as web/build.sh.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$PWD/../web/.tools:$HOME/.cargo/bin:$PATH"
cargo build --manifest-path ../Cargo.toml --release --target wasm32-unknown-unknown -p apex-online
rm -rf pkg && mkdir -p pkg
wasm-bindgen --target web --out-dir pkg ../target/wasm32-unknown-unknown/release/apex_online.wasm
if command -v wasm-opt >/dev/null; then
  wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int pkg/apex_online_bg.wasm -o pkg/apex_online_bg.wasm
fi
echo "referee: $(du -h pkg/apex_online_bg.wasm | cut -f1)"
