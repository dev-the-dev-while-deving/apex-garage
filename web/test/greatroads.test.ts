import { test } from 'node:test';
import assert from 'node:assert/strict';
import { GreatRuns, readGreatRoad, clock, flowScore } from '../src/greatroads.ts';

const road = readGreatRoad([1000, 3000, -12, 4], 'Raven Snake')!;

test('a great road is read, named and keyed', () => {
  assert.equal(road.name, 'THE RAVEN SNAKE');
  assert.equal(road.key, '-12:4');
  assert.equal(readGreatRoad([], ''), null);
  assert.equal(clock(65.25), '1:05.3');
  assert.equal(flowScore(30, 60, 2), 600);
});

test('the line counts down, times the run and keeps the best', () => {
  const g = new GreatRuns();
  assert.match(g.update(0, 0.1, 600, road, 0, 0)!, /AHEAD · THE RAVEN SNAKE · 400 M/);
  assert.match(g.update(1000, 0.1, 1010, road, 1, 0)!, /0.0 \/ 2.0 KM/);
  // 60 s of full flow and one near miss.
  let line = '';
  for (let i = 1; i <= 600; i++) line = g.update(1000 + i * 100, 0.1, 1010 + i * 3.4, road, 1, i === 5 ? 1 : 0)!;
  assert.match(line, /THE RAVEN SNAKE · 0:58\.\d · FLOW 1050 · FIRST RUN/);
  const bests = g.takeFinished()!;
  assert.equal(bests.length, 1);
  assert.equal(g.takeFinished(), null);
  // The result stays a while, then the line clears.
  assert.match(g.update(70000, 0.1, 3100, road, 0, 0)!, /FIRST RUN/);
  assert.equal(g.update(90000, 0.1, 3100, null, 0, 0), null);
  // Next time the countdown shows the best.
  assert.match(new GreatRuns(bests).update(0, 0.1, 900, road, 0, 0)!, /BEST 0:58/);
});

test('joining late is not timed, and leaving the road drops the run', () => {
  const g = new GreatRuns();
  g.update(0, 0.1, 1500, road, 1, 0);
  assert.match(g.update(100, 0.1, 3001, road, 1, 0)!, /START AT THE GATE/);
  assert.equal(g.takeFinished(), null);
  const h = new GreatRuns();
  h.update(0, 0.1, 1005, road, 1, 0);
  assert.equal(h.update(100, 0.1, 50, null, 1, 0), null);
  assert.match(h.update(200, 0.1, 2000, road, 1, 0)!, /1.0 \/ 2.0 KM$/);
});
