import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

// The picture of a shared link: 1200 by 630 as the meta tags say, and light enough for crawlers.
test('og.png is 1200 by 630 and under 300 KB', () => {
  const file = readFileSync(new URL('../public/og.png', import.meta.url));
  assert.equal(file.readUInt32BE(16), 1200);
  assert.equal(file.readUInt32BE(20), 630);
  assert.ok(file.length < 300 * 1024);
});
