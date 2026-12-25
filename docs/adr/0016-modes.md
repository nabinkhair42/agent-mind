# Only the person of a computer chooses the mode of an agent

The prompt box offers the modes that an agent takes from outside, under the agent's own names. A mode decides what an agent may do without a question, so a choice can raise the rights of a session. That is for the person of that computer alone: here, or on another device that they called theirs there ([decision 0017](0017-my-other-computer.md)). A teammate chooses none, and their follow-ups go by the rules from before.

Modes without any check, such as Bypass permissions and Full access, are not offered to anybody.

## Considered options

- **A teammate may choose a stricter mode:** rejected. What is stricter cannot always be told. In Codex a mode takes the place of the person's own permission profile, so even Read only can open a file that the profile denied.
- **One list of modes for all agents:** rejected. "Plan" does not mean the same in Claude Code and in Copilot, and a translation would promise something that the agent does not do.
- **Modes without any check behind a question:** not now. They need a word of the owner. `docs/modes.md` names them.

## Consequences

- The computer with the session looks at the mode when it arrives and again when it is sent. A mode that it does not know, or that is not offered, is refused, and nothing is sent.
- When the person takes "My device" back, a follow-up with a mode that still waits is refused.
- A follow-up without a mode does the same as before, and so does a task.
- A person who chooses a mode for a Codex session with a profile of their own loses that profile in this session.
- A mode never goes into a running turn.
