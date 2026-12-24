# AgentMind product

AgentMind puts every coding agent session of a team on one board, whichever computer it runs on. People can open a session, read its changes and send the next instruction. Agents can ask what other sessions already did. The words used here are defined in the [glossary](../GLOSSARY.md).

## Problem

People run several agents at once, on several computers. They lose track of which one is waiting for them. Teammates cannot see each other's sessions, so two agents can solve the same problem, and what one session learned is gone when it ends.

## Who it is for

- **A developer with several sessions** who wants to see which one needs them.
- **A small team** that wants to know what was done today without asking around.
- **An agent** that should know what other sessions decided before it starts.

## Features

"Built" means it runs and has passing tests. "In progress" means code is being written. "Planned" means nothing exists yet.

### Board

| Feature | Status |
|---|---|
| One card for each session, in the columns Needs you, Working, Ready and Finished | In progress |
| Cards move by themselves when the session's state changes; they cannot be dragged | In progress |
| Finished shows the last 7 days | In progress |
| Cards grouped by project, with a project filter | In progress |
| Light, dark and system looks on macOS, Windows and Linux | In progress |
| A sidebar on every page, with each project and its open sessions | In progress |
| Show the agents a session started: their task, state, conversation and edited files | Planned |
| Settings for this computer, the agents, the team, the knowledge graph and secrets | Planned |

### Session view

| Feature | Status |
|---|---|
| The conversation, with the follow-up box below it | In progress |
| Between two messages, how long the agent worked, which files it edited and what it committed | In progress |
| The changed files with the diff of the selected file, and the commits, in a side panel with two tabs | In progress |
| A choice of changes: this session's files, everything uncommitted, the branch, or one commit | In progress |
| The project's other sessions, and a way back to the board | In progress |
| Changes for a session on another computer | In progress: the engine reads them |

The session view is for reading. It does not edit, stage or undo changes.

### Follow-ups and tasks

| Feature | Status |
|---|---|
| A follow-up waits until the session is free, and never interrupts it | Built |
| Follow-ups keep their order, and each is sent at most once | Built |
| A follow-up that fails keeps its reason and is not sent again | Built |
| Send to an open Codex session that was started in a terminal | Built |
| Send to an open Claude Code session, through a mod the person installs once | Built |
| Say why a session cannot receive follow-ups, and what it waits for | Built |
| Start a new task on a chosen computer | In progress |

Sending was tested with stand-in agents, and with the real Claude Code program connected to a stand-in model. No one has sent a follow-up in everyday use yet.

### Knowledge graph

| Feature | Status |
|---|---|
| Reads Claude Code and Codex sessions, and picks up only what is new | Built |
| Stores messages, commits, edited files and the project of each session | Built |
| A secret filter that everything passes through before it is stored, and that marks what it removed | Built |
| Cleans an older graph again when the filter improves | Built |
| Reads Codex sessions that Codex has compressed | Built |
| Shows a removed secret as a blurred bar in conversations and diffs; the real value is not kept in the graph and cannot be revealed | In progress |
| Agents ask it questions through MCP: recent work, search, and reading one session | Built |
| Updates by itself while the app runs | Built |
| Keeps working on a computer without a screen, with `agentmind run` | Built, not tried on Windows and Linux |
| Keeps working when the window is closed | Built on macOS; on Windows and Linux, closing the window quits |
| Reads and sends to OpenCode and GitHub Copilot sessions | Planned |
| Reads Antigravity and Kiro sessions | Planned |

### Team

| Feature | Status |
|---|---|
| Computers in a team share the knowledge graph directly, encrypted between them | Built, tried only between two engines on one computer |
| A computer joins with an invite that works once | Built for the command line, planned for the window |
| List the computers of the team, and remove one | Built for the command line, planned for the window |
| See, and send to, sessions on another computer | Built, tried only between two engines on one computer |
| Start a task on another computer | Built, tried only between two engines on one computer |
| Learn that a follow-up failed later on another computer | Planned: today it shows only there |

## Platforms

The app is for macOS, Windows and Linux. On Linux, the knowledge graph and follow-up tests pass and the command line runs; the window has not been tried there. For Windows, everything except the window compiles, and its tests pass in Wine, a stand-in for Windows; no real Windows computer has run it yet. iPhone and Android are on hold.

## Limits we accept

- **The graph can miss files that an agent changed through shell commands**, and commits whose message is not in the command.
- **The secret filter cannot recognize every secret.** A password written in an ordinary sentence can get through.
- **Everyone in a team sees everything the team shares.** There are no roles or private sessions.
- **A sleeping computer cannot act.** Its follow-ups wait until it is awake.
- **Codex sessions opened in the Codex app cannot receive follow-ups**, only those started in a terminal.
- **A Claude Code task started from AgentMind can stop at a permission question** until someone opens that session.

## Quality targets

| Measure | Target |
|---|---|
| First screen after opening the app | Under 1 second |
| Opening another session | Under 100 ms |
| Drawing one frame | Under 8.3 ms, which allows 120 frames a second |

These are targets. The window has not been measured against them.

## Out of scope

- Running a language model, or using a person's agent credit to build the knowledge graph.
- Storing logins or passwords for any agent.
- A server that the team or the project has to run.
- Editing code. The agent does that, or the person's editor.

## Decisions

- [Everything is written in Rust, with a native window](adr/0001-rust-and-gpui.md)
- [The knowledge graph is read from transcripts, without a model](adr/0002-graph-from-transcripts.md)
- [Follow-ups wait and use only the agents' supported routes](adr/0003-queued-follow-ups.md)
- [Computers in a team connect directly](adr/0004-direct-team-sync.md)
- [One engine on each computer, inside the app](adr/0005-one-engine.md)
