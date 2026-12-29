# Wishes are private rows that the person's own devices send each other

**Replaced on 29 December 2026 by [decision 0041](0041-wishes-of-a-session.md):** a wish belongs to a session and runs by itself.

New ideas come while agents work, and starting them at once makes the agents change the same files. The owner asked on 28 December 2026 for a wish list for each project, the same on all of their devices.

A wish is a row of the private table `wish` in `graph.db` (`crates/graph/src/store/wishes.rs`). It is no node, so teammates do not get it and no search finds it. It belongs to a project by its name, and has no provider until it is started.

- **Every own device has the whole list,** and so nothing waits for one that is offline. Each says in `Live::wishes` how new its list is, only to a device that is "My device" ([decision 0017](0017-my-other-computer.md)). The other one sends what is missing with `Ask::Wish`, its pictures and files first. An older AgentMind says nothing there and is sent nothing.
- **The later change wins,** for the words with the project and for the place apart. So a wish that was moved on one device and reworded on another one keeps both. When both changed the words while they were apart, those of the earlier change are gone.
- **A deleted wish stays as a row without words,** or a device that was offline would bring it back.
- **A wish leaves the list when its session runs,** never before. So a start that fails loses nothing. Two devices that are apart can both start the same one.
- **An agent can add a wish and read the list.** Neither the command nor the MCP tools can start, change, move or delete one. What an agent adds says who wrote it, or "an agent" when its session is not known.

## Considered options

- **One device holds the list, as with [the choice for the next message](0031-one-choice-on-all-devices.md):** rejected. A wish belongs to no session, so no device is the right one, and the list would be gone while that one is offline.
- **Nodes of the graph that the team exchanges:** rejected. Teammates get those too, and they stay for good.
