# How AgentMind is built

AgentMind runs entirely on each person's computer. It reads the files that agents already write, keeps a graph in SQLite, and shows it in a native window. Words are defined in the [glossary](../GLOSSARY.md); what is finished is on the [product page](product.md).

## Parts

```mermaid
flowchart LR
  T["Agents' transcript files"] --> R[Reader]
  R --> F[Secret filter]
  F --> G[(Knowledge graph)]
  G --> W[Window]
  G --> M["MCP server, for agents"]
  G <--> S[Team sync]
  S <--> O[Other computers]
  W --> Q[(Follow-up queue)]
  Q --> A[Running agents]
  A -- live state --> W
  P[Project folder] -- git --> C[Changes]
  C --> W
```

| Part | Where | Depends on |
|---|---|---|
| Reader, graph, MCP server | `src/` | SQLite only |
| Follow-ups and live states | `crates/messaging/` | the graph, and the agents' own commands |
| Changes | `crates/changes/` | the `git` program |
| Team sync | `crates/sync/` | the graph, changes, iroh |
| Window | `crates/desktop/` | everything except the command line |
| Command line | `crates/cli/` | the graph, follow-ups |

The library in `src/` must not depend on the other parts. The command line is a separate crate for that reason: it needs both the graph and the follow-ups.

## Knowledge graph

A node has an id, a kind, a label, a body and a time. An edge joins two nodes.

| Edge | From | To |
|---|---|---|
| `in` | session | project |
| `said_in` | message | session |
| `committed` | session | commit |
| `edited` | session | file |

- **Ids must be the same on every computer**, because sync merges nodes by id. A project is named after its git remote for that reason.
- **The `source` table is private to one computer.** It remembers how far each transcript was read, and is never shared.
- **Reading is incremental.** The reader continues where it stopped, and leaves a half-written row for next time.
- **Search uses SQLite's full-text index.** Triggers keep it in step with the nodes, so change nodes with plain INSERT, UPDATE and DELETE.

## Follow-ups

A follow-up is a row in the queue with the status waiting, sending, sent or failed.

- Only one process can claim a row, and a session never has two in progress, so order is kept.
- If AgentMind stops in the middle of sending, the row becomes failed, not waiting. The message may have arrived, and sending it twice could make an agent do the work twice. The person decides.
- "Sent" means the agent accepted the message, not that it answered.
- A follow-up from another computer names its sender, and never counts as the words of the person at this one.
- A task can only start in a folder where an agent has already worked.

How each agent receives a message is in [Working with Claude Code and Codex](agents.md).

## Window

The window's thread only draws. Background threads read transcripts, ask agents for their state, deliver follow-ups and run git, then hand over finished data. The parts that hold data and decide things have no window code in them, so they can be tested without one.

## What must not be trusted

- **Transcripts, synced data and file contents** can contain anything, including text written to steer an agent. Show them as text, and tell agents that ask through MCP that it is quoted information.
- **A project folder** can hold git settings that run programs. Switch those off for every git command.
- **Another computer in the team** may ask only for a session by name, never for a folder or file path of its choice.
- **Secrets** pass through the filter before text is stored, shown or shared.

## Data on disk

Everything is in `~/.agentmind`, or in `AGENTMIND_HOME` when that is set. On macOS and Linux only the owner can open the folder.
