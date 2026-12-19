// Server-side verification of joining vehicles and rated-field filtering (plain TypeScript with no
// Cloudflare APIs, so it can be tested directly in Node).

export interface ResolvedVehicle {
  /// Vehicle JSON text passed to the referee and broadcast to other players.
  vehicle: string;
  /// Measured performance index, or null when unmeasurable.
  pi: number | null;
  /// Measured class id, or '' when unmeasurable.
  cls: string;
  /// Server-derived: true for raw vehicle JSON or builds carrying custom part files.
  /// Never derived from any client-supplied custom flag.
  custom: boolean;
  /// Suggested build display label input (sanitized by caller).
  buildLabel: unknown;
}

interface RebuildResponse {
  ok: boolean;
  error?: string;
  car?: string;
  vehicle?: string;
  pi?: number;
  class?: string;
  parts?: number;
  custom?: boolean;
}

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

/// Lightweight pre-WASM validation for incoming `join` messages so obviously doomed requests
/// (malformed track JSON when opening a room, invalid vehicle/build shape) are rejected before
/// running synchronous vehicle physics. Returns an error message, or `null` when structurally valid.
export function validatePreJoin(m: unknown, isFirstPlayer: boolean): string | null {
  if (!isPlainObject(m)) return 'invalid join message';

  if (isFirstPlayer && m.track !== undefined && m.track !== null && m.track !== '') {
    if (typeof m.track !== 'string') return 'invalid track';
    const trimmed = m.track.trim();
    if (trimmed.length > 0) {
      let parsed: unknown;
      try {
        parsed = JSON.parse(trimmed);
      } catch {
        return 'invalid track';
      }
      if (!isPlainObject(parsed) || !Array.isArray(parsed.control_points) || parsed.control_points.length < 3) {
        return 'invalid track';
      }
    }
  }

  if (typeof m.car === 'string' && isPlainObject(m.build)) {
    if (m.car.trim().length === 0) return 'the build names no car';
    if (m.parts !== undefined && m.parts !== null && !isPlainObject(m.parts)) {
      return 'parts must be an object';
    }
    return null;
  }

  if (m.vehicle !== undefined && m.vehicle !== null && m.vehicle !== '') {
    if (typeof m.vehicle !== 'string') return 'invalid vehicle';
    const trimmed = m.vehicle.trim();
    if (trimmed.length > 0) {
      let parsed: unknown;
      try {
        parsed = JSON.parse(trimmed);
      } catch {
        return 'invalid vehicle';
      }
      if (!isPlainObject(parsed)) return 'invalid vehicle';
    }
  }

  return null;
}

/// Resolve a joining player's vehicle strictly on the server, ignoring any client-supplied `m.custom`.
///
/// - When `m` supplies a structured build descriptor (`{car, build, parts?}` where `car` is a string and
///   `build` is a plain object), rebuild the vehicle server-side via `rebuild` and take `vehicle`, `pi`,
///   `cls`, and `custom` from the server result. Throws if the build is invalid.
/// - Otherwise (raw `m.vehicle` JSON string without a verified build descriptor), force `custom = true`
///   so the car can still race for fun while staying unrated and off official leaderboards.
export function resolveJoinVehicle(
  m: Record<string, unknown>,
  rebuild: (payload: string) => string,
  measureVehicle: (vehicle: string) => string,
): ResolvedVehicle {
  if (typeof m.car === 'string' && isPlainObject(m.build)) {
    if (m.parts !== undefined && m.parts !== null && !isPlainObject(m.parts)) {
      throw new Error('parts must be an object');
    }
    const payload = {
      car: m.car,
      build: m.build,
      parts: m.parts ?? {},
    };
    const res = JSON.parse(rebuild(JSON.stringify(payload))) as RebuildResponse;
    if (!res.ok || typeof res.vehicle !== 'string') {
      throw new Error(res.error || 'invalid build');
    }
    const partsCount = typeof res.parts === 'number' ? res.parts : Object.keys(m.build).length;
    return {
      vehicle: res.vehicle,
      pi: typeof res.pi === 'number' ? res.pi : null,
      cls: typeof res.class === 'string' ? res.class : '',
      custom: res.custom === true,
      buildLabel: typeof m.buildName === 'string' ? m.buildName : partsCount > 0 ? 'tuned' : 'stock',
    };
  }

  // Raw vehicle JSON without a verified stock/catalogue descriptor is always custom (unrated, off-board).
  const vehicle = String(m.vehicle ?? '');
  let pi: number | null = null;
  let cls = '';
  try {
    const c = JSON.parse(measureVehicle(vehicle)) as { pi: number; class: string };
    pi = c.pi;
    cls = c.class;
  } catch {
    pi = null;
    cls = '';
  }
  return {
    vehicle,
    pi,
    cls,
    custom: true,
    buildLabel: m.build,
  };
}

/// Filter race standings to the rated field: only non-custom, identified, racing players.
export function ratedField<P extends { id: number; pid: string; name: string; racing: boolean; custom: boolean }>(
  order: { id: number; finish: number | null }[],
  players: P[],
): { pid: string; name: string; place: number }[] {
  const finishers = order.filter((o) => o.finish !== null).length;
  return order
    .map((o, i) => ({ o, i, p: players.find((q) => q.id === o.id) }))
    .filter((x) => x.p && !x.p.custom && x.p.pid && x.p.racing)
    .map(({ o, i, p }) => ({ pid: p!.pid, name: p!.name, place: o.finish !== null ? i + 1 : finishers + 1 }));
}
