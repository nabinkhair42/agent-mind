# 27: The side panel for changes and commits

**What to build:** Looking through what a session changed is quick and pleasant, as in Codex: which changes, which file, what changed in it.

**Blocked by:** None (can start immediately)

**Status:** claimed

The owner: the panel "needs detailed work", and the "This session" menu works but does not look good.

- [ ] How Codex and two other great review panels work was looked up, with links and measured sizes, before drawing
- [ ] The menu that chooses the changes reads clearly: each choice says what it holds, the chosen one is marked, and one that is empty or not possible says why
- [ ] The files are easy to scan: state, name, folder and numbers line up, long names stay readable, and many files stay fast
- [ ] A person can go through all files without returning to the list, by mouse and keyboard
- [ ] Commits say when they were made, and opening one shows its changes in the same way
- [ ] The panel has a good smallest and largest width, is dragged easily, and remembers it
- [ ] No changes, no git, a deleted folder, a teammate who is offline, a huge file and a binary file each look finished
- [ ] Works by keyboard, in both looks and in a narrow window

## Facts

- The code is `crates/desktop/src/ui/panel.rs` and `crates/desktop/src/changes_view/`. The data comes from `crates/changes`.
- The session page is for reading. It does not edit, stage or undo changes.
- A tab Agents joins Changes and Commits later, issue 20.
