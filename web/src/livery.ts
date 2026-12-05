// Paint and livery: what the player picks in the garage's PAINT tab, kept in the browser, and sent to the
// renderer (`Game.set_paint`, `Game.set_livery`; the fields match `apex_render::Livery`).

export type Pattern = 'plain' | 'twin_stripes' | 'centre_stripe' | 'side_stripe' | 'two_tone' | 'hoop';

export const PATTERNS: { id: Pattern; name: string }[] = [
  { id: 'plain', name: 'PLAIN' },
  { id: 'twin_stripes', name: 'TWIN STRIPES' },
  { id: 'centre_stripe', name: 'CENTRE STRIPE' },
  { id: 'side_stripe', name: 'SIDE STRIPE' },
  { id: 'two_tone', name: 'TWO-TONE' },
  { id: 'hoop', name: 'HOOP' },
];

/// Paint swatches: classic racing colours and a few bright ones.
export const SWATCHES = [
  '#d92924', '#f26b1d', '#f2c230', '#2f9e44', '#1c6e3d', '#1f4fbf', '#5fb4e6', '#f2f2f2', '#9aa0a6', '#25272c',
  '#7a1f6b', '#e85d9b',
];

export interface Paint {
  /// Body colour, `#rrggbb`.
  paint: string;
  pattern: Pattern;
  stripe: string;
  /// Stripe width, m.
  width: number;
  /// Racing number, or null for none.
  number: number | null;
  roundel: string;
}

export const DEFAULT_PAINT: Paint = {
  paint: '#d92924', pattern: 'plain', stripe: '#f2f2f2', width: 0.16, number: null, roundel: '#f2f2f2',
};

export function hexToRgb(hex: string): [number, number, number] {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return [0.85, 0.16, 0.14];
  const v = parseInt(m[1], 16);
  return [((v >> 16) & 255) / 255, ((v >> 8) & 255) / 255, (v & 255) / 255];
}

export function rgbToHex([r, g, b]: [number, number, number]): string {
  const c = (x: number) => Math.round(Math.min(1, Math.max(0, x)) * 255).toString(16).padStart(2, '0');
  return `#${c(r)}${c(g)}${c(b)}`;
}

/// A saved paint, made safe: unknown patterns, bad colours and out-of-range numbers fall back to defaults.
export function cleanPaint(p: Partial<Paint> | null | undefined): Paint {
  const hex = (h: unknown, d: string) => (typeof h === 'string' && /^#[0-9a-f]{6}$/i.test(h) ? h.toLowerCase() : d);
  const pattern = PATTERNS.some((x) => x.id === p?.pattern) ? (p!.pattern as Pattern) : DEFAULT_PAINT.pattern;
  const n = p?.number;
  return {
    paint: hex(p?.paint, DEFAULT_PAINT.paint),
    pattern,
    stripe: hex(p?.stripe, DEFAULT_PAINT.stripe),
    width: typeof p?.width === 'number' && Number.isFinite(p.width) ? Math.min(0.4, Math.max(0.06, p.width)) : DEFAULT_PAINT.width,
    number: typeof n === 'number' && Number.isInteger(n) && n >= 0 && n <= 99 ? n : null,
    roundel: hex(p?.roundel, DEFAULT_PAINT.roundel),
  };
}

/// The renderer's livery JSON, or '' when the car is plain paint with no number.
export function liveryJson(p: Paint): string {
  if (p.pattern === 'plain' && p.number === null) return '';
  return JSON.stringify({
    pattern: p.pattern,
    stripe: hexToRgb(p.stripe),
    width: p.width,
    number: p.number,
    roundel: hexToRgb(p.roundel),
  });
}

/// A small CSS preview of the livery for lists (the collection): body colour with the stripe shown.
export function swatchCss(p: Paint): string {
  const s = p.stripe;
  switch (p.pattern) {
    case 'twin_stripes': return `linear-gradient(90deg, ${p.paint} 30%, ${s} 30% 42%, ${p.paint} 42% 58%, ${s} 58% 70%, ${p.paint} 70%)`;
    case 'centre_stripe': return `linear-gradient(90deg, ${p.paint} 35%, ${s} 35% 65%, ${p.paint} 65%)`;
    case 'side_stripe': return `linear-gradient(180deg, ${p.paint} 40%, ${s} 40% 60%, ${p.paint} 60%)`;
    case 'two_tone': return `linear-gradient(180deg, ${p.paint} 50%, ${s} 50%)`;
    case 'hoop': return `linear-gradient(90deg, ${p.paint} 40%, ${s} 40% 60%, ${p.paint} 60%)`;
    default: return p.paint;
  }
}
