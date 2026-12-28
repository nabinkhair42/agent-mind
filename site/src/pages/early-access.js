import { open, save } from '../signups.js';

export const prerender = false;

let db;

export async function POST({ request, redirect }) {
  const form = await request.formData().catch(() => new FormData());
  db ??= open(process.env.SIGNUPS ?? 'data/signups.db');
  if (save(db, form)) return redirect('/joined', 303);
  return new Response('This email address is not complete. Go back and check it.', { status: 400 });
}
