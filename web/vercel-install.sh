#!/usr/bin/env bash
# Vercel's install step: the Rust toolchain with the WebAssembly target, the wasm-bindgen CLI that matches
# Cargo.lock, and the Node tools. Vercel caches ~/.cargo and ~/.rustup between builds of the same project.
set -euo pipefail
BINDGEN=0.2.130
if ! command -v cargo >/dev/null && [ ! -x "$HOME/.cargo/bin/cargo" ]; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
fi
export PATH="$HOME/.cargo/bin:$PATH"
rustup target add wasm32-unknown-unknown
# wasm-bindgen goes in web/.tools, which build.sh puts on PATH (the build image keeps cargo outside ~/.cargo).
TOOLS="$(cd "$(dirname "$0")" && pwd)/.tools"
mkdir -p "$TOOLS"
if [ "$("$TOOLS/wasm-bindgen" --version 2>/dev/null | cut -d' ' -f2)" != "$BINDGEN" ] && [ "$(wasm-bindgen --version 2>/dev/null | cut -d' ' -f2)" != "$BINDGEN" ]; then
  curl -sSfL "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$BINDGEN/wasm-bindgen-$BINDGEN-x86_64-unknown-linux-musl.tar.gz" \
    | tar xz -C /tmp
  cp "/tmp/wasm-bindgen-$BINDGEN-x86_64-unknown-linux-musl/wasm-bindgen" "$TOOLS/"
fi
# binaryen's wasm-opt makes the modules smaller and faster; build.sh uses it when it is on PATH. Optional: if the
# download fails the build goes ahead with unoptimised modules.
BINARYEN=133
if ! "$TOOLS/wasm-opt" --version 2>/dev/null | grep -q "version $BINARYEN"; then
  if curl -sSfL "https://github.com/WebAssembly/binaryen/releases/download/version_$BINARYEN/binaryen-version_$BINARYEN-x86_64-linux.tar.gz" \
      | tar xz -C /tmp; then
    cp "/tmp/binaryen-version_$BINARYEN/bin/wasm-opt" "$TOOLS/"
  else
    echo "binaryen download failed; building without wasm-opt" >&2
  fi
fi
if [ "${SKIP_WEB_NPM:-0}" != "1" ]; then
  cd "$(dirname "$0")" && npm ci
fi
