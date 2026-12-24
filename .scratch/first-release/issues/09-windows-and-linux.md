# 09: Try the app on Windows and Linux

**What to build:** The app opens and works on a real Windows PC and on a Linux desktop.

**Blocked by:** 06, 08

**Status:** ready-for-human

- [ ] The owner's Windows PC runs a build from GitHub
- [ ] The window opens on Linux
- [ ] Problems found become issues of their own
- [x] Everything except the window compiles for Windows without warnings, and its tests pass in Wine

**Checked without a Windows computer.** Some sync test runs end early in Wine because Wine's own server stops; other runs of the same program pass every test. These tests do not run on Windows: the whole engine with stand-in agents (`crates/engine/tests/engine.rs`), links, pipes, hooks, unreadable files and slow git in `crates/changes`, and who may read `machine.key`.

**Still to try on a real Windows PC:** the window, which needs Microsoft's build tools; Ctrl+C in `agentmind run`; that no console window flashes; the real `git`, `claude` and `codex`.
