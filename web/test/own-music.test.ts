import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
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

test('the music picker uses a native button trigger and live regions for count and errors', () => {
  const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
  const css = readFileSync(new URL('../style.css', import.meta.url), 'utf8');
  const main = readFileSync(new URL('../src/main.ts', import.meta.url), 'utf8');

  // Native focusable button replaces non-focusable label[for="own-files"]; file input remains hidden (single focus stop).
  assert.doesNotMatch(html, /<label[^>]*for="own-files"/);
  assert.match(html, /<button\s+type="button"\s+class="btn small"\s+id="own-add">ADD MUSIC FILES<\/button>/);
  assert.match(html, /<input\s+type="file"\s+id="own-files"[^>]*\bhidden\b/);

  // Count status uses polite atomic live region; error uses mounted assertive alert region without hidden.
  assert.match(html, /id="own-count"[^>]*role="status"[^>]*aria-live="polite"[^>]*aria-atomic="true"/);
  const errorTag = html.match(/<p[^>]*id="own-error"[^>]*><\/p>/)?.[0];
  assert.ok(errorTag, 'expected mounted empty #own-error element');
  assert.match(errorTag, /\bclass="warn"/);
  assert.match(errorTag, /\brole="alert"/);
  assert.match(errorTag, /\baria-live="assertive"/);
  assert.doesNotMatch(errorTag, /\bhidden\b/);

  // Empty #own-error collapses visually without display: none so screen readers keep the alert region registered.
  const emptyRule = css.match(/#own-error:empty\s*\{([^}]*)\}/)?.[1];
  assert.ok(emptyRule, 'expected #own-error:empty CSS rule');
  assert.match(emptyRule, /height:\s*0/);
  assert.doesNotMatch(emptyRule, /display:\s*none/);

  // main.ts wires #own-add click synchronously to #own-files.click(), skips redundant #own-count writes,
  // and routes upload errors to #own-error instead of hidden #hud-message via flash().
  assert.match(main, /\$\('own-add'\)\.onclick\s*=\s*\(\)\s*=>\s*\$\<HTMLInputElement\>\('own-files'\)\.click\(\)/);
  assert.match(main, /if\s*\(el\.textContent\s*!==\s*label\)\s*el\.textContent\s*=\s*label/);
  assert.match(main, /showOwnError\('NO MUSIC FILES IN THAT PICK'\)/);
  assert.match(main, /showOwnError\('COULD NOT KEEP THOSE FILES IN THIS BROWSER'\)/);
  assert.doesNotMatch(main, /flash\('NO MUSIC FILES IN THAT PICK'/);
  assert.doesNotMatch(main, /flash\('COULD NOT KEEP THOSE FILES IN THIS BROWSER'/);
});
