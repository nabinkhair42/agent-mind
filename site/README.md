# AgentMind website

The early-access page and the privacy page, made with Astro. The scripts draw the light and turn the form into its answer; without them the form still works and ends on `/joined`. One small program serves them and keeps the sign-ups in a SQLite file.

- Work on it: `npm install`, then `npm run dev`
- Test: `npm test`
- Build: `DOMAIN=example.com npm run build`
- Serve on a VM: `HOST=127.0.0.1 PORT=4321 SIGNUPS=/var/lib/agentmind/signups.db npm start`, behind a proxy that adds HTTPS and sends `X-Forwarded-Host` and `X-Forwarded-Proto`. The proxy also has to limit how often one address may post to `/early-access`.
- Read the sign-ups: `sqlite3 -csv signups.db 'select * from signups'`

Without `SIGNUPS` they go to `data/signups.db`, which git ignores.
