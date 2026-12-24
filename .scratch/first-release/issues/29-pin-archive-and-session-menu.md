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
- [ ] Open in was tried with the real file manager and VS Code, on macOS, Windows and Linux

## Facts

- The rules and the file are in `crates/desktop/src/kept.rs`, the menu is `crates/desktop/src/ui/session_menu.rs`, and `crates/desktop/src/ui/folder.rs` shows and opens folders.
- Pins, names and the archive are in `sessions.json` in AgentMind's data folder, by the id of the session. They are not shared with the team, and nothing is written to the files of an agent. A damaged file is put aside as `sessions.damaged`, and the app starts without pins.
- "Open in" starts programs without a shell and only for a path that is a folder, because the path comes from a transcript.
- Search finds a renamed session by its own name, not by the title from its agent.
- On the board the menu opens by right click only. By keyboard it opens from the title on the session page.
- The list of archived sessions belongs to Settings, issue 17.
- Not built: share, delete, fork, mark as unread, and moving a session to another project.
