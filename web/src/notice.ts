// Small pop-up notes in a corner of the screen, for the game server's state: online paused for today's free-plan
// limit, the server out of reach, a run waiting on its check, its board place. They never take the keyboard or
// the mouse away and make no sound. A note with the same key replaces the last one, so a retry loop shows one note.
//
// The free plan's daily limit answers with Cloudflare's own error page (error 1027), which carries none of our CORS
// headers, so the browser sees a failed fetch, the same as a dead network. `diagnose` tells them apart: if a
// `no-cors` request to the server gets any answer, the server's address answers but our code doesn't run there.

export type NoticeKind = 'info' | 'good' | 'warn' | 'bad';
/// Why a server call failed: no network here, the server's daily limit, or the server not answering at all.
export type Trouble = 'offline' | 'limit' | 'down';

export const DAY_MS = 86_400_000;

/// When the free plan's daily counts reset (00:00 UTC), as the player's own clock shows it: "5:30 AM".
export function backAt(now = Date.now(), locale?: string): string {
  const next = (Math.floor(now / DAY_MS) + 1) * DAY_MS;
  return new Date(next).toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' }).toUpperCase().replace(/\s/g, '\u00a0');
}

/// The words for a failed server call.
export function troubleText(t: Trouble, now = Date.now(), locale?: string): { kind: NoticeKind; title: string; body: string } {
  switch (t) {
    case 'offline':
      return { kind: 'bad', title: "YOU'RE OFFLINE", body: 'Online racing and boards come back when your connection does. Everything else still works.' };
    case 'limit':
      return { kind: 'warn', title: 'ONLINE IS PAUSED FOR TODAY', body: `The free server's daily limit is used up. It's back at ${backAt(now, locale)}. Offline modes still work.` };
    default:
      return { kind: 'bad', title: "CAN'T REACH THE SERVER", body: "The game server isn't answering right now. Offline modes still work; try again in a minute." };
  }
}

/// Read a failed call. `status` 0 means the fetch itself failed; `body` is the server's JSON when it sent some.
/// `reached` answers whether the server's address answers at all (see `diagnose`).
export function classify(status: number, body: Record<string, unknown>, online: boolean, reached: boolean): Trouble | null {
  if (!online) return 'offline';
  if (body.status === 'limit' || status === 1027) return 'limit';
  if (status === 429 && body.error === undefined) return 'limit';
  if (status === 0) return reached ? 'limit' : 'down';
  if (status === 502 || status === 503 || status === 504) return 'down';
  return null;
}

// ---------- The notes themselves (DOM) ----------

const shown = new Map<string, { el: HTMLElement; timer: number }>();
let box: HTMLElement | null = null;

function host(): HTMLElement {
  if (box && box.isConnected) return box;
  box = document.createElement('div');
  box.className = 'notices';
  box.setAttribute('role', 'status');
  box.setAttribute('aria-live', 'polite');
  document.body.append(box);
  return box;
}

/// Show a note. `key` replaces an earlier note with the same key; `ms` 0 keeps it until clicked or replaced.
export function notify(kind: NoticeKind, title: string, body = '', opts: { key?: string; ms?: number } = {}) {
  if (typeof document === 'undefined') return;
  const key = opts.key ?? `${title}`;
  const ms = opts.ms ?? 6000;
  const old = shown.get(key);
  const el = old?.el ?? document.createElement('div');
  if (old) clearTimeout(old.timer);
  el.className = `notice ${kind}`;
  const t = document.createElement('b');
  t.textContent = title;
  el.replaceChildren(t);
  if (body) {
    const p = document.createElement('span');
    p.textContent = body;
    el.append(p);
  }
  el.onclick = () => dismiss(key);
  if (!old) host().append(el);
  // Keep only the newest few.
  while (host().children.length > 3) {
    const first = host().firstElementChild as HTMLElement;
    const k = [...shown].find(([, v]) => v.el === first)?.[0];
    if (k) dismiss(k); else first.remove();
  }
  shown.set(key, { el, timer: ms > 0 ? window.setTimeout(() => dismiss(key), ms) : 0 });
}

export function dismiss(key: string) {
  const s = shown.get(key);
  if (!s) return;
  clearTimeout(s.timer);
  shown.delete(key);
  s.el.classList.add('out');
  setTimeout(() => s.el.remove(), 250);
}

// ---------- Working out what went wrong ----------

let lastCheck = { at: -Infinity, t: null as Trouble | null };

/// Does anything answer at the server's address? A `no-cors` request succeeds on any answer, our server's or
/// Cloudflare's limit page, and fails only when nothing answers.
async function reaches(base: string): Promise<boolean> {
  const ctl = new AbortController();
  const stop = setTimeout(() => ctl.abort(), 6000);
  try {
    await fetch(`${base}/`, { mode: 'no-cors', cache: 'no-store', signal: ctl.signal });
    return true;
  } catch {
    return false;
  } finally {
    clearTimeout(stop);
  }
}

/// Our server's own answer to `/`, read normally: if it comes back, the failure was a passing blip.
async function answers(base: string): Promise<boolean> {
  try { return (await fetch(`${base}/`, { cache: 'no-store' })).ok; } catch { return false; }
}

/// Work out why a call to `base` failed, and show the note for it. Checks at most every 30 seconds.
export async function diagnose(base: string, status = 0, body: Record<string, unknown> = {}): Promise<Trouble | null> {
  const online = typeof navigator === 'undefined' || navigator.onLine !== false;
  let t: Trouble | null;
  if (!online || status !== 0) {
    t = classify(status, body, online, true);
  } else if (performance.now() - lastCheck.at < 30_000) {
    t = lastCheck.t;
  } else {
    t = (await answers(base)) ? null : classify(0, {}, online, await reaches(base));
    lastCheck = { at: performance.now(), t };
  }
  if (t) {
    const w = troubleText(t);
    notify(w.kind, w.title, w.body, { key: 'server', ms: t === 'limit' ? 0 : 9000 });
  }
  return t;
}

/// Watch the browser's own network state: a note when it drops, another when it comes back.
export function watchNetwork() {
  if (typeof window === 'undefined') return;
  let wasOff = false;
  window.addEventListener('offline', () => {
    wasOff = true;
    const w = troubleText('offline');
    notify(w.kind, w.title, w.body, { key: 'server', ms: 0 });
  });
  window.addEventListener('online', () => {
    if (!wasOff) return;
    wasOff = false;
    lastCheck = { at: -Infinity, t: null };
    notify('good', 'BACK ONLINE', '', { key: 'server', ms: 3000 });
  });
}
