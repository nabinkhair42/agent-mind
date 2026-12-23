# 18: An engine that runs without a window

**What to build:** One engine per computer keeps the graph up to date, delivers follow-ups and shares with the team, whether or not a window is open. See `docs/adr/0005-one-engine.md`.

**Blocked by:** 01 for the shared secret filter, 05 for the team part

**Status:** claimed

- [ ] `crates/engine` holds everything the window asks for, and has no window code
- [ ] `agentmind run` does all the background work without a window, and stops cleanly
- [ ] Two engines never run on the same data folder, also after a crash
- [ ] A failure in one part, such as a bad transcript, an agent that hangs or a lost network, does not stop the others
- [ ] The app keeps working in the background when its window is closed
- [ ] Sessions, follow-ups, new tasks and changes work the same for this computer and for another one in the team
- [ ] One test runs the whole path with stand-in agents: transcript, graph, follow-up, second computer
- [ ] Measured with a large made-up history: first scan, a scan without changes, memory, and use of the processor when idle
