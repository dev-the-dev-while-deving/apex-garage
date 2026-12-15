// Photo mode's camera gestures: drag to turn round the car, wheel or pinch to zoom.

/// What the gestures need from the page (a real element in the game, a stand-in in tests).
export interface GestureTarget {
  addEventListener(type: string, fn: (e: any) => void, opts?: AddEventListenerOptions): void;
  setPointerCapture?(id: number): void;
  classList?: { toggle(name: string, on?: boolean): void };
}

/// Turn the camera by (yaw, pitch) radians and scale its distance by zoom.
export type Turn = (dyaw: number, dpitch: number, zoom: number) => void;

/// Controls (buttons, links, the share card) keep their own clicks; only the open picture turns the camera.
function onControl(e: { target?: unknown }): boolean {
  const t = e.target as { closest?: (sel: string) => unknown } | null | undefined;
  return !!t?.closest?.('button, a, input, .photo-bar, .photo-card');
}

/// Listen on the photo screen itself: it lies over the game canvas and takes every pointer event, so listeners on
/// the canvas below never hear a drag (the bug that left photo mode's camera stuck).
export function photoGestures(el: GestureTarget, active: () => boolean, turn: Turn) {
  const pts = new Map<number, { x: number; y: number }>();
  let pinch = 0;
  el.addEventListener('pointerdown', (e: PointerEvent) => {
    if (!active() || onControl(e)) return;
    pts.set(e.pointerId, { x: e.clientX, y: e.clientY });
    try { el.setPointerCapture?.(e.pointerId); } catch { /* the pointer may already be gone */ }
    el.classList?.toggle('dragging', true);
  });
  el.addEventListener('pointermove', (e: PointerEvent) => {
    const was = pts.get(e.pointerId);
    if (!active() || !was) return;
    pts.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pts.size >= 2) {
      const [a, b] = [...pts.values()];
      const d = Math.hypot(a.x - b.x, a.y - b.y);
      if (pinch > 0 && d > 0) turn(0, 0, pinch / d);
      pinch = d;
      return;
    }
    turn(-(e.clientX - was.x) * 0.006, (e.clientY - was.y) * 0.005, 1);
  });
  const up = (e: PointerEvent) => {
    pts.delete(e.pointerId);
    pinch = 0;
    if (!pts.size) el.classList?.toggle('dragging', false);
  };
  el.addEventListener('pointerup', up);
  el.addEventListener('pointercancel', up);
  el.addEventListener('wheel', (e: WheelEvent) => {
    if (!active() || onControl(e)) return;
    e.preventDefault();
    turn(0, 0, Math.exp(e.deltaY * 0.001));
  }, { passive: false });
}
