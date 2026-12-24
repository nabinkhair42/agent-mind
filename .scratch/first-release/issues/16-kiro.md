# 16: Read Kiro sessions

**What to build:** Kiro sessions appear on the board and in the knowledge graph.

**Blocked by:** 01, 06

**Status:** needs-info

- [ ] The place and format of its files are confirmed on a computer that has Kiro
- [ ] Sessions are read
- [ ] New tasks start through ACP

## Facts

[The research of 25 December](../research-credit-kiro-antigravity.md) found the places and rows in public readers, one of them from AWS Labs. A reader can be built with made-up data and must say "not tried with a real Kiro". `kiro-cli acp` can start a task and go on with a closed session.

Kiro's documentation names only a database in `~/.kiro/`. Users report `~/.kiro/sessions/<hash>/sess_<uuid>/messages.jsonl`. No way is known to send a follow-up to a session that a person already has open.
