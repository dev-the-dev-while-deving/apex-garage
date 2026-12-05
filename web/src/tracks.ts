// Player-made tracks: the track file shape, saving them in this browser, and sharing them by link.
// A shared link carries the whole track in the URL (#track=...), so no server is needed.

export interface TrackFile {
  format: string;
  id: string;
  name: string;
  description?: string;
  width_m: number;
  kerb_width_m?: number;
  /// Run-off from the asphalt edge to the barriers, m; null for an open circuit (missing means 12 m).
  runoff_m?: number | null;
  /// Where a real layout comes from.
  source?: string;
  /// [x, y] or [x, y, height above the surrounding ground]; all in metres.
  control_points: Corner[];
  scenery?: { trees: number; seed: number };
}

export type Corner = [number, number] | [number, number, number];

export const FORMAT = 'apex-track/0.1';
const SAVED = 'apex.tracks';

/// A short fingerprint of a track's shape, so each layout keeps its own ghosts and edits start fresh ones.
export function shapeKey(t: TrackFile): string {
  const text = `${t.width_m}|${t.kerb_width_m ?? 0.9}|${t.control_points.map((p) => p.join(',')).join(';')}`;
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193);
  return (h >>> 0).toString(36);
}

/// A fresh track to start editing: a rounded rectangle about 1 km round.
export function newTrack(): TrackFile {
  return {
    format: FORMAT,
    id: `my-${Date.now().toString(36)}`,
    name: 'MY TRACK',
    width_m: 11,
    kerb_width_m: 0.9,
    control_points: [[0, 0], [150, 0], [260, 20], [280, 110], [200, 160], [60, 160], [-60, 140], [-80, 40]],
    scenery: { trees: 200, seed: Math.floor(Math.random() * 1000) },
  };
}

export function loadSaved(): TrackFile[] {
  try {
    const v = JSON.parse(localStorage.getItem(SAVED) ?? '[]');
    return Array.isArray(v) ? (v as TrackFile[]) : [];
  } catch {
    return [];
  }
}

export function storeSaved(list: TrackFile[]) {
  try { localStorage.setItem(SAVED, JSON.stringify(list)); } catch { /* storage full or blocked: tracks last this visit */ }
}

// ---------- Share links ----------

// The link holds [name, width, kerb, seed, x0, y0, x1, y1, ...] with points in half metres, deflated when the
// browser can, then base64url. 'z' marks deflated, 'j' plain. A hilly track adds one last element, the list of
// corner heights in tenths of a metre; links from before hills have none and read as flat.

function b64url(bytes: Uint8Array): string {
  let s = '';
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

function unb64url(text: string): Uint8Array {
  const s = atob(text.replace(/-/g, '+').replace(/_/g, '/'));
  return Uint8Array.from(s, (c) => c.charCodeAt(0));
}

async function pipe(bytes: Uint8Array, stream: CompressionStream | DecompressionStream): Promise<Uint8Array> {
  const out = new Blob([bytes as BlobPart]).stream().pipeThrough(stream);
  return new Uint8Array(await new Response(out).arrayBuffer());
}

export async function encodeShare(t: TrackFile): Promise<string> {
  const flat = t.control_points.flatMap(([x, y]) => [Math.round(x * 2), Math.round(y * 2)]);
  const heights = t.control_points.map((p) => Math.round((p[2] ?? 0) * 10));
  const hills = heights.some((h) => h !== 0) ? [heights] : [];
  const json = JSON.stringify([t.name, t.width_m, t.kerb_width_m ?? 0.9, t.scenery?.seed ?? 0, ...flat, ...hills]);
  const raw = new TextEncoder().encode(json);
  if (typeof CompressionStream === 'undefined') return `j${b64url(raw)}`;
  return `z${b64url(await pipe(raw, new CompressionStream('deflate-raw')))}`;
}

/// Read a shared track. Throws on a damaged link; the track itself is checked by the physics before use.
export async function decodeShare(code: string): Promise<TrackFile> {
  const bytes = unb64url(code.slice(1));
  const raw = code[0] === 'z' ? await pipe(bytes, new DecompressionStream('deflate-raw')) : bytes;
  const a = JSON.parse(new TextDecoder().decode(raw));
  const heights: unknown[] = Array.isArray(a) && Array.isArray(a[a.length - 1]) ? a.pop() : [];
  if (!Array.isArray(a) || a.length < 12 || (a.length - 4) % 2 !== 0) throw new Error('this track link is damaged');
  const [name, width, kerb, seed] = a;
  const pts: Corner[] = [];
  for (let i = 4; i < a.length; i += 2) {
    const [x, y, h] = [Number(a[i]) / 2, Number(a[i + 1]) / 2, Number(heights[(i - 4) / 2] ?? 0) / 10];
    pts.push(h ? [x, y, h] : [x, y]);
  }
  const t: TrackFile = {
    format: FORMAT,
    id: '',
    name: String(name).slice(0, 40),
    width_m: Number(width),
    kerb_width_m: Number(kerb),
    control_points: pts,
    scenery: { trees: 200, seed: Number(seed) || 0 },
  };
  t.id = `shared-${shapeKey(t)}`;
  return t;
}

export async function shareLink(t: TrackFile): Promise<string> {
  return `${location.origin}${location.pathname}#track=${await encodeShare(t)}`;
}
