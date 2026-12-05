// Share codes: a build (its car, parts, paint and any imported part files it uses) packed into a short text code
// that can be pasted anywhere, and the share hub's upload format. Works without a server: the code carries
// everything, and whoever pastes it checks every imported part with the validator before using it.

import { cleanPaint, type Paint } from './livery.ts';

export interface SharedBuild {
  name: string;
  /// Stock car id.
  car: string;
  /// Slot to part id.
  build: Record<string, string>;
  paint: Paint;
  /// The part files of imported (not built-in) parts the build uses, by id.
  parts: Record<string, string>;
}

const PREFIX = 'APX1.';
/// Largest unpacked build, bytes (a few big part files fit easily).
export const MAX_SHARE_BYTES = 256 * 1024;
const ID = /^[a-z0-9][a-z0-9._-]{0,63}$/i;
const SLOT = /^[a-z]+(\.[a-z]+)?$/;

/// A shared build made safe: everything that is not the expected shape is dropped, and the paint is cleaned.
/// Throws when there is no car or the build is unusable.
export function cleanShared(v: unknown): SharedBuild {
  if (!v || typeof v !== 'object') throw new Error('That is not a build.');
  const o = v as Record<string, unknown>;
  const car = typeof o.car === 'string' && ID.test(o.car) ? o.car : '';
  if (!car) throw new Error('The build names no car.');
  const build: Record<string, string> = {};
  if (o.build && typeof o.build === 'object') {
    for (const [slot, id] of Object.entries(o.build as Record<string, unknown>)) {
      if (SLOT.test(slot) && typeof id === 'string' && ID.test(id)) build[slot] = id;
    }
  }
  const parts: Record<string, string> = {};
  if (o.parts && typeof o.parts === 'object') {
    for (const [id, text] of Object.entries(o.parts as Record<string, unknown>)) {
      // Only files for parts the build actually uses.
      if (ID.test(id) && typeof text === 'string' && Object.values(build).includes(id)) parts[id] = text;
    }
  }
  const name = typeof o.name === 'string' ? o.name.replace(/[^\p{L}\p{N} _.'-]/gu, '').trim().slice(0, 32).toUpperCase() : '';
  return { name: name || 'SHARED BUILD', car, build, paint: cleanPaint(o.paint as Partial<Paint>), parts };
}

function toBase64Url(bytes: Uint8Array): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

function fromBase64Url(text: string): Uint8Array {
  const b64 = text.replace(/-/g, '+').replace(/_/g, '/');
  const bin = atob(b64 + '='.repeat((4 - (b64.length % 4)) % 4));
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}

async function pipe(bytes: Uint8Array, stream: CompressionStream | DecompressionStream, limit: number): Promise<Uint8Array> {
  const out: Uint8Array[] = [];
  let size = 0;
  const reader = new Blob([bytes as Uint8Array<ArrayBuffer>]).stream().pipeThrough(stream).getReader();
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > limit) {
      await reader.cancel();
      throw new Error('That build is too big.');
    }
    out.push(value);
  }
  const all = new Uint8Array(size);
  let at = 0;
  for (const c of out) { all.set(c, at); at += c.length; }
  return all;
}

/// Pack a build into a share code.
export async function encodeShare(b: SharedBuild): Promise<string> {
  const json = new TextEncoder().encode(JSON.stringify({ v: 1, ...cleanShared(b) }));
  if (json.length > MAX_SHARE_BYTES) throw new Error('That build is too big to share.');
  return PREFIX + toBase64Url(await pipe(json, new CompressionStream('deflate-raw'), MAX_SHARE_BYTES));
}

/// Unpack a share code (spaces and line breaks are ignored, so a code that was wrapped still reads).
export async function decodeShare(code: string): Promise<SharedBuild> {
  const text = code.replace(/\s+/g, '');
  if (!text.startsWith(PREFIX)) throw new Error('That is not an Apex Garage build code.');
  let bytes: Uint8Array;
  try {
    bytes = fromBase64Url(text.slice(PREFIX.length));
  } catch {
    throw new Error('That build code is damaged.');
  }
  let json: string;
  try {
    json = new TextDecoder().decode(await pipe(bytes, new DecompressionStream('deflate-raw'), MAX_SHARE_BYTES));
  } catch (e) {
    throw e instanceof Error && e.message.includes('too big') ? e : new Error('That build code is damaged.');
  }
  let v: unknown;
  try {
    v = JSON.parse(json);
  } catch {
    throw new Error('That build code is damaged.');
  }
  if ((v as { v?: unknown })?.v !== 1) throw new Error('That build code is from a newer version of the game.');
  return cleanShared(v);
}
