# What we can learn from others

Two questions, looked up in December 2026 from each project's own pages: how agents should talk to each other, and how to build knowledge from sessions. "Measured" figures come from the projects themselves unless it says otherwise.

## Agents talking to each other: A2A and Claude Code

[A2A](https://github.com/a2aproject/A2A) (Agent2Agent) is the open protocol that Google started. Version 1.0 is released, and there is an [official Rust library](https://github.com/a2aproject/a2a-rs). It is made for agents of different companies that run on separate servers: they find each other, hand over long tasks, and keep their inner workings hidden. Its own guide says MCP connects an agent to tools, and A2A connects agents to each other.

AgentMind uses four different connections:

| Between | Today |
|---|---|
| Two computers in a team | Our own small messages over iroh, encrypted, without a server |
| An agent and the knowledge graph | MCP |
| AgentMind and a running agent | The agent's own supported route, see [Working with Claude Code and Codex](agents.md) |
| One agent and another | Two commands, `agentmind ask` and `agentmind tell`: [decision 0012](adr/0012-ask-a-session.md) |

**A2A does not replace these now.** It expects each agent to be a web service with an address, and none of our supported routes into Claude Code or Codex offers that. Its ideas fit well, though:

- **Task states.** A2A separates "needs input" from "needs permission", and "rejected" from "failed". Our session and follow-up states can make the same difference.
- **An agent card.** Each computer can say what it offers: which agents are installed, which projects it has, and whether it can start tasks.
- **An id for each message,** so that a message sent twice is handled once.

A2A allows custom connections, so it could later run over iroh, or as a door for agents outside the team. That is worth building when a real agent needs it. Looked at again on 28 December 2026:

- The [three standard connections](https://a2a-protocol.org/latest/specification/) are all network services. One of our own would have to carry every core operation and be declared in an agent card.
- Local programs are only proposed: issues [1074](https://github.com/a2aproject/A2A/issues/1074), [2048](https://github.com/a2aproject/A2A/issues/2048) and [2605](https://github.com/a2aproject/A2A/issues/2605), all open. Look again when one is accepted.
- It does not say how a message gets into a session that runs, which is the hard part here.

**Claude Code** has [messages between its own sessions](https://code.claude.com/docs/en/cross-session-messaging). It does not mention A2A.

| | Claude Code | AgentMind |
|---|---|---|
| Which agents | Its own sessions | Every provider that takes follow-ups |
| On one computer | A socket for each session; the format of a message is not documented | The queue |
| Between computers | Through Anthropic's servers, with Remote Control and a claude.ai login | Our own encrypted connection, also between accounts |
| A busy session | Reads it between two tools | The same where its agent can, else it comes first after the turn. A teammate's waits |
| Hearing the end | `notify_when_idle`, once, for twelve hours, on the same computer | `tell --notify`, once, for twelve hours, on every computer of the team, with the result |
| Out of credit | Not described | The graph answers |

## Knowledge from sessions

| Project | How it builds knowledge | What to learn |
|---|---|---|
| [Graphiti](https://github.com/getzep/graphiti) (Zep) | A model turns text into facts | A fact has a time when it became true and a time when it stopped. Old facts are kept, not deleted. Every fact leads back to its source. |
| [Session Graph](https://ceur-ws.org/Vol-4293/paper34.pdf) (paper, 2026) | A model turns agent messages into relations from a fixed list of 24 | A short fixed list keeps the graph clean. Search the graph first, then read only the messages it points to. |
| [Backtrail](https://github.com/touhi99/backtrail) | The person's own agent extracts decisions after a session | Every claim must quote a real line, or it is refused. Replaced decisions rank lower. |
| [kgai](https://github.com/kgaidev/kgai) | The agent records decisions while it works | Records why, and what was rejected. Decisions are never changed, only replaced, so teammates cannot conflict. |
| [Entire](https://github.com/entireio/cli) | Saves each session with its commit | A commit should lead to the conversation behind it. |

Zep's [paper](https://arxiv.org/abs/2501.13956) reports better answers than giving a model the whole history. It does not compare a graph with plain text search, so it does not prove that we need a more complex graph.

## What this means for AgentMind

We already have what happened: messages, commits, files, and links back to the session. Nearly every project above adds what we lack: **why** something was decided, and whether that is **still true**.

The proposal is one new kind of entry, the decision:

- It holds what was decided, why, what was rejected, and which files it is about.
- It points to the message it came from.
- A newer decision replaces an older one. The old one stays readable, marked as replaced.
- Before an agent changes something, it can ask what was already decided there.

There are two ways to fill it:

| Way | For | Against |
|---|---|---|
| The agent records a decision while it works, through one MCP tool | No extra model run, and the agent knows the reason at that moment | Uses a little of the session's credit, and an agent can forget |
| A model reads finished sessions | Also covers old sessions | Extra credit for every session, or a local model; both are ruled out in [decision 0002](adr/0002-graph-from-transcripts.md) |

The first way fits AgentMind best. It changes one promise, that the graph costs no agent credit at all, so the owner decides.
