# AgentMind website

The landing page and the privacy page, made with Astro. The result is plain files, so any web server can serve them.

The landing page has line drawings made for it (`src/art/`), one picture of the board with made-up sessions (`public/pictures/`, from 29 December 2026 until the control room makes new ones with the 0.9.1 window), and terminals with made-up sessions. `src/style.css` uses the variable names and component parts of shadcn/ui (button, badge, card, tabs, accordion, kbd) with the values that the app gives its kit in `crates/desktop/src/theme/`, so change them there first. The only JavaScript is `src/download.js`; the steps of the sample session, Allow and Deny, and the questions work with HTML and CSS. There are no outside fonts, trackers or cookies.

- Work on it: `npm install`, then `npm run dev`
- Test: `npm test`
- Build: `npm ci && npm run build`. The files are in `dist/`.
- Serve: `dist/` as the root of the site, with `/privacy` answered by `dist/privacy/index.html`

The page sends Mac visitors to the latest release asset for an Apple chip and Windows visitors to the 64-bit installer. Linux, phones, unknown systems and browsers without JavaScript lead to the install part of the README. The old early-access API at `https://api.hitchai.chat/api/early-access` stays as it is, and the page does not call it.
