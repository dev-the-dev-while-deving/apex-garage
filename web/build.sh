#!/usr/bin/env bash
# Builds the browser game into web/dist: the two WebAssembly modules (renderer, physics worker), the
# TypeScript UI and the static files. Needs Rust with the wasm32-unknown-unknown target, wasm-bindgen-cli
# matching the wasm-bindgen version in Cargo.lock, and Node (for esbuild).
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$PWD/.tools:$HOME/.cargo/bin:$PATH"
ROOT=..
OUT=dist

cargo build --manifest-path "$ROOT/Cargo.toml" --release --target wasm32-unknown-unknown -p apex-web -p apex-web-sim

rm -rf "$OUT"
mkdir -p "$OUT/pkg"
for crate in apex_web apex_web_sim; do
  wasm-bindgen --target web --out-dir "$OUT/pkg" "$ROOT/target/wasm32-unknown-unknown/release/$crate.wasm"
done
# Type declarations for the TypeScript checker (src/pkg is generated, not committed).
mkdir -p src/pkg && cp "$OUT"/pkg/*.d.ts src/pkg/ && rm "$OUT"/pkg/*.d.ts
if command -v wasm-opt >/dev/null; then
  for f in "$OUT"/pkg/*.wasm; do wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int "$f" -o "$f"; done
fi

npx esbuild src/main.ts --bundle --format=esm --minify --target=es2022 --outfile="$OUT/main.js" --external:./pkg/*
npx esbuild src/sim-worker.ts --bundle --format=esm --minify --target=es2022 --outfile="$OUT/sim-worker.js" --external:./pkg/*
cp index.html style.css "$OUT/"
node make-kit.mjs "$OUT/apex-part-kit.zip"
echo "built $(du -sh "$OUT" | cut -f1) into web/$OUT"
