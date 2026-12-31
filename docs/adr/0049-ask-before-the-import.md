# AgentMind asks before it reads the sessions of an agent

AgentMind read the transcripts of every agent at its first start without a question. The owner wanted a question first (31 December 2026, issue 90), and somebody who uses it wrote "started auto importing claude code without my approval".

- **One question, with a switch for each agent that is found here.** Found is known from the names of the files, without opening one. "Not now" and Escape read none. Before the answer nothing touches an agent: no transcript is read, `watch` asks it nothing, none of its programs starts, and its limits are not asked for.
- **Who had a graph before is asked once too,** with "Keep". Until that answer everything goes on as before, so that nothing that runs breaks, and Escape answers nothing.
- **Off keeps what was imported,** and only nothing new is read. So a switch asks nothing first.
- **Remove takes out what was imported of one agent** (issue 91): it switches the agent off and takes what Delete takes ([decision 0021](0021-delete-a-session.md)), except the sessions begun here and those that work. The graph notes each id as `taken out:` with its agent, not as deleted, so that a reader in the middle of a look leaves it out, and switching the agent on forgets the note and reads them again. What the person deleted one by one stays deleted.
- **An agent that appears after the answer is off** until the person says yes, with a toast once.
- **A session that the person began or went on with in AgentMind is always read,** also of an agent that is off. It is one that has a follow-up here, or whose start the activity log has.
- **The choice is in the graph** (`meta`: `import`, and `import:<agent>`), so the engine without a window and `agentmind scan` keep to it. It counts for this device. What another device shares is that device's choice.
- The rule stands in one place, `import::allowed` in the engine.

## Considered options

- **Ask only who has no graph yet:** what the issue said first. The owner changed it: who updated is asked once too.
- **A list of sessions begun here, as a table of its own:** not needed. A follow-up stays in the queue, and the log keeps a start for two weeks. A session begun here that nobody went on with and that its agent writes to after that is not read while its agent is off.

## Consequences

- With an agent off, nobody learns whether it can start a task, because no program of it is started to find out. Unknown counts as no "no".
- `agentmind scan` reads OpenCode's database only when OpenCode is on, also for a session begun here.
- `cut.rs` and `delivery.rs` read only a session that the person branches or sends a follow-up to, so they keep to the choice. Steps, pictures, notes and the MCP server read only what is in the graph already.
