# Only the person of a computer chooses the mode of an agent

The prompt box offers the modes that an agent takes from outside, under the agent's own names. A mode decides what an agent may do without a question, so a choice can raise the rights of a session. That is for the person of that computer alone: here, or on another device that they called theirs there ([decision 0017](0017-my-other-computer.md)). A teammate chooses none, and their follow-ups go by the rules from before.

**Changed on 26 December 2026.** Until then, modes without any check, such as Bypass permissions and Full access, were offered to nobody. The owner said: "You can add the feature to enable bypass mode directly from our app, I think." Now the same person can choose them too, under these rules:

- It is a choice of its own each time: the last row, in red, and a question before it. It is never the default of the next task, and a copy, a session that goes on in another provider and an edited message begin without it.
- AgentMind marks the session on that computer, below `free/` in its data folder. The session stays in the mode for what the same person writes, also after a restart, until they choose another mode.
- While it works without checks, what a teammate or another agent (`agentmind tell`) writes to it is refused: their words would run without anybody looking.
- AgentMind never changes the provider's settings to make it possible. Where the provider refuses, the window says what the person can do.

## Considered options

- **A teammate may choose a stricter mode:** rejected. What is stricter cannot always be told. In Codex a mode takes the place of the person's own permission profile, so even Read only can open a file that the profile denied.
- **One list of modes for all agents:** rejected. "Plan" does not mean the same in Claude Code and in Copilot, and a translation would promise something that the agent does not do.
- **A teammate's words in such a session, after a switch to the mode that asks:** rejected. It would take the person's mode away behind their back.
- **Going on without checks because the transcript says so:** rejected. A session that got the mode in the provider's own window goes on from AgentMind in the one that asks, until the person chooses here.

## Consequences

- The computer with the session looks at the mode when it arrives and again when it is sent. A mode that it does not know, or that is not offered, is refused, and nothing is sent.
- When the person takes "My device" back, a follow-up with a mode that still waits is refused.
- A follow-up without a mode does the same as before, and so does a task.
- A person who chooses a mode for a Codex session with a profile of their own loses that profile in this session.
- A mode never goes into a running turn.
