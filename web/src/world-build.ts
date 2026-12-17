// The page's side of the world workers (world-worker.ts): starts them for each endless world, hands them the build
// jobs the renderer queues (shared out between them), and puts what comes back into the world a few meshes a frame.
// If no worker can start, the renderer keeps building on this thread as before.
import type { Game } from './pkg/apex_web.js';

type Out =
  | { type: 'ready'; epoch: number }
  | { type: 'built'; epoch: number; job: number[]; bytes: Uint8Array };

/** Two builders where the machine has the cores for it (each keeps its own copy of the road), else one. */
const COUNT = (navigator.hardwareConcurrency ?? 2) >= 4 ? 2 : 1;
let workers: Worker[] = [];
/** `?inline` keeps the building on the page, for comparing the two. */
let failed = new URLSearchParams(location.search).has('inline');
/** Counts the worlds started, so a mesh built for an earlier one is never put into this one. */
let epoch = 0;
/** The workers ready for this world. */
let ready = new Set<Worker>();
/** The worker the next job goes to. */
let turn = 0;
const inbox: { job: number[]; bytes: Uint8Array }[] = [];
/** Meshes put into the world per frame at most: spreads the uploads when many arrive at once. */
const PER_FRAME = 8;
/** Meshes put in and results dropped so far (for tests). */
export const worldStats = { used: 0, dropped: 0, remote: false, workers: 0 };

function lost(w: Worker, why: unknown) {
  console.warn('world worker stopped:', why);
  w.terminate();
  workers = workers.filter((x) => x !== w);
  ready.delete(w);
  // With none left, the page builds the world itself.
  if (!workers.length) failed = true;
}

/** Start building the endless world from `seed` in the workers (null: no endless world). */
export function worldStart(seed: number | null) {
  epoch++;
  inbox.length = 0;
  ready = new Set();
  if (seed === null || failed) return;
  if (!workers.length) {
    for (let i = 0; i < COUNT; i++) {
      let w: Worker;
      try {
        w = new Worker(new URL('./world-worker.js', import.meta.url), { type: 'module' });
      } catch (e) {
        console.warn('world worker unavailable:', e);
        break;
      }
      w.onmessage = (e: MessageEvent<Out>) => {
        const m = e.data;
        if (m.epoch !== epoch) return;
        if (m.type === 'ready') ready.add(w);
        else inbox.push({ job: m.job, bytes: m.bytes });
      };
      w.onerror = (e) => lost(w, e.message);
      workers.push(w);
    }
    if (!workers.length) {
      console.warn('building the world on the page');
      failed = true;
      return;
    }
  }
  worldStats.workers = workers.length;
  for (const w of workers) w.postMessage({ type: 'start', seed, epoch });
}

/** Once a frame, before drawing: switch the renderer to the workers when one is ready, share out new jobs and put
 *  in what has been built. Falls back to building on the page if every worker failed. */
export function worldPump(g: Game) {
  const live = workers.filter((w) => ready.has(w));
  if (failed || !live.length) {
    if (failed && g.endless_is_remote()) g.endless_remote(false);
    return;
  }
  if (!g.endless_is_remote()) g.endless_remote(true);
  worldStats.remote = true;
  for (let i = 0; i < PER_FRAME && inbox.length; i++) {
    const r = inbox.shift()!;
    if (r.bytes.length > 0 && g.endless_deliver(r.bytes)) worldStats.used++;
    else {
      worldStats.dropped++;
      g.endless_drop(new Float64Array(r.job.slice(0, 4)));
    }
  }
  const jobs: number[] = Array.from(g.endless_jobs() as Float64Array);
  if (!jobs.length) return;
  // Jobs come as [kind, a, b, c, version]... then the car [x, y, s]; nearest first. Deal them out in turn, so
  // each worker gets its share of the nearest.
  const n = Math.floor((jobs.length - 3) / 5);
  const car = jobs.slice(n * 5);
  const forks = Array.from(g.endless_forks() as Float64Array);
  const parts: number[][] = live.map(() => []);
  for (let i = 0; i < n; i++) {
    parts[(turn + i) % live.length].push(...jobs.slice(i * 5, i * 5 + 5));
  }
  turn = (turn + n) % live.length;
  live.forEach((w, k) => {
    if (parts[k].length) w.postMessage({ type: 'jobs', epoch, jobs: parts[k].concat(car), forks });
  });
}
