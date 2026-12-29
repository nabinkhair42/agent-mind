# AgentMind website

The early-access page and the privacy page, made with Astro. The result is plain files, so any web server can serve them.

- Work on it: `npm install`, then `npm run dev`
- Build: `npm ci && npm run build`. The files are in `dist/`.
- Serve: `dist/` as the root of the site, with `/privacy` answered by `dist/privacy/index.html`

The form posts to `https://api.hitchai.chat/api/early-access`, which keeps the addresses. Its code is not in this repository.
