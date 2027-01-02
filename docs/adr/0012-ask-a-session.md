# A copy of a session answers another agent, and the graph when no copy can

**Changed on 29 December 2026:** an open session is asked itself first, and both sides can write on: [decision 0036](0036-two-sessions-talk.md). What follows is still the fallback, and the way for closed sessions.

An agent asks another session with `agentmind ask <session> "<question>"`. AgentMind starts a copy of that session which can use no tool and is saved nowhere, puts the question to it and prints what it says. The session itself is neither interrupted nor changed, and gets no new message. When no copy can answer, the command prints what the knowledge graph has about the session, after one sentence that says why: it is out of credit until a time, it did not answer in time, its agent has no such copy, or its computer cannot be reached. The command still ends well then, because the agent has something to work with.

It is a command because every agent can run one, also in a session that does not have our MCP server. The text behind a session that a person names with `#` says how to call it.

A session on another computer of the team answers in the same way. The question goes over the team's connection, the computer that has the session makes the copy there, and the answer comes back. Nothing of it is shared or enters the graph. There, at most two such copies run at a time.

Work is something else than a question. `agentmind tell <session> "<text>"` puts a follow-up into the session's own queue. It goes into the turn that runs there, and else it waits until the session is free (see 29 December 2026 below). It begins with a line that says which session it is from and that no person typed it, and ends with one that says that it approves nothing.

Such a piece of work has a number, as in `tell:42`, which the asking agent gets at once. `agentmind read tell:42` says how far it is and what came of it, for free: Waiting, Working, Needs its person, Answered, Stopped, Failed, Refused or Removed. The last five are final. The result is what the session said last in that turn, with the commits and files of that session in it. Nothing comes back unasked, and nobody polls: the agent looks when it needs the answer, or says `--notify` when it gives the work. The number is that of the follow-up in the queue, and it stands in the first line of the words, so they are found again in the conversation, on whatever device it is. There is no second table.

