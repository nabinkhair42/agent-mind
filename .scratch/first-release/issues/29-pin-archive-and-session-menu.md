# 29: Pin, archive and the session menu

**What to build:** A person keeps the sessions that matter at the top, puts the others away, and finds everything that can be done with a session in one menu, as in Codex.

**Blocked by:** None (can start immediately)

**Status:** claimed

The owner: the title of a session opens a menu, as in Codex, and the row with the number of finished sessions goes away.

- [x] A session's row in the sidebar shows Pin and Archive under the pointer and for the arrow keys, and nothing else in the row moves
- [x] Pinned sessions stand once, in a group above the projects, also when they have finished
- [x] An archived session is out of the sidebar, the board and the counts. Search still finds it
- [x] It comes back by itself on newer activity or when it needs the person. One that works or needs the person cannot be archived
- [x] The same menu opens from the title, from a row and from a card: Pin, Rename, Copy, Open in, Archive
- [x] An own name stands everywhere in place of the agent's title, and an empty one brings the title back
- [x] The sidebar lists only open sessions, and those that are pinned or on screen
- [x] Mark as unread puts a blue dot on the row and the card until the session is opened. A session that finishes out of sight gets the same dot
- [x] Fork opens the New task page with the session named, for Claude Code, Codex and OpenCode, and starts only when the person sends
- [x] The menu of a card and of a row opens by keyboard too
- [ ] Open in was tried with the real file manager and VS Code, on macOS, Windows and Linux

## Facts

- The rules and the file are in `crates/desktop/src/kept.rs`, the menu is `crates/desktop/src/ui/session_menu.rs`, and `crates/desktop/src/ui/folder.rs` shows and opens folders.
- Pins, names and the archive are in `sessions.json` in AgentMind's data folder, by the id of the session. They are not shared with the team, and nothing is written to the files of an agent. A damaged file is put aside as `sessions.damaged`, and the app starts without pins.
- "Open in" starts programs without a shell and only for a path that is a folder, because the path comes from a transcript. VS Code gets `--new-window`: with its setting `window.openFoldersInNewWindow` off, a folder would else replace the person's last window ([its source](https://github.com/microsoft/vscode/blob/main/src/vs/platform/windows/electron-main/windowsMainService.ts)).
- Search finds a renamed session by its own name, not by the title from its agent.
- By keyboard the menu opens on the chosen card or row with Shift+F10, the menu key of a PC, or Control+Enter, and from the title on the session page.
- Unread: Codex has the row "Mark as unread" (U), and people report that its blue dot also appears by itself when an answer is complete while they look at another thread ([report](https://community.openai.com/t/intermittent-missing-blue-unread-indicators-and-completion-notifications-in-chatgpt-desktop/1414784)). Its own documentation does not describe the dot. So both lead to one mark here, `Kept::unread`, with one rule in `Kept::notice`.
- A Codex session never gets the dot by itself: Codex does not say whether it is busy, so AgentMind sees no end of its work. Neither does work that ended while the window was closed.
- A finished session that is unread has its dot on the board only, because the sidebar lists open sessions.
- Fork: which agents can do it, how, and the sources are in `docs/agents.md`. Nothing is copied before the person sends.
- The list of archived sessions belongs to Settings, issue 17.
- Not built: share, delete, and moving a session to another project or section.
