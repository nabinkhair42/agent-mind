# A session works through its own wish list

Replaces [decision 0037](0037-wishes.md), in which a wish belonged to a project, stood on the board and started nothing. The owner said on 29 December 2026 that wishes are part of one session, not of the board, and that they run by themselves once the session has done its work, "more like a queue" that the person can still change.

A wish is a row of the private table `wishes` in `graph.db` (`crates/graph/src/store/wishes.rs`), with the agent's own id of its session, which is the same on all devices. It is no node, so teammates do not get it and no search finds it.

- **Only the end of a turn starts one,** and each end at most one (`crates/engine/src/wishes/runs.rs`). Until when the ends are dealt with is kept in memory only. So a start of AgentMind, an update, a new wish for a session that rests, and the end of a pause start nothing.
- **The turn has to end well.** Not after a stop, an error or used-up credit, not while a sub-agent works, the session asks something, or a message waits or failed. A command in the background does not hold it. Claude Code, Codex and Grok Build 1 write down the end of a turn. For the others the last words count once the session is open, free and quiet for ten seconds. One that is closed without a written end may have been cut off, so it gets nothing.
- **It goes as a message of the person through the queue that is there,** without a model, an effort or a mode, so the session keeps its own. It never ends a pause, as words that the person types do.
- **It leaves the list and enters the queue in one transaction.** Both tables are in the same file. So a crash neither loses it nor sends it twice. The row stays marked as gone, and no device can bring it back with a later change. One that fails stands in the queue as any other message, and the list waits.
- **What an agent wrote needs the yes of the person,** one click in its row. Else an agent could keep itself busy on the person's credit, or a web page could start work through it. Until then the next one of the person goes. An agent can add to the list of its own session and read it. It cannot start, allow, change, move or delete one. When nobody knows which session calls, nothing is added.
- **Every own device has all lists** and tells the others what they lack, as before: the later change wins, for the place and for the rest apart. **Only the device with the session sends.** "Start now" on another one is a mark in the row that this device acts on.
- **A pause is a row too,** with an id made from the session, so that the other devices hear it in the same way.
- **While a person edits the next wish, the list waits** on that device. Another device does not know it, and the session can get the old words.
- **A chat that goes on in another session** keeps its list, and the newest session gets the wishes.

## Version 0.8.7

- Its table `wish` is taken over at the first start, and its wishes stand in the tab of the sessions of their project under "From the project". They have no session, so they never run. One click adds one to the open session.
- `Live::wishes` is not said any more, and `Live::wish_lists` is new. So a device with 0.8.7 neither gets our rows, which it would show as wishes of a project, nor sends its own. It loses nothing: its wishes come over when it is updated.

## Considered options

- **A row of the queue that waits longer:** rejected. The queue belongs to the device with the session, gives up after 7 days, and holds messages that were sent. A wish can still change.
- **More columns in the table `wish`:** rejected. An AgentMind 0.8.7 that opens the same graph would show the new rows as wishes of a project, and could start them.
- **The end of a turn as the keeper sees it, without the transcript:** rejected. It does not say whether the turn ended well.
