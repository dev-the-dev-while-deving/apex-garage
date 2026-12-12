import { test } from 'node:test';
import assert from 'node:assert/strict';
import { songName, shuffled, musicLevel } from '../src/own-music.ts';

test('song names come from file names', () => {
  assert.equal(songName('01_Night_Drive.mp3'), '01 Night Drive');
  assert.equal(songName('a.flac'), 'a');
  assert.equal(songName('.mp3'), 'Untitled');
  assert.equal(songName(`${'x'.repeat(60)}.ogg`).length, 48);
});

test('the shuffle plays every song once, the same way for the same seed', () => {
  const a = shuffled(12, 42);
  assert.deepEqual([...a].sort((x, y) => x - y), Array.from({ length: 12 }, (_, i) => i));
  assert.deepEqual(shuffled(12, 42), a);
  assert.notDeepEqual(shuffled(12, 43), a);
  assert.deepEqual(shuffled(0, 1), []);
});

test('the music is quieter while paused and never past full', () => {
  assert.equal(musicLevel(0.5, false), 0.5);
  assert.equal(musicLevel(0.5, true), 0.2);
  assert.equal(musicLevel(3, false), 1);
});
