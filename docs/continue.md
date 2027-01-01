# Continue this project

Everything needed to carry on is in this repository. [Where to look](README.md) names the page for each task. Check every plan against [the vision](vision.md).

The to-do list and the issues are in `.scratch/`, which git ignores. They stay on the owner's Mac, so take that folder along to another computer.

1. Read `.scratch/first-release/todo.md`: what is in work, on which branch, and what waits for the owner. Keep it true with every merge.
2. Take the lowest issue in `.scratch/first-release/issues/` that is ready. One marked `claimed` may have been left behind: look at `git status` and the branches.

## What the owner wants

- **Mac and Windows first.** They use the app on both and report what they see. Fix that before anything new. Linux has to build.
- **A new version only when every branch is merged and checked.** The owner gets the packages together, with a short list of what to try, and tests by hand.
- **Nobody explains the same thing twice. That is the core.** Two ways of working lead there, and both count the same: one session as the control room, or many sessions that ask each other. Then come several accounts and providers, and the whole team in one place ([vision](vision.md)).
- **The prompt box is the most important component.** It goes before other parts of the window.
- **Codex is the reference** for how it looks and behaves. When a decision is open, build what Codex does, without asking. The board stays the first screen.
- **Every feature for every provider**, not for one first. Where one cannot, the window says why, and so does [the table](providers/README.md).
- **No lag.** The targets on the product page are real requirements.
- **A clean interface.** The owner is a design engineer and judges by looking. Show pictures before and after a change to the window.
- **Only Rust.** Do not propose TypeScript or a web framework again ([decision 0001](adr/0001-rust-and-gpui.md)).
- **Small, careful code**, with nothing added for later.
- **Independent work in parallel**, with each agent owning its own folders.
- **Plain language**, and no AI credited in commits or pull requests.

## Ask the owner before

- clicking "Add it" for the add-on, because it changes their Claude Code settings
- sending anything to a real agent session
- making anything public: a release, a package or a page. Each version needs their yes
- accepting a license, such as the one for Microsoft's Windows build files

**Not needed:** finished and checked `main` goes to GitHub without asking. The repository is public since 30 December 2026, so look for private things before each push.

## Joining the parts

Each part is written by a session of its own, on a branch of its own. The session that keeps the to-do list, the control room, writes no code: it reads the change, joins it into `main` when its tests and the lint pass, and talks with the owner. **Builds are bundled**, because they are expensive on the owner's computer: a branch is compiled once, when it is written, and packages are made once for a version. Then the window is looked at in both looks.

Still to do for the team: a try through a relay, between two houses.

## On hold: iPhone and Android

Phones wait until the three desktop systems work. A phone would only be a remote control. Nothing has run on one yet.

- The code of the graph builds for iOS and Android unchanged.
- The library to try is `itsbalamurali/gpui-mobile` at commit `a6d4262`, under Apache-2.0. Its license file is cut off, so ship the standard text. By its issue 121 the Android app crashes when its screen is started again.
- Try scrolling, the keyboard, selecting text, switching apps and VoiceOver before building any screen. If it is not good enough, use each phone's own interface over the same Rust code.

## Similar projects

[Research](research.md) covers agent messages and knowledge from sessions. Zeron (`zeronsh/zeron`, MIT, Rust) is the closest: look at it before planning a large feature. Happier covers similar ground, mostly in TypeScript. Copy no code from projects under the GPL or AGPL.
