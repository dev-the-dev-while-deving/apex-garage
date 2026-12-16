#!/usr/bin/env node
// Verifies that the V1.0 browser WebAssembly bundles do not embed unreachable road-car/kit meshes
// or non-V1.0 vehicle, track, part, and upgrade JSON catalogs.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const pkgDir = process.argv[2];
if (!pkgDir) {
  console.error('usage: node check-wasm-assets.mjs <pkg-dir>');
  process.exit(2);
}

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function walk(dir, ext) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walk(full, ext));
    else if (entry.name.endsWith(ext)) out.push(full);
  }
  return out.sort();
}

const meshFiles = walk(path.join(root, 'crates/render/assets'), '.mesh');
const nonV1JsonFiles = [
  ...walk(path.join(root, 'vehicles'), '.json').filter((f) => path.basename(f) !== 'f1-2025.json'),
  ...walk(path.join(root, 'tracks'), '.json').filter((f) => path.basename(f) !== 'test-loop.json'),
  ...walk(path.join(root, 'parts'), '.json'),
  ...walk(path.join(root, 'upgrades'), '.json').filter((f) => !f.includes(`${path.sep}upgrades${path.sep}f1${path.sep}`)),
];

if (meshFiles.length < 81) {
  console.error(`expected at least 81 .mesh files, found ${meshFiles.length}`);
  process.exit(1);
}
if (nonV1JsonFiles.length < 143) {
  console.error(`expected at least 143 non-V1.0 JSON files, found ${nonV1JsonFiles.length}`);
  process.exit(1);
}

const wasmFiles = ['apex_web_bg.wasm', 'apex_web_sim_bg.wasm'].map((name) => ({
  name,
  buf: fs.readFileSync(path.join(pkgDir, name)),
}));

const forbidden = [...meshFiles, ...nonV1JsonFiles];
const leaked = [];

for (const asset of forbidden) {
  const bytes = fs.readFileSync(asset);
  if (bytes.length === 0) continue;
  for (const { name, buf } of wasmFiles) {
    if (buf.includes(bytes)) {
      leaked.push(`${path.relative(root, asset)} found in ${name} (${bytes.length} bytes)`);
    }
  }
}

if (leaked.length > 0) {
  console.error(`ERROR: ${leaked.length} unreachable asset(s) leaked into V1.0 WASM binaries:`);
  for (const item of leaked) console.error(`  - ${item}`);
  process.exit(1);
}

console.log(
  `check-wasm-assets: ok (0 of ${meshFiles.length} .mesh files and 0 of ${nonV1JsonFiles.length} non-V1.0 JSON files found in WASM)`,
);
