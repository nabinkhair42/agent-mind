# 13: Read and follow up OpenCode sessions

**What to build:** OpenCode sessions appear on the board and in the knowledge graph, and take follow-ups.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Sessions, sub-agents, edited files and commits are read, for versions 1 and 2
- [ ] The tables with login tokens are never opened
- [ ] Working and Needs you come from the local server
- [ ] A follow-up is always sent with `delivery: "queue"`, never with the default, which joins the running turn
- [ ] A session that the server does not know says why it cannot receive follow-ups

## Facts

From the source of v2.6.7 (`anomalyco/opencode`, MIT). Not tested against a running server.

- Sessions: `~/.local/share/opencode/opencode.db`, SQLite, on every system. `XDG_DATA_HOME` moves it. The tables are internal: `session_v2`, `session_message`, `session_part`. Older messages have rows in `session_part`, newer ones keep their content in `session_message.data`.
- Login tokens are in `account`, `credential` and `control_account` of the same database.
- Server: address and password in `~/.local/state/opencode/service.json`, HTTP basic, user `opencode`. The password is a secret.
- Running: `GET /api/session/active`. Waiting: `GET /api/permission/request` and `GET /api/form`.
- Follow-up: `POST /api/session/{id}/prompt` with `id`, `text` and `delivery`. The same `id` makes a repeat safe.
- New task: `POST /api/session` with `location.directory`, or `opencode run`.
- Knowledge graph: `opencode mcp add`.
