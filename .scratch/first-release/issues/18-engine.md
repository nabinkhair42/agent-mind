# 18: An engine that runs without a window

**What to build:** One engine per computer keeps the graph up to date, delivers follow-ups and shares with the team, whether or not a window is open. See `docs/adr/0005-one-engine.md`.

**Blocked by:** 01 for the shared secret filter, 05 for the team part

**Status:** claimed

- [x] `crates/engine` holds everything the window asks for, and has no window code
- [x] `agentmind run` does all the background work without a window, and stops cleanly
- [x] Two engines never run on the same data folder, also after a crash
- [x] A failure in one part, such as a bad transcript, an agent that hangs or a lost network, does not stop the others
- [ ] The app keeps working in the background when its window is closed
- [x] Sessions, follow-ups, new tasks and changes work the same for this computer and for another one in the team
- [x] One test runs the whole path with stand-in agents: transcript, graph, follow-up, second computer
- [x] Measured with a large made-up history: first scan, a scan without changes, memory, and use of the processor when idle

## Comments

Still open:

- **Closed window:** works on macOS. On Windows and Linux closing quits, because GPUI has no tray icon and no event that could bring the window back.

**Proposal for the closed window on Windows and Linux. Not built.** Do as Codex does: go on in the tray where there is one, and quit as today where there is none.

- **Codex on Windows** stays in the tray after its last window closes ([changelog](https://developers.openai.com/codex/changelog), April 2026). A person reports that there is no setting for it, and that Ctrl+Q really quits ([issue 45851](https://github.com/openai/codex/issues/45851)).
- **Codex on Linux** does the same, by the report of one person on Fedora ([issue 63257](https://github.com/openai/codex/issues/63257)). OpenAI's own words on it were not found.
- **A tray icon** with "Open AgentMind" and "Quit AgentMind". The crate `tray-icon` (MIT or Apache-2.0) has Windows, and Linux without GTK through its feature `ksni`. It was not tried together with GPUI.
- **Quit or go on:** the app may go on without a window only while its icon really shows. Else nobody could open or quit it. KDE shows such icons. GNOME as it comes does not, so there closing goes on to quit.
- **A second start** opens the window of the first in place of "already running". It needs a small signal between the two starts, and is useful without a tray too.
- **Words:** "Closing the window" in Settings, General, says what is true on this computer.

A background service is not proposed: decision 0005 is against it, for the protocol and the installers it needs.

Tried failures: a transcript that cannot be read, a panic, an agent that hangs, a locked database, a teammate that goes away, and a network that fails each time it is opened. Git and the login shell have a time limit; a transcript whose git was cut off is read again later, so no commit is lost.

Measured on a Mac in a release build, with 300 made-up sessions of 537 MB:

| What | Result |
|---|---|
| First scan | 3.8 s |
| Scan without changes | 0.02 s |
| Memory of `agentmind run` | 19 MB at most |
| Processor when idle | 0.3 % of one core, plus about 1 % for starting `claude` to ask for its sessions |
| A follow-up during a first scan that was slowed down on purpose | delivered within 3.5 s |
