// The community side of the server as plain functions (no Cloudflare APIs), so they can be tested in Node:
// account tokens, the share hub's ranking and listing rules, rate limits, and the checks that keep votes and
// uploads honest.

/// An account token: the account id (32 hex digits, the same id the player's ratings are filed under) and a
/// secret (64 hex digits) only the player's devices know. The server keeps a hash of the secret, never the secret.
export function parseToken(token: unknown): { id: string; secret: string } | null {
  const m = /^([0-9a-f]{32})\.([0-9a-f]{64})$/.exec(String(token ?? '').trim());
  return m ? { id: m[1], secret: m[2] } : null;
}

export function bearer(req: { headers: { get(name: string): string | null } }) {
  const h = req.headers.get('authorization') ?? '';
  return parseToken(h.startsWith('Bearer ') ? h.slice(7) : '');
}

export async function sha256Hex(text: string): Promise<string> {
  const d = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
  return Array.from(new Uint8Array(d), (b) => b.toString(16).padStart(2, '0')).join('');
}

/// Compare two equal-length strings in time that doesn't depend on where they differ.
export function sameText(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let d = 0;
  for (let i = 0; i < a.length; i++) d |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return d === 0;
}

/// A display name: letters, digits, spaces and a little punctuation, up to 16 characters. Rude names become the
/// fallback.
export function cleanName(name: unknown, fallback = 'DRIVER'): string {
  return cleanText(name, 16, fallback);
}

/// Any text other players see (names, track names, build and car names): letters, digits, spaces and a little
/// punctuation, at most `max` characters, never rude (then `fallback`). Nothing in it can be read as HTML.
export function cleanText(v: unknown, max: number, fallback: string, extra = ''): string {
  const allowed = new RegExp(`[^\\p{L}\\p{N} _.\\-${extra}]`, 'gu');
  const s = String(v ?? '').slice(0, max * 4).replace(allowed, '').replace(/\s+/g, ' ').trim().slice(0, max);
  return s && !isRude(s) ? s : fallback;
}

/// Words no name may contain anywhere inside a word (after undoing look-alike digits and dropping punctuation).
/// Only words that don't hide inside ordinary ones, so "class", "Scunthorpe" and "Mitsubishi" stay fine. A short
/// list on purpose: it stops the obvious; players can still report builds, and names can be changed.
const RUDE = [
  'fuck', 'fuk', 'shit', 'nigger', 'nigga', 'faggot', 'bitch', 'whore', 'slut', 'retard', 'nazi', 'hitler',
  'kike', 'penis', 'vagina', 'pussy', 'porn', 'wank', 'twat', 'bastard', 'dildo', 'jizz', 'boob', 'molest',
  'motherf', 'killyourself',
];
/// Worst words, caught even when spaced out ("f u c k").
const RUDE_SPACED = ['fuck', 'nigger', 'nigga', 'faggot'];
/// Words that are only rude on their own, not inside another word (grape, torpedo, cucumber, canal, and any word
/// starting "cunt", which Scunthorpe doesn't).
const RUDE_WORDS = [
  'ass', 'arse', 'dick', 'cock', 'fag', 'spic', 'chink', 'tit', 'tits', 'sex', 'cum', 'anal', 'rape', 'raped',
  'rapist', 'pedo', 'paedo', 'kys', 'heil', 'kkk', 'nonce', 'fck', 'stfu',
];
const LOOKALIKE: Record<string, string> = { '0': 'o', '1': 'i', '3': 'e', '4': 'a', '5': 's', '7': 't', '8': 'b', '9': 'g', '$': 's', '@': 'a' };

export function isRude(text: string): boolean {
  const lower = text.toLowerCase().normalize('NFKD').replace(/[\u0300-\u036f]/g, '');
  const plain = lower.replace(/[0-9$@]/g, (c) => LOOKALIKE[c] ?? c);
  const words = plain.split(/\s+/).map((w) => w.replace(/[^a-z]/g, '')).filter(Boolean);
  if (words.some((w) => RUDE.some((r) => w.includes(r)))) return true;
  if (words.some((w) => RUDE_WORDS.includes(w) || /^(ass|arse|dick|cock)(hole|head|face|wipe)s?$/.test(w) || /^cunt/.test(w))) return true;
  const squashed = words.join('');
  return RUDE_SPACED.some((r) => squashed.includes(r));
}

