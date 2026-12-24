# 14: Read and follow up GitHub Copilot sessions

**What to build:** Copilot sessions from the terminal and from VS Code appear on the board and in the knowledge graph. Those in VS Code take follow-ups.

**Blocked by:** None (can start immediately)

**Status:** resolved

- [x] One reader covers the terminal and VS Code
- [x] Text that no person typed is not shown as typed
- [x] Follow-ups reach a session in VS Code through its queue
- [x] For the terminal, the choice between an extension and a hook is tested and written down

## Facts

From the documentation of Copilot CLI 1.0.129 and the source of VS Code 1.151.1 (MIT). What the programs did differently is in `docs/agents.md`.

- Sessions: `~/.copilot/session-state/<uuid>/events.jsonl` with `workspace.yaml` beside it. `COPILOT_HOME` moves the folder. The place is documented, the format can change.
- A `user.message` whose source starts with `agent-` was not typed by a person.
- State in VS Code: `code agent ps --json`.
- Follow-up in VS Code: the Agent Host Protocol over a local socket, action `chat/pendingMessageSet` with `kind: "queued"`. Rust packages: `ahp`, `ahp-types`, `ahp-ws`. The token beside the socket is a secret. It works only while VS Code runs.
- Follow-up in the terminal: an extension (JavaScript, experimental) or the `agentStop` hook, which cannot wake a session that is idle.
- Skip the older "Local" chat of VS Code: it is removed in February 2027.

## Comments

After a review: an editor that refuses its list no longer hides the next one, two editors cannot mix up their chats, an exchange ends after ten seconds, and a follow-up whose answer was lost says that it may have arrived. On Windows a silent editor leaves a waiting thread behind each time it is asked, because one read from a pipe has no limit.

Tried with VS Code 1.151.1's agent host and Copilot CLI 1.0.129, both with a stand-in model and without an account. The host was started from the command line; the VS Code window itself was not tried. The state comes from the agent host too, not from `code agent ps`. For the terminal, an extension is the better route, because a hook cannot wake an idle session. It is not built while extensions are experimental, so terminal sessions are read only. No Rust packages were added: the part of the protocol that is needed is small.
