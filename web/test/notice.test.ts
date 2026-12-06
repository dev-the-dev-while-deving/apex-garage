import { test } from 'node:test';
import assert from 'node:assert/strict';
import { backAt, classify, troubleText, DAY_MS } from '../src/notice.ts';

test('a failed call is read as offline, the daily limit, or the server down', () => {
  assert.equal(classify(0, {}, false, false), 'offline');
  // Cloudflare's limit page has no CORS headers: the fetch fails, but something answers at the address.
  assert.equal(classify(0, {}, true, true), 'limit');
  assert.equal(classify(0, {}, true, false), 'down');
  assert.equal(classify(503, { status: 'limit' }, true, true), 'limit');
  assert.equal(classify(503, { status: 'busy' }, true, true), 'down');
  // Our own per-player limits carry their own message: not the daily limit.
  assert.equal(classify(429, { error: 'Too many runs sent from here.' }, true, true), null);
  assert.equal(classify(404, {}, true, true), null);
});

test('the limit note says when online is back, in the player\'s time', () => {
  const now = 20_000 * DAY_MS + 10 * 3_600_000; // 10:00 UTC
  assert.match(backAt(now, 'en-US'), /^\d{1,2}:\d{2}\s?(AM|PM)$/);
  const next = new Date((20_001) * DAY_MS);
  assert.equal(backAt(now, 'en-US'), next.toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' }).toUpperCase().replace(/\s/g, '\u00a0'));
  assert.match(troubleText('limit', now, 'en-US').body, /back at/);
  assert.match(troubleText('offline').body, /still works/);
});
