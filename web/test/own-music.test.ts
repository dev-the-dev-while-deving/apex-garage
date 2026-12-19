import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { OwnMusic, songName, shuffled, musicLevel } from '../src/own-music.ts';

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

// ---------- In-memory IndexedDB stub for OwnMusic storage tests ----------

interface StoreData {
  keyPath: string;
  autoIncrement: boolean;
  nextKey: number;
  records: Map<number, Record<string, unknown>>;
}

interface DbData {
  version: number;
  stores: Map<string, StoreData>;
}

interface DbOp {
  store: string;
  op: 'getAll' | 'get' | 'add' | 'put' | 'clear' | 'openCursor';
  key?: number;
}

interface TxRecord {
  stores: string[];
  mode: string;
}

function createFakeIndexedDB() {
  const dbs = new Map<string, DbData>();
  const ops: DbOp[] = [];
  const txs: TxRecord[] = [];

  function makeTransaction(db: DbData, storeNames: string[], mode: string, onComplete?: () => void) {
    const allowed = new Set(storeNames);
    let pending = 0;
    let settled = false;

    const tx = {
      mode,
      error: null as Error | null,
      oncomplete: null as (() => void) | null,
      onerror: null as (() => void) | null,
      onabort: null as (() => void) | null,
      objectStore(name: string) {
        if (!allowed.has(name) && mode !== 'versionchange') {
          throw new Error(`Store ${name} is not in transaction scope`);
        }
        const store = db.stores.get(name);
        if (!store) throw new Error(`Store ${name} does not exist`);
        return makeStoreHandle(name, store);
      },
    };

    function maybeComplete() {
      if (settled || pending > 0) return;
      settled = true;
      queueMicrotask(() => {
        if (pending > 0) {
          settled = false;
          return;
        }
        tx.oncomplete?.();
        onComplete?.();
      });
    }

    function schedule<T>(run: () => T) {
      pending++;
      const req = {
        result: undefined as T,
        error: null as Error | null,
        onsuccess: null as (() => void) | null,
        onerror: null as (() => void) | null,
      };
      queueMicrotask(() => {
        try {
          req.result = run();
          req.onsuccess?.();
        } catch (err) {
          req.error = err as Error;
          tx.error = err as Error;
          req.onerror?.();
          tx.onerror?.();
        } finally {
          pending--;
          maybeComplete();
        }
      });
      return req;
    }

    function makeStoreHandle(name: string, store: StoreData) {
      return {
        getAll() {
          ops.push({ store: name, op: 'getAll' });
          return schedule(() => [...store.records.values()].map((r) => ({ ...r })));
        },
        get(key: number) {
          ops.push({ store: name, op: 'get', key });
          return schedule(() => {
            const found = store.records.get(key);
            return found ? { ...found } : undefined;
          });
        },
        add(value: Record<string, unknown>) {
          if (mode === 'readonly') throw new Error('ReadOnlyError');
          ops.push({ store: name, op: 'add' });
          return schedule(() => {
            const copy = { ...value };
            let key = copy[store.keyPath] as number | undefined;
            if (key === undefined) {
              if (!store.autoIncrement) throw new Error('DataError: missing key');
              key = store.nextKey++;
              copy[store.keyPath] = key;
            } else if (store.autoIncrement && key >= store.nextKey) {
              store.nextKey = Math.floor(key) + 1;
            }
            if (store.records.has(key)) throw new Error('ConstraintError');
            store.records.set(key, copy);
            return key;
          });
        },
        put(value: Record<string, unknown>) {
          if (mode === 'readonly') throw new Error('ReadOnlyError');
          ops.push({ store: name, op: 'put' });
          return schedule(() => {
            const copy = { ...value };
            let key = copy[store.keyPath] as number | undefined;
            if (key === undefined) {
              if (!store.autoIncrement) throw new Error('DataError: missing key');
              key = store.nextKey++;
              copy[store.keyPath] = key;
            } else if (store.autoIncrement && key >= store.nextKey) {
              store.nextKey = Math.floor(key) + 1;
            }
            store.records.set(key, copy);
            return key;
          });
        },
        clear() {
          if (mode === 'readonly') throw new Error('ReadOnlyError');
          ops.push({ store: name, op: 'clear' });
          return schedule(() => {
            store.records.clear();
            return undefined;
          });
        },
        openCursor() {
          ops.push({ store: name, op: 'openCursor' });
          const entries = [...store.records.entries()].sort((a, b) => a[0] - b[0]);
          let idx = 0;
          pending++;
          const req = {
            result: null as { key: number; value: Record<string, unknown>; continue: () => void } | null,
            error: null as Error | null,
            onsuccess: null as (() => void) | null,
            onerror: null as (() => void) | null,
          };
          const step = () => {
            queueMicrotask(() => {
              if (idx < entries.length) {
                const [key, value] = entries[idx++];
                req.result = {
                  key,
                  value: { ...value },
                  continue() {
                    pending++;
                    step();
                  },
                };
              } else {
                req.result = null;
              }
              req.onsuccess?.();
              pending--;
              maybeComplete();
            });
          };
          step();
          return req;
        },
      };
    }

    if (mode !== 'versionchange') {
      txs.push({ stores: [...storeNames], mode });
      queueMicrotask(maybeComplete);
    }

    return { tx, finishUpgradeIfIdle: maybeComplete };
  }

  function makeDbHandle(db: DbData) {
    return {
      get version() {
        return db.version;
      },
      objectStoreNames: {
        contains(name: string) {
          return db.stores.has(name);
        },
      },
      createObjectStore(name: string, opts?: { keyPath?: string; autoIncrement?: boolean }) {
        const store: StoreData = {
          keyPath: opts?.keyPath ?? 'id',
          autoIncrement: opts?.autoIncrement ?? false,
          nextKey: 1,
          records: new Map(),
        };
        db.stores.set(name, store);
        return {
          put(value: Record<string, unknown>) {
            const copy = { ...value };
            let key = copy[store.keyPath] as number | undefined;
            if (key === undefined) {
              key = store.nextKey++;
              copy[store.keyPath] = key;
            } else if (store.autoIncrement && key >= store.nextKey) {
              store.nextKey = Math.floor(key) + 1;
            }
            store.records.set(key, copy);
            ops.push({ store: name, op: 'put' });
            return { result: key, onsuccess: null as (() => void) | null };
          },
        };
      },
      deleteObjectStore(name: string) {
        db.stores.delete(name);
      },
      transaction(storeNames: string | string[], mode = 'readonly') {
        const list = Array.isArray(storeNames) ? storeNames : [storeNames];
        return makeTransaction(db, list, mode).tx;
      },
      close() {},
    };
  }

  const fakeIDB = {
    open(name: string, version = 1) {
      const req = {
        result: null as ReturnType<typeof makeDbHandle> | null,
        transaction: null as ReturnType<typeof makeTransaction>['tx'] | null,
        error: null as Error | null,
        onupgradeneeded: null as (() => void) | null,
        onsuccess: null as (() => void) | null,
        onerror: null as (() => void) | null,
      };
      queueMicrotask(() => {
        let db = dbs.get(name);
        if (!db) {
          db = { version: 0, stores: new Map() };
          dbs.set(name, db);
        }
        const handle = makeDbHandle(db);
        req.result = handle;
        if (db.version < version) {
          db.version = version;
          const { tx, finishUpgradeIfIdle } = makeTransaction(db, [...db.stores.keys()], 'versionchange', () => {
            req.transaction = null;
            req.onsuccess?.();
          });
          req.transaction = tx;
          try {
            req.onupgradeneeded?.();
            finishUpgradeIfIdle();
          } catch (err) {
            req.error = err as Error;
            req.onerror?.();
          }
        } else {
          req.onsuccess?.();
        }
      });
      return req;
    },
  };

  return {
    indexedDB: fakeIDB as unknown as IDBFactory,
    dbs,
    ops,
    txs,
    resetLogs() {
      ops.length = 0;
      txs.length = 0;
    },
    seedV1(name: string, rows: { id: number; name: string; blob: Blob }[]) {
      const records = new Map<number, Record<string, unknown>>();
      let maxId = 0;
      for (const r of rows) {
        records.set(r.id, { id: r.id, name: r.name, blob: r.blob });
        if (r.id > maxId) maxId = r.id;
      }
      dbs.set(name, {
        version: 1,
        stores: new Map([
          ['songs', { keyPath: 'id', autoIncrement: true, nextKey: maxId + 1, records }],
        ]),
      });
    },
  };
}

