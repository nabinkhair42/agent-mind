# A session without checks hears what it began

> Replaced on 2 January 2027 by the change of [decision 0016](0016-modes.md) (issue 139): a session without checks takes everything that another session writes to it, so this exception is gone from the code.

[Decision 0036](0036-two-sessions-talk.md) gave a session without checks no words of another agent, also no answer in its own exchange, and [decision 0038](0038-the-control-room.md) made one exception: the control room. The owner found that too narrow (31 December 2026, issue 94): a session without checks started two others, the person said yes to both, and even AgentMind's own "Your person said yes" stood as a red row "Not delivered" with "Send again".

- **It hears every answer in an exchange that it began:** the answer to its `ask`, questions back about work that it gave with `tell` or `start`, and the end. They come into the running turn, as for a control room. It asked for them, and could read them with `agentmind read` before, so it gets no new right.
- **What AgentMind says is never refused:** "Your person said yes", that a mode or model could not be had, the end of a piece of work. No other agent wrote it.
- **New work from an agent that nobody named stays refused** ([decision 0016](0016-modes.md)). The agent hears it, at once or in the end of its work. A row refused so is not shown on the page of the session that was protected: there is nothing for its person to do.
- An answer is known by its mark (`answers …`, `end of …`), which only AgentMind writes and only on a message to the one that began. From another device it counts only when the exchange began here (`exchange::arrives`).

## Considered options

- **Keep the answers for `agentmind read`:** what 0036 said. Then the session waits for nothing and never learns what came of the work that it gave.

## Consequences

- An answer can hold text that a misled agent wrote, and it runs without anybody looking. It is the same text that the session read before, as a quote.
