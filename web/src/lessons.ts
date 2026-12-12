// Tonight's physics: three things the car measured on the night drive, shown on the dawn card beside the energy
// lesson. The grip ring (how much of the tyres' grip you used, and whether you braked and turned together), weight
// transfer (how much of the car's weight braking moved onto the front tyres) and stopping distance (your hardest
// stop, set against a road car and a driver's reaction time). Each ends on the real world. Pure, so tests and the
// page agree; main.ts feeds `NightMeter` every frame.

/// One frame of what the car is doing.
export interface Sample {
  /// Speed, km/h.
  readonly kmh: number;
  /// Cornering and braking/accelerating g (braking negative).
  readonly latG: number;
  readonly longG: number;
  /// Brake pedal, 0 to 1.
  readonly brake: number;
  /// Share of the car's weight on the front tyres (both), 0 to 1.
  readonly frontShare: number;
}

/// The hardest stop of the night: from where, how far, how hard on average.
export interface Stop { readonly fromKmh: number; readonly metres: number; readonly g: number }

/// The grip ring's dots: at most this many, spread over the night.
export const RING_DOTS = 600;
/// A stop counts once the car brakes this hard from at least this speed.
const STOP_FROM_KMH = 80;
/// Hard combined use of the ring: braking (or accelerating) and turning at once, each past this, in g.
const COMBINED_G = 0.5;
/// Gravity, m/s².
const G = 9.81;

/// What the night measured.
export interface NightMeasures {
  readonly seconds: number;
  /// Peak combined g, and the peak cornering and braking g on their own.
  readonly peakG: number;
  readonly peakLat: number;
  readonly peakBrake: number;
  /// Share of driving time spent braking or accelerating hard while turning hard.
  readonly combinedShare: number;
  /// Weight on the front tyres standing still and at the hardest stop, shares of the car's weight.
  readonly staticFront: number;
  readonly brakingFront: number;
  /// The hardest stop, if there was one.
  readonly stop: Stop | null;
  /// Dots for the grip ring, [lat g, long g].
  readonly dots: readonly (readonly [number, number])[];
}

export class NightMeter {
  private seconds = 0;
  private peakG = 0;
  private peakLat = 0;
  private peakBrake = 0;
  private combined = 0;
  private cruising: number[] = [];
  private brakingFront = 0;
  private dots: [number, number][] = [];
  private dotEvery = 0.25;
  private dotClock = 0;
  // The stop in progress: start speed, distance, time.
  private run: { from: number; m: number; t: number } | null = null;
  private best: Stop | null = null;

  /// Add `dt` seconds of driving.
  add(s: Sample, dt: number) {
    if (!(dt > 0) || dt > 0.5) return;
    this.seconds += dt;
    const g = Math.hypot(s.latG, s.longG);
    this.peakG = Math.max(this.peakG, g);
    this.peakLat = Math.max(this.peakLat, Math.abs(s.latG));
    this.peakBrake = Math.max(this.peakBrake, -s.longG);
    if (Math.abs(s.latG) > COMBINED_G && Math.abs(s.longG) > COMBINED_G) this.combined += dt;
    // Weight on the nose: at a steady cruise (to learn the car's static share) and at the hardest stop.
    if (Math.abs(s.longG) < 0.05 && Math.abs(s.latG) < 0.1 && s.kmh > 20 && this.cruising.length < 400) this.cruising.push(s.frontShare);
    if (s.brake > 0.3 && -s.longG >= this.peakBrake - 1e-6) this.brakingFront = s.frontShare;
    this.dotClock += dt;
    if (this.dotClock >= this.dotEvery && s.kmh > 5) {
      this.dotClock = 0;
      this.dots.push([s.latG, s.longG]);
      // Keep the whole night in the ring: when full, drop every other dot and sample half as often.
      if (this.dots.length >= RING_DOTS) {
        this.dots = this.dots.filter((_, i) => i % 2 === 0);
        this.dotEvery *= 2;
      }
    }
    this.trackStop(s, dt);
  }

  private trackStop(s: Sample, dt: number) {
    const braking = s.brake > 0.5 && s.longG < -0.3;
    if (!this.run) {
      if (braking && s.kmh >= STOP_FROM_KMH) this.run = { from: s.kmh, m: 0, t: 0 };
      return;
    }
    if (braking && s.kmh > 3) {
      this.run.m += (s.kmh / 3.6) * dt;
      this.run.t += dt;
      return;
    }
    // The stop ended: keep it if the car came (nearly) to rest or shed at least half its speed.
    const r = this.run;
    this.run = null;
    if (r.t < 0.5 || s.kmh > r.from * 0.5) return;
    const shed = (r.from - s.kmh) / 3.6;
    const g = shed / r.t / G;
    // Distance a full stop from that speed would take at that average deceleration.
    const metres = (r.from / 3.6) ** 2 / (2 * g * G);
    if (!this.best || r.from * g > this.best.fromKmh * this.best.g) this.best = { fromKmh: r.from, metres, g };
  }

