# 01: A graph that is safe and correct

**What to build:** The knowledge graph holds no recognizable secrets, no imported copies of other sessions, and the commits and edited files that sessions really made.

**Blocked by:** None (can start immediately)

**Status:** claimed

- [ ] Every stored text passes the secret filter, and an older graph is cleaned again
- [ ] Imported Claude history is not stored twice
- [ ] Commits made quietly and files edited by subagents are recorded
- [ ] One file has the same name on macOS, Windows and Linux
- [ ] A bad line from an agent cannot stop the MCP server
