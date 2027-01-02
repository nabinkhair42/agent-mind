# A session named with @ may get work

> Replaced on 2 January 2027 by the change of [decision 0016](0016-modes.md) (issue 139): every session may write to one without checks, so the check of the names and the mark `named` are gone. The window still sends the names with a message, and nothing reads them.

The owner wrote to a session "make the @Design Day 1 aware about this problem", and its `tell` was refused, because Design Day 1 worked without checks (31 December 2026, issue 94). The person had just asked for exactly that. This loosens [decision 0036](0036-two-sessions-talk.md) and [decision 0016](0016-modes.md); [decision 0038](0038-the-control-room.md) and [decision 0050](0050-a-session-without-checks-hears-what-it-began.md) stand beside it.

- **The person names it with @ in a message that they send in AgentMind.** The window gives the ids from its @ list with the message (`follow_up.names`). Nothing else fills it: no name in the words of an agent, a file, a quote, a suggested task, a message of another session or of another device.
- **Then the session that got this message may `tell`, `ask` and `reply` to the named one,** also when that one works without checks. Nothing else of the control room's role comes with it: no mode, no model, no stop, no archive.
- **What counts is the newest message of its person that reached the session** (given or sent). One that still waits gives nothing and ends nothing. An edit of a waiting message changes its names with it. The next message that reaches it without the name ends the permission. What the person types in the agent's own window is not known, and ends nothing.
- **The caller is proven as a control room is,** by the key of the program that AgentMind runs (`AGENTMIND_RUN`), or by the person's yes for that program. An id alone is refused.
- **It is looked at once, when the caller writes.** The row gets `named`, set only by the command after that check, and then it goes also when the named session gets it later, after the person wrote something else.
- The named session reads in the frame that its person named it, and that no person typed the words.

## Considered options

- **Read the names from the text below the message:** rejected. The person can paste a quote with the same block, and an agent can write it.
- **Look again at delivery:** what the issue asked first. The owner chose once, when it is written: less code, and work that was allowed does not vanish because the named session was busy.

## Consequences

- **Not there yet:** a named session on another device. Its device refuses the work, because it has no message of the person to the caller. The first message of New task and a wish with @ carry no names either, because they do not go through the same step.
- A message that AgentMind writes in the queue of a session by itself, such as one after a reset, counts as one of its person and ends the permission. That errs on the safe side.
