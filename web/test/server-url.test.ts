import { test } from 'node:test';
import assert from 'node:assert/strict';
import { testServer } from '../src/server-url.ts';

test('a ?server= link can only point the game at a server on this computer', () => {
  const live = 'apex-garage-five.vercel.app';
  assert.equal(testServer('https://evil.example', live), '');
  assert.equal(testServer('http://localhost:8787', live), 'http://localhost:8787');
  assert.equal(testServer('http://127.0.0.1:8787', live), 'http://127.0.0.1:8787');
  assert.equal(testServer('https://my-test.workers.dev', 'localhost'), 'https://my-test.workers.dev');
  assert.equal(testServer('javascript:alert(1)', 'localhost'), '');
  assert.equal(testServer('not a url', live), '');
  assert.equal(testServer(null, live), '');
});