function makeAudioFile(name: string, bytes = 'audio-data'): File {
  return new File([bytes], name, { type: 'audio/mpeg' });
}

test('v1-to-v2 upgrade migrates songs into meta and blobs via cursor and deletes legacy store', async (t) => {
  const fake = createFakeIndexedDB();
  const prevIDB = globalThis.indexedDB;
  globalThis.indexedDB = fake.indexedDB;
  t.after(() => { globalThis.indexedDB = prevIDB; });

  const blob1 = new Blob(['first-track'], { type: 'audio/mpeg' });
  const blob2 = new Blob(['second-track'], { type: 'audio/flac' });
  fake.seedV1('apex-music', [
    { id: 1, name: 'Midnight Run', blob: blob1 },
    { id: 5, name: 'Coastal Highway', blob: blob2 },
  ]);

  const music = new OwnMusic();
  await music.load();

  const db = fake.dbs.get('apex-music')!;
  assert.equal(db.version, 2);
  assert.equal(db.stores.has('songs'), false);
  assert.equal(db.stores.has('meta'), true);
  assert.equal(db.stores.has('blobs'), true);
  assert.deepEqual(music.tracks, [
    { id: 1, name: 'Midnight Run' },
    { id: 5, name: 'Coastal Highway' },
  ]);

  // Meta records contain only { id, name } with no blob payloads.
  assert.deepEqual(db.stores.get('meta')!.records.get(1), { id: 1, name: 'Midnight Run' });
  assert.deepEqual(db.stores.get('meta')!.records.get(5), { id: 5, name: 'Coastal Highway' });
  assert.equal(db.stores.get('blobs')!.records.get(1)?.blob, blob1);
  assert.equal(db.stores.get('blobs')!.records.get(5)?.blob, blob2);

  // Subsequent add() generates a non-colliding ID > 5 and preserves migrated tracks.
  const added = await music.add([makeAudioFile('03_Sunrise.mp3', 'third-track')]);
  assert.equal(added, 1);
  assert.equal(music.tracks.length, 3);
  assert.ok(music.tracks[2].id > 5);
  assert.equal(music.tracks[2].name, '03 Sunrise');
});

