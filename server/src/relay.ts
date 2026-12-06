// Live car poses, passed from each player straight on to the others (see web/src/netcode.ts).
//
// The referee steps the pack together, so its copy of the cars is only as far on as the slowest player's inputs.
// Drawing other cars from it made everyone see everyone else late and stuttering. So each browser also sends where
// its car is at its latest tick, and the room passes that on at once. It is for drawing only: lap times, results and
// collisions still come from the referee. A pose far from where the referee has that car is not passed on (the
// others then draw the referee's copy), so nobody can make their car appear somewhere it isn't.

/// Numbers in a pose: position (3), rotation (4), velocity m/s (3), rate of turn rad/s (1).
export const POSE_LEN = 11;
/// Faster than any car here (m/s), to bound how far a car can have gone since the referee's copy.
const TOP_SPEED = 110;
/// Room for the referee's copy being a snapshot old, m.
const SLACK_M = 15;

/// The referee's latest copy of a car: tick, position.
export interface RefPos { tick: number; x: number; y: number; z: number }

/// The pose a player sent, cleaned, or `null` if it can't be passed on. `tick` is the tick it is for (the player's
/// latest), `ref` the referee's latest copy of that car.
export function checkPose(p: unknown, tick: number, ref: RefPos | undefined): number[] | null {
  if (!Array.isArray(p) || p.length !== POSE_LEN || !Number.isInteger(tick) || tick < 0) return null;
  const v = p.map(Number);
  if (!v.every(Number.isFinite)) return null;
  if (v.slice(0, 3).some((x) => Math.abs(x) > 1e6)) return null;
  const q = Math.hypot(v[3], v[4], v[5], v[6]);
  if (q < 0.9 || q > 1.1) return null;
  if (Math.hypot(v[7], v[8], v[9]) > TOP_SPEED * 1.5 || Math.abs(v[10]) > 20) return null;
  if (ref) {
    const ahead = Math.max(0, tick - ref.tick) * 0.01;
    if (Math.hypot(v[0] - ref.x, v[1] - ref.y, v[2] - ref.z) > SLACK_M + ahead * TOP_SPEED) return null;
  }
  // Short numbers: millimetres and thousandths are plenty to draw with, and the messages stay small.
  return v.map((x) => Math.round(x * 1000) / 1000);
}
