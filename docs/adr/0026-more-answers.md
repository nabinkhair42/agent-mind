# A yes can hold for the session, and never longer

[Decision 0019](0019-answer-a-question.md) gave two answers to an agent that waits: Allow and Deny. The owner wants to handle a waiting session without leaving AgentMind, so there are more now. Who may answer stays the same: the person of the computer, there or on another device that they called theirs ([decision 0017](0017-my-other-computer.md)). A teammate sees the question without an answer, and the computer with the session refuses theirs.

## Allow for this session

A third button stands beside Deny and Allow where the agent offers a yes that ends with the session. The line above it says what it allows, in the agent's own rule, because that can be more than the one command: "For this session: Bash(npm run *)".

AgentMind never writes a lasting rule into the settings of an agent or into a project. So there is no third button where the lasting yes of an agent would be saved, or where nobody can find out how long it lasts.

- **Claude Code:** the rules that it suggests itself, with the destination `session` in place of its settings file. For a change of a file it suggests its mode Accept edits.
- **Codex:** `acceptForSession`, which its server keeps in memory.
- **Copilot in VS Code:** its choice "in this Session", which it keeps with that one session.
- **Not OpenCode:** its "always" is saved for the project, also for later sessions.
- **Not over the Agent Client Protocol:** the agent decides how long "always" lasts, and Kiro saves it.

## Considered options

- **"Always allow":** rejected. It would change what later sessions may do, and the agent's own window offers it.
- **A rule of our own that is narrower than the one of the agent:** rejected. The rule on the page would then be another one than the agent shows for the same thing.

## Consequences

- A session keeps the add-on it started with. One from before AgentMind 0.5.3 takes only Allow and Deny.
- A rule longer than 300 characters gets no button, because nobody would read it.
