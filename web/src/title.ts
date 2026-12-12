// The title screen is the start of tonight's road. The endless world is built behind the menu at dusk, the camera
// circles the car on the line, and DRIVE glides that orbit round behind the car into the chase camera while the
// menu slides away: no loading cut, no second world. Pure maths here, so tests and the page agree.

/// An orbit camera round the car: angle round (world frame, radians), angle above, distance (m).
export interface Orbit { readonly yaw: number; readonly pitch: number; readonly dist: number }

/// How long the glide from the title orbit to the chase camera takes, s.
export const GLIDE_S = 1.6;
/// How fast the title camera circles the car, rad/s.
export const TITLE_SPIN = 0.07;

/// The car's heading (radians, world frame) from its rotation quaternion `[x, y, z, w]`.
export function headingOf(x: number, y: number, z: number, w: number): number {
  return Math.atan2(2 * (w * z + x * y), 1 - 2 * (y * y + z * z));
}

/// The chase camera as an orbit: behind the car (7.5 m back, 2.6 m up, looking at 0.6 m), see crates/web's
/// `Camera::chase`.
export function chaseOrbit(heading: number): Orbit {
  return { yaw: heading + Math.PI, pitch: Math.atan2(2.0, 7.5), dist: Math.hypot(7.5, 2.0) };
}

/// The title shot at `t` seconds: a low three-quarter view from in front of the car, turning slowly round it.
export function titleOrbit(heading: number, t: number): Orbit {
  return { yaw: heading + 0.75 + TITLE_SPIN * t, pitch: 0.1, dist: 8.5 };
}

/// Ease in and out.
export function smooth(t: number): number {
  const u = Math.min(1, Math.max(0, t));
  return u * u * (3 - 2 * u);
}

/// The shortest signed turn from angle `a` to angle `b`.
export function turn(a: number, b: number): number {
  return Math.atan2(Math.sin(b - a), Math.cos(b - a));
}

/// Part-way (`t` 0 to 1 of the glide) from the title orbit to the chase camera, taking the short way round and
/// rising a little in the middle so the camera sweeps over the car's flank rather than through it.
export function glide(from: Orbit, to: Orbit, t: number): Orbit {
  const k = smooth(t);
  return {
    yaw: from.yaw + turn(from.yaw, to.yaw) * k,
    pitch: from.pitch + (to.pitch - from.pitch) * k + 0.12 * Math.sin(Math.PI * k),
    dist: from.dist + (to.dist - from.dist) * k,
  };
}
