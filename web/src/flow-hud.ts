// The flow meter's HUD: a slim bar that fills as you thread the traffic, and a short call-out for each near miss.
// The game (crates/web/src/flow.rs) does the sums; this only words what it reports.

export interface FlowState {
  level: number;
  streak: number;
  best: number;
  drafting: boolean;
  events: { kind: 'near' | 'crash'; close: number; oncoming: boolean }[];
}

/// Read `Game.flow_state()`: level, streak, best, drafting, event count, then 3 numbers an event.
export function parseFlow(v: ArrayLike<number>): FlowState {
  const n = Math.max(0, Math.floor(v[4] ?? 0));
  const events: FlowState['events'] = [];
  for (let i = 0; i < n; i++) {
    const k = v[5 + i * 3];
    if (k === undefined) break;
    events.push({ kind: k === 2 ? 'crash' : 'near', close: v[6 + i * 3] ?? 0, oncoming: (v[7 + i * 3] ?? 0) > 0.5 });
  }
  return { level: v[0] ?? 0, streak: v[1] ?? 0, best: v[2] ?? 0, drafting: (v[3] ?? 0) > 0.5, events };
}

/// The call-out for a near miss: closer and oncoming passes get bigger words, and the streak counts up.
export function nearMissLabel(close: number, oncoming: boolean, streak: number): string {
  const word = close > 0.7 ? 'WHISKER' : close > 0.35 ? 'CLOSE' : 'NEAR MISS';
  return `${oncoming ? 'ONCOMING ' : ''}${word}${streak > 1 ? ` ×${streak}` : ''}`;
}

export interface FlowHudNodes {
  root: {
    hidden: boolean;
    classList: { toggle(token: string, force?: boolean): unknown };
  };
  bar: {
    setAttribute(name: string, value: string): void;
  };
  fill: {
    style: { transform: string };
  };
  call: {
    textContent: string | null;
    classList: { toggle(token: string, force?: boolean): unknown };
  };
}

/// Memoized flow meter DOM updater: writes transform, ARIA, classes, text, and visibility only when values change.
export class FlowHud {
  private nodes: FlowHudNodes;
  private hidden: boolean | null = null;
  private pct = -1;
  private hot = false;
  private draft = false;
  private callText = '';
  private crash = false;
  private show = false;
  private callUntil = 0;

  constructor(nodes: FlowHudNodes) {
    this.nodes = nodes;
  }

  hide() {
    if (this.hidden !== true) {
      this.nodes.root.hidden = true;
      this.hidden = true;
    }
  }

  update(f: FlowState, now: number) {
    if (this.hidden !== false) {
      this.nodes.root.hidden = false;
      this.hidden = false;
    }

    const level = Number.isFinite(f.level) ? f.level : 0;
    const pct = Math.min(100, Math.max(0, Math.round(level * 100)));
    if (pct !== this.pct) {
      this.pct = pct;
      this.nodes.fill.style.transform = `scaleX(${pct / 100})`;
      this.nodes.bar.setAttribute('aria-valuenow', String(pct));
    }

    const hot = level > 0.66;
    if (hot !== this.hot) {
      this.hot = hot;
      this.nodes.root.classList.toggle('hot', hot);
    }

    const draft = f.drafting;
    if (draft !== this.draft) {
      this.draft = draft;
      this.nodes.root.classList.toggle('draft', draft);
    }

    const last = f.events[f.events.length - 1];
    let nextText = this.callText;
    let nextCrash = this.crash;
    let nextShow = this.show;
    if (last) {
      nextText = last.kind === 'crash' ? 'FLOW LOST' : nearMissLabel(last.close, last.oncoming, f.streak);
      nextCrash = last.kind === 'crash';
      nextShow = true;
      this.callUntil = now + 1100;
    } else if (draft && now > this.callUntil) {
      nextText = 'SLIPSTREAM';
      nextCrash = false;
      nextShow = true;
      this.callUntil = now + 200;
    }
    if (now > this.callUntil) {
      nextShow = false;
    }

    if (nextText !== this.callText) {
      this.callText = nextText;
      this.nodes.call.textContent = nextText;
    }
    if (nextCrash !== this.crash) {
      this.crash = nextCrash;
      this.nodes.call.classList.toggle('crash', nextCrash);
    }
    if (nextShow !== this.show) {
      this.show = nextShow;
      this.nodes.call.classList.toggle('show', nextShow);
    }
  }
}
