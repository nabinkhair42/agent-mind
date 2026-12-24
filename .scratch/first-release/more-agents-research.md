# How AgentMind could support five more coding agents

Research date: 2026-12-24. Nothing in the project was changed, no agent was started, nothing was installed or sent.

How to read the labels:

- [docs] the maker's documentation
- [source] the maker's source code at the version named
- [local] seen on this Mac: file names, table and field names, counts only
- [tracker] a user report in the maker's own issue tracker, so not a promise by the maker
- [guess] my own conclusion, not tested

`<user data>` is the VS Code data folder: `~/Library/Application Support/Code` on macOS, `%APPDATA%\Code` on Windows, `~/.config/Code` on Linux. Only macOS was confirmed here.

## Overview

| Agent | Readable | Live state | Follow-ups | New tasks | MCP | Effort |
|---|---|---|---|---|---|---|
| OpenCode | Yes, SQLite or local HTTP server | Yes, server | Yes, real queue in the server | Yes | Yes | Small to medium |
| Copilot in the terminal | Yes, JSON lines | Yes, from the log; hooks | Partly: experimental extension, or a hook at the end of a turn | Yes | Yes | Medium |
| Copilot in VS Code | Yes, same JSON lines | Yes, `code agent ps --json` | Yes, real queue over a local socket | Yes | Yes | Small on top of Copilot reader, medium for follow-ups |
| Antigravity | Yes, JSON lines, row format undocumented | Partly: hooks | App only: sidecar with `agentapi send-message`; busy behavior untested | Yes | Yes | Medium |
| Kiro | Yes, JSON lines, undocumented | Partly: hooks | No outside route found for an open session, except the Stop hook, unproven | Yes | Yes | Medium to large |
| Replit | No, cloud only | No | No, only through its own MCP server and a sign-in | Yes, through that MCP server | Yes, public HTTPS servers only | Large, little gain |

## 1. OpenCode

Version studied: v2.6.7 of 2026-12-22, commit e78283a2217c8c7501c5b45a4687ab1781f8e8c2, repository `anomalyco/opencode`, MIT. Installed here: OpenCode.app 2.4.3 and the command line program.

### Storage

- `~/.local/share/opencode/opencode.db`, SQLite with a write-ahead log, on macOS, Linux and Windows alike. `XDG_DATA_HOME` moves it, `OPENCODE_DB` names another file. [source: packages/util/src/global-roots.ts] [docs: troubleshooting page] [local, macOS]
- The location is documented. The tables are internal, and they changed between major versions 1 and 2. The documented interface is the HTTP server.
- Tables [local]: `session_v2` (folder, title, parent_id for sub-agents, times, changed file summary, idle outcome), `session_message` (type, seq, time, JSON data), `session_part` (text, reasoning, tool), `session_inbox` (queued messages), `project`, `permission`.
- Trap: only 1,087 of 9,017 assistant messages had rows in `session_part`. The others keep their content inside `session_message.data`. A reader must handle both.
- Files edited and commands run: yes, in tool calls (`edit` and `write` with a path, `shell` with the command and folder). Sub-agents: yes. Title: yes. Commits: no own record, derive them from shell commands.
- The same database holds login tokens in `account`, `credential` and `control_account`. Never read these tables.

### Live state

- The background server writes `~/.local/state/opencode/service.json` with its address and password (private file). [docs: troubleshooting] [source: packages/client/src/service.ts]
- `GET /api/session/active`: running now. `GET /api/permission/request` and `GET /api/form`: waiting for the person. There is also an event stream. [source and built-in API guide]
- Sign-in is HTTP basic, user name `opencode`.

### Follow-ups

- `POST /api/session/{id}/prompt` with `{"id": "...", "text": "...", "delivery": "queue"}`. "queue" waits until the current work is finished. The default is "steer", which joins the running turn, so `queue` must always be set. The same `id` makes a repeat safe. [source: packages/core/src/plugin/skill/opencode/api/session/prompt.md]
- `GET` and `DELETE /api/session/{id}/inbox` list and cancel. [source: inbox.md beside it]
- Limit: sessions started with `--standalone`, or with the background service off, are not reached through the shared server.