test('load() and add() never read blobs, and add() appends without rescanning meta', async (t) => {
  const fake = createFakeIndexedDB();
  const prevIDB = globalThis.indexedDB;
  globalThis.indexedDB = fake.indexedDB;
  t.after(() => { globalThis.indexedDB = prevIDB; });

  const music = new OwnMusic();
  await music.load();
  fake.resetLogs();

  const count1 = await music.add([
    makeAudioFile('01_Night_Drive.mp3', 'one'),
    makeAudioFile('02_Tunnel.flac', 'two'),
    new File(['ignored'], 'notes.txt', { type: 'text/plain' }),
  ]);
  assert.equal(count1, 2);
  assert.deepEqual(music.tracks.map((tr) => tr.name), ['01 Night Drive', '02 Tunnel']);
  assert.equal(fake.ops.filter((o) => o.store === 'blobs' && (o.op === 'get' || o.op === 'getAll' || o.op === 'openCursor')).length, 0);
  assert.equal(fake.ops.filter((o) => o.store === 'meta' && o.op === 'getAll').length, 0);

  // A second upload preserves existing tracks and still avoids any reads.
  fake.resetLogs();
  const count2 = await music.add([makeAudioFile('03_Dawn.wav', 'three')]);
  assert.equal(count2, 1);
  assert.deepEqual(music.tracks.map((tr) => tr.name), ['01 Night Drive', '02 Tunnel', '03 Dawn']);
  assert.equal(fake.ops.filter((o) => o.store === 'blobs' && (o.op === 'get' || o.op === 'getAll' || o.op === 'openCursor')).length, 0);
  assert.equal(fake.ops.filter((o) => o.store === 'meta' && o.op === 'getAll').length, 0);

  // A fresh OwnMusic.load() reads only meta, never blobs.
  fake.resetLogs();
  const fresh = new OwnMusic();
  await fresh.load();
  assert.deepEqual(fresh.tracks, music.tracks);
  assert.equal(fake.ops.filter((o) => o.store === 'blobs').length, 0);
  assert.deepEqual(fake.ops.filter((o) => o.store === 'meta').map((o) => o.op), ['getAll']);
});

