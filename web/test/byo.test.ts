import { test } from 'node:test';
import assert from 'node:assert/strict';
import { aiPrompt, extractPart } from '../src/byo.ts';

const part = '{\n  "format": "apex-part/0.2",\n  "id": "x",\n  "name": "Brace { in a string }"\n}';

test('the part comes out of a fenced answer with chat around it', () => {
  const answer = `Here is your part:\n\n\`\`\`json\n${part}\n\`\`\`\n\nI estimated the {mass}.`;
  assert.equal(extractPart(answer), part);
});

test('a bare object and a missing one', () => {
  assert.equal(JSON.parse(extractPart(`Sure! ${part} Hope that helps`)!).id, 'x');
  assert.equal(extractPart('No JSON here {not json}'), null);
  assert.equal(extractPart(''), null);
});

test('the prompt carries the instructions, the car and the ask', () => {
  const p = aiPrompt('INSTR', 'RANGES', { id: 'mx5-nd2', name: 'MX-5', text: '{"id":"mx5-nd2"}' }, 'a turbo');
  for (const s of ['INSTR', 'RANGES', '"relative_to": "mx5-nd2"', '{"id":"mx5-nd2"}', 'a turbo']) assert.ok(p.includes(s), s);
  assert.ok(aiPrompt('I', 'R', { id: 'a', name: 'A', text: '{}' }, '  ').includes('Suggest one part'));
});
