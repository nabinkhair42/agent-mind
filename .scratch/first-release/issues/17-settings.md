# 17: Settings

**What to build:** A person opens Settings from the user control and finds there everything that can be set, and the state of every part.

**Blocked by:** 21

**Status:** claimed

- [x] Pages: Computers, Agents, General and Data controls. No page for something that does not work yet
- [x] Each page shows the real state, also when something is off, missing or failed
- [x] Nothing here changes another program's settings. For the Claude Code mod it shows the command, and says that it changes the settings of Claude Code
- [x] Unarchive brings a session back
- [ ] Import: what was imported from each agent, what could not be read, and a button that looks at everything again. Written, but its tests have not run and nobody has seen it in the window yet
- [x] Works by keyboard, in both looks, and in a narrow window

## Facts

How it looks: `docs/design.md`, "The window". Leave out a control until the part behind it works.

## Pages

The owner cares most about **Computers**, because it is where they connect their devices.

- **Way in:** the user control at the foot of the sidebar shows this computer's name. One click on it, or Cmd+, (Ctrl+,), opens Settings on Computers. There is no menu; the look is on General. Settings has its own list of pages with a way back on top, and Escape goes back to where the person was. Drafts stay.
- **Computers:** this one on top, with a name that can be changed. Below it the team: name, online or not, last synced in words. "Connect a computer" offers both ways: make an invite, with Copy and the time that is left, or paste one. Remove asks first.
- **Agents:** whether Claude Code and Codex were found, and whether follow-ups can reach them. For the Claude Code mod, show its state and what to do; do not install it.
- **General:** the look, and what closing the window does on this system.
- **Data controls:** what was imported from each agent (`App::import`) and Import again: every file is checked once more and read on from where the reader was, so nothing is stored twice, and sessions of deleted files stay. Then where AgentMind keeps its data, how much room it takes, and a button that shows the folder in the file manager. Below it the archived sessions, the latest first, each with Unarchive, and a field to filter them when there are more than ten. Nothing that deletes data: that needs the owner's decision first.

The engine has all of it in `crates/engine/src/app.rs`. `computers`, `link` and `reach` only look at what is in memory. `invite`, `invited`, `cancel_invite`, `join`, `remove`, `name`, `set_name` and `agent` can wait for the network, the disk or a program, so never call them on the window's thread.

Say what is true, in the words of the command line and `docs/adr/0004-direct-team-sync.md`: an invite works once, for ten minutes, while AgentMind is open on both computers. Removing is for good, that computer keeps what it has, and it needs a new invite to come back.

An invite is a secret: never log it, and forget it when it is used or the page closes.

**States:** no team yet, invite waiting, invite ran out, joining, invite refused, computer offline, never synced, name empty or too long, engine error.

**Try it for real** with two engines on made-up data in separate folders, as in `crates/cli/tests/run.rs`.
