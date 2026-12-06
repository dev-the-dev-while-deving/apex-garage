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
# Smaller, faster modules where binaryen's wasm-opt is installed (vercel-install.sh fetches it). The features are
# the ones rustc's wasm32 target emits. A module wasm-opt cannot handle ships as built rather than failing the build.
if command -v wasm-opt >/dev/null; then
  for f in "$OUT"/pkg/*.wasm; do
    if wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals \
        --enable-reference-types --enable-multivalue "$f" -o "$f.opt"; then
      echo "wasm-opt: $(basename "$f") $(stat -c%s "$f") -> $(stat -c%s "$f.opt") bytes"
      mv "$f.opt" "$f"
    else
      echo "wasm-opt failed on $(basename "$f"); shipping it unoptimised" >&2
      rm -f "$f.opt"
    fi
  done
fi

# APEX_SERVER is the online racing server's address (see server/README.md); empty leaves online racing off.
npx esbuild src/main.ts --bundle --format=esm --minify --target=es2022 --outfile="$OUT/main.js" --external:./pkg/* \
  --define:__APEX_SERVER__="\"${APEX_SERVER:-}\""
for w in sim-worker sound-worker; do
  npx esbuild src/$w.ts --bundle --format=esm --minify --target=es2022 --outfile="$OUT/$w.js" --external:./pkg/*
done
cp index.html style.css "$OUT/"
# Endless mode's songs (CC0, see music/CREDITS.md): the tape deck streams each only when it plays.
cp -r music "$OUT/"
# The part kit's instructions, for the garage's COPY AI PROMPT (the whole kit is the zip below).
mkdir -p "$OUT/kit" && cp ../kit/AI-INSTRUCTIONS.md ../kit/RANGES.md "$OUT/kit/"
# Give the WebAssembly modules a folder named after their contents, so a browser that cached an older build can
# never pair new page code with old modules (vercel.json lets these folders be cached for good).
HASH=$(cat "$OUT"/pkg/* | sha256sum | cut -c1-10)
mv "$OUT/pkg" "$OUT/pkg-$HASH"
sed -i "s#\./pkg/#./pkg-$HASH/#g" "$OUT/main.js" "$OUT/sim-worker.js" "$OUT/sound-worker.js"
sed -i "s#\"pkg/#\"pkg-$HASH/#g" "$OUT/index.html"
grep -q "pkg-$HASH/" "$OUT/main.js" && grep -q "pkg-$HASH/" "$OUT/sim-worker.js" && grep -q "pkg-$HASH/" "$OUT/sound-worker.js" || { echo "pkg rename missed an import" >&2; exit 1; }
node make-kit.mjs "$OUT/apex-part-kit.zip"
echo "built $(du -sh "$OUT" | cut -f1) into web/$OUT"
