import { test } from 'node:test';
import assert from 'node:assert/strict';
import { STATIONS, station, chartUrl, streamUrl, playable, credit, FADE_IN } from '../src/live-radio.ts';

const ok = { id: 'abc', title: ' Night Tide ', duration: 200, permalink: '/artist/night-tide', is_streamable: true, access: { stream: true }, user: { name: 'Neon Fox', handle: 'neonfox' } };

test('every station has a unique id and a genre', () => {
  assert.equal(new Set(STATIONS.map((s) => s.id)).size, STATIONS.length);
  for (const s of STATIONS) assert.ok(s.genre && s.name);
  assert.equal(station('house')?.genre, 'House');
  assert.equal(station('nope'), null);
  assert.equal(station(''), null);
});

test('chart and stream addresses name the app and escape the genre', () => {
  const u = chartUrl(station('dnb')!);
  assert.ok(u.startsWith('https://api.audius.co/v1/tracks/trending?'));
  assert.ok(u.includes('app_name=apex-garage'));
  assert.ok(u.includes('genre=Drum%20%26%20Bass'));
  assert.equal(streamUrl('a/b'), 'https://api.audius.co/v1/tracks/a%2Fb/stream?app_name=apex-garage');
});

test('only free, whole, normal-length songs are played', () => {
  const list = playable({ data: [
    ok,
    { ...ok, id: 'gated', is_stream_gated: true },
    { ...ok, id: 'locked', access: { stream: false } },
    { ...ok, id: 'gone', is_delete: true },
    { ...ok, id: 'short', duration: 30 },
    { ...ok, id: 'long', duration: 3600 },
    { ...ok, id: 5 },
    null,
  ] });
  assert.deepEqual(list.map((t) => t.id), ['abc']);
  assert.equal(list[0].title, 'Night Tide');
  assert.equal(list[0].link, 'https://audius.co/artist/night-tide');
  assert.equal(credit(list[0]), 'Night Tide · Neon Fox');
});

test('bad answers give no songs, missing artist falls back to the handle', () => {
  assert.deepEqual(playable(null), []);
  assert.deepEqual(playable({ data: 'x' }), []);
  const t = playable({ data: [{ ...ok, user: { handle: 'neonfox' }, permalink: 'https://evil.example' }] })[0];
  assert.equal(t.artist, 'neonfox');
  assert.equal(t.link, 'https://audius.co');
});

test('songs fade in', () => {
  assert.ok(FADE_IN >= 1);
});

import { upcoming } from '../src/player.ts';

test('up next wraps round the play order and never repeats the song playing', () => {
  assert.deepEqual(upcoming(2, 5, 8), [3, 4, 0, 1]);
  assert.deepEqual(upcoming(0, 10, 3), [1, 2, 3]);
  assert.deepEqual(upcoming(-1, 3, 8), [0, 1, 2]);
  assert.deepEqual(upcoming(0, 1, 8), []);
  assert.deepEqual(upcoming(0, 0, 8), []);
});
