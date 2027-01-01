# AgentMind website

The landing page and the privacy page, made with Astro. The result is plain files, so any web server can serve them.

The landing page opens as GitHub's Copilot page does: the name, the sentence and the download, and the real board below on the blue of the app with a grid; letters fall by themselves at its sides. Every picture is a real screenshot of the 0.9.1 window with made-up sessions (`public/pictures/`, made by the control room), with nothing drawn over it; in the control room picture an example address and a folder path are painted over with the panel's own color. The sample session and the control room each have three scenes of real windows of the app, laid out on one calm color, such as the asking session in front of the one that answers; a click on the title of a point shows its scene and lights the title as the links of the header are lit. What else it does is a row of cards that goes by sideways, with the features the control room names as exceptional. The type is that of GitHub's Copilot page: Mona Sans and Mona Sans Mono, variable, unmodified from their authors (`public/fonts/`, OFL with the reserved name "Mona", so the files must not be changed or subset). `src/style.css` uses the variable names and component parts of shadcn/ui with the values that the app gives its kit in `crates/desktop/src/theme/`, so change them there first. JavaScript: `src/download.js` gives every download button the visitor's system, `src/field.js` lets the letters beside the start fall by themselves and under the pointer, and the page switches the pictures of the stories and moves the cards. With less motion nothing moves and each scene shows its end. There are no outside fonts, trackers or cookies.

- Work on it: `npm install`, then `npm run dev`
- Test: `npm test`
- Build: `npm ci && npm run build`. The files are in `dist/`.
- Serve: `dist/` as the root of the site, with `/privacy` answered by `dist/privacy/index.html`

The page sends Mac visitors to the latest release asset for an Apple chip and Windows visitors to the 64-bit installer. Linux, phones, unknown systems and browsers without JavaScript lead to the install part of the README. The old early-access API at `https://api.hitchai.chat/api/early-access` stays as it is, and the page does not call it.
