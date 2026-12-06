// Bring your own AI: the prompt a player pastes into any AI tool, and reading the part file back out of the AI's
// answer. Pure functions, so the tests can call them (web/test/byo.test.ts).

/// The prompt for an AI tool: the kit's instructions and ranges, the player's car (so the AI can start from its
/// real values), and what the player asked for.
export function aiPrompt(instructions: string, ranges: string, car: { id: string; name: string; text: string }, ask: string): string {
  const want = ask.trim() || 'Suggest one part that would make this car more fun to drive, and design it.';
  return [
    instructions.trim(),
    '',
    '---',
    '',
    ranges.trim(),
    '',
    '---',
    '',
    `## My car: ${car.name} (id \`${car.id}\`)`,
    '',
    `Its full vehicle file is below. Start from its values for the slot you change, and if your part is written for this car, set \`"relative_to": "${car.id}"\`.`,
    '',
    '```json',
    car.text,
    '```',
    '',
    '## What I want',
    '',
    want,
  ].join('\n');
}

/// The part file inside an AI's answer: the first JSON object in it, found in a ```json block or bare text.
/// Answers null when there is none. Brace matching skips braces inside strings.
export function extractPart(answer: string): string | null {
  const fenced = [...answer.matchAll(/```[a-zA-Z]*\s*\n([\s\S]*?)```/g)].map((m) => m[1]);
  for (const t of [...fenced, answer]) {
    const found = firstObject(t);
    if (found) return found;
  }
  return null;
}

function firstObject(t: string): string | null {
  for (let start = t.indexOf('{'); start >= 0; start = t.indexOf('{', start + 1)) {
    let depth = 0;
    let inString = false;
    for (let i = start; i < t.length; i++) {
      const c = t[i];
      if (inString) {
        if (c === '\\') i++;
        else if (c === '"') inString = false;
      } else if (c === '"') inString = true;
      else if (c === '{') depth++;
      else if (c === '}' && --depth === 0) {
        const text = t.slice(start, i + 1);
        try {
          const v = JSON.parse(text);
          if (v && typeof v === 'object' && !Array.isArray(v)) return text;
        } catch { /* not JSON: try the next brace */ }
        break;
      }
    }
  }
  return null;
}