  measures(): NightMeasures {
    const c = [...this.cruising].sort((a, b) => a - b);
    const staticFront = c.length ? c[Math.floor(c.length / 2)] : 0;
    return {
      seconds: this.seconds,
      peakG: this.peakG,
      peakLat: this.peakLat,
      peakBrake: this.peakBrake,
      combinedShare: this.seconds > 0 ? this.combined / this.seconds : 0,
      staticFront,
      brakingFront: this.brakingFront,
      stop: this.best,
      dots: this.dots,
    };
  }
}

/// Reaction time a careful driver needs to start braking, s (the UK Highway Code's stopping distances use 0.67 s;
/// tired or distracted drivers take well over a second).
export const REACTION_S = 1.5;
/// A good road car's stop on dry asphalt, g.
export const ROAD_CAR_G = 0.9;

export type PhysicsTopic = 'ring' | 'weight' | 'stop';
export const PHYSICS_TOPICS: readonly PhysicsTopic[] = ['ring', 'weight', 'stop'];

export interface PhysicsLesson {
  readonly topic: PhysicsTopic;
  readonly title: string;
  readonly fact: string;
  readonly world: string;
}

/// Tonight's physics topic: they take turns by night, skipping one the night gave nothing to say about.
export function physicsTopic(night: number, m: NightMeasures): PhysicsTopic {
  for (let k = 0; k < PHYSICS_TOPICS.length; k++) {
    const t = PHYSICS_TOPICS[(night - 1 + k + PHYSICS_TOPICS.length) % PHYSICS_TOPICS.length];
    if (t === 'stop' && !m.stop) continue;
    if (t === 'weight' && !(m.brakingFront > m.staticFront && m.staticFront > 0)) continue;
    return t;
  }
  return 'ring';
}

const f1 = (x: number) => x.toFixed(1);

export function physicsLesson(topic: PhysicsTopic, m: NightMeasures): PhysicsLesson {
  switch (topic) {
    case 'weight': {
      const moved = Math.round((m.brakingFront - m.staticFront) * 100);
      return {
        topic,
        title: 'BRAKING MOVED THE CAR ONTO ITS NOSE',
        fact: `Standing still, ${Math.round(m.staticFront * 100)}% of the car's weight sits on the front tyres. In your hardest stop (${f1(m.peakBrake)} g) it was ${Math.round(m.brakingFront * 100)}%: ${moved}% of the car moved forward. A tyre grips in proportion to the weight on it, so the fronts can brake and steer harder, and the rears get light.`,
        world: 'This is why lorries carry their load low and why you lean forward on a braking bus. It is also why a car that brakes hard into a corner can swing its tail round: the rear tyres have little weight left to grip with.',
      };
    }
    case 'stop': {
      const s = m.stop!;
      const v = s.fromKmh / 3.6;
      const road = v * v / (2 * ROAD_CAR_G * G);
      const react = v * REACTION_S;
      return {
        topic,
        title: 'HOW FAR IT TAKES TO STOP',
        fact: `Your hardest stop was from ${Math.round(s.fromKmh)} km/h at ${f1(s.g)} g on average: about ${Math.round(s.metres)} m to stand still. A good road car needs about ${Math.round(road)} m from that speed, and that is before the ${Math.round(react)} m it covers in the ${REACTION_S} s a driver takes to react.`,
        world: 'Stopping distance grows with the square of speed: double it and you need four times the road. The reaction part grows in step with speed and never gets shorter, which is why the gap to the car ahead matters more than its brakes.',
      };
    }
    case 'ring': {
      const pct = Math.round(m.combinedShare * 100);
      return {
        topic,
        title: 'THE GRIP RING',
        fact: `Each dot is a moment of the night: sideways is cornering, up and down is accelerating and braking. Your tyres reached ${f1(m.peakG)} g. A tyre has one budget of grip to share between braking and turning, so the dots fill a ring, not a cross. You braked or accelerated hard while turning hard ${pct}% of the time.`,
        world: 'Racing drivers call blending the two trail braking. The same ring decides how hard a cyclist can brake in a bend, and why a road car that brakes and steers at once in the wet slides wide.',
      };
    }
  }
}
