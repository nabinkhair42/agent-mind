# Delete takes a session out of AgentMind and not from its agent

"Delete" in the menu of a session takes the whole chat out of the knowledge graph, with its queue, its draft, its pin and name, AgentMind's own copies of its pictures, and the transcript that AgentMind itself wrote for a Cursor session ([decision 0022](0022-agent-client-protocol.md)). Every other transcript stays where the agent keeps it, because AgentMind never writes there. The question before it says so.

The transcript would bring the session back with the next scan. So the graph remembers the id, and only that, and the reader passes it over from then on. There is no way back in the app.

## Considered options

- **Deleting the transcript too:** rejected. It is the agent's file, and people may still resume the session there.
- **Only hiding it:** rejected. That is the archive. Whoever deletes wants the words gone, also from what agents find in the graph.
- **Deleting a teammate's session here:** rejected. It would come back with the next exchange or need a second list of ids. It can be archived.

## Consequences

- Teammates lose it with the next exchange, the way every removed row is told. One that is offline has it until then.
- What is written in that session later, in the agent's own program, does not appear in AgentMind.
- A session that works cannot be deleted before it is stopped.
- Its tokens stay in the usage: they are numbers without words, and they were used.
- A picture that a fork shares with a deleted session is gone in the fork as well.
