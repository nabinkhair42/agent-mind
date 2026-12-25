# 16: Read Kiro sessions

**What to build:** Kiro sessions appear on the board and in the knowledge graph.

**Blocked by:** 01, 06

**Status:** needs-info

- [ ] The place and format of its files are confirmed on a computer that has Kiro
- [x] Sessions are read: built from public facts, not tried with a real Kiro
- [ ] New tasks start through ACP

## Facts

[The research of 25 December](../research-credit-kiro-antigravity.md) found the places and rows in public readers, one of them from AWS Labs. The reader is tested with made-up data only. `kiro-cli acp` can start a task and go on with a closed session.

Kiro's documentation names only a database in `~/.kiro/`. The files, the rows and the sources, each at a fixed version, are in [docs/agents.md](../../../docs/agents.md). A session that a person has open takes no follow-ups, because Kiro lets only one process use it.

## To check on a computer that has Kiro

- One session of the editor and one of `kiro-cli` show up with their title, project, messages, changed files and commits.
- An edit that the person refused: does its `tool_call` row say so in `status`?
- Messages in the conversation that nobody typed.
