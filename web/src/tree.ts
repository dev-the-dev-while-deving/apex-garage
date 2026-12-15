// The dawn tree: the night's choices drawn as a tree growing from dusk (bottom) to dawn (top). Each fork the car
// came to is a branch point: the road taken carries on up the trunk in its land's colour, the road not taken
// stops short, greyed, with the name of the land it would have led to. Pure layout here; main.ts draws it.

export interface Fork { readonly biome: number; readonly other: number; readonly right: boolean }

export interface Segment { x0: number; y0: number; x1: number; y1: number; biome: number; taken: boolean }
export interface Label { x: number; y: number; biome: number; align: 'left' | 'right' }

/// Lay out a tree for a night that started in land `start` and took `forks` in order, in a `w` by `h` box.
export function treeLayout(start: number, forks: readonly Fork[], w: number, h: number): { segments: Segment[]; labels: Label[] } {
  const segments: Segment[] = [];
  const labels: Label[] = [];
  const pad = 14;
  // Each fork takes 1.3 steps of height (up to it, then the lean), and the last stretch one more.
  const step = (h - 2 * pad) / (forks.length * 1.3 + 1);
  const swing = Math.min(w * 0.08, 40);
  let x = w / 2;
  let y = h - pad;
  let biome = start;
  for (const f of forks) {
    // Up the trunk to the fork.
    const fy = y - step;
    segments.push({ x0: x, y0: y, x1: x, y1: fy, biome, taken: true });
    // The road not taken: a short spur out to the other side, named.
    const side = f.right ? -1 : 1;
    const ox = x + side * swing * 1.6;
    const oy = fy - step * 0.55;
    segments.push({ x0: x, y0: fy, x1: ox, y1: oy, biome: f.other, taken: false });
    labels.push({ x: ox + side * 4, y: oy, biome: f.other, align: side < 0 ? 'right' : 'left' });
    // The trunk leans a little towards the side taken, so the night zigzags as it was driven.
    const nx = Math.max(pad, Math.min(w - pad, x - side * swing));
    segments.push({ x0: x, y0: fy, x1: nx, y1: fy - step * 0.3, biome: f.biome, taken: true });
    x = nx;
    y = fy - step * 0.3;
    biome = f.biome;
  }
  // On to dawn.
  segments.push({ x0: x, y0: y, x1: x, y1: pad, biome, taken: true });
  return { segments, labels };
}
