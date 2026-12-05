import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { Tape, FILE_TRACKS, GEN_TRACKS } from '../src/tape.ts';

const tracks = [...FILE_TRACKS, ...GEN_TRACKS];

test('tape: play/pause, next wraps and plays, stop', () => {
  const t = new Tape(tracks);
  assert.equal(t.state, 'play');
  t.toggle(); assert.equal(t.state, 'pause');
  t.toggle(); assert.equal(t.state, 'play');
  t.stop(); assert.equal(t.state, 'stop');
  t.next(); assert.equal(t.index, 1); assert.equal(t.state, 'play');
  t.index = tracks.length - 1; t.next(); assert.equal(t.index, 0);
});

test('tape: remembers its place and a stop, ignores a stale index', () => {
  const t = new Tape(tracks);
  t.next(); t.next(); t.stop();
  const u = new Tape(tracks);
  u.load(t.save());
  assert.equal(u.index, 2); assert.equal(u.state, 'stop');
  const v = new Tape(tracks);
  v.load({ index: 999 });
  assert.equal(v.index, 0); assert.equal(v.state, 'play');
});

test('tape: every song ships, is small, and is credited as CC0', () => {
  const credits = readFileSync(new URL('../music/CREDITS.md', import.meta.url), 'utf8');
  assert.ok(FILE_TRACKS.length > 0);
  for (const tr of FILE_TRACKS) {
    assert.equal(tr.kind, 'file');
    if (tr.kind !== 'file') continue;
    const f = new URL(`../${tr.url}`, import.meta.url);
    assert.ok(existsSync(f), tr.url);
    assert.ok(statSync(f).size < 2_000_000, `${tr.url} under 2 MB`);
    assert.ok(credits.includes(tr.url.replace('music/', '')) && credits.includes(tr.title), `${tr.title} credited`);
    assert.ok(tr.plays >= 1);
  }
});

test('tape: a generated track for the road and one per mood', () => {
  assert.equal(GEN_TRACKS[0].kind === 'gen' && GEN_TRACKS[0].mood, -1);
  assert.equal(GEN_TRACKS.length, 8);
});
