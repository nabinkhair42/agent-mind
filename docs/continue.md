# Continue this project

Everything needed to carry on is in this repository, so a new person or a new agent can take over at any point.

## Read first

1. [Vision](vision.md): what the owner wants it to be. Check every plan against it.
2. [Product](product.md): what AgentMind is, and what exists.
3. [Glossary](../GLOSSARY.md): the words to use.
4. [How it is built](architecture.md) and the [decisions](adr/).
5. [Working with the agents](agents.md), before touching the reader or follow-ups.
6. [The rules for changing code](../AGENTS.md).

The to-do list and the issues are notes in `.scratch/`. They are not in git: they stay on the owner's Mac, so take that folder along when you work on another computer.

With them, read the to-do list (`.scratch/first-release/todo.md`): what is in work, on which branch, what waits for the owner, and how work gets into `main`. Keep it true with every merge.

Then open `.scratch/first-release/issues/` and take the lowest issue that is ready. An issue marked `claimed` may have been left behind: run `git status` and look at the branches to see how far it came.

## What the owner wants

- **Mac and Windows first.** They use the app on both and report what they see. Fix that before anything new. Linux has to build.
- **A new version only when every branch is merged and checked.** The owner gets the Mac and the Windows package together, with a short list of what to try, and tests by hand.
- **Every plan is checked against the first day.** Agents that ask each other and give each other work are the core.
- **The prompt box is the most important component**, in the owner's words. It goes before other parts of the window.
- **Codex is the reference for the interface and for how it behaves**, in light, dark and system looks. When a decision about either is open, look at what Codex does and build that, without asking. The board stays the first screen.
- **No lag.** Speed is a feature, and the targets on the product page are real requirements.
- **A world-class, clean interface.** The owner is a design engineer and judges it by looking. Show screenshots or drawings before and after a change to the window.
- **Only Rust.** Do not propose TypeScript or a web framework again; [decision 0001](adr/0001-rust-and-gpui.md) has the reasons.
- **Small, careful code.** The least that fully works, with nothing added for later.
- **Independent work in parallel**, with each agent owning its own folders.
- **No AI credited** in commits or pull requests.
- **Plain language**, without jargon.

## Ask the owner before

- clicking "Add it" for the add-on of Claude Code, because it changes their Claude Code settings
- sending anything to a real agent session
- creating a GitHub repository, pushing, or making anything public
- accepting a license, such as the one for Microsoft's Windows build files

## Joining the parts

Several parts are often written at the same time, each on a branch of its own. The to-do list names each branch, how far it is, and how it gets into `main`; the session that keeps that list also talks with the owner. Work goes first into the branch `next`. When all tests pass there together, the lint is clean and the window was looked at in both looks, it goes into `main`.

Still to do for the team: try it through a relay, between two houses (issue 05). [The first test](first-team-test.md) has the steps.

## On hold: iPhone and Android

Phones wait until the three desktop systems work. Nothing has run on a phone or a simulator, so it is unknown whether GPUI is good enough there.

- The knowledge graph code builds for iOS and Android unchanged.
- The library to try is `itsbalamurali/gpui-mobile` at commit `a6d4262`, used under Apache-2.0. Its license file is cut off, so ship the standard text. In its issue 121, the Android app crashes when its screen is started again.
- Try scrolling, the keyboard, selecting text, switching apps and VoiceOver before building any screen.
- If it is not good enough, use each phone's own interface with the same Rust code underneath.

A phone would only be a remote control. Agents run on computers.

## Similar projects

[What we can learn from others](research.md) covers agent communication and knowledge from sessions.

Zeron (`zeronsh/zeron`, MIT, Rust) is the closest: look at it before planning a large feature. In December 2026 its introduction did not mention a knowledge graph shared by a team. Happier covers similar ground, mostly in TypeScript. Do not copy code from projects under the GPL or AGPL.
