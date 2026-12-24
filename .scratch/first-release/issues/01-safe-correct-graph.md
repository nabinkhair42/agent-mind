# 01: A graph that is safe and correct

**What to build:** The knowledge graph holds no recognizable secrets, no imported copies of other sessions, and the commits and edited files that sessions really made.

**Blocked by:** None (can start immediately)

**Status:** resolved

- [x] Every stored text passes the secret filter, and an older graph is cleaned again
- [x] Imported Claude history is not stored twice
- [x] Commits made quietly and files edited by subagents are recorded
- [x] One file has the same name on macOS, Windows and Linux
- [x] A bad line from an agent cannot stop the MCP server

## Comments

The rule for file names is tested by itself, but has not run on Windows. Codex also keeps older transcripts compressed: that is issue 19.
