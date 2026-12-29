# What we can learn from others

Looked up in December 2026 on each project's own pages. Figures come from the projects themselves.

## Agents talking to each other

AgentMind uses its own messages over iroh between computers, MCP between an agent and the graph, each agent's own supported way in, and `agentmind ask` and `tell` between agents.

**[A2A](https://github.com/a2aproject/A2A)** (Agent2Agent) is the open protocol that Google started, for agents of different companies on separate servers. It does not replace these now ([decision 0012](adr/0012-ask-a-session.md)): it expects each agent to be a web service, and does not say how a message gets into a session that runs.

- We took over its states of a task, an id for each message, and the result apart from the talk.
- An agent card could later say what a computer offers.
- Local programs are only proposed: issues [1074](https://github.com/a2aproject/A2A/issues/1074), [2048](https://github.com/a2aproject/A2A/issues/2048) and [2605](https://github.com/a2aproject/A2A/issues/2605), all open on 28 December 2026. Look again when one is accepted. There is an [official Rust library](https://github.com/a2aproject/a2a-rs).

**Claude Code** has [messages between its own sessions](https://code.claude.com/docs/en/cross-session-messaging):

| | Claude Code | AgentMind |
|---|---|---|
| Which agents | its own sessions | every provider that takes follow-ups |
| On one computer | a socket with an undocumented format | the queue |
| Between computers | Anthropic's servers and a claude.ai login | our own encrypted connection, also between accounts |
| A busy session | reads it between two tools | the same where its agent can, else it comes first after the turn. A teammate's waits |
| Hearing the end | `notify_when_idle`, on the same computer | `tell --notify`, on every computer, with the result |
| Out of credit | not described | the graph answers |

## Knowledge from sessions

| Project | How it builds knowledge | What to learn |
|---|---|---|
| [Graphiti](https://github.com/getzep/graphiti) (Zep) | a model turns text into facts | a fact has a time when it became true and one when it stopped, and leads back to its source |
| [Session Graph](https://ceur-ws.org/Vol-4293/paper34.pdf) (paper, 2026) | a model picks relations from a fixed list of 24 | a short list keeps the graph clean. Search the graph first, then read the messages it points to |
| [Backtrail](https://github.com/touhi99/backtrail) | the person's agent extracts decisions after a session | every claim quotes a real line, or is refused |
| [kgai](https://github.com/kgaidev/kgai) | the agent records decisions while it works | it records why, and what was rejected. Decisions are replaced and never changed |
| [Entire](https://github.com/entireio/cli) | saves each session with its commit | a commit leads to the conversation behind it |

Zep's [paper](https://arxiv.org/abs/2501.13956) reports better answers than giving a model the whole history. It does not compare a graph with plain text search, so it does not prove that we need a more complex one.

## Open proposal: decisions

We have what happened. Nearly every project above adds **why** something was decided, and whether that is **still true**. The proposal is one new kind of entry:

- It holds what was decided, why, what was rejected and which files it is about, and points to its message.
- A newer decision replaces an older one, which stays readable.
- Before an agent changes something, it can ask what was already decided there.

The agent would record it while it works, through one MCP tool. That needs no extra model run, but uses a little of the session's credit, and an agent can forget. A model that reads finished sessions is ruled out by [decision 0002](adr/0002-graph-from-transcripts.md). It changes the promise that the graph costs no credit at all, so the owner decides.
