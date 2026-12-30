# AgentMind website

The download page and the privacy page, made with Astro. The result is plain files, so any web server can serve them.

- Work on it: `npm install`, then `npm run dev`
- Test: `npm test`
- Build: `npm ci && npm run build`. The files are in `dist/`.
- Serve: `dist/` as the root of the site, with `/privacy` answered by `dist/privacy/index.html`

The page sends Mac visitors to the latest release asset for an Apple chip and Windows visitors to the 64-bit installer. Linux, phones, unknown systems and browsers without JavaScript lead to the install part of the README. The old early-access API at `https://api.hitchai.chat/api/early-access` stays as it is, and the page does not call it.