### New tasks

- `POST /api/session` with `location.directory`, then a prompt. Or `opencode run "<text>"` in the folder. ACP: `opencode acp`.

### MCP

- `opencode mcp add <name> [--global]`, or `opencode.jsonc` under `mcp.servers.<name>`, in the project or in `~/.config/opencode`. Version 1 put the names directly under `mcp`.

### Terms

- MIT. No limit found.

## 2. GitHub Copilot in the terminal

Version studied: Copilot CLI v1.0.129 of 2026-12-18 (closed source), docs `github/docs` commit 4810584fb4e8cbac9a162cda0bdcad0b35de0dea, Copilot SDK `microsoft/copilot-sdk` v2.0.16 (MIT). The program itself is not on this Mac's path, so the CLI was not seen running.

### Storage

- `~/.copilot/session-state/<uuid>/events.jsonl` plus `workspace.yaml` beside it, on every system. `COPILOT_HOME` moves the folder. [docs: cli-config-dir-reference] [local, files written by VS Code and by another Copilot client]
- The place is documented. The SDK docs describe the event types and say persisted events are "saved to the session event log on disk" (docs/features/streaming-events.md). I found no promise that the file format stays stable.
- `workspace.yaml`: folder, git root, repository, branch, title, times, `client_name`.
- Events [local]: `session.start` (folder, branch, head commit, version), `user.message`, `assistant.message`, `tool.execution_start` (tool and arguments), `tool.execution_complete` (success, file edits), `subagent.*`, `permission.requested` and `permission.completed`, `assistant.turn_start` and `assistant.turn_end`, `session.shutdown`.
- `user.message.source` starting with `agent-` means no person typed it (24 of 82 here). Skip system prompts and hook rows, they are large.
- Commits: derive from shell commands. `~/.copilot/session-store.db` is a lagging index with 4 of 12 sessions here: do not use it.

### Live state

