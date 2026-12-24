# 22: The New task page

**What to build:** New task is a page with one box, as in Codex and `docs/design.md`.

**Blocked by:** 21, 17

**Status:** resolved

- [x] Heading "What needs doing?", and one composer with the computer and the project on a tray above it and the agent inside it
- [x] Each menu starts with the last choice
- [x] The text "It appears on the board in a few seconds" is replaced by what really happens
- [x] Starting a task was tried with a stand-in agent, on this computer and on a connected one

## Comments

- "A connected one" was a second engine in another folder of the same Mac, with made-up data. Two real computers were not tried, nor Windows and Linux.
- The menus start with the last choice, no longer with the project on the screen.
- A task sent to another computer begins with "Task from <name>, sent through AgentMind…". Its title is now its own first words, on every computer that reads it with this version; the line stays in the conversation. A session that already has the old title keeps it until its transcript is read again from the start.
- Another computer sends no project names, so its projects show their folder's name: `api`, not `acme/api`. The graph here cannot tell either: it knows the projects of a teammate's sessions, but no folder. Comparing names would guess wrong when a session ran in a subfolder, such as `monorepo/api` beside `acme/api`, and a task would start in the wrong project. It needs the project names beside the folders in `Live` (`crates/sync`).