/// Fixed-window counters: at most `limit` hits per key in each window. Used to slow down account creation,
/// uploads and votes from one player or one address.
export class Limiter {
  private hits = new Map<string, { until: number; n: number }>();
  private lastSweep = -Infinity;
  private readonly maxEntries: number;
  private readonly sweepIntervalMs: number;

  constructor(maxEntries = 10_000, sweepIntervalMs = 60_000) {
    this.maxEntries = Math.max(1, Math.floor(maxEntries));
    this.sweepIntervalMs = Math.max(0, sweepIntervalMs);
  }

  get size(): number {
    return this.hits.size;
  }

  /// Count a hit; false when the key is over its limit for this window.
  hit(key: string, limit: number, windowMs: number, now = Date.now()): boolean {
    const h = this.hits.get(key);
    if (h) {
      if (now < h.until) {
        if (h.n >= limit) return false;
        h.n++;
        return true;
      }
      this.hits.delete(key);
    } else if (this.hits.size >= this.maxEntries) {
      if (now - this.lastSweep >= this.sweepIntervalMs) this.sweep(now);
      if (this.hits.size >= this.maxEntries) this.evictOne(now);
    }
    this.hits.set(key, { until: now + windowMs, n: 1 });
    return true;
  }

  private sweep(now: number) {
    this.lastSweep = now;
    for (const [k, h] of this.hits) if (now >= h.until) this.hits.delete(k);
  }

  /// Evict one entry when at capacity, preferring an expired or soonest-expiring entry near the front
  /// of insertion order so short-window bursts do not displace long-window counters.
  private evictOne(now: number) {
    let victim: string | undefined;
    let earliest = Infinity;
    let checked = 0;
    for (const [k, h] of this.hits) {
      if (now >= h.until) {
        this.hits.delete(k);
        return;
      }
      if (h.until < earliest) {
        earliest = h.until;
        victim = k;
      }
      if (++checked >= 16) break;
    }
    if (victim !== undefined) this.hits.delete(victim);
  }
}

/// Escape SQLite LIKE wildcards (`%`, `_`, `\`) for queries using `ESCAPE '\'`.
export function escapeLike(s: string): string {
  return s.replace(/[\\%_]/g, '\\$&');
}

/// Stars a build needs to be trusted: a few votes are pulled towards an average 3 stars, so one 5-star vote
/// doesn't top the list (a Bayesian average with the weight of 5 votes).
export const PRIOR_VOTES = 5;
export const PRIOR_STARS = 3;
export function hubScore(starSum: number, votes: number): number {
  return (starSum + PRIOR_STARS * PRIOR_VOTES) / (votes + PRIOR_VOTES);
}

/// Hidden from the hub once this many different players report it.
export const HIDE_AFTER_REPORTS = 3;
/// A new account waits this long before its votes count (so making accounts to vote doesn't pay).
export const VOTE_AFTER_MS = 60 * 60_000;

export interface Voter { id: string; created: number }

/// Why a report can't be made, or null when it can. New accounts wait like voters do, so a few fresh accounts
/// can't hide someone's build.
export function reportRefusal(reporter: Voter, author: string, now = Date.now()): string | null {
  if (reporter.id === author) return 'That is your own build.';
  if (now - reporter.created < VOTE_AFTER_MS) return 'New accounts can report builds an hour after they are made.';
  return null;
}

/// Why a vote can't be cast, or null when it can.
export function voteRefusal(voter: Voter, author: string, stars: unknown, now = Date.now()): string | null {
  if (voter.id === author) return 'You can\'t rate your own build.';
  if (now - voter.created < VOTE_AFTER_MS) return 'New accounts can rate builds an hour after they are made.';
  if (!Number.isInteger(stars) || (stars as number) < 1 || (stars as number) > 5) return 'Rate from 1 to 5 stars.';
  return null;
}

export const CLASS_IDS = ['D', 'C', 'B', 'A', 'S1', 'S2', 'X'];
/// `efficient`: least fuel energy per km on the NEDC drive cycle (the efficiency board, best read per class).
export const SORTS = ['top', 'new', 'downloads', 'efficient'] as const;
export type Sort = (typeof SORTS)[number];