- Busy: a turn start without a turn end. Waiting: a permission request without its answer. [guess from the log's fields]
- Open: `inuse.<pid>.lock` in the session folder. [local, undocumented]
- Documented alternative: hooks `sessionStart`, `agentStop`, `notification`, `permissionRequest`, `sessionEnd` in `~/.copilot/hooks/`. [docs: hooks reference]

### Follow-ups

- Extension in `~/.copilot/extensions/<name>/extension.mjs` using `joinSession`, then `session.send({prompt, mode: "enqueue"})`, "processed after the current turn finishes". [docs: extensions; SDK docs: steering and queueing] It must be JavaScript, like today's Claude Code mod. Extensions are marked experimental and need the person's approval. Not tested in an open terminal session.
- Hook `agentStop` returning `{"decision":"block","reason":"<text>"}` makes the text the next prompt. It fires only when a turn ends, so it cannot wake an idle session. At most 8 in a row. [docs: hooks reference]
- `copilot --resume=<id> -p "<text>"` only for a closed session: there is no lock against two writers. [SDK docs: session persistence]

### New tasks

- `copilot -p "<text>"` in the folder, with the tools it may use named by `--allow-tool`. Or ACP: `copilot --acp`. Or the SDK, which has a Rust version.

### MCP

- `~/.copilot/mcp-config.json` (`mcpServers`), `copilot mcp add`, or `.mcp.json` in the project.

### Terms

- GitHub Copilot CLI License: use is allowed; no modified copies, redistribution only unmodified as part of an app. We only run what the person installed.

## 3. GitHub Copilot in VS Code

Version studied: VS Code 1.151.1, commit 5333c1dd678257d8b3d71cbd683e0923ad2d3d0d, MIT, also the version installed here. Docs `microsoft/vscode-docs` commit 98fd20ed40dfda56a143a4f10fa7f244e70ad07a. Agent Host Protocol (AHP) `microsoft/agent-host-protocol` v1.1.0, MIT.

### Storage

- The default "Copilot" harness writes the same `~/.copilot/session-state/<uuid>/events.jsonl` as the terminal. 10 of 12 sessions here had `client_name: vscode-agent-host`. One reader covers both. [local]
- The older "Local" chat writes `<user data>/User/workspaceStorage/<hash>/chatSessions/<id>.jsonl`. It is a log of changes to one object and must be replayed, not read line by line. The docs say this harness is deprecated and will be removed in February 2027 (docs/agents/run/agent-harnesses.md). Do not build it.

### Live state

- `code agent ps --json` lists the sessions of every running host with their status. [source: cli/src/commands/agent_ps.rs and args.rs] It was not run here.
- Status is a set of bits: 1 idle, 2 error, 8 in progress, 24 input needed, 32 read, 64 archived. [source: AHP]

### Follow-ups

- Local endpoint: files in `<user data>/agent-host/local-endpoint/entries/` name a socket, pipe or port and a token. The source describes it as meant for other programs of the same user. [source: src/vs/platform/agentHost/LOCAL_ENDPOINT.md] [local: two entries exist]
- Connect by WebSocket and send the AHP action `chat/pendingMessageSet` with `kind: "queued"`: "Sent automatically as a new turn after the current turn finishes". An idle session starts at once. Cancel with `chat/pendingMessageRemoved`. [AHP spec] [source: node/agentSideEffects.ts]
- Official Rust packages: `ahp`, `ahp-types`, `ahp-ws`, MIT. No JavaScript needed.
- The token is a secret and must never be logged. Works only while VS Code runs. Not tested.
- The two entries here used different protocol versions (1.2.0 and 0.1.0), so the client must negotiate and accept a refusal. [local]
- Bonus: Claude and Codex sessions that VS Code's Agent Host runs use the same list and queue.

### New tasks

- AHP `createSession` with a folder, then a message. Or `code chat "<text>"` in the folder. [docs]

### MCP

- `~/.copilot/mcp-config.json` or `.mcp.json` in the project, as in the terminal. `.vscode/mcp.json` belongs to the Local harness.

## 4. Antigravity (Google)

Version studied: Antigravity CLI 1.6.3 of 2026-12-23 and antigravity.google/docs. Closed source: the public repository holds only a readme, a changelog and examples. Installed here: Antigravity.app 2.37.0; the `agy` command is not installed.

### Storage

- App `~/.gemini/antigravity`, CLI `~/.gemini/antigravity-cli`, IDE `~/.gemini/antigravity-ide`, under the home folder. [docs: hooks] Only the App folder was seen here.
- `<data>/brain/<uuid>/.system_generated/logs/transcript.jsonl`. The path is documented as the `transcriptPath` given to hooks. The row format is not documented. 52 files here. [local]
- `transcript_full.jsonl` beside it has the same rows without shortening (2,358 of 10,033 rows were shortened in the first file). Prefer the full file, but it is not mentioned in the docs I read.
- Rows [local]: `step_index`, `source`, `type`, `status`, `created_at`, `content`, `tool_calls`. A person's text has source `USER_EXPLICIT`. Steps can appear again or out of order (28 rows), so use `step_index` as the key.
- Files: `edit_file` and `write_file`. Commands: `run_command` with its folder. Commits: derive.
- Title, folders and parent: `<data>/conversation_summaries.db`, SQLite, internal. [local]

### Live state

- Hooks `SessionStart`, `PreInvocation`, `Stop` (with `fullyIdle`) in `~/.gemini/config/hooks.json`, with conversation, folder and transcript path. [docs: hooks]
- `conversation_summaries.db` has a status column. [local, internal]
- `agy conversations list` shows active or idle as text. [docs] "Needs you" is shown only in the interactive Agent View. [docs]

### Follow-ups

- App: a sidecar, which is a background program the App starts, may call `agentapi send-message <conversation_id> <prompt>`: "Sends a message to an existing conversation". [docs: sidecars] Set in `~/.gemini/config/sidecars/<id>/sidecar.json`; its `command` can be any program, so ours could be Rust. It stays off until the person turns it on.
- The docs do not say whether that message waits, steers or interrupts when the agent is busy. So send only after `Stop` reports `fullyIdle`, and test first. There is still a small race if the person types at that moment.
- The docs say `agentapi new-conversation` works in the sidecar's own project. They do not say whether `send-message` reaches conversations of other projects. Test this first: the whole route depends on it.
- CLI: sidecars do not run there. The `Stop` hook can return `{"decision":"continue","reason":"<text>"}`. It reaches the agent as a system message, only at the end of a turn. [docs: hooks]
- `agy -p "<text>" --conversation <id>` continues a closed CLI conversation. One open elsewhere is read-only. [docs]
- ACP (`agy acp`) loads CLI conversations only, not App or IDE ones. [docs]

### New tasks

- `agy -p "<text>" --output-format json` in the folder, or `agy acp`. Or `agentapi new-conversation` in a sidecar.

### MCP

- `~/.gemini/config/mcp_config.json`, shared by App, CLI and IDE. Or `.agents/mcp_config.json` in the project, or `agy mcp add`. [docs]

### Terms

- antigravity.google/terms forbids using its login tokens in other software, changing or bypassing the runtime, and using it as a raw model proxy. It expressly permits wrapping the unmodified program with another interface (for example through ACP), headless mode, hooks, plugins and MCP servers. Our plan fits. Reading the transcript files is not mentioned.

## 5. Kiro (Amazon)

Studied: kiro.dev documentation on 2026-12-24. Newest CLI version named in the docs is 3.12.0; the tracker names 3.13.0. Closed source: `kirodotdev/Kiro` holds issues, not the program. Kiro is not installed here. Only an old, empty database of CLI 2.21.1 remains, so none of the file facts below were confirmed locally.

### Storage

- The docs say only "SQLite database in ~/.kiro/", saved after every turn. [docs: cli/chat/session-management]
- The files users report in Kiro's own tracker are different [tracker]:
  - CLI 3 and IDE 1.x: `~/.kiro/sessions/<workspace hash>/sess_<uuid>/messages.jsonl`, with `session.json`. On Windows `%USERPROFILE%\.kiro\sessions\`. (issues 12763, 11605 for the CLI; IDE reports use the same shape)
  - CLI 2: `~/.kiro/sessions/cli/<uuid>.json`, `.jsonl`, `.lock`. The first folder is also named in the docs' ACP migration page, as the way clients found sessions in version 2.
  - Old IDE before 1.0: `<Kiro data>/User/globalStorage/kiro.kiroagent/workspace-sessions/`.
- The IDE's export is documented as a zip with `session.json`, `messages.jsonl` ("prompts, responses, code blocks, tool calls") and `sub-executions/*.jsonl` for sub-agents. [docs: ide/chat/chat-export] This is good evidence for the content, but the fields are not documented. [guess: the files on disk match it]
- The exported `session.json` holds agent name, model and times. Edited files and titles: not verified. Commits: derive.
- Cloud sessions are stored in the account, not on the computer. [docs: cloud-sessions]

### Live state

- Hooks `SessionStart`, `UserPromptSubmit`, `Stop`, `PermissionRequest`, in `~/.kiro/hooks/*.json` for every folder or `.kiro/hooks/` for one. [docs: hooks/types, cli/v3/hooks-migration] The IDE and CLI 3 both run them; `SubagentStop` is CLI 3 only.
- `kiro-cli chat --list-sessions -f json` exists according to a user, who also reports that running CLI 3 sessions show "idle" and that `--all-cwds` leaves them out. [tracker: 12902, open] Do not rely on it.
- `kmux` shows needs you, working, done, idle, but only on its own screen. [docs: cli/kmux]

### Follow-ups

- Queue mode exists for typed messages (Ctrl+S). The queue is a local buffer of the terminal program. No outside command, file or port for it was found in the docs. [docs: cli/chat/queue-steering]
- A session can be active in one process only, so `--resume-id` or ACP `session/load` cannot join an open one. [docs: session-management]
- `Stop` hook: a user reports that `{"decision":"block","reason":"..."}` made the agent continue in CLI 2.6.0. [tracker: 9284, closed] The docs describe that reply for `SubagentStop`, not for `Stop`. For `Stop` they say only that the output is added to the agent's context. Needs a test, and cannot wake an idle session.
- `kmux` sessions can message each other, but only when the person asks an agent to. [docs: cli/kmux]
- Closed session: `kiro-cli chat --no-interactive --resume-id <id> "<text>"`. [docs: cli/headless]
- Kiro Crew has a documented HTTP interface (`http://localhost:5476/v1`), but for its own conversations, one turn at a time. It is not a way into IDE or CLI sessions. [docs: crew/api]

### New tasks

- `kiro-cli chat --no-interactive --trust-tools=<list> "<text>"` in the folder. Or ACP: `kiro-cli acp --agent-engine=v3`, with `session/new`, `session/list` and `session/load`. [docs: cli/headless, cli/v3/acp-migration]
- If AgentMind starts the session through ACP, it holds the session and can send the next prompt when a turn ends. That is the cleanest route.

### MCP

- `~/.kiro/settings/mcp.json`, read by IDE and CLI, or `.kiro/settings/mcp.json` in the project. [docs: mcp/configuration]

### Terms

- "AWS Content" under the AWS Customer Agreement and the AWS Intellectual Property License: no modifying, no distributing, no derivative works. Running it and using hooks, ACP and MCP is documented use. [kiro.dev/license, aws.amazon.com/legal/aws-ip-license-terms]

## 6. Replit

Studied: docs.replit.com and replit.com/terms-of-service on 2026-12-24. Not installed here.

### Storage

- Projects and chats run in Replit's cloud. The Desktop App for Windows, macOS and Debian-based Linux offers "the same experience you get on the web". [docs: features/platforms/desktop-app] I found no documented local session file. I could not inspect the app, so a local cache cannot be ruled out.
- Checkpoints are Git commits. [docs: learn/projects-and-artifacts/version-control] If the project is connected to GitHub and cloned here, AgentMind can read those commits as it reads any others. It cannot see the conversation.
- Enterprise account admins only: the Compliance API `GET https://api.replit.com/v1/compliance/messages` returns the prompts people wrote, not the agent's answers. [docs: teams/identity-and-access-management/compliance-api] It is made for security work and is a poor fit for a board.

### Live state

- The Desktop App shows it to the person. No public interface for it was found.

### Follow-ups and new tasks

- Replit has its own queue (Steer or Queue), set in its settings and used in its own chat box. No documented outside command for it. [docs: features/agent/steer-and-queue-messages]
- The Replit MCP server `https://mcp.replit.com/server/mcp` (sign-in with OAuth) can create, find, ask about, update and publish apps. [docs: platforms/mcp-server] So a new task, or a change to an existing app, is possible. The docs do not say whether a change waits for running work, or whether it lands in an existing chat. Replit says it may add or change these tools over time.
- SSH into a Replit App is documented. It gives files, not chats. [docs: features/workspace-tools/ssh]

### MCP

- Custom servers can be added, but Replit needs a public HTTPS address and skips servers started by a command. [docs: build/connect-via-mcp, features/platforms/desktop-import] Our local graph server would have to be put on the internet, which breaks the rule that transcripts stay private. Do not do this.

### Terms

- Prohibited: "Scraping or otherwise obtaining content [...] for any other purpose". Reading the website or its private web calls is therefore out.

## Recommended order

1. **OpenCode.** The only one with a documented server that gives live state and a true queue together. Everything can be Rust.
2. **Copilot reader, then VS Code follow-ups.** One reader covers the terminal and VS Code, and the format is close to today's. VS Code then gets a true queue through official Rust packages. Terminal follow-ups come last, because the extension route is experimental.
3. **Antigravity.** Readable now. Test `agentapi send-message` with a made-up conversation before promising follow-ups.
4. **Kiro.** Install it on a test computer first and confirm the files. Begin with reading, hooks for live state, and tasks AgentMind starts itself through ACP.
5. **Replit.** Show only its Git commits. Nothing more until it offers a public interface for sessions.

MCP is only a configuration entry for the first four, so it can come early. Ask the person before writing into their settings.

One warning for all: ACP starts a new process that belongs to our app. It does not join a session the person already has open. It suits new tasks, not follow-ups to existing sessions.

## Not verified

- No follow-up was sent to any agent. All sending routes come from docs or source, not from a test.
- Windows and Linux paths come from docs, source or user reports. Only macOS was seen.
- `code agent ps --json` and the VS Code local endpoint were read in source, not called.
- Copilot: whether an extension's queued message works in an open terminal session.
- Antigravity: what `send-message` does when the agent is busy, and whether it reaches conversations outside the sidecar's project.
- Kiro: every file path and field. It is not installed here.
- Replit: whether the Desktop App keeps a local cache.
- Licence notes are my reading, not legal advice.

## Source addresses

- OpenCode: https://github.com/anomalyco/opencode/tree/v2.6.7 and https://opencode.ai/docs
- Copilot CLI: https://github.com/github/copilot-cli/releases/tag/v1.0.129 and https://docs.github.com/en/copilot (text read from https://github.com/github/docs at the commit above)
- Copilot SDK: https://github.com/microsoft/copilot-sdk/tree/v2.0.16/docs/features (streaming-events.md, steering-and-queueing.md, session-persistence.md; streaming-events.md was read from the main branch)
- VS Code: https://github.com/microsoft/vscode/tree/1.151.1 and https://github.com/microsoft/vscode-docs
- AHP: https://github.com/microsoft/agent-host-protocol/tree/v1.1.0
- ACP: https://github.com/agentclientprotocol/agent-client-protocol (schema-v1.39.1, Apache-2.0)
- Antigravity: https://antigravity.google/docs, https://antigravity.google/terms, https://github.com/google-antigravity/antigravity-cli
- Kiro: https://kiro.dev/docs/cli/chat/session-management/, https://kiro.dev/docs/cli/chat/queue-steering/, https://kiro.dev/docs/cli/headless/, https://kiro.dev/docs/cli/v3/acp-migration/, https://kiro.dev/docs/cli/v3/hooks-migration/, https://kiro.dev/docs/cli/kmux/, https://kiro.dev/docs/hooks/types/, https://kiro.dev/docs/hooks/actions/, https://kiro.dev/docs/ide/chat/chat-export/, https://kiro.dev/docs/mcp/configuration/, https://kiro.dev/docs/cloud-sessions/, https://kiro.dev/docs/crew/api/, https://kiro.dev/license/, https://github.com/kirodotdev/Kiro/issues (numbers above)
- AWS licence: https://aws.amazon.com/legal/aws-ip-license-terms/
- Replit: https://docs.replit.com/platforms/mcp-server, https://docs.replit.com/features/platforms/desktop-app, https://docs.replit.com/features/platforms/desktop-import, https://docs.replit.com/features/agent/steer-and-queue-messages, https://docs.replit.com/teams/identity-and-access-management/compliance-api, https://docs.replit.com/teams/admin-api, https://docs.replit.com/learn/projects-and-artifacts/version-control, https://docs.replit.com/build/connect-via-mcp, https://replit.com/terms-of-service
