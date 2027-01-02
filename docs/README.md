# Where to look

Read the page for your task, and no more: all of them together are 37,000 words, and nobody keeps that apart. A page says at its top which other one it needs.

| Your task | Read |
|---|---|
| Know why AgentMind exists, or judge whether something belongs here | [vision.md](vision.md) |
| Take over, or plan what comes next | [continue.md](continue.md), then [vision.md](vision.md) |
| Know whether something exists | [product.md](product.md), and [providers/README.md](providers/README.md) for one provider |
| Read transcripts, send, stop, answer, choose a model or a mode | [agents.md](agents.md), and the page of the provider in [providers/](providers/README.md) |
| Change the window | [design.md](design.md), and the page of the part in `window/` |
| Change where a person answers every session that asks | [window/needs-you.md](window/needs-you.md) |
| Change the graph, the engine, the queue or anything that crosses parts | [architecture.md](architecture.md) |
| Change the team sync | [architecture.md](architecture.md) and [decision 0004](adr/0004-direct-team-sync.md) |
| Count tokens or costs | [tokens.md](tokens.md) |
| Change what sessions say to each other: `ask`, `tell`, `reply`, `start`, the control room, wishes, Side chat, MCP | [between-sessions.md](between-sessions.md) |
| Undo or question an earlier choice | the file in [adr/](adr/) with that name |
| Build a package or release | [packaging/README.md](../packaging/README.md) |
| Find the right word | search [GLOSSARY.md](../GLOSSARY.md) |
| Look at what others do | [research.md](research.md) |

`agents/` is for the owner's skills: issues, labels and domain docs.

## When you write here

- Write only what the code, its types and its tests cannot say: how another program behaves, with source and date, a reason, a limit that the owner set, a rule.
- One fact stands in one place. Link to it.
- Say how it is now. History is in git, and reasons for a choice are in `adr/`.
- When you add a sentence, look for one that it replaces.
