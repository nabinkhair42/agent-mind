# 04: Board and session view

**What to build:** Open the app, see every session on the board, open one, and read its conversation beside its changes.

**Blocked by:** None (can start immediately)

**Status:** claimed

- [x] Four columns that update by themselves
- [ ] The whole app can be used from the keyboard
- [x] Removed secrets appear as grey bars
- [ ] Meets the quality targets on the product page, with measurements
- [ ] A choice of System, Light or Dark is remembered, and System follows the computer while the app is open
- [x] The session page and the side panel have the shape of Codex

## Comments

The session page has the shape of `docs/design.md`: blue bubbles, "Worked for 4 min", the follow-up box, and a side panel with Changes and Commits. Tried on macOS only, with made-up sessions.

- **Time:** "Worked for" is the time between two messages, so waiting for a permission counts too.
- **Files:** the graph keeps only the latest edit of a file, so a file that was edited twice shows in the later line alone.
- **Left for other issues:** the look is in 21 and New task in 22.