**With `agentmind tell --notify` the session that gave the work hears once what came of it** (28 December 2026), also when the work was done on another computer or failed. It gets a message with the state, the last words, the commits and the files, taken from the graph. The rules come from the [notice of Claude Code](https://code.claude.com/docs/en/cross-session-messaging) for sessions that go idle:

- It comes only while that session is open, since 29 December also in the middle of a turn. It starts no session that its person closed. One that is opened again within seven days hears it then.
- After twelve hours it hears how far the work is, and then no more. Until then AgentMind keeps the program of a session open that it runs itself.
- It is signed as the words of an agent, and approves nothing. A session that works without checks got none until 2 January 2027, when [decision 0016](0016-modes.md) took that rule back.
- It does not count among the ten in an hour. Two sessions still cannot go on for ever, because each new piece of work counts.
- When a session has no credit for an answer, the message and the command say how to read in the graph what it knew.

**What an agent of the same person writes comes first** (29 December 2026). The owner saw two messages between their own sessions wait for the end of a long turn: "These cross agent session must be prioritized rather than queuing." This is for `tell` from this device or from "My device" ([decision 0017](0017-my-other-computer.md)), and for the notice of `--notify`:

- It goes into the running turn after the present step, by the way of "Send now" ([decision 0007](0007-send-now.md)). The turn is neither stopped nor started again.
- Where the agent takes nothing into a turn, or the session waits for its person, it stands first in the queue, behind what other agents wrote before it. It never overtakes what the person sends now or what is on its way, and it ends no pause.
- A teammate's agent waits as before. A session without checks refused until 2 January 2027, and takes it since.
- A notice whose session was closed before it went waits there, and never starts it alone.
- The words below the message fit a running turn: go on with the present work, use news or an answer right away, and do new work after the present task or give it to a sub-agent.
- A question belongs into `ask`. In `tell` it is answered late or never, and the help and the text behind a tagged session say so.

**A person can ask in the same way** (29 December 2026), in the tab "Side chat" or with `/btw`, as in Claude Code and Codex. The copy, its limits and the way to another device are the same. The words around the question say that a person asks, and a question brings those that were answered before it in that tab, because each goes to a new copy. No command waits, so it may take five minutes. The graph does not answer in its place: that would look as if the agent had said it. Questions and answers pass the secret filter and stay in memory only. A stop ends the copy on this device. On another one, and at the server of OpenCode, the answer still comes and nobody gets it.

## Considered options

- **Asking the live session through its queue:** rejected for questions. The answer would come only when the session is free, which can take hours, while the agent that asks waits. The question and the answer would stand in the person's conversation, and take room in its context for good. A copy knows the same and answers at once. For work this is reversed: a copy has no hands, and the work belongs into the session that goes on with it.
- **Only the graph:** rejected as the first answer. It has what was said and changed, but not what the agent read and thought, and it answers no question. It stays the second answer, because it costs nothing and is always there.
- **A copy that may read files:** rejected. It would answer better about the code of today, but what it may read without a question depends on the person's settings, and it would take longer. The agent that asks can read files itself.
- **A copy that is saved, and deleted after the answer** (the forks of OpenCode, Copilot in VS Code and Antigravity): rejected. It would show up in the agent's own list and on the board, and a copy that cannot be deleted because of a crash would stay. The copies of the last two could also use tools. Copilot, Cursor, Antigravity and Kiro are answered by the graph.
- **A2A, the open protocol between agents:** not now. It expects every agent to be a web service with an address, and none of these is one. A command and our own encrypted connection do the same with nothing to set up. We took over [its model](https://a2a-protocol.org/latest/specification/) where it fits, because it was thought through for the same case: a question leaves nothing behind and work is a task with an id, a task that ended never starts again and more work is a new one that names it, and the result stands apart from the talk. Only its person can bring a failed or refused one back, by sending it again from the queue, and it keeps its number then.
- **`ask` as a tool of our MCP server:** not now. The server answers one request after the other and knows only the graph, so a question would hold it up for a minute and a half.

- **Claude Code's own messages between sessions** as the way for all: rejected. On one computer they go through a socket whose message format is not documented, between computers through the servers of Anthropic with one account, and the documentation speaks only of sessions of Claude Code.
- **A notice for every piece of work:** rejected. Each one is a turn that costs credit, so the agent asks for it.

## Consequences

- **A question costs credit of the person whose session answers.** The copy reads the whole conversation once more, and with other tools than before, so the agent's cache does not help. The text behind a tagged session says to ask only when the quote is not enough. Everyone in a team can ask every session of the team.
- The copy knows what the session knew when it was last written down, not what it does at this moment.
- OpenCode makes no copy. Its server answers from the session with one request to the model and writes neither the question nor the answer down, also while a turn runs. The model still sees its tools, but the server carries out no call. An answer that is only such a call counts as none. The tokens count for the session in OpenCode, and not in AgentMind. When its server does not run, AgentMind starts it.
- Claude Code gives the copy no tools at all. Codex has no option for that: a few of its tools stay, which can read, and its sandbox refuses every change.
- Codex starts the copy without the person's own configuration, because MCP servers from there would run outside of the sandbox. A session that uses a model provider from that configuration is answered by the graph.
- An agent whose commands run in a sandbox has to run this one outside of it, because it needs the network and AgentMind's folder. Some agents ask the person first.
- Two agents could go on telling each other things for ever, so one session can tell others ten times in an hour. That counts on the device of the session that tells, so it also holds for two sessions on two devices that answer each other inside their turns: after twenty messages both are silent. A copy can run no command, so it cannot ask on.
- **What a session is told goes by the rules for what its person writes.** So an agent with few rights can give work to a session with more, and nobody has to confirm that. The first line, the line "Message from" in the conversation and the limit are all that stands between: since 29 December the words can be in the turn before the person sees them in the queue.
