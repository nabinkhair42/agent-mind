# Sub-agents are kinds of their own in the graph

A sub-agent and its words are nodes of the kinds `subagent` and `submessage`, not sessions and messages with a mark on them. The graph is shared, and an older AgentMind on another computer would take such a mark for nothing: its board and its search would fill up with sub-agents, up to hundreds for one session. It skips kinds it does not know, row by row, so it goes on as before.

This is hard to change later, because the kinds, relations and ids are copied to every computer of a team.

## Consequences

- A session keeps every edit and commit of its sub-agents as its own. A sub-agent has them a second time, under its own id.
- A row of a known kind must never get a relation that older versions do not know, because they refuse the whole row. So the link goes from the sub-agent to its session.
- The search index leaves both kinds out. `recent` and the board only ask for sessions.
- After the update, a computer asks each teammate once more for everything, because it had skipped these rows before.