/// What a hub listing asks for, made safe.
export function hubQuery(params: URLSearchParams): { sort: Sort; cls: string; car: string; q: string; offset: number } {
  const sort = (SORTS as readonly string[]).includes(params.get('sort') ?? '') ? (params.get('sort') as Sort) : 'top';
  const cls = CLASS_IDS.includes(params.get('class') ?? '') ? params.get('class')! : '';
  const car = /^[a-z0-9._-]{1,64}$/i.test(params.get('car') ?? '') ? params.get('car')! : '';
  const q = (params.get('q') ?? '').replace(/[^\p{L}\p{N} _.-]/gu, '').trim().slice(0, 32).toUpperCase();
  const offset = Math.max(0, Math.min(10_000, Math.floor(Number(params.get('offset')) || 0)));
  return { sort, cls, car, q, offset };
}

/// A short id for a hub item (10 characters, no look-alike letters).
export function itemId(): string {
  const abc = 'abcdefghjkmnpqrstuvwxyz23456789';
  return Array.from(crypto.getRandomValues(new Uint8Array(10)), (b) => abc[b % abc.length]).join('');
}

/// The parts of a shared build the hub keeps and serves (the rest of an upload is dropped).
export interface HubPayload {
  name: string;
  car: string;
  build: Record<string, string>;
  paint: Record<string, unknown>;
  parts: Record<string, string>;
}

const ID = /^[a-z0-9][a-z0-9._-]{0,63}$/i;
/// Largest imported part file in a shared build, and all of them together, characters.
export const MAX_PART = 64 * 1024;
export const MAX_PARTS_TOTAL = 256 * 1024;
const SLOT = /^[a-z]+(\.[a-z]+)?$/;
const HEX = /^#[0-9a-f]{6}$/i;
const PATTERNS = ['plain', 'twin_stripes', 'centre_stripe', 'side_stripe', 'two_tone', 'hoop'];

/// Keep only the expected fields of an uploaded build. Null when it isn't a build at all.
export function cleanPayload(v: unknown): HubPayload | null {
  if (!v || typeof v !== 'object') return null;
  const o = v as Record<string, unknown>;
  if (typeof o.car !== 'string' || !ID.test(o.car)) return null;
  const build: Record<string, string> = {};
  for (const [slot, id] of Object.entries((o.build ?? {}) as Record<string, unknown>)) {
    if (SLOT.test(slot) && typeof id === 'string' && ID.test(id)) build[slot] = id;
  }
  const parts: Record<string, string> = {};
  let total = 0;
  for (const [id, text] of Object.entries((o.parts ?? {}) as Record<string, unknown>)) {
    if (typeof text !== 'string' || !Object.values(build).includes(id)) continue;
    if (text.length > MAX_PART || (total += text.length) > MAX_PARTS_TOTAL) return null;
    parts[id] = text;
  }
  const p = (o.paint ?? {}) as Record<string, unknown>;
  const paint: Record<string, unknown> = {
    paint: HEX.test(String(p.paint)) ? String(p.paint).toLowerCase() : '#d92924',
    pattern: PATTERNS.includes(String(p.pattern)) ? p.pattern : 'plain',
    stripe: HEX.test(String(p.stripe)) ? String(p.stripe).toLowerCase() : '#f2f2f2',
    width: typeof p.width === 'number' && Number.isFinite(p.width) ? Math.min(0.4, Math.max(0.06, p.width)) : 0.16,
    number: Number.isInteger(p.number) && (p.number as number) >= 0 && (p.number as number) <= 99 ? p.number : null,
    roundel: HEX.test(String(p.roundel)) ? String(p.roundel).toLowerCase() : '#f2f2f2',
  };
  const name = cleanText(o.name, 32, 'SHARED BUILD', "'").toUpperCase();
  return { name, car: o.car, build, paint, parts };
}

/// A fingerprint of what a build is (its car, parts and part files), so the same build isn't listed twice.
export async function buildFingerprint(p: HubPayload): Promise<string> {
  const slots = Object.keys(p.build).sort();
  const text = JSON.stringify([p.car, slots.map((s) => [s, p.build[s], p.parts[p.build[s]] ?? ''])]);
  return (await sha256Hex(text)).slice(0, 32);
}

/// How often one connection may send messages to a room: at most `limit` in any `windowMs`. The game sends about
/// ten a second while racing; a connection that floods is closed.
export class MessageBudget {
  private start = 0;
  private n = 0;
  private limit: number;
  private windowMs: number;
  constructor(limit = 60, windowMs = 1000) {
    this.limit = limit;
    this.windowMs = windowMs;
  }

  /// Count one message; false when this connection has sent too many.
  take(now = Date.now()): boolean {
    if (now - this.start >= this.windowMs) {
      this.start = now;
      this.n = 0;
    }
    return ++this.n <= this.limit;
  }
}
