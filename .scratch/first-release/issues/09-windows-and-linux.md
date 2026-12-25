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

**`agentmind.exe` and a Mac as one team, with the `.exe` in Wine on the same Mac:** joining, history and new sessions pass in both directions, also with spaces, umlauts and Japanese in the paths. A second engine is refused, Ctrl+C stops it, and `remove` works from both sides. After the program was paused for 35 seconds or ended without warning, the PC and the Mac had everything within 6 seconds. Repeated with the programs of commit `c7790a1`: invites from both sides name a relay after 2 to 5 seconds, and without internet they say after 10 to 12 seconds that they only work on the same network. Again with those of `5ef08d2`, whose join protocol no longer fits older programs: the same, and joining, new sessions and a restart also pass when the two can only use the relay. Closing the console window was not tried. By the code of the `ctrlc` library, Windows then ends the program at once, like the second case.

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
- With `c7790a1`: lint has no warnings and all tests pass. The title menu, pin and archive, and all pages of Settings look right, on X11 in light, Sway in dark and Weston in both, where the app draws its own title bar.

**Found:**

- The sidebar can stay empty after launch, issue 25.
- **A jump of 20 px in Sway, not ours and not corrected.** It happens to a floating window with a rule such as `for_window [...] border csd`. Without the rule, tiled and floating windows do not jump, and neither does Weston. A tiled window with the rule was not tried. Sway takes its title bar away 8 ms after the first picture. The kit then draws a shadow of 20 px inside the window, but tells the Wayland code about it only while drawing, after the new size was already answered. So the window shrinks by 20 px on each side, and gets its size back at the next change of focus. Calling `window.set_client_inset(px(20.))` before the first picture stops it, but GPUI then also keeps menus 20 px away from the edge on every desktop that draws the title bar itself. The right place is the kit: `gpui-component`, `window_border.rs`, and `gpui_platform_linux`, `wayland/window.rs`.
- Done: when the desktop puts the window's buttons at the left, they stand in the corner of the window, and the sidebar button after them. A change of that setting shows while the app is open. Seen in Weston, light and dark, with the sidebar open, closed and over the page. With the buttons at the right, pictures before and after are the same, but for the ring that turns and the cursor. Not yet done: the new test, lint, and the same comparison on a Mac.
- Done: the window had no app id, so no desktop could find its name and icon. It is `agentmind` now, like the file `agentmind.desktop` in the package. Seen as the window's class in X11 and as its app id in Sway. The icon itself was not seen, because no package was installed.
- The window that says "AgentMind is already running" has no title bar. By the code, it has no button to close it where the desktop draws none either, and on Windows. This was not tried.

**Still to try:** a real desktop with a graphics card, such as GNOME and KDE; an Intel or AMD processor; screens with scaling; a real mouse and input methods; the real `claude` and `codex`; the package in `packaging/linux`.

A debug build reads its icons from the source and Cargo folders. Without them it opens with icons missing.
