/// World codes: a run's seed written as seven easy-to-read characters (Crockford base 32, no I, L, O or U),
/// like "7Q2-KX9D". Share one and a friend drives exactly the same world: same regions, same roads, same land.

const ALPHABET = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';

/// The code for a 32-bit seed: seven characters, with a dash after the third.
export function worldCode(seed: number): string {
  let v = seed >>> 0;
  let out = '';
  for (let i = 0; i < 7; i++) {
    out = ALPHABET[v % 32] + out;
    v = Math.floor(v / 32);
  }
  return `${out.slice(0, 3)}-${out.slice(3)}`;
}

/// The seed a typed code stands for, or null if it isn't one. Forgiving: case, spaces and dashes are ignored,
/// and O, I and L read as 0, 1 and 1.
export function parseWorldCode(text: string): number | null {
  const clean = text
    .toUpperCase()
    .replace(/[\s-]/g, '')
    .replace(/O/g, '0')
    .replace(/[IL]/g, '1');
  if (!/^[0-9A-HJKMNP-TV-Z]{7}$/.test(clean)) return null;
  let v = 0;
  for (const ch of clean) v = v * 32 + ALPHABET.indexOf(ch);
  return v <= 0xffffffff ? v : null;
}

/// The world asked for in the page's address (`?world=7Q2-KX9D`), if any.
export function worldFromUrl(search: string): number | null {
  const code = new URLSearchParams(search).get('world');
  return code ? parseWorldCode(code) : null;
}

/// A link that opens the game in a world.
export function worldLink(origin: string, path: string, seed: number): string {
  return `${origin}${path}?world=${worldCode(seed)}`;
}

/// The day's shared road: the same world for everyone on a given UTC day, so a night can be compared.
export function dailySeed(date: Date): number {
  const day = date.getUTCFullYear() * 10000 + (date.getUTCMonth() + 1) * 100 + date.getUTCDate();
  // A 32-bit mix of the day number, so neighbouring days give unrelated worlds.
  let h = (day ^ 0x5bd1e995) >>> 0;
  h = Math.imul(h ^ (h >>> 16), 0x45d9f3b) >>> 0;
  h = Math.imul(h ^ (h >>> 16), 0x45d9f3b) >>> 0;
  return (h ^ (h >>> 16)) >>> 0;
}
