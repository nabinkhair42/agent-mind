# 13: Read and follow up OpenCode sessions

**What to build:** OpenCode sessions appear on the board and in the knowledge graph, and take follow-ups.

**Blocked by:** None (can start immediately)

**Status:** resolved

- [x] Sessions, sub-agents, edited files and commits are read, for versions 1 and 2
- [x] The tables with login tokens are never opened
- [x] Working and Needs you come from the local server
- [x] A follow-up is always sent with `delivery: "queue"`, never with the default, which joins the running turn
- [x] A session that the server does not know says why it cannot receive follow-ups

## Facts

From the source of v2.6.7 (`anomalyco/opencode`, MIT). What a running 2.6.4 did differently is in `docs/agents.md`.

- Sessions: `~/.local/share/opencode/opencode.db`, SQLite, on every system. `XDG_DATA_HOME` moves it. The tables are internal: `session_v2`, `session_message`, `session_part`. Older messages have rows in `session_part`, newer ones keep their content in `session_message.data`.
- Login tokens are in `account`, `credential` and `control_account` of the same database.
- Server: address and password in `~/.local/state/opencode/service.json`, HTTP basic, user `opencode`. The password is a secret.
- Running: `GET /api/session/active`. Waiting: `GET /api/permission/request` and `GET /api/form`.
- Follow-up: `POST /api/session/{id}/prompt` with `text` and `delivery`. Ids are shared by all sessions, so AgentMind sends a random one, and the same one when it sends a follow-up again.
- New task: `POST /api/session` with `location.directory`, or `opencode run`.
- Knowledge graph: `opencode mcp add`.

## Comments

After a review: one odd row no longer hides newer sessions, a commit is found by the time its command ended, a lost answer no longer leads to a second message, and a server that is slow, silent or endless is given up after ten seconds. Message ids were tried with OpenCode 2.6.4 and a stand-in model.

Tried with OpenCode 2.6.4, a stand-in model and folders of its own. A follow-up waited through a permission question and was sent after the turn. Version 1 is tested with a made-up database only. A session the server does not know shows as Finished on the board; if it disappears between the check and the sending, the follow-up fails and says why.
