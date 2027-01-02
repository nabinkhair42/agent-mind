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

## Note of 3 January 2027: the name and the archive also stand at the provider (issue 82)

What the person sets in AgentMind stands at the provider too, where it documents a way and the person can undo it there. Nothing is deleted; Delete is [decision 0021](0021-delete-a-session.md) and waits for the owner.

- **What goes:** a name, by Codex `thread/name/set` and OpenCode `PATCH /api/session/<id>` with `title`; Archive and Unarchive, by Codex `thread/archive` and `thread/unarchive` and OpenCode `PATCH` with `archived`. Nothing else has a documented way for a session that runs: the table is in [providers](../providers/README.md#a-name-and-the-archive-at-the-provider), and `only_here` in `crates/messaging/src/provider.rs` answers it for the window and for the test that reads the table.
- **Only the person's own click or key.** `App::mark` is that way and tells the provider; what AgentMind puts away by itself (`keep`) and what another agent asks for with `agentmind archive` do not.
- **In the background, one after the other**, after the name stands here. If the provider refuses or cannot be reached, the name or the archive stays here and one line in the log of AgentMind says so.
- **The home where the session lies**, so the account of a session that went on with another login is the one that is asked.
- **Another device:** the mark goes to the device with the session, as before, and that device tells its provider when it takes the mark. It is not `act_there`, which is for what an agent asks. An AgentMind before 0.9.3 does not, so there it stays in AgentMind only.
- **Codex archive, three conditions** (tried with the real Codex 0.180.0, see the providers page): the reader follows the file of a known session between `sessions` and `archived_sessions` by renaming its row, so nothing is read twice; a turn to an archived thread asks `thread/unarchive` first, because Codex refuses it; and a session that works, or has agents that work, is archived in AgentMind only, because Codex would end the work.
- **Never in our own line while another program holds the thread**: Codex is asked in the shared server that has the thread, or not at all.
- **Where a provider has no way,** the tooltip of Rename and Archive says so after "Only in AgentMind:".
- **The other way round is as before:** a name or an archive set at the provider is read from its files and its server.
