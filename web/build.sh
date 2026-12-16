#!/usr/bin/env bash
# Builds the browser game into web/dist: the two WebAssembly modules (renderer, physics worker), the
# TypeScript UI and the static files. Needs Rust with the wasm32-unknown-unknown target, wasm-bindgen-cli
# matching the wasm-bindgen version in Cargo.lock, and Node (for esbuild).
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$PWD/.tools:$HOME/.cargo/bin:$PATH"
ROOT=..
OUT=dist

cargo build --manifest-path "$ROOT/Cargo.toml" --profile wasm-release --no-default-features --target wasm32-unknown-unknown -p apex-web -p apex-web-sim

rm -rf "$OUT"
mkdir -p "$OUT/pkg"
for crate in apex_web apex_web_sim; do
  wasm-bindgen --target web --out-dir "$OUT/pkg" "$ROOT/target/wasm32-unknown-unknown/wasm-release/$crate.wasm"
done
# Type declarations for the TypeScript checker (src/pkg is generated, not committed).
mkdir -p src/pkg && cp "$OUT"/pkg/*.d.ts src/pkg/ && rm "$OUT"/pkg/*.d.ts
# Smaller, faster modules where binaryen's wasm-opt is installed (vercel-install.sh fetches it). The features are
# the ones rustc's wasm32 target emits. A module wasm-opt cannot handle ships as built rather than failing the build.
if command -v wasm-opt >/dev/null; then
  for f in "$OUT"/pkg/*.wasm; do
    if wasm-opt -Os --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals \
        --enable-reference-types --enable-multivalue "$f" -o "$f.opt"; then
      echo "wasm-opt: $(basename "$f") $(stat -c%s "$f") -> $(stat -c%s "$f.opt") bytes"
      mv "$f.opt" "$f"
    else
      echo "wasm-opt failed on $(basename "$f"); shipping it unoptimised" >&2
      rm -f "$f.opt"
    fi
  done
fi
node check-wasm-assets.mjs "$OUT/pkg"

npx esbuild src/main.ts --bundle --format=esm --minify --target=es2022 --outfile="$OUT/main.js" --external:./pkg/*
for w in sim-worker sound-worker world-worker; do
  npx esbuild src/$w.ts --bundle --format=esm --minify --target=es2022 --outfile="$OUT/$w.js" --external:./pkg/*
done
cp index.html style.css "$OUT/"
# Endless mode's songs (CC0, see music/CREDITS.md): the tape deck streams each only when it plays.
cp -r music "$OUT/"
# Give the WebAssembly modules a folder named after their contents, so a browser that cached an older build can
# never pair new page code with old modules (vercel.json lets hashed assets be cached for good).
HASH=$(cat "$OUT"/pkg/* | sha256sum | cut -c1-10)
mv "$OUT/pkg" "$OUT/pkg-$HASH"
sed -i "s#\./pkg/#./pkg-$HASH/#g" "$OUT/main.js" "$OUT/sim-worker.js" "$OUT/sound-worker.js"
sed -i "s#\"pkg/#\"pkg-$HASH/#g" "$OUT/index.html"
sed -i "s#\./pkg/#./pkg-$HASH/#g" "$OUT/world-worker.js"
grep -q "pkg-$HASH/" "$OUT/world-worker.js" || { echo "pkg rename missed the world worker" >&2; exit 1; }
grep -q "pkg-$HASH/" "$OUT/main.js" && grep -q "pkg-$HASH/" "$OUT/sim-worker.js" && grep -q "pkg-$HASH/" "$OUT/sound-worker.js" && grep -q "pkg-$HASH/apex_web_sim.js" "$OUT/index.html" && grep -q "pkg-$HASH/apex_web_sim_bg.wasm" "$OUT/index.html" || { echo "pkg rename missed an import" >&2; exit 1; }

# Content-hash the worker scripts after their pkg/ imports are rewritten, then update main.js and index.html before hashing main.js.
SIM_HASH=$(sha256sum "$OUT/sim-worker.js" | cut -c1-10)
mv "$OUT/sim-worker.js" "$OUT/sim-worker-$SIM_HASH.js"
SOUND_HASH=$(sha256sum "$OUT/sound-worker.js" | cut -c1-10)
mv "$OUT/sound-worker.js" "$OUT/sound-worker-$SOUND_HASH.js"
sed -i "s#\./sim-worker\.js#./sim-worker-$SIM_HASH.js#g" "$OUT/main.js"
sed -i "s#\./sound-worker\.js#./sound-worker-$SOUND_HASH.js#g" "$OUT/main.js"
sed -i "s#\"sim-worker\.js\"#\"sim-worker-$SIM_HASH.js\"#g" "$OUT/index.html"
WORLD_HASH=$(sha256sum "$OUT/world-worker.js" | cut -c1-10)
mv "$OUT/world-worker.js" "$OUT/world-worker-$WORLD_HASH.js"
sed -i "s#\./world-worker\.js#./world-worker-$WORLD_HASH.js#g" "$OUT/main.js"
grep -q "world-worker-$WORLD_HASH.js" "$OUT/main.js" || { echo "world worker rename missed main.js" >&2; exit 1; }
grep -q "sim-worker-$SIM_HASH.js" "$OUT/main.js" && grep -q "sim-worker-$SIM_HASH.js" "$OUT/index.html" && grep -q "sound-worker-$SOUND_HASH.js" "$OUT/main.js" || { echo "worker rename missed a reference" >&2; exit 1; }

# Content-hash main.js and style.css and rewrite index.html to reference them.
MAIN_HASH=$(sha256sum "$OUT/main.js" | cut -c1-10)
mv "$OUT/main.js" "$OUT/main-$MAIN_HASH.js"
CSS_HASH=$(sha256sum "$OUT/style.css" | cut -c1-10)
mv "$OUT/style.css" "$OUT/style-$CSS_HASH.css"
sed -i "s#\"main\.js\"#\"main-$MAIN_HASH.js\"#g" "$OUT/index.html"
sed -i "s#\"style\.css\"#\"style-$CSS_HASH.css\"#g" "$OUT/index.html"
grep -q "main-$MAIN_HASH.js" "$OUT/index.html" && grep -q "style-$CSS_HASH.css" "$OUT/index.html" || { echo "asset rename missed index.html" >&2; exit 1; }

echo "built $(du -sh "$OUT" | cut -f1) into web/$OUT"
