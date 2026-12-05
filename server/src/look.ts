// How a player's car looks to the others in a room: its paint and livery. Only drawn, never raced.

/// A car's paint (RGB, 0 to 1) and livery (the renderer's livery JSON, '' for plain paint).
export interface Look { paint: [number, number, number]; livery: string }

/// The look a joining player sent, kept to sane values (it is only drawn, never raced).
export function lookOf(v: any): Look {
  const c = Array.isArray(v?.paint) ? v.paint.slice(0, 3).map((x: unknown) => Math.max(0, Math.min(1, Number(x) || 0))) : [];
  const paint: [number, number, number] = c.length === 3 ? [c[0], c[1], c[2]] : [0.85, 0.16, 0.14];
  let livery = typeof v?.livery === 'string' && v.livery.length <= 2000 ? v.livery : '';
  try { if (livery) JSON.parse(livery); } catch { livery = ''; }
  return { paint, livery };
}
