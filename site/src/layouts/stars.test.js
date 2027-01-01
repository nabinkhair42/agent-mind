import test from 'node:test';
import assert from 'node:assert/strict';

test('star counts are written as GitHub writes them', async () => {
  globalThis.fetch = async () => ({ ok: false });
  const { short } = await import('./stars.js');
  assert.equal(short(5), '5');
  assert.equal(short(999), '999');
  assert.equal(short(1234), '1.2k');
  assert.equal(short(25000), '25k');
});
