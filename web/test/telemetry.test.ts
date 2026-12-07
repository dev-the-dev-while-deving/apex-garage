import { test } from 'node:test';
import assert from 'node:assert/strict';
import { chartSvg } from '../src/telemetry.ts';

test('chartSvg escapes label, color, and unit against SVG/HTML injection', () => {
  const svg = chartSvg(
    [{
      points: [{ x: 0, y: 10 }, { x: 50, y: 20 }],
      color: '#fff" onload="alert(1)',
      label: '<script>evil()</script> & "quote" \'apos\'',
    }],
    { w: 200, h: 100, xMax: 100, yMin: 0, yMax: 50, unit: 'Speed"><svg onload=x>' },
  );
  assert.ok(!svg.includes('<script>'), 'raw <script> must be escaped');
  assert.ok(!svg.includes('onload="alert(1)"'), 'raw attribute injection in color must be escaped');
  assert.ok(!svg.includes('<svg onload=x>'), 'raw tag injection in unit must be escaped');
  assert.ok(svg.includes('stroke="#fff&quot; onload=&quot;alert(1)"'));
  assert.ok(svg.includes('<title>&lt;script&gt;evil()&lt;/script&gt; &amp; &quot;quote&quot; &#39;apos&#39;</title>'));
  assert.ok(svg.includes('aria-label="Speed&quot;&gt;&lt;svg onload=x&gt;"'));
});

test('chartSvg renders polyline points and zero line when range crosses zero', () => {
  const svg = chartSvg(
    [{ points: [{ x: 0, y: -1 }, { x: 100, y: 1 }], color: '#ff8a4c', label: 'Delta', dash: true }],
    { w: 100, h: 100, xMax: 100, yMin: -2, yMax: 2, unit: 'Delta s' },
  );
  assert.ok(svg.includes('stroke-dasharray="6 4"'));
  assert.ok(svg.includes('points="0.0,75.0 100.0,25.0"'));
  assert.ok(svg.includes('y1="50" y2="50"'));
});
