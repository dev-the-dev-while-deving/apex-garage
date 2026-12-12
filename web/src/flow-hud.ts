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
