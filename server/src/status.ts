// What the server says when Cloudflare's free-plan allowance runs out inside it (Durable Object requests or
// duration for the day). The browser shows "online is paused for today" from `status: 'limit'` (web/src/notice.ts).
// The Worker's own daily request limit never reaches this code: Cloudflare answers those itself (error 1027).

export const DAY_MS = 86_400_000;

/// Does this error mean a daily allowance is used up?
export function isLimit(e: unknown): boolean {
  const m = e instanceof Error ? e.message : String(e);
  return /exceeded|free tier|limit|quota|overloaded/i.test(m);
}

/// The answer for an error thrown while handling a request: 503 with when the allowance comes back (00:00 UTC).
export function troubleBody(e: unknown, now = Date.now()): { error: string; status: 'limit' | 'busy'; back: number } {
  const limit = isLimit(e);
  return {
    error: limit ? "Today's free server allowance is used up. Online is back at 00:00 UTC." : 'The server hit a problem. Try again in a minute.',
    status: limit ? 'limit' : 'busy',
    back: limit ? (Math.floor(now / DAY_MS) + 1) * DAY_MS : now + 60_000,
  };
}
