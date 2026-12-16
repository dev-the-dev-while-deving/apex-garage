import { test } from 'node:test';
import assert from 'node:assert/strict';
import { parseFlow, nearMissLabel, FlowHud, type FlowHudNodes, type FlowState } from '../src/flow-hud.ts';

test('flow state parses with its events', () => {
  const f = parseFlow([0.5, 3, 7, 1, 2, 1, 0.8, 1, 2, 0, 0]);
  assert.equal(f.level, 0.5);
  assert.equal(f.streak, 3);
  assert.ok(f.drafting);
  assert.deepEqual(f.events, [
    { kind: 'near', close: 0.8, oncoming: true },
    { kind: 'crash', close: 0, oncoming: false },
  ]);
  assert.deepEqual(parseFlow([]).events, []);
});

test('near-miss call-outs grow with how close and count the streak', () => {
  assert.equal(nearMissLabel(0.1, false, 1), 'NEAR MISS');
  assert.equal(nearMissLabel(0.5, false, 2), 'CLOSE ×2');
  assert.equal(nearMissLabel(0.9, true, 5), 'ONCOMING WHISKER ×5');
});

function stubFlowNodes() {
  let writes = 0;
  let rootHidden = true;
  let fillTransform = 'scaleX(0)';
  let callText: string | null = '';
  const attrs = new Map<string, string>();
  const rootClasses = new Set<string>();
  const callClasses = new Set<string>();

  const makeClassList = (set: Set<string>) => ({
    toggle(token: string, force?: boolean) {
      writes++;
      const on = force ?? !set.has(token);
      if (on) set.add(token);
      else set.delete(token);
      return on;
    },
  });

  const nodes: FlowHudNodes = {
    root: {
      get hidden() { return rootHidden; },
      set hidden(v: boolean) { writes++; rootHidden = v; },
      classList: makeClassList(rootClasses),
    },
    bar: {
      setAttribute(name: string, value: string) { writes++; attrs.set(name, value); },
    },
    fill: {
      style: {
        get transform() { return fillTransform; },
        set transform(v: string) { writes++; fillTransform = v; },
      },
    },
    call: {
      get textContent() { return callText; },
      set textContent(v: string | null) { writes++; callText = v; },
      classList: makeClassList(callClasses),
    },
  };

  return {
    nodes,
    get writes() { return writes; },
    resetWrites() { writes = 0; },
    get hidden() { return rootHidden; },
    get transform() { return fillTransform; },
    get ariaNow() { return attrs.get('aria-valuenow'); },
    get callText() { return callText; },
    rootClasses,
    callClasses,
  };
}

test('FlowHud performs zero DOM writes on unchanged steady-state frames', () => {
  const stub = stubFlowNodes();
  const hud = new FlowHud(stub.nodes);
  const steady: FlowState = { level: 0.42, streak: 1, best: 1, drafting: false, events: [] };

  // First frame writes hidden, transform, and aria-valuenow.
  hud.update(steady, 1000);
  assert.equal(stub.hidden, false);
  assert.equal(stub.transform, 'scaleX(0.42)');
  assert.equal(stub.ariaNow, '42');
  assert.equal(stub.writes, 3);

  // 60 steady-state frames at 60 fps should perform zero DOM writes.
  stub.resetWrites();
  for (let i = 1; i <= 60; i++) {
    hud.update(steady, 1000 + i * 16.67);
  }
  assert.equal(stub.writes, 0);
});

test('FlowHud writes scaleX, ARIA, classes, and call-outs only when state changes', () => {
  const stub = stubFlowNodes();
  const hud = new FlowHud(stub.nodes);

  hud.update({ level: 0.25, streak: 0, best: 0, drafting: false, events: [] }, 1000);
  stub.resetWrites();

  // Cross hot threshold, start drafting, and fire a near-miss event.
  hud.update({
    level: 0.8,
    streak: 3,
    best: 3,
    drafting: true,
    events: [{ kind: 'near', close: 0.85, oncoming: true }],
  }, 1100);
  assert.equal(stub.transform, 'scaleX(0.8)');
  assert.equal(stub.ariaNow, '80');
  assert.ok(stub.rootClasses.has('hot'));
  assert.ok(stub.rootClasses.has('draft'));
  assert.equal(stub.callText, 'ONCOMING WHISKER ×3');
  assert.ok(stub.callClasses.has('show'));
  assert.ok(!stub.callClasses.has('crash'));
  assert.equal(stub.writes, 6);

  // Next frame within call-out window: no events, same level & drafting -> 0 writes.
  stub.resetWrites();
  hud.update({ level: 0.8, streak: 3, best: 3, drafting: true, events: [] }, 1500);
  assert.equal(stub.writes, 0);

  // Crash event updates text and sets crash class without rewriting show/hot/draft.
  hud.update({
    level: 0,
    streak: 0,
    best: 3,
    drafting: false,
    events: [{ kind: 'crash', close: 0, oncoming: false }],
  }, 1600);
  assert.equal(stub.transform, 'scaleX(0)');
  assert.equal(stub.ariaNow, '0');
  assert.ok(!stub.rootClasses.has('hot'));
  assert.ok(!stub.rootClasses.has('draft'));
  assert.equal(stub.callText, 'FLOW LOST');
  assert.ok(stub.callClasses.has('crash'));
  assert.ok(stub.callClasses.has('show'));

  // After crash call-out expires, show is removed once and stays quiet on later frames.
  stub.resetWrites();
  hud.update({ level: 0, streak: 0, best: 3, drafting: false, events: [] }, 2800);
  assert.ok(!stub.callClasses.has('show'));
  assert.equal(stub.writes, 1);

  stub.resetWrites();
  hud.update({ level: 0, streak: 0, best: 3, drafting: false, events: [] }, 2900);
  assert.equal(stub.writes, 0);

  // Drafting after expiry shows SLIPSTREAM and clears crash class.
  hud.update({ level: 0, streak: 0, best: 3, drafting: true, events: [] }, 3000);
  assert.equal(stub.callText, 'SLIPSTREAM');
  assert.ok(stub.callClasses.has('show'));
  assert.ok(!stub.callClasses.has('crash'));
});

test('FlowHud clamps out-of-range flow levels to 0..100 and syncs hide()', () => {
  const stub = stubFlowNodes();
  const hud = new FlowHud(stub.nodes);

  hud.update({ level: 1.45, streak: 0, best: 0, drafting: false, events: [] }, 100);
  assert.equal(stub.transform, 'scaleX(1)');
  assert.equal(stub.ariaNow, '100');

  hud.update({ level: -0.3, streak: 0, best: 0, drafting: false, events: [] }, 200);
  assert.equal(stub.transform, 'scaleX(0)');
  assert.equal(stub.ariaNow, '0');

  // NaN clamps to 0 without writing since pct is already 0.
  stub.resetWrites();
  hud.update({ level: Number.NaN, streak: 0, best: 0, drafting: false, events: [] }, 300);
  assert.equal(stub.writes, 0);

  // hide() writes once, repeated hide() writes zero, and next update() unhides.
  hud.hide();
  assert.equal(stub.hidden, true);
  assert.equal(stub.writes, 1);

  stub.resetWrites();
  hud.hide();
  assert.equal(stub.writes, 0);

  hud.update({ level: 0, streak: 0, best: 0, drafting: false, events: [] }, 400);
  assert.equal(stub.hidden, false);
  assert.equal(stub.writes, 1);
});
