import { mkdirSync } from 'node:fs';
import { dirname } from 'node:path';
import { DatabaseSync } from 'node:sqlite';

export function open(file) {
  if (file !== ':memory:') mkdirSync(dirname(file), { recursive: true });
  const db = new DatabaseSync(file);
  db.exec('create table if not exists signups (email text primary key collate nocase, at text not null)');
  return db;
}

/** Whether the address looks like one. An address that is known already changes nothing, and nobody is told. */
export function save(db, form) {
  // People do not see this field, programs that send spam fill it in.
  if (form.get('website')) return true;
  const email = String(form.get('email') ?? '').trim();
  if (email.length > 254 || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) return false;
  db.prepare('insert or ignore into signups values (?, ?)').run(email, new Date().toISOString());
  return true;
}
