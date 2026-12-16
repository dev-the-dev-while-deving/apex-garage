// The page's side of the world worker (world-worker.ts): starts it for each endless world, hands it the build jobs
// the renderer queues, and puts what comes back into the world a few meshes a frame. If the worker can't start, the
// renderer keeps building on this thread as before.
import type { Game } from './pkg/apex_web.js';

type Out =
  | { type: 'ready'; epoch: number }
  | { type: 'built'; epoch: number; job: number[]; bytes: Uint8Array };

let worker: Worker | null = null;
/** `?inline` keeps the building on the page, for comparing the two. */
let failed = new URLSearchParams(location.search).has('inline');
/** Counts the worlds started, so a mesh built for an earlier one is never put into this one. */
let epoch = 0;
let readyFor = -1;
const inbox: { job: number[]; bytes: Uint8Array }[] = [];
/** Meshes put into the world per frame at most: spreads the uploads when many arrive at once. */
const PER_FRAME = 6;
/** Meshes put in and results dropped so far (for tests). */
export const worldStats = { used: 0, dropped: 0, remote: false };

/** Start building the endless world from `seed` in the worker (null: no endless world). */
export function worldStart(seed: number | null) {
  epoch++;
  inbox.length = 0;
  readyFor = -1;
  if (seed === null || failed) return;
  if (!worker) {
    try {
      worker = new Worker(new URL('./world-worker.js', import.meta.url), { type: 'module' });
    } catch (e) {
      console.warn('world worker unavailable, building on the page:', e);
      failed = true;
      return;
    }
    worker.onmessage = (e: MessageEvent<Out>) => {
      const m = e.data;
      if (m.epoch !== epoch) return;
      if (m.type === 'ready') readyFor = m.epoch;
      else inbox.push({ job: m.job, bytes: m.bytes });
    };
    worker.onerror = (e) => {
      console.warn('world worker stopped, building on the page:', e.message);
      failed = true;
      readyFor = -1;
      worker = null;
    };
  }
  worker.postMessage({ type: 'start', seed, epoch });
}

/** Once a frame, before drawing: switch the renderer to the worker when it's ready, hand over new jobs and put in
 *  what has been built. Falls back to building on the page if the worker failed. */
export function worldPump(g: Game) {
  if (failed || !worker || readyFor !== epoch) {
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
  const jobs = g.endless_jobs();
  if (jobs.length) worker.postMessage({ type: 'jobs', epoch, jobs: Array.from(jobs), forks: Array.from(g.endless_forks()) });
}
