import assert from 'node:assert/strict';
import { test } from 'node:test';
import { open, save } from './signups.js';

test('keeps each address once and nothing that is no address', () => {
  const db = open(':memory:');
  const send = (fields) => save(db, new Map(Object.entries(fields)));
  assert.ok(send({ email: ' ana@acme.test ' }));
  assert.ok(send({ email: 'ANA@acme.test' }));
  assert.ok(send({ email: 'ben@acme.test' }));
  assert.ok(send({ email: 'spam@acme.test', website: 'x' }));
  assert.ok(![{}, { email: 'ana' }, { email: 'a b@acme.test' }, { email: `${'a'.repeat(250)}@acme.test` }].some(send));
  const rows = db.prepare('select email from signups').all().map((row) => row.email);
  assert.deepEqual(rows, ['ana@acme.test', 'ben@acme.test']);
});
