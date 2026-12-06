// Friends and the weekly event, the browser's side. A friend is known by their friend code: eight letters and
// digits worked out from their player id (the server works out the same, server/src/daily.ts `friendCode`), so
// sharing it never shares the id. Friends are kept in this browser (and in the synced save) as {code, name}.

export const DAY_MS = 86_400_000;
/// Weeks run Monday to Sunday, UTC (crates/web-sim/src/daily.rs `week_of_day`).
export const thisWeek = (now = Date.now()) => Math.floor((Math.floor(now / DAY_MS) + 3) / 7);

/// Time left in the week, for the "new event in" line.
export function untilNextWeek(now = Date.now()): string {
  const end = ((thisWeek(now) + 1) * 7 - 3) * DAY_MS;
  const left = Math.max(0, end - now);
  const d = Math.floor(left / DAY_MS);
  const h = Math.floor((left % DAY_MS) / 3_600_000);
  const m = Math.floor((left % 3_600_000) / 60_000);
  return d > 0 ? `${d} D ${h} H` : h > 0 ? `${h} H ${m} MIN` : `${m} MIN`;
}

const B32 = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';

export async function friendCode(pid: string): Promise<string> {
  const h = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(`apex-friend:${pid}`)));
  let out = '';
  for (let i = 0; i < 8; i++) out += B32[h[i] % 32];
  return out;
}

/// A code as typed or pasted (any case, with spaces or a dash). `null` if it isn't a code: codes leave out 0, 1, I
/// and O, which are easy to misread.
export function readCode(s: string): string | null {
  const c = s.toUpperCase().replace(/[\s-]/g, '');
  return /^[A-HJ-NP-Z2-9]{8}$/.test(c) ? c : null;
}

/// Shown as two groups of four, easier to read out.
export const showCode = (c: string) => `${c.slice(0, 4)}-${c.slice(4)}`;

export interface Friend { code: string; name: string }
export const MAX_FRIENDS = 50;

export function cleanFriends(v: unknown): Friend[] {
  if (!Array.isArray(v)) return [];
  const out: Friend[] = [];
  for (const f of v) {
    const code = f && typeof f.code === 'string' ? readCode(f.code) : null;
    if (!code || out.some((o) => o.code === code)) continue;
    out.push({ code, name: typeof f.name === 'string' ? f.name.slice(0, 16) : '' });
    if (out.length >= MAX_FRIENDS) break;
  }
  return out;
}

/// Add a friend (or rename one already there). Answers false if the list is full or it is your own code.
export function addFriend(list: Friend[], code: string, name: string, mine: string): boolean {
  if (code === mine) return false;
  const old = list.find((f) => f.code === code);
  if (old) { if (name) old.name = name.slice(0, 16); return true; }
  if (list.length >= MAX_FRIENDS) return false;
  list.push({ code, name: name.slice(0, 16) });
  return true;
}

/// Two devices' lists together: everyone on either, names from this device first.
export function mergeFriends(mine: unknown, theirs: unknown): Friend[] {
  const out = cleanFriends(mine);
  for (const f of cleanFriends(theirs)) if (!out.some((o) => o.code === f.code)) addFriend(out, f.code, f.name, '');
  return out;
}

/// A link that adds you as a friend: the game opens with `#friend=CODE.NAME`.
export function inviteLink(base: string, code: string, name: string): string {
  return `${base.split('#')[0]}#friend=${code}.${encodeURIComponent(name.slice(0, 16))}`;
}

/// The friend in an invite link's hash, if there is one.
export function readInvite(hash: string): Friend | null {
  const m = hash.match(/^#friend=([A-Za-z0-9-]+)(?:\.(.*))?$/);
  if (!m) return null;
  const code = readCode(m[1]);
  if (!code) return null;
  let name = '';
  try { name = decodeURIComponent(m[2] ?? ''); } catch { /* a broken name: leave it blank */ }
  return { code, name: name.slice(0, 16) };
}

/// A run's ghost from the server's samples (flat `[time, x, y, z, qx, qy, qz, qw]`): its pose `t` seconds after the
/// start, holding the last pose once it has finished. Empty before the start or with nothing to show.
export function runGhostPose(samples: Float32Array, t: number): Float32Array {
  const n = Math.floor(samples.length / 8);
  if (n < 2 || t < 0) return new Float32Array(0);
  const step = samples[8] - samples[0] || 0.05;
  let i = Math.min(n - 2, Math.max(0, Math.floor(t / step) - 1));
  while (i > 0 && samples[i * 8] > t) i--;
  while (i < n - 2 && samples[(i + 1) * 8] < t) i++;
  const a = i * 8;
  const c = (i + 1) * 8;
  const k = Math.min(1, Math.max(0, (t - samples[a]) / Math.max(1e-6, samples[c] - samples[a])));
  const out = new Float32Array(7);
  for (let j = 0; j < 3; j++) out[j] = samples[a + 1 + j] + (samples[c + 1 + j] - samples[a + 1 + j]) * k;
  const dot = samples[a + 4] * samples[c + 4] + samples[a + 5] * samples[c + 5] + samples[a + 6] * samples[c + 6] + samples[a + 7] * samples[c + 7];
  const sign = dot < 0 ? -1 : 1;
  let len = 0;
  for (let j = 0; j < 4; j++) {
    out[3 + j] = samples[a + 4 + j] + (sign * samples[c + 4 + j] - samples[a + 4 + j]) * k;
    len += out[3 + j] * out[3 + j];
  }
  len = Math.sqrt(len) || 1;
  for (let j = 0; j < 4; j++) out[3 + j] /= len;
  return out;
}
