// Packs the part kit (see kit/README.md) into a zip for download: node make-kit.mjs OUT.zip
// No dependencies: a minimal zip writer (deflate from Node's zlib).
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const root = path.resolve(path.dirname(new URL(import.meta.url).pathname), '..');
const files = [];
const add = (name, file) => files.push([`apex-part-kit/${name}`, fs.readFileSync(path.join(root, file))]);
for (const f of fs.readdirSync(path.join(root, 'kit')).sort()) add(f, `kit/${f}`);
add('spec-format.md', 'docs/spec-format.md');
add('reference/mx5-nd2.json', 'vehicles/mx5-nd2.json');
for (const f of fs.readdirSync(path.join(root, 'parts')).sort()) if (f.endsWith('.json')) add(`examples/${f}`, `parts/${f}`);

const table = new Uint32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
const crc32 = (b) => {
  let c = 0xffffffff;
  for (const x of b) c = table[(c ^ x) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
};

// A fixed timestamp (2026-01-01) so the zip only changes when its contents do.
const DOS_TIME = 0, DOS_DATE = ((2026 - 1980) << 9) | (1 << 5) | 1;
const locals = [], centrals = [];
let offset = 0;
for (const [name, data] of files) {
  const n = Buffer.from(name, 'utf8');
  const packed = zlib.deflateRawSync(data, { level: 9 });
  const crc = crc32(data);
  const head = Buffer.alloc(30);
  head.writeUInt32LE(0x04034b50, 0); head.writeUInt16LE(20, 4); head.writeUInt16LE(0x0800, 6); head.writeUInt16LE(8, 8);
  head.writeUInt16LE(DOS_TIME, 10); head.writeUInt16LE(DOS_DATE, 12); head.writeUInt32LE(crc, 14);
  head.writeUInt32LE(packed.length, 18); head.writeUInt32LE(data.length, 22); head.writeUInt16LE(n.length, 26);
  locals.push(head, n, packed);
  const c = Buffer.alloc(46);
  c.writeUInt32LE(0x02014b50, 0); c.writeUInt16LE(20, 4); c.writeUInt16LE(20, 6); c.writeUInt16LE(0x0800, 8); c.writeUInt16LE(8, 10);
  c.writeUInt16LE(DOS_TIME, 12); c.writeUInt16LE(DOS_DATE, 14); c.writeUInt32LE(crc, 16);
  c.writeUInt32LE(packed.length, 20); c.writeUInt32LE(data.length, 24); c.writeUInt16LE(n.length, 28);
  c.writeUInt32LE(offset, 42);
  centrals.push(c, n);
  offset += head.length + n.length + packed.length;
}
const dir = Buffer.concat(centrals);
const end = Buffer.alloc(22);
end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(files.length, 8); end.writeUInt16LE(files.length, 10);
end.writeUInt32LE(dir.length, 12); end.writeUInt32LE(offset, 16);
fs.writeFileSync(process.argv[2], Buffer.concat([...locals, dir, end]));
console.log(`part kit: ${files.length} files`);
