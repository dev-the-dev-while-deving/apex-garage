/// The run card: one image that sums up a night, to share. The night's numbers, its route drawn on the map, and
/// the world code, so whoever sees it can drive the same world.

export interface RunCard {
  night: number;
  km: number;
  kmh: number;
  nearMisses: number;
  bestStreak: number;
  regions: string[];
  moments: string[];
  code: string;
  link: string;
  date: string;
  /// Whether this was the day's shared road (see world-code.ts's `dailySeed`).
  daily: boolean;
}

/// The big numbers on the card, as `[label, value]`.
export function runCardStats(c: RunCard): [string, string][] {
  return [
    ['DISTANCE', `${c.km.toFixed(1)} KM`],
    ['AVERAGE', `${Math.round(c.kmh)} KM/H`],
    ['NEAR MISSES', String(c.nearMisses)],
    ['BEST STREAK', String(c.bestStreak)],
  ];
}

/// The regions crossed, in order, without repeats next to each other, cut to fit one line.
export function routeLine(regions: string[], max = 5): string {
  const out: string[] = [];
  for (const r of regions) if (out[out.length - 1] !== r) out.push(r);
  return out.length > max ? `${out.slice(0, max).join(' › ')} › +${out.length - max}` : out.join(' › ');
}

const W = 1080;
const H = 1350;
const font = (px: number) => `${px}px "Press Start 2P", ui-monospace, monospace`;

/// Draw the card, 1080 by 1350 (a portrait post), with `map` (tonight's route) in the middle.
export function drawRunCard(c: RunCard, map: HTMLCanvasElement | null): HTMLCanvasElement {
  const canvas = document.createElement('canvas');
  canvas.width = W;
  canvas.height = H;
  const g = canvas.getContext('2d')!;
  const sky = g.createLinearGradient(0, 0, 0, H);
  sky.addColorStop(0, '#05050c');
  sky.addColorStop(0.7, '#0d0b1d');
  sky.addColorStop(1, '#2a1426');
  g.fillStyle = sky;
  g.fillRect(0, 0, W, H);
  g.fillStyle = '#ff4d6d';
  g.fillRect(0, 0, W, 10);
  const pad = 72;
  g.textBaseline = 'top';
  g.fillStyle = '#ff4d6d';
  g.font = font(22);
  g.fillText(c.daily ? `TONIGHT'S ROAD · ${c.date}` : `NIGHT ${c.night} · ${c.date}`, pad, 70);
  g.fillStyle = '#ffffff';
  g.font = font(64);
  g.fillText('NIGHT RUN', pad, 118);
  const stats = runCardStats(c);
  stats.forEach(([label, value], i) => {
    const x = pad + (i % 2) * 480, y = 260 + Math.floor(i / 2) * 150;
    g.fillStyle = '#9aa3b8';
    g.font = font(20);
    g.fillText(label, x, y);
    g.fillStyle = '#ffffff';
    g.font = font(44);
    g.fillText(value, x, y + 40);
  });
  const mapY = 580, mapH = 360;
  g.fillStyle = 'rgba(255,255,255,0.04)';
  g.fillRect(pad, mapY, W - 2 * pad, mapH);
  if (map) {
    g.imageSmoothingEnabled = false;
    const s = Math.min((W - 2 * pad) / map.width, mapH / map.height);
    const w = map.width * s, h = map.height * s;
    g.drawImage(map, pad + (W - 2 * pad - w) / 2, mapY + (mapH - h) / 2, w, h);
  }
  g.fillStyle = '#c9cfdd';
  g.font = font(18);
  g.fillText(routeLine(c.regions), pad, mapY + mapH + 28, W - 2 * pad);
  if (c.moments.length) {
    g.fillStyle = '#ffb36b';
    g.fillText(`RARE · ${c.moments.join(', ')}`, pad, mapY + mapH + 64, W - 2 * pad);
  }
  g.fillStyle = '#9aa3b8';
  g.font = font(20);
  g.fillText('DRIVE THIS WORLD', pad, H - 200);
  g.fillStyle = '#ffffff';
  g.font = font(52);
  g.fillText(c.code, pad, H - 160);
  g.fillStyle = '#ff4d6d';
  g.font = font(16);
  g.fillText(c.link.replace(/^https?:\/\//, ''), pad, H - 80, W - 2 * pad);
  return canvas;
}