test('next() reads a single blob key on demand and handles missing blobs safely', async (t) => {
  const fake = createFakeIndexedDB();
  const prevIDB = globalThis.indexedDB;
  const prevAudio = globalThis.Audio;
  const prevCreateObjectURL = URL.createObjectURL;
  const prevRevokeObjectURL = URL.revokeObjectURL;

  const createdBlobs: Blob[] = [];
  const revokedUrls: string[] = [];
  let playCalls = 0;

  class FakeAudio {
    src = '';
    volume = 1;
    paused = true;
    currentTime = 0;
    onended: (() => void) | null = null;
    async play() {
      this.paused = false;
      playCalls++;
    }
    pause() {
      this.paused = true;
    }
  }

  globalThis.indexedDB = fake.indexedDB;
  globalThis.Audio = FakeAudio as unknown as typeof Audio;
  URL.createObjectURL = (blob: Blob) => {
    createdBlobs.push(blob);
    return `blob:test/${createdBlobs.length}`;
  };
  URL.revokeObjectURL = (url: string) => {
    revokedUrls.push(url);
  };
  t.after(() => {
    globalThis.indexedDB = prevIDB;
    globalThis.Audio = prevAudio;
    URL.createObjectURL = prevCreateObjectURL;
    URL.revokeObjectURL = prevRevokeObjectURL;
  });

  const music = new OwnMusic();
  const f1 = makeAudioFile('Track_A.mp3', 'a');
  const f2 = makeAudioFile('Track_B.mp3', 'b');
  const f3 = makeAudioFile('Track_C.mp3', 'c');
  await music.add([f1, f2, f3]);

  const announced: string[] = [];
  music.onSong = (name) => announced.push(name);
  music.playing = true;
  fake.resetLogs();

  await music.next();

  const blobGets = fake.ops.filter((o) => o.store === 'blobs' && o.op === 'get');
  assert.equal(blobGets.length, 1);
  assert.equal(fake.ops.filter((o) => o.store === 'blobs' && o.op === 'getAll').length, 0);
  assert.equal(fake.ops.filter((o) => o.store === 'meta').length, 0);
  assert.equal(playCalls, 1);
  assert.equal(announced.length, 1);
  assert.equal(createdBlobs.length, 1);

  // Missing blob entry for the next track returns cleanly without playing.
  const db = fake.dbs.get('apex-music')!;
  db.stores.get('blobs')!.records.clear();
  fake.resetLogs();
  await music.next();
  assert.equal(fake.ops.filter((o) => o.store === 'blobs' && o.op === 'get').length, 1);
  assert.equal(playCalls, 1);
  assert.equal(announced.length, 1);
  assert.equal(revokedUrls.length, 0);
});

test('clear() empties both meta and blobs in one readwrite transaction and stops playback', async (t) => {
  const fake = createFakeIndexedDB();
  const prevIDB = globalThis.indexedDB;
  globalThis.indexedDB = fake.indexedDB;
  t.after(() => { globalThis.indexedDB = prevIDB; });

  const music = new OwnMusic();
  await music.add([makeAudioFile('01_One.mp3'), makeAudioFile('02_Two.mp3')]);
  music.playing = true;
  fake.resetLogs();

  await music.clear();

  assert.equal(music.playing, false);
  assert.deepEqual(music.tracks, []);
  const db = fake.dbs.get('apex-music')!;
  assert.equal(db.stores.get('meta')!.records.size, 0);
  assert.equal(db.stores.get('blobs')!.records.size, 0);
  assert.equal(fake.txs.length, 1);
  assert.equal(fake.txs[0].mode, 'readwrite');
  assert.deepEqual([...fake.txs[0].stores].sort(), ['blobs', 'meta']);
});
