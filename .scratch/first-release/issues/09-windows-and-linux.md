# 09: Try the app on Windows and Linux

**What to build:** The app opens and works on a real Windows PC and on a Linux desktop.

**Blocked by:** 06, 08

**Status:** ready-for-human

- [ ] The owner's Windows PC runs a build from GitHub
- [x] The window opens on Linux, on virtual X11 and Wayland screens
- [ ] The window opens on a real Linux desktop
- [ ] Problems found become issues of their own
- [x] Everything except the window compiles for Windows without warnings, and its tests pass in Wine

**Checked without a Windows computer.** Some sync test runs end early in Wine because Wine's own server stops; other runs of the same program pass every test. Now and then `agentmind.exe` ends with a "page fault" within the first seconds in Wine: Wine's own `GetAdaptersAddresses` loses registers when two threads call it at once. A program of 30 lines without AgentMind shows the same in 4 of 360 starts, so it is no fault of AgentMind. These tests do not run on Windows: the whole engine with stand-in agents (`crates/engine/tests/engine.rs`), links, pipes, hooks, unreadable files and slow git in `crates/changes`, and who may read `machine.key`.

**`agentmind.exe` and a Mac as one team, with the `.exe` in Wine on the same Mac:** joining, history and new sessions pass in both directions, also with spaces, umlauts and Japanese in the paths. A second engine is refused, Ctrl+C stops it, and `remove` works from both sides. After the program was paused for 35 seconds or ended without warning, the PC and the Mac had everything within 6 seconds. Repeated with the programs of commit `c7790a1`: invites from both sides name a relay after 2 to 5 seconds, and without internet they say after 10 to 12 seconds that they only work on the same network. Closing the console window was not tried. By the code of the `ctrlc` library, Windows then ends the program at once, like the second case.

**Known on Windows, from reading the code and not from a test:**

- `machine.key` has no protection of its own. The user's own folder keeps other people out, but with `AGENTMIND_HOME` somewhere else, other users of the PC may be able to read the key.
- Closing the console window leaves the computer "online" for the team for up to 15 seconds.
- Smart App Control in Windows 11 may block an unsigned program, without a way to allow it.

**Still to try on a real Windows PC:** the window, which needs Microsoft's build tools; real sleep, the firewall question and Windows' warning about unsigned programs; that no console window flashes; the real `git`, `claude` and `codex`.

### First try on a real Windows PC

1. Install Rust, Git for Windows and Visual Studio Build Tools with the Windows SDK. The owner accepts Microsoft's licence.
2. Run `cargo test` with `-p` for each part except the window: `agentmind`, `agentmind-changes`, `agentmind-messaging`, `agentmind-engine`, `agentmind-cli`, `agentmind-sync`.
3. Set `AGENTMIND_HOME` to an empty test folder and start `agentmind run` twice. The second must say that it is already running. Ctrl+C must stop the first.
4. Run `agentmind scan` and `agentmind recent`. File names and projects must look right.
5. Build and open the window in all three looks. For a minute, watch for console windows that flash.
6. In a throwaway project, start a Codex task with two lines, quotes and `%PATH%`. The text must arrive unchanged.
7. Join a team with a Mac. Windows may ask to let AgentMind through its firewall. This step can be done first and alone, with `docs/first-team-test.md`: it needs only `agentmind.exe`.

### Linux

**Proved in Ubuntu 24.04 containers, with made-up sessions and stand-in agents:**

- Lint and all tests pass with only the packages that `.github/workflows/check.yml` installs, also as a normal user.
- `agentmind run` starts, refuses a second one, and stops cleanly on Ctrl+C and on a termination signal.
- The window opens on X11 (Openbox) and Wayland (Sway). The board, a session and its diff look right in light and dark.
- System starts in the desktop's look and follows a change while the app is open. Light and Dark ignore the desktop.
- Closing the window quits.

**Found:** the sidebar can stay empty after launch, issue 25.

**Still to try:** a real desktop with a graphics card, such as GNOME and KDE; an Intel or AMD processor; screens with scaling; a real mouse and input methods; the real `claude` and `codex`; the package in `packaging/linux`.

A debug build reads its icons from the source and Cargo folders. Without them it opens with icons missing.
