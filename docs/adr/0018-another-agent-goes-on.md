# Another agent goes on in a new session that shows the old one above it

[Decision 0020](0020-one-chat.md) changes this: both sessions are one chat in every list, and the new agent gets more of the conversation. Since [decision 0027](0027-another-agent-on-my-other-device.md) it also works for a session on the person's own other device.

In the prompt box of a session a person can choose another agent, beside the model and the mode. The next message then starts that agent in the same folder. It gets what the person asked, the last messages, the edited files and the commits, as with "Continue in another agent". The page goes on with the new session, which has the same title, and the conversation of the old one stands above its first message.

No agent can write into the session of another one, so there are always two. That one goes on with the other is not stored anywhere: the first message of the new session says it, in words that its agent needs anyway. So every computer of a team that has both sessions knows it.

## Considered options

- **One session in AgentMind with several agents behind it:** rejected for now. Follow-ups, stops, modes, usage and the graph all go by the session of one agent.
- **A new kind of link in the graph:** rejected. Older computers of a team would not know it, and the message says it already.
- **Hiding the old session:** rejected. It can still work or have messages that wait, and people look for it in their agent.

## Consequences

- The new agent knows the hand-over and not the whole conversation.
- What waits in the queue of the old session stays there, and the prompt box says so before the message goes. Since 29 December 2026 the new agent begins only when the old one is done.
- Only for sessions of this computer, and only an agent that AgentMind can start a task with can be chosen. The first ones were Claude Code and Codex; the others followed.
- Messages of the old session cannot be edited or branched from in the new one.
- A first message by hand with the same words and quote has the same effect. The other session has to be of the same computer and to have begun earlier.
