# The name, the moved project and the archive belong to the session

Until 0.9.0 the window kept them in `sessions.json`, and each device had its own. The owner wanted them the same everywhere (30 December 2026). Since AgentMind connects several people, the control room cut it in two (31 December 2026, issue 77):

- **Of the session, and so the same on every connected device:** its name, the project that it was moved to, and whether it is archived.
- **Of the one who sits in front, and so only here:** pins, unread, folding and the order. A colleague's pins are not mine.

## How it works

- **The device with the session keeps them**, in the private row `marks` of `meta` in `graph.db` (`crates/graph/src/store/marks.rs`, `crates/engine/src/marks.rs`). So the engine has them also without a window, and an agent archives a session with `agentmind archive` there too.
- **Every connected device changes them there** with `Ask::Mark`, and hears all of them in `Live::marks`, with the number of the last change. **The later change wins**, by the clock of the device where it was made. A change made on the device with the session is always later than what it had there.
- **While that device is offline, the change waits here**, and this device shows it already. It goes when the device is back, and is forgotten once that device says a number from after it, or when it is removed.
- **The device with the session takes it out of the archive** when it did something after the archive or works now, so every device sees it come back.
- **What the window kept before goes to the device with the session once**: at the first start of 0.9.0 as a change from the year 1970, so whatever that device has itself wins.
- **An AgentMind before 0.9.0 says no `marks`.** What is changed here for its sessions stays here, as before, and goes there once it is updated.
- The window still writes the three into `sessions.json`, as a copy of what the engine said last, which it shows at a start until the engine has answered.

## Considered options

- **Each device keeps its own, as before:** rejected by the owner.
- **Pins and unread too:** rejected by the control room, because a colleague's pins and unread marks would be mine.
- **The rows in the shared graph, so that the team sync carries them:** rejected. That sync is for what agents wrote, every device keeps all of it, and a change could not wait for the device with the session.

This changes the sidebar in [window/sidebar.md](../window/sidebar.md), and [decision 0045](0045-one-kind-of-connected-device.md), whose list of what another device does now has these three too.
