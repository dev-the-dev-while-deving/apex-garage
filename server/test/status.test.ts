import { test } from 'node:test';
import assert from 'node:assert/strict';
import { isLimit, troubleBody, DAY_MS } from '../src/status.ts';

test('a used-up free allowance answers with status limit and when it comes back', () => {
  const now = 20_000 * DAY_MS + 5_000;
  const e = new Error('Exceeded allowed volume of requests in Durable Objects free tier.');
  assert.ok(isLimit(e));
  assert.deepEqual(troubleBody(e, now).status, 'limit');
  assert.equal(troubleBody(e, now).back, 20_001 * DAY_MS);
  assert.equal(troubleBody(new Error('boom'), now).status, 'busy');
});
