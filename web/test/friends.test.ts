import { test } from 'node:test';
import assert from 'node:assert/strict';
import { friendCode, readCode, showCode, cleanFriends, addFriend, mergeFriends, inviteLink, readInvite, thisWeek, untilNextWeek, runGhostPose, DAY_MS } from '../src/friends.ts';
import { friendCode as serverCode, weekOf } from '../../server/src/daily.ts';

test('the browser and the server work out the same friend code and week', async () => {
  for (const pid of ['abcdefghijklmnop', 'a1b2c3d4e5f6g7h8', 'zzzzzzzzzzzzzzzz']) assert.equal(await friendCode(pid), await serverCode(pid));
  for (const ms of [0, 20_794 * DAY_MS - 1, 20_794 * DAY_MS, 20_800 * DAY_MS + 5]) assert.equal(thisWeek(ms), weekOf(ms));
  // Sunday 23:59 before Monday 2026-12-07.
  assert.equal(untilNextWeek(20_794 * DAY_MS - 60_000), '1 MIN');
  assert.equal(untilNextWeek(20_794 * DAY_MS), '7 D 0 H');
});

test('codes are read however they are typed, and shown in two fours', async () => {
  const c = await friendCode('abcdefghijklmnop');
  assert.equal(readCode(showCode(c).toLowerCase()), c);
  assert.equal(readCode(` ${c.slice(0, 4)} ${c.slice(4)} `), c);
  assert.equal(readCode('ABCD-EFG0'), null, 'no zeros');
  assert.equal(readCode('short'), null);
});

test('the friends list: no repeats, not yourself, a cap, and merging two devices', () => {
  const list = cleanFriends([{ code: 'ABCD-EFGH', name: 'Ana' }, { code: 'abcdefgh', name: 'dup' }, { code: 'bad' }, 7]);
  assert.deepEqual(list, [{ code: 'ABCDEFGH', name: 'Ana' }]);
  assert.ok(!addFriend(list, 'MMMMMMMM', 'me', 'MMMMMMMM'));
  assert.ok(addFriend(list, 'ABCDEFGH', 'Ana B', ''));
  assert.equal(list[0].name, 'Ana B');
  const many = Array.from({ length: 60 }, (_, i) => ({ code: `AAAAAA${'23456789'[i % 8]}${'ABCDEFGHJK'[Math.floor(i / 8)]}`, name: '' }));
  assert.equal(cleanFriends(many).length, 50);
  assert.deepEqual(mergeFriends([{ code: 'ABCDEFGH', name: 'Ana' }], [{ code: 'ABCDEFGH', name: 'x' }, { code: 'HGFEDCBA', name: 'Bo' }]),
    [{ code: 'ABCDEFGH', name: 'Ana' }, { code: 'HGFEDCBA', name: 'Bo' }]);
});

test('invite links carry the code and name', () => {
  const link = inviteLink('https://apex.example/#room=AB12', 'ABCDEFGH', 'Ana Ö');
  assert.equal(link, 'https://apex.example/#friend=ABCDEFGH.Ana%20%C3%96');
  assert.deepEqual(readInvite(link.slice(link.indexOf('#'))), { code: 'ABCDEFGH', name: 'Ana Ö' });
  assert.equal(readInvite('#friend=nope'), null);
  assert.equal(readInvite('#room=AB12'), null);
});

test("a run's ghost moves between samples and holds at the finish", () => {
  const s = new Float32Array([0, 0, 0, 0, 0, 0, 0, 1, 0.05, 1, 0, 0, 0, 0, 0, 1, 0.1, 2, 0, 0, 0, 0, 0, 1]);
  assert.equal(runGhostPose(s, -1).length, 0);
  assert.ok(Math.abs(runGhostPose(s, 0.025)[0] - 0.5) < 1e-6);
  assert.ok(Math.abs(runGhostPose(s, 5)[0] - 2) < 1e-6, 'holds the last pose');
});
