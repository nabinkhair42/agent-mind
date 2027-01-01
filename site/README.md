# AgentMind website

The landing page and the privacy page, made with Astro. The result is plain files, so any web server can serve them.

The landing page tells why AgentMind exists: nine agents in a Dock make room for one board. It has line drawings made for it (`src/art/`), one picture of the board from the 0.9.1 window with made-up sessions (`public/pictures/`), and the app's session page, Tasks panel and Allow question rebuilt in HTML from how the app draws them, with the same made-up story. `src/style.css` uses the variable names and component parts of shadcn/ui with the values that the app gives its kit in `crates/desktop/src/theme/`, so change them there first. JavaScript: `src/download.js` gives every download button the visitor's system, and `src/field.js` lights the letters under the pointer; the Dock plays once when it comes into view. The steps of the sample session, Allow and Deny, and the questions work with HTML and CSS. With less motion nothing moves. There are no outside fonts, trackers or cookies.

- Work on it: `npm install`, then `npm run dev`
- Test: `npm test`
- Build: `npm ci && npm run build`. The files are in `dist/`.
- Serve: `dist/` as the root of the site, with `/privacy` answered by `dist/privacy/index.html`

The page sends Mac visitors to the latest release asset for an Apple chip and Windows visitors to the 64-bit installer. Linux, phones, unknown systems and browsers without JavaScript lead to the install part of the README. The old early-access API at `https://api.hitchai.chat/api/early-access` stays as it is, and the page does not call it.
