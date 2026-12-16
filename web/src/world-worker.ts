// The world worker: builds the endless world's meshes (land tiles, road chunks, branch roads) off the page's thread,
// so driving fast through new land never costs the page a frame. It keeps its own copy of the road, from the same
// seed and taking the same junctions as the page (see WorldBuilder in crates/render/src/endless.rs).
// Messages in: start (seed, epoch), jobs (epoch, jobs as [kind, a, b, c, version]... then the car [x, y, s], forks).
// Messages out: built (epoch, job, packed meshes; empty when it could not be built), ready.
import init, { WorldWorker } from './pkg/apex_web.js';

type In =
  | { type: 'start'; seed: number; epoch: number }
  | { type: 'jobs'; epoch: number; jobs: number[]; forks: number[] };

const ctx = self as unknown as DedicatedWorkerGlobalScope;
const ready = init();
let builder: WorldWorker | null = null;
let epoch = -1;

ctx.onmessage = async (e: MessageEvent<In>) => {
  await ready;
  const m = e.data;
  if (m.type === 'start') {
    builder?.free();
    builder = new WorldWorker(m.seed >>> 0);
    epoch = m.epoch;
    ctx.postMessage({ type: 'ready', epoch });
    return;
  }
  if (m.type !== 'jobs' || m.epoch !== epoch || !builder) return;
  const n = Math.floor((m.jobs.length - 3) / 5);
  const car = new Float64Array(m.jobs.slice(n * 5, n * 5 + 3));
  const forks = new Float64Array(m.forks);
  for (let i = 0; i < n; i++) {
    const job = m.jobs.slice(i * 5, i * 5 + 5);
    let bytes: Uint8Array;
    try {
      bytes = builder.build(new Float64Array(job), forks, car);
    } catch (err) {
      console.error('world worker could not build', job, err);
      bytes = new Uint8Array(0);
    }
    ctx.postMessage({ type: 'built', epoch, job, bytes }, [bytes.buffer]);
  }
};
