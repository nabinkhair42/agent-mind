# A stop names one turn, and nobody keeps it for later

While an agent works and the prompt box is empty, its send button stops the turn. The agent gives each turn a name, the name travels with the live picture of the page, and a stop carries it back. The computer where the session runs ends that turn only while it still runs. A stop that comes too late does nothing, and never ends the turn after it.

A stop counts only now. It is no row in the queue. For a computer that is offline it fails at once with a sentence, and nothing is sent when that computer comes back.

Whoever can send a follow-up to a session can stop it: every computer of the team. One that comes from the person's own other computer, or a teammate's, counts as clicked here. After a stop the queue of the session waits for the person, as after a stop in the agent itself.

## Considered options

- **"Stop this session" without a name:** rejected. Over the network it could end the next turn, which nobody meant to stop.
- **A flag that says what a computer can stop:** rejected. An older AgentMind names no turn, so the button is not there. The same is true for an agent that cannot be stopped.
- **Only the person at the computer, as with "Send now" (decision 0007):** rejected. The owner's first use was to stop a session on their other computer. AgentMind knows since [decision 0017](0017-my-other-computer.md) which one is theirs, but a second rule for teammates would only make the button come and go: they can already tell the agent to stop.
- **Ending the agent's process:** rejected. It would close the session of the person, and for a shared server all sessions in it. There are two exceptions, and nobody has a window of either. A program that AgentMind runs for one session ends when its turn does not. A Claude Code session in the background with an old add-on names no turn and can wait for an answer forever; it goes on with the next follow-up.

## Consequences

- The button works only for Claude Code with the add-on, Codex in its shared server or started by AgentMind, OpenCode, and Copilot in VS Code. For any other session that works it is dimmed and says where to stop it. [What each agent offers](../agents.md#stopping-a-turn) has the details.
- Codex and Claude Code check the name themselves. OpenCode takes none and VS Code does not look at it, so AgentMind compares it right before. A turn that begins in the milliseconds between would be stopped.
- A sub-agent has no button. What becomes of the sub-agents of a stopped turn is up to the agent.
- When a teammate stopped a session, the computer where it runs says "You stopped" as well, because the agents' records do not say who did it.
