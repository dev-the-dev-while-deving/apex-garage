// Endless mode's cinematic layer on the page: the letterbox bars, the HUD tucked away while the director cuts
// shots (the shots and the film look are drawn by the renderer, see crates/web/src/cinema.rs), and the title
// moments: the region's name fading in as the road enters it, with the music swelling under it.

/// Height of each letterbox bar in CSS px for a `w` x `h` view, framing it to the 2.39:1 of widescreen film. A
/// view already that wide (or wider) gets thin bars all the same, so the switch always reads as "film".
export function letterbox(w: number, h: number): number {
  const film = (h - w / 2.39) / 2;
  return Math.round(Math.max(h * 0.06, Math.min(film, h * 0.16)));
}

/// What a title says on entering a region: the name, and a line under it (distance in, and weather news).
export function titleFor(name: string, km: number, news: string): { title: string; line: string } {
  const where = km < 0.05 ? 'THE ROAD BEGINS' : `${km.toFixed(1)} KM IN`;
  return { title: name.toUpperCase(), line: news ? `${where} · ${news}` : where };
}

/// The music swell under a title: louder by `gain` (x level) over `rise` s, held, then back over `fall` s.
/// Gentle on purpose (about +3 dB), and every step is a ramp, so it can never jump (see the audio safety rule).
export const SWELL = { gain: 1.4, rise: 1.6, hold: 2.6, fall: 3.2 } as const;

/// The swell's level multiplier `t` s after it starts (1 outside it), as a smooth curve.
export function swellAt(t: number): number {
  const { gain, rise, hold, fall } = SWELL;
  if (t <= 0 || t >= rise + hold + fall) return 1;
  const ease = (x: number) => x * x * (3 - 2 * x);
  if (t < rise) return 1 + (gain - 1) * ease(t / rise);
  if (t < rise + hold) return gain;
  return 1 + (gain - 1) * (1 - ease((t - rise - hold) / fall));
}

/// How long a title stays up (fade in, hold, fade out), ms.
export const TITLE_MS = 5200;

export class CinemaUi {
  on = false;
  private bars: HTMLElement;
  private title: HTMLElement;
  private titleTimer = 0;
  private root: HTMLElement;

  constructor(root: HTMLElement) {
    this.root = root;
    this.bars = root.querySelector('.cine-bars')!;
    this.title = root.querySelector('.cine-title')!;
    window.addEventListener('resize', () => this.size());
  }

  /// Show or hide the letterbox and tuck the HUD away (body class `cine`, see style.css).
  set(on: boolean) {
    this.on = on;
    this.size();
    this.bars.classList.toggle('in', on);
    document.body.classList.toggle('cine', on);
  }

  private size() {
    this.root.style.setProperty('--bar', `${letterbox(innerWidth, innerHeight)}px`);
  }

  /// Fade in a region title (over the lower part of the picture; inside the bottom bar when it is showing).
  showTitle(title: string, line: string) {
    const [t, l] = [this.title.querySelector('.ct-name')!, this.title.querySelector('.ct-line')!];
    t.textContent = title;
    l.textContent = line;
    this.title.classList.remove('show');
    // Restart the fade even when one is still running.
    void this.title.offsetWidth;
    this.title.classList.add('show');
    this.title.hidden = false;
    clearTimeout(this.titleTimer);
    this.titleTimer = window.setTimeout(() => { this.title.classList.remove('show'); this.title.hidden = true; }, TITLE_MS);
  }

  /// Leaving the endless road: everything off.
  reset() {
    this.set(false);
    clearTimeout(this.titleTimer);
    this.title.classList.remove('show');
    this.title.hidden = true;
  }
}
