# Working with the agents

AgentMind depends on how other companies' programs behave, and those can change with any update. This page holds what we found, checked in December 2026 with Claude Code 2.1.352, Codex 0.178.0, OpenCode 2.6.4, VS Code 1.151.1 and Copilot CLI 1.0.129. Of Cursor only the first messages of `cursor-agent acp` 2026.11.22 were tried. Antigravity was not run: its part comes from its documentation and from what its files look like. Neither were Kiro, Cursor, Grok Build and Cline: their parts come from public source code and documentation. When something stops working after an update, start here.

## Transcripts

| Agent | Files | Session id |
|---|---|---|
| Claude Code | `~/.claude/projects/<project>/<id>.jsonl` | the file name |
| Claude Code subagents | deeper folders, below the parent session's folder | the parent folder's name |
| Codex | `~/.codex/sessions/<year>/<month>/<day>/rollout-<time>-<id>.jsonl` | the last 36 characters of the name, or those before the `_` in `rollout-<time>-<id>_<segment>.jsonl` |
| OpenCode | `~/.local/share/opencode/opencode.db`, a SQLite database | the session's row |
| GitHub Copilot, in the terminal and in VS Code | `~/.copilot/session-state/<id>/events.jsonl` | the folder's name |
| Antigravity | `~/.gemini/<app>/brain/<id>/.system_generated/logs/`, where the app is `antigravity`, `antigravity-cli` or `antigravity-ide` | the folder below `brain` |
| Kiro's editor, and version 3 of its command line | `~/.kiro/sessions/<hash>/sess_<id>/messages.jsonl` | the folder's name |
| Kiro's sub-agents | `sub-executions/<id>.jsonl` in the folder of the session | the name of the session's folder |
| Kiro's command line, version 2 | `~/.kiro/sessions/cli/<id>.jsonl` | the file name |
| Cursor's editor and command line | `~/.cursor/projects/<project>/agent-transcripts/<id>/<id>.jsonl`, in older versions `agent-transcripts/<id>.jsonl` | the file name |
| Cursor's sub-agents | `subagents/<id>.jsonl` in the folder of the session | the name of the session's folder |
| Grok Build's command line, version 2 | `~/.grok/agent-host/projects/<project>/agent-transcripts/<id>/<id>.jsonl` | the file name |
| Its sub-agents | `subagents/<id>/<id>.jsonl` in the folder of the session, or `subagents/<id>.jsonl` | the name of the session's folder |
| Grok Build's command line, version 1, sub-agents too | `~/.grok/sessions/<folder>/<id>/updates.jsonl` | the folder's name. `parent_session_id` in `summary.json` names the session of a sub-agent |
| Cline | `~/.cline/data/sessions/<id>/<id>.messages.json` on every system, with `<id>.json` beside it | the folder's name |
| Its sub-agents | `<own id>.messages.json` in the folder of the session, `<agent>__<task>.messages.json` for a member of a team | the folder's name |

`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `XDG_DATA_HOME`, `COPILOT_HOME`, `KIRO_HOME` and `GROK_HOME` move these folders, and for Cline `CLINE_DIR`, `CLINE_DATA_DIR` (its `data`) or `CLINE_SESSION_DATA_DIR` (its `sessions`). The row formats are not something to rely on: read them defensively and skip what is unknown.

Things that surprised us in real history:

- Codex compresses a transcript to `rollout-….jsonl.zst` once it has not changed for seven days, and removes the plain file. When the session goes on, Codex unpacks the whole file again and appends to it. For a moment both files exist, and Codex reads the plain one. The text is the same in both, so the graph knows a transcript by its plain name. Open transcripts with `ingest::open`, which reads either.
- A fork of Codex can hold only its new rows. The first row then has `history_base`: the id at the end of another file's name, and how many bytes of that file come before (`end_byte_offset`, which counts that file alone, also when it goes on from a third one). After an edit in Codex itself the same thread goes on in a new file, `…-<thread>_<segment>.jsonl`, that points back in the same way, or nowhere when the first message was edited. Older threads are copied whole. `crates/graph/src/rollout.rs` joins them, so `ingest::open` gives the whole conversation, and a file that was replaced is not read any more. Tried with 0.178.0.
- One session can have more than one transcript, as after an edit in Codex. What it may do stands in the newest of them, and the older ones can say more. What is read back from the file, such as a picture, can be in either: try all (`steps::transcripts`).
- The changes of a session can be read from its edits when git no longer tells them (`crates/graph/src/edits.rs`): `Edit`, `MultiEdit` and `Write` in Claude Code, patches in Codex, and the edit tools of Copilot. They have no line numbers of the file, and what a command changed is not in them.
- Codex can import Claude Code history. Those copies carry the import date and made up about 80% of all messages. `~/.codex/external_agent_session_imports.json` lists many of them.
- Not every "user" row was typed by a person: summaries, interruptions and tool output use the same row type.
- Prompts written while an agent is busy are stored as another row type (`queued_command`).
- Agents often commit in git's quiet mode, which prints nothing, so the output alone misses commits.

Sub-agents of Claude Code. None of this is documented: it was read in the program of version 2.1.311, and the names are still in 2.1.352. It was not compared with real transcripts.

- `agent-<id>.meta.json` beside the transcript holds `description`, `agentType`, `parentAgentId` (the agent that started it, missing when that was the session), `stoppedByUser` and `finished`. Any of them can be missing.
- `finished` is only written for an agent in the background, after the last row of its transcript, and is taken away when the agent goes on. So a change of that file alone has to be read too.
- Other agents end with an answer whose `stop_reason` is `end_turn`. Older versions wrote `null` there, so nothing says that those agents ended. An interrupted agent ends with a user row that starts with `[Request interrupted`. An agent of a workflow can end with the tool result `Structured output provided successfully`.
- Claude Code starts helpers for itself, for example to shorten a session. They have no `.meta.json` and an id such as `a<name>-<16 hex digits>` or `hook-agent-…`. AgentMind does not list them, nor those marked `isObserver`, which Claude Code hides as well. Their edits still count for the session.
- `subagents/workflows/<id>/journal.jsonl` is not an agent.

Sub-agents of Codex, from the source of 0.178.0 and from transcripts that this version wrote with a stand-in model:

- Each is a transcript of its own beside the others. Its first row, `session_meta`, has `source.subagent.thread_spawn` with `parent_thread_id`, `depth`, `agent_nickname`, `agent_role` and `agent_path`, whose last part names the task. `session_id` is the thread at the top. Older versions lack it, so AgentMind goes up from one `parent_thread_id` to the next.
- One that was started with the conversation so far begins with a copy of it, and `crates/graph/src/rollout.rs` reads the transcript without that copy. Rows whose `ordinal` is below `subagent_history_start_ordinal` are the copy. In a file without that number, its own rows begin with the first `task_started` whose `turn_id` is higher than its own id: ids of Codex grow with the time. In a file whose turns have no id either, the copy cannot be told from the rest, and shows.
- The task can also come as a `response_item` of the type `agent_message`, which Codex can encrypt. Then the page has no task on top, only its name.
- `source.subagent` is a word such as `review`, or `{"other": "guardian"}`, for Codex's own helpers. Codex lists these nowhere, so AgentMind does not either. Their edits and tokens count for the session.
- It ends with `task_complete` or `turn_aborted`, and goes on with another `task_started`.
- Up to AgentMind 0.4 each was a session of its own. The reader takes such a session out when it reads the transcript again, which happens once and only for these. One that Codex moved to `archived_sessions` before is taken out when the graph opens, and is not a sub-agent then, because that folder is not read.

OpenCode:

- The same database holds login tokens, in `account`, `credential` and `control_account`. AgentMind opens it read-only and never names those tables. Whose logins it has comes from `GET /api/integration`, which names them without a secret ([more](switching.md#whose-login-it-is)).
- Version 2 has `session_v2`, `session_message` and `session_part`. Version 1 has `session`, `message` and `part`, and version 2 copies them when it first starts. AgentMind reads version 2 when its tables exist, otherwise version 1. Version 1 was checked against OpenCode's source, not by running it.
- Version 1 can change a part without moving its session, so the reader looks at every part. With 3,000 sessions that takes a fifth of a second. The slower the answer, the longer the engine rests before it asks again, up to half a minute.
- A message's time is when the agent began to write it. A command in it can run much later, so its commits are looked for up to the time the tool finished. Its words grow for as long: its session takes the time at which the message was completed, so the board looks at the last line again.
- A message that changes twice in the same millisecond, or while the clock is set back, can be missed until it changes again.
- Reading can leave `opencode.db-shm` and `opencode.db-wal` beside the database. SQLite needs them for a database of this kind, OpenCode uses the same two, and the database itself is not changed.
- A message's parts can be in `session_part`, in the message itself, or in both.
- A session's `time_updated` moves with every message, so a quiet session costs one comparison.
- A sub-agent is a session with a `parent_id`, and can have some of its own. A copy of a session has `fork_session_id` instead, and is no sub-agent.
- In version 2 a message of type `idle` ends every turn, also one that failed. Version 1 has none: there the last answer has an `error`, or a `finish` other than `tool-calls` and `unknown`.

GitHub Copilot:

- A message that an agent or an automation wrote has a `source`. A helper agent's rows have an `agentId`. In the [public types](https://github.com/github/copilot-sdk/blob/main/nodejs/src/generated/session-events.ts) `subagent.started` ties that id to the `toolCallId` of the tool that started it, whose arguments hold the task, and `subagent.completed` or `subagent.failed` ends it. Older versions had no `agentId` and named that call as `parentToolCallId` in each row. So one file holds the session and all of its sub-agents, and `crates/graph/src/ingest/copilot.rs` reads each row for the one it belongs to. The first prompt can stand there twice, in the call and as a message, and is kept once. Tried with test files of VS Code's source and made-up ones, not with a real sub-agent. Copilot's own "go on" has `isAutopilotContinuation`. None of these counts as typed.
- Text that a hook adds at the end of a turn is stored exactly like typed text. AgentMind cannot tell them apart.
- `tool.execution_complete` names the edited files.

Antigravity:

- The row format is not documented. A step can be written again or out of order, so `step_index` is the key.
- `transcript_full.jsonl` has the same rows with more of the text, and is read when it exists. One user reports that it still cuts tool output at about 10 KB, without a mark.
- No row names the session's folder. `conversation_summaries.db` beside `brain` does, in `workspace_uris`, a JSON list of `file://` addresses ([Atuin](https://github.com/atuinsh/atuin/blob/1c0ee691f91544d0debcaef1bf234ca9e5eb602d/crates/atuin-common/src/harnesstools/antigravity/session.rs), AgentsView and CodeBurn agree). For a conversation over the Agent Client Protocol it is the `cwd` in `conversations/<id>.meta`, by CodeBurn alone. AgentMind takes the first of them that is a folder here (`crates/graph/src/folder.rs`), and else that of the first command the agent runs. Until then the project is "unknown".
- Only rows of type `PLANNER_RESPONSE` count as the agent's words. That name was not checked on a real file. If the agent's side of a conversation is missing, look there first.
- **What came back from a tool has a row of its own**, with the `source` `MODEL`, another `type` and no `tool_calls`. Nothing names the call: the rows after an answer stand in the order of its calls. [CommandMate](https://github.com/Kewton/CommandMate/blob/c813e22766c46748b6808fa00bf4fd8ebe9c3a4c/docs/design/antigravity-transcript-reader.md) and [AgentsView](https://github.com/kenn-io/agentsview/tree/20dafb61a0734a8b20341431232968546725da2d) counted that in real transcripts, and [Atuin](https://github.com/atuinsh/atuin/tree/1c0ee691f91544d0debcaef1bf234ca9e5eb602d) reads it the same way. So a step opens by the place of its row and its number in it. The lines `Created At:` and `Completed At:` before the text are left out.
- A command that goes on in the background has only a notice in its row. What it printed comes later in a `SYSTEM` row, which AgentMind does not read.

Thoughts, steps and turns. AgentMind keeps only that there was a thought, its title and length, that a tool was used, and when a turn ended. The rest is read from the transcript when somebody opens the line, by `crates/graph/src/steps.rs`. "Tried" means with a stand-in model.

| Agent | A thought | A step and its failure | The end of a turn |
|---|---|---|---|
| Claude Code | A part of type `thinking`, tried. Its text is mostly empty, and `thinkingDurationMs` has the length | `tool_use` and its `tool_result`, which has `is_error` | `system` with `turn_duration` and `durationMs`. Sessions in an editor and sub-agents have none, so AgentMind counts from the question to the last answer |
| Codex | A `reasoning` row, whose `summary` has the text, tried. Its length is in the `item_completed` row with the same id | In new threads `item_completed` with `CommandExecution` and others. In older ones only the call and its output, which [says the exit code in words](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/core/src/tools/mod.rs), read in the source | `task_complete` or `turn_aborted`, with `duration_ms` |
| OpenCode | A part of type `reasoning` with its times, tried. The end can be written late, so the start of what follows counts when it is earlier | A `tool` part with `state.status` and its times | A message of type `idle` |
| GitHub Copilot | `reasoningText` of `assistant.message`, without a length, tried | `tool.execution_start` and `tool.execution_complete`, which has `success` | An `assistant.message` that asks for no tool, or `abort` |
| Antigravity | `thinking` of a `PLANNER_RESPONSE`. Google does not document it; [programs that read real transcripts](https://github.com/Kewton/CommandMate/blob/c813e22766c46748b6808fa00bf4fd8ebe9c3a4c/docs/design/antigravity-transcript-reader.md) name it | `tool_calls`, and a row for what came back. Whether one failed is not known | Not known |
| Kiro | An `assistant` row with the `operationType` `Reasoning`, from public source code only | `tool_call`, then `tool_result` with the same `toolCallId` and `success`. In version 2 `toolUse` and `toolResult` with the same `toolUseId`, which do not say whether it failed. How long one took is not known | Not used, because one source only names it |
| Cursor | Not in the transcript | `tool_use`. Nothing says how one ended | A `turn_ended` row, but only after some turns ([CursorDump](https://github.com/lpalbou/CursorDump/tree/492ea3686ba13220564bceb4942e8eac42252c08)), so not used |
| Grok Build 1 | `agent_thought_chunk`, in parts | `tool_call`, then `tool_call_update` with its `status` and the exit code | `turn_completed`, with `elapsed_ms` and why it ended |
| Grok Build 2 | As Cursor | As Cursor | As Cursor |
| Cline | A part `thinking`, without a length | `tool_use` and `tool_result`. One call can run several commands or read several files, each with `success` of its own, and AgentMind shows each as a step | An answer without a `tool_use`, or the tool `submit_and_exit`. AgentMind counts from the question to it |

- Never keep or show `encrypted_content`, `reasoningOpaque`, `signature` or `native`: they are for the model's maker only.
- A script that Codex runs (`exec`) starts commands that have rows of their own. AgentMind shows those and not the script.
- A thread that Codex imported from Claude Code has the time of the import, so its turns have no length.

Kiro, **not tried with a real Kiro**. Its maker documents no format. This is what the maker's own [Kiro Crew](https://github.com/kirodotdev/KiroCrew/tree/9700c37443b53ca9f913ddb15cedd02fc9efd279) shows, or what at least two of these readers agree on: [AWS Labs](https://github.com/awslabs/aidlc-workflows/tree/abc458999cd90147ebcefb9b8ea0dc492c2984be), [Atuin](https://github.com/atuinsh/atuin/tree/1c0ee691f91544d0debcaef1bf234ca9e5eb602d), [CodeBurn](https://github.com/getagentseal/codeburn/tree/2dac5e8a1f37cf90dcdb1bdacf9441045bc7b03b), [AgentsView](https://github.com/kenn-io/agentsview/tree/20dafb61a0734a8b20341431232968546725da2d) and [Tokscale](https://github.com/junhoyeo/tokscale/tree/9dd21d06bfb09594d9b6a2235a2602f382d513fd).

- The editor and version 3 write rows `{"timestamp", "payload": {"type", …}}`. AgentMind reads `user`, `assistant`, `tool_call` and `tool_result`. An `assistant` row with the `operationType` `Reasoning` is its thinking. `Summary` stands in for old messages and is left out.
- Version 2 writes rows `{"kind", "data"}`: `Prompt`, `AssistantMessage` and `ToolResults`. Only a prompt has a time, so an answer in the graph carries the time of its prompt, and all files and commits of a turn stand above its first answer.
- No row names the title or the folder. They are in `session.json` beside `messages.jsonl`, or in `<id>.json` for version 2. Kiro finds the title later, so a change of that file alone is read too.
- The `id` of a row can repeat, so a message is known by its place in the file.
- A `tool_call` row is written when the tool has ended. So its commits are looked for from the last message on.
- `success` in a `tool_result` is `false` for a call that failed or was denied, by AgentsView and [Atuin](https://github.com/atuinsh/atuin/tree/1c0ee691f91544d0debcaef1bf234ca9e5eb602d), which looked at Kiro 2.34 and 2.36.
- **What was in a file never opens.** So `tool` in `crates/graph/src/steps/tools.rs` must know every tool that reads one, also by its older names, such as `fs_read` and `readCode`.
- A sub-agent has a transcript of its own with the same rows, but without its prompt. That is in the transcript of the session, in a row `sub_agent_start` with `subSessionId`, `subAgentName` and `prompt`, and `sub_agent_complete` ends it. Its answer is what it gives to the tool `subagent_response`, and the `response` of `sub_agent_complete`. Atuin and AgentsView agree on this, and Atuin has a sample.
- Kiro can cut a long text in the middle of a word ([report](https://github.com/kirodotdev/Kiro/issues/12763)).
- Known from one source only, so not used: `denied` and `failed` as the `status` of a `tool_call` (a refused edit therefore counts as an edit), user rows that Kiro wrote itself, `pending_interaction` for a session that waits for its person, and `~/.kiro/session-leases/` for one that is open.
- Not read: sessions of older editors in `globalStorage/kiro.kiroagent`, those of older command lines in `data.sqlite3`, and those in Kiro's cloud.

Cursor, **not tried with a real Cursor**. Its maker documents no format, but says [on its forum](https://forum.cursor.com/t/accessing-the-full-agent-transcript-in-cursor/157311) that the transcripts hold messages, answers and what a tool was asked, and on purpose not what came back. This is what at least two of these readers agree on, unless it says otherwise: [CodeBurn](https://github.com/getagentseal/codeburn/tree/2dac5e8a1f37cf90dcdb1bdacf9441045bc7b03b), [AgentsView](https://github.com/kenn-io/agentsview/tree/756fb07af4b263adfc6da8bf140f440d4ac94e7a), [CursorDump](https://github.com/lpalbou/CursorDump/tree/492ea3686ba13220564bceb4942e8eac42252c08), [vibe-replay](https://github.com/tuo-lei/vibe-replay/tree/4bd82afb1d004dea23b2c9e9ac1abaf1447d649d), [cursor-history](https://github.com/S2thend/cursor-history/tree/603bedfca45254eba4e936cdce3170f696b9d8c9), [xurl](https://github.com/Xuanwo/xurl/tree/24eedb2ff2b141b025efa1a1658fd7f3e88cdd01) and [Harness Notes](https://harnessnotes.com/session-transcripts/format?harness=cursor-agent).

- **Cursor is called Grok Build [since 30 November 2026](https://forum.cursor.com/raw/179623).** By CodeBurn alone, the renamed app keeps new chats in `~/.grok/agent-host-daemon/sessions/`, in another format. AgentMind does not read those. If new chats are missing, look there first.
- The editor and the command line write the same rows, `{"role", "message": {"content": […]}}`, with parts of type `text` and `tool_use`. No row has an id, a time, a model or tokens, and the `id` of a tool is empty. So a message is known by its place in the file.
- A prompt stands in `<user_query>`, after a `<timestamp>` with the time to the minute. An answer in the graph carries the time of its prompt, as with version 2 of Kiro. Without the tag, the text counts as something that Cursor added.
- `[REDACTED]` stands for a thought and is left out.
- The title, folder, model and times are elsewhere. For the command line: `~/.cursor/chats/<hash>/<id>/meta.json`, and the `meta` table of `store.db` beside it. For the editor: the key `composerData:<id>` in the table `cursorDiskKV` of `Cursor/User/globalStorage/state.vscdb`, in the folder where VS Code has its `Code`. Without them the title is the first words, and the folder comes from the name of `<project>`: Cursor puts one `-` in place of all that is no letter and no digit (read in the program 2026.11.22). Several paths can give one name, so AgentMind takes a folder only when exactly one on this computer fits, or when the path of a file or the `working_directory` of a command lies in one that has this name (`crates/graph/src/folder.rs`). Else the project is "unknown". The same holds for version 2 of Grok Build when its `meta.json` is missing. They are looked up when the transcript changes, so a later title shows with the next row.
- **That database can have [97 GB](https://forum.cursor.com/t/state-vscdb-grew-from-3-1-gb-97-gb-macos/166013).** AgentMind only looks up the one row by its key, never searches it, and reads no message from it.
- **Opening a closed SQLite database can write beside it, also when it is opened read-only:** with a write-ahead log, SQLite makes a new `-wal` and `-shm`. So without a `-shm`, AgentMind opens it as `immutable`, which makes no file and takes no lock.
- `store.db` also holds a key for encryption. The query picks two fields, so the key is never read into AgentMind.
- A sub-agent has a transcript of its own with the same rows, which begins with its task. Nothing in it names its type or ties it to the tool `Task` of the session. It counts as finished after an answer without a tool, or after `turn_ended`.
- Nothing says whether a step failed, so a refused edit counts as an edit.
- Known from one source only, so not used: notices of sub-agents inside `<user_query>`, which therefore show as the person's words, and `CURSOR_DATA_DIR`, which moves the transcripts. Harness Notes alone says that Cursor writes a transcript anew after it compacts. The graph then forgets what the new one lacks.
- Not read: chats without a transcript, such as older ones, those that are not of an agent, and those of a person who [switched transcripts off](https://docs.grok.com/build/agents-window/hooks); older transcripts in `.txt`; chats on another machine through SSH, WSL or a container; `acp-sessions/`; and those in Cursor's cloud.

Grok Build's command line, **not tried with a real Grok Build**. Two versions keep their sessions in different forms, and both can be on one computer. The sources are the [public source of version 1](https://github.com/xai-org/grok-build/tree/2bdd1d6a), the readers [Beacon](https://github.com/asymptote-labs/agent-beacon) (which read files of 2.0.15) and [CodeBurn](https://github.com/getagentseal/codeburn), and the [maker's documentation](https://docs.x.ai/build/features/sessions).

- **Version 2 writes the rows of Cursor's transcripts**, so `crates/graph/src/cursor.rs` reads both, and what is missing there is missing here. `agent-host/sessions/<id>/meta.json` has the title, the folders and the times, and `usage.json` the tokens and the model of each turn.
- **Version 1 writes what it tells over the Agent Client Protocol**, one `session/update` in a row. A message can come in several rows, which AgentMind joins. `summary.json` beside it has the title, the folder and the model.
- **Not each prompt of version 1 is the person's.** The program writes one when a command in the background or a sub-agent ended. It marks them with `hideFromScrollback` or `hostTurn`, or by the first letters of the `promptId`, such as `task-completed-`. They are left out.
- A file beside the transcript that is missing or damaged hides nothing: the title is then the first words, and the project "unknown".
- Messages that the person took back in version 1 still show. Pictures in a prompt of version 1 do not.
- Not read: chats of the renamed app in `~/.grok/agent-host-daemon/sessions/`, which are in another format (see Cursor above), and those in the cloud.

Cline, **not tried with a real Cline**. All of it is from the [public source](https://github.com/cline/cline/tree/9989d14323e87ca176c90916100e9437751b9129) of 16 December 2026, command line 3.0.77 and extension 4.1.30.

- **A conversation is one JSON document, [written anew after every step](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/sdk/packages/core/src/session/stores/session-manifest-store.ts).** `crates/graph/src/cline.rs` turns it into rows in the form of Claude Code's transcripts, one for each message, and `ingest::open` gives those. So a place in a transcript of Cline is one in these rows, not in the file. It is not replaced in one move: half a document cannot be read, and is tried again when it changes.
- The document also holds the system prompt, and the ids of its messages can change. AgentMind uses neither.
- `<id>.json` has the title, the folder, the state and the process. A title can change alone, so a change of that file is read too.
- The words of a person stand in [`<user_input mode="…">`](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/sdk/packages/shared/src/prompt/format.ts), and a command in `<user_command slash="…">`. Messages of the role `user` with [certain names in `metadata.kind`](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/sdk/packages/core/src/session/user-run-messages.ts) are Cline's own, and are left out. An error is an answer with `displayRole: "error"`.
- **A sub-agent's file is empty until it has ended**, and then has all of it at once. So one that works has no task, and one that failed stays "unfinished".
- **Cline can [import sessions](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/sdk/packages/core/src/services/session-import/service.ts) of Claude Code, Codex and OpenCode.** AgentMind reads those itself, so of such a session only what was said after `importedAt` counts.
- Nothing says that the person stopped a turn.
- Not read: tasks of the extension's older code (`tasks/<id>/api_conversation_history.json` in VS Code's storage), which are in another form; the extension [has both codes and chooses one for each window](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/CHANGELOG.md). Also searches that the model's maker ran itself, attached files, and folders given with `--data-dir` or `--config`.

### Names of a session

A session has more than one name, and a person speaks of it by the one they remember. The graph shows the name that the provider's own list shows, and the private table `called` keeps every other one: what the title was before, and what a transcript said in passing (`crates/graph/src/store/names.rs`). The name that a person gives a session in AgentMind stays in `sessions.json` beside the graph, and the search for a session reads it there.

| Agent | Its names |
|---|---|
| Claude Code | `ai-title`, which it makes up, and `custom-title` and `agent-name`, which come from the person. AgentMind takes them in the order `custom-title`, `agent-name`, `ai-title` |
| Codex, Antigravity | none that AgentMind reads: the first line of the first message |
| OpenCode, Kiro, Cursor, Grok Build, Cline | one title, from its database or from the file beside the transcript. When it changes, the old one goes into `called` |
| Copilot | the first line of the first message |

Known of `agent-name`: `claude -n <name> -p …` of version 2.1.352, run with a made-up home and no server, wrote `custom-title` and `agent-name` with the same name at the start of the transcript and again at its end. The [documentation](https://code.claude.com/docs/en/sessions) says that the list shows the name the person set before the title that Claude Code makes up. Not known: whether the two rows can ever differ, and whether `agent-name` can hold the name that Claude Code gives a session by itself, such as `my-app-3f`. That is why `custom-title` goes first. A name in the middle of a transcript of more than a megabyte, read before AgentMind knew these rows, is only found when Claude Code repeated it at the end.

## Live states

| Agent | Source | Tells us |
|---|---|---|
| Claude Code | the program itself for a session that [AgentMind runs](#the-direct-line-to-claude-code), and `claude agents --json` for all others, corrected by the [add-on](#sending-a-follow-up) | open sessions, whether each is busy, what it waits for (`waitingFor`), and when this run of it began (`startedAt`, in milliseconds) |
| Codex | a lock on `~/.codex/thread-writer-locks/<id>.lock`, and the rows of the transcript | that the session is open; whether a turn runs (`task_started` without `task_complete` or `turn_aborted`), and why the last one stopped. Nothing says that it waits for a permission |
| OpenCode | its background server | whether each session is busy, and whether it waits for a permission or an answer |
| Copilot in VS Code | VS Code's agent host | whether each session is busy, and whether it waits for the user |
| Copilot in the terminal, Antigravity, Kiro, Cursor, Grok Build | their server, for a session that [AgentMind runs](#over-the-agent-client-protocol) | whether it is busy, and whether it asks. In a window of their own nothing is read, and they show as Finished |
| Cline | `status` and `pid` in `<id>.json` | that a turn runs: `running`, a program with that number, and something written in the last hour. Not whether it waits for a permission. An idle session shows as Finished, because Cline's background program keeps it after its window is closed |

### The open page

The page on screen, and nothing else, also follows what its agent does at this moment. It stays in memory: `crates/graph/src/live.rs` has the few things that every source tells, `crates/engine/src/live.rs` chooses the source.

| Agent | Source | Thinking | Words while they are written | Steps |
|---|---|---|---|---|
| Claude Code, while AgentMind runs it | the rows of its program | while it thinks, where Claude Code has the text | yes | yes |
| Claude Code with the add-on | the add-on in the session | while it thinks, where Claude Code has the text | yes | yes |
| Claude Code without it, also a session that began before the add-on, and its sub-agents | the end of the transcript | when the answer it belongs to is done | no, whole messages | yes |
| Codex, in its shared server or while AgentMind runs it | that server | the summary, while it is written | yes | yes |
| Codex elsewhere | the end of the transcript | the summary, when it is over | no, whole messages | yes |
| Copilot in VS Code | the chat's actions from the agent host | while it thinks | yes | yes |
| Copilot in the terminal, Antigravity, Kiro, Cursor, Grok Build, while AgentMind runs them | `session/update` of their server | where they send it | yes | yes |
| Copilot in the terminal and Antigravity elsewhere | the end of the transcript | when it is over | no | yes |
| Cline, not its sub-agents | its whole file, after each step | when the step is over | no | yes, when they are over |
| OpenCode, also its sub-agents | `GET /api/event` of its background server | while it thinks | yes | yes |
| A teammate's session | the computer where the agent runs, which follows it for this page | as there | as there | as there. With an older AgentMind there, only that it works |

- **VS Code:** `subscribe` with `view: {turns: 1}` gives the running turn so far, and then an `action` for each piece. The first piece of a text comes in `chat/responsePart`, the others as deltas. While somebody is subscribed, the host keeps the session loaded and warns whoever opens it in a terminal, so AgentMind unsubscribes when the page closes or another one covers it. A host may ping while a chat rests, and that is no message. The input of a tool with the status `streaming` is only half of it and is not shown. Each connection needs a `clientId` of its own. The first turn of a new chat has no stream, because the host names Copilot's id only after the first answer. The same host also runs Claude and Codex chats. They have no stream here, because their ids are not known to be those of the transcripts.
- **OpenCode:** nothing is sent again after a lost connection, so the stream is opened first and the messages are read after that. For a thought that began before, the text is empty there until it ends, so only "Thinking" shows until then. Words that began before are read again once a second.
- **Claude Code writes the rows of one answer together,** when that answer is done: its thought, its text and its tools. The result of each tool follows when the tool ends. So without the add-on a long thought shows nothing new until it is over, and the page says only that it works.
- **A stream can be there and say little.** The add-on does not say how a tool ended, or what was done before the page opened. That comes from the transcript, by the id of the tool. When the transcript is more than five seconds ahead of the stream, the page shows the transcript.
- **A call begins without its input.** Claude Code's add-on, VS Code and OpenCode first tell only the name of the tool, and the command or file when all of it is written, which takes a while for a long one. Until then a step has a kind and no text (`tool` in `crates/graph/src/steps/tools.rs`). When the second message is lost, the transcript fills it in, by the id of the call.
- **After a lost stream** AgentMind connects anew and starts with all that runs. VS Code's `reconnect` is not needed for that.
- **A secret can be cut in two by any piece.** So each text is kept whole, cleaned as a whole each time, and its unfinished end is held back. A piece whose beginning was missed is dropped.
- **Nobody lists a session of Copilot in a terminal or of Antigravity,** so its page goes by the transcript. An agent that is silent for two minutes counts as done, or after an hour while a tool or a question has no answer. Antigravity's next row ends all tools of an answer, so the second of two long ones still looks done after two minutes. Copilot writes `session.shutdown` when it is closed, and that ends the turn. After a crash in the middle of a tool the page shows it for that hour.
- **A list of 28 sub-agents reads no more files.** The reader reads their new rows anyway and remembers the last step of each, in memory. After a start it is known from their next step on.

The Codex lock folder is not documented. A lock file without a lock means nothing, because a crash leaves the file behind. A server keeps the lock for 60 seconds after the last window left the session, so a closed one shows as Ready until then.

Copilot keeps files named `inuse.<process>.lock` beside a transcript it has open. They are not documented and AgentMind does not use them, but they could show a terminal session as open.

OpenCode and VS Code never close a session: they can continue any of them. VS Code only does so while it runs. AgentMind shows one as open while it works, and for a day after it last changed. That day is our own rule, and only for what is shown: [an older one takes follow-ups too](#a-finished-session).

An agent that is asked and does not answer says nothing about its sessions. After the second time in a row, or 60 seconds after its last answer, they count as unknown, not as finished. The same holds before the first answer: a finished session is looked for until its agent said whether it can go on. When one of two VS Code editors is silent, the sessions that it listed last stay open, and nobody knows what they do. What a program of AgentMind says about its own session counts all the same. One that has quit refuses the connection, and that is an answer. Every agent is asked by a thread of its own, because one that hangs takes ten seconds, and Claude Code up to thirty.

**OpenCode's server:** `~/.local/state/opencode/service.json` holds its address and a password, which `XDG_STATE_HOME` moves. It speaks HTTP with basic login, user `opencode`. The password must not reach a log, the graph or an error.

- The password is only sent to an address on this computer. A server that listens on another address does not show.
- When `/api/session/active` or a question about a session fails, its state is unknown: it shows as open, and follow-ups wait.
- `/api/permission/request` and `/api/form` answer for one folder only, by default OpenCode's own. Ask `/api/session/<id>/permission` and `/api/session/<id>/form` instead.

**VS Code's agent host:** each running host leaves a file in `agent-host/local-endpoint/entries/` in VS Code's user data folder, with an address and a token. It speaks the Agent Host Protocol: JSON-RPC over a WebSocket. The token must stay as secret as the password above. A host that quit can leave its file behind.

- The documentation calls the Copilot provider `copilot`. The program calls it `copilotcli`.
- The host gives a session an id of its own. Copilot's id, which names the transcript, is only in the chat: `usage._meta["vscode.modelCall"].sdkSessionId` of an answered turn. It is not documented. Without it the session is not shown as open, so a new session shows as Finished until its first answer.
- The host also lists Claude and Codex sessions that run inside VS Code. AgentMind leaves them out.

## Sending a follow-up

**Codex:** `codex queue --thread <id> --message=<text>`. Codex starts the message when the current turn ends. All of the following was tried with 0.178.0 and a stand-in model on macOS.

- It works for every open session, also those of the Codex app, which look into the queue every 10 seconds. `source` in the first row says nothing about it: a terminal now runs its sessions in a shared background server and saves them as `vscode`.
- After a person stops a turn, waiting messages stay without a word, although `codex queue` reports success. At a used-up limit all waiting messages are started, refused and gone within milliseconds. So hand over one at a time, and none after a stop.
- **A finished session** goes on in a program of AgentMind, [as below](#the-direct-line-to-codex). AgentMind shows what it may do, from its last `turn_context` row (`sandbox_policy` and `permission_profile`; the wider one counts).
- **Never queue while `codex exec` of the person runs the session.** The message is started and cut off when that program ends.
- **A session of the shared server can be followed live**, also from the middle of a turn: `codex app-server proxy --sock <CODEX_HOME>/app-server-control/app-server-control.sock` leads there on every system, and speaks JSON-RPC over a WebSocket on its stdin and stdout. AgentMind listens only for the page on screen (`crates/messaging/src/codex/server.rs`) and never starts this server. For the app, the editor extension and `--no-daemon` only the transcript is left.
  - `thread/resume` also **opens** a session that is not in the server. Ask `thread/read` first: `notLoaded` means that it is not there.
  - A question to the person comes to every program that follows the session, as a request with an id of the server's own, which can be the same as one of ours. AgentMind leaves it to the terminal. `serverRequest/resolved` says that it was answered.
  - What is cut off by a message that joins the turn gets no `item/completed`.
  - Until `thread/unsubscribe`, the session stays open there, and no other program can write in it.
- The transcript keeps thinking as summaries, the time of each thought, and `duration_ms` for a turn.

**Claude Code:** a mod in `crates/messaging/claude-mod/` runs inside each session. It is JavaScript because Claude Code requires that, and it only passes messages along; the Rust code decides everything.

1. AgentMind writes the follow-up to its queue and creates an empty file, `claude/<id>.waiting`, in its data folder.
2. A child of the mod, `agentmind claude-follow <id>`, sees that at once and says so. When the session is idle, or becomes idle, the mod runs `agentmind claude-next <id>`.
3. The mod calls `$.prompt.submit` with the text, then reports the result with `agentmind claude-done`.

- The child is read with `$.process.open` and `$.process.read`, which Claude Code has since 2.1.336. When it cannot start or ends, the mod looks for the file itself every two seconds, and tries the child again after a minute. It ends with Claude Code, also when that was killed, because its input ends then.
- A prompt of the mod stands in the transcript as a `user` row with `origin: {"kind":"plugin","name":"agentmind","asUser":true}`. Without `asUser`, for a teammate's words, Claude Code writes sentences of its own around the text, and the reader takes them off.
- The mod also writes `claude/<id>.alive` every ten seconds. AgentMind offers sending only when that file is less than 30 seconds old.
- **"Send now"** is `$.prompt.submit` with `wait: false`: Claude reads the words after its present step, and nothing is cut off. That can take minutes, for example while a command runs. Its transcript gets the message only then, as a `queued_command` with the time at which it was sent, so until then AgentMind says "Claude reads it after this step". In a running turn the mod asks for such a message only, with `claude-next <id> busy`. Its `.alive` file then holds the word `joins`. An older mod leaves the file empty, and its sessions do not get the button.
- After a turn that ended by a stop or an error, the mod runs `agentmind claude-ended <id> <reason>` before it asks for the next follow-up, because the queue pauses then. The order of the events differs: after an answer or an error `turn.complete` comes first and `session.state` a few milliseconds later, after Esc it is the other way round.
- The mod writes the word of `session.state` into `claude/<id>.state` whenever Claude Code raises it, and once at the start: `busy`, `waiting` or `idle`. That is a sign to ask `claude agents --json` now instead of up to 30 seconds later. Each question starts the program, so while a session works a new line in a transcript is no such sign, and AgentMind asks every three seconds or a little slower. A page that sees a turn begin or end has it asked at once. **When the mod says `idle` and the list says `busy`, the mod counts:** the list calls a session busy as long as a command runs in the background, for example a server for a project, and the types of the mod say that such a session is idle (both seen with 2.1.358). What the session waits for stands only in the list. An older mod leaves the file empty. Tried with Claude Code 2.1.352 and a stand-in model: the list is already right when the event comes, for a permission (`permission prompt`) and for a question (`input needed`). The event does not come when a session starts. AgentMind reacts only when a sign changes, so one that a crash left behind wakes nothing, and a word counts only while the mod is there.
- The word beside Claude Code's own star, such as "Calculating…", is no part of the transcript. The mod reads it where Claude Code draws it: `ui.render` for the component `Spinner`, with `message` in place of `word` while there is one, and then `suffix`. In the program of 2.1.337 the `requestId` is `main` for the session itself and else the id of the sub-agent. Whether the desktop app and VS Code name it the same way was not checked; if not, AgentMind shows "Working". In the desktop app the word can say what a step does, and `message` can hold any text, so both go through the secret filter. No other agent has such a word.
- After a person stops a session, Claude Code refuses prompts until that person writes again. The follow-up goes back to waiting.
- `asUser: true` is only for text the person at this computer wrote.
- Claude Code refuses submitted text that starts with `/`. AgentMind refuses a leading `!`, and a leading `/` unless it is one of the session's [commands](#commands), so a message that starts with a file path is refused too.
- If sending is cut off midway, the follow-up is marked failed and never sent again.
- The mod needs Claude Code 2.1.333, the first version that tells a mod whether its session is idle (`$.session.info().state`). From 2.1.323 on, Claude Code does not load a plugin outside the range in its `engines`; before that, it ignores the range. The mod writes no `.alive` file while the state is missing, and AgentMind then compares `claude --version` and asks for an update. This comes from Claude Code's changelog and was not tried with an old version.
- `claude plugin list --json` shows whether the mod is installed. After an installation, sessions that are already open load it by themselves, in 5 to 9 seconds (tried with 2.1.352). A session that works loads it when its turn has ended. Only versions before 2.1.339 need `/reload-plugins`, typed by the person. A session that never loads it, such as one in WSL or over SSH in the desktop app, keeps its follow-ups in the queue, and they go in when it is closed, because a finished session needs no installed mod. AgentMind sees at once that a mod has started, by the new `.alive` file. After an update of the mod an open session can keep the old one.
- **Claude Code reads a mod from the folder that was given at the installation,** and not from a copy (tried with 2.1.352 in a made-up home folder: `readFromFolder` in the list). When that folder is gone, the mod is still listed as `enabled`, with the error `marketplace-load-failed`, and does not run. `claude plugin marketplace list --json` names the folder. Taking the mod out works without the folder.
- A session that was killed can look ready for up to 30 seconds. Its follow-up stays in the queue.

**OpenCode:** `POST /api/session/<id>/prompt` with `delivery: "queue"`. The default is `steer`, which joins the running turn: tried with a stand-in model, a steered message arrived between two steps, and a queued one after the last. The message `id` starts with `msg_` and is random. OpenCode answers a known id with the message it already has, so a follow-up whose answer was lost can be sent again and arrives once. Changed words get a new id, because OpenCode would answer them with the old message. Ids are shared by all sessions, and one that another session used is refused with status 409, so they must not be numbered. After that refusal the next try gets a new id. After any other failure it keeps its id, because an earlier try may have arrived. Their order does not matter: tried with the lowest and the highest.

**Copilot in VS Code:** the action `chat/pendingMessageSet` with `kind: "queued"`, sent to the session's chat. VS Code starts it as a turn of its own when the current one ends, or at once when the session is idle. An action to a chat that does not exist gets no error, so AgentMind subscribes to the chat first. The rest was tried with VS Code's own host and a stand-in model:

- The same message `id` replaces a message that still waits. Sent again after it started, it runs a second time. So when the answer is lost, AgentMind looks for the id in the chat's `queuedMessages` and for the words in its running turn, and else says that the message may have arrived.
- A message without an `agent` takes the person's custom agent away. AgentMind copies it from the latest turn.
- After a turn that ended with a `resumable` error, such as used-up credit, the host takes messages and starts none, and says nothing about it. AgentMind sends nothing then, and the queue pauses. When the person lets it go on, `chat/turnResume` repeats the failed turn, and the message comes after it.

An exchange with OpenCode ends after ten seconds, however little or much the other side sends. All VS Code hosts are asked at once and share the same ten seconds. Nothing is sent to a session that waits for its user.

### What shows that a follow-up arrived

That an agent took a message does not say that it will read it. A follow-up is "given" until the agent's own transcript shows its words in a row of the person that is later than the sending, and only then "sent". An open Claude Code session is the exception: there a follow-up is "sent" when `$.prompt.submit` comes back without a refusal, which is when its turn begins (tried with 2.1.358). A command is "sent" when it was accepted, because no transcript has to show it.

- A free session that has not started on it after two minutes counts as silent: the follow-up fails with the words that it can still arrive, and turns to "sent" if it is found within 7 days.
- Agents change line ends and trim the text, so blanks are not compared.
- The reader leaves out words that begin with `<`, because tools write such rows. A follow-up that begins so is never found, and ends as one that can still arrive.

### Into the running turn

"Send now" ([decision 0007](adr/0007-send-now.md)) lets the agent read a follow-up after its present step. No command is cut off, and without a running turn the message starts one.

| Agent | How |
|---|---|
| Codex, for a session that a terminal runs in its shared server | `turn/steer` in that server, without resuming the session first: the model reads the words after its present step. A command runs to its end first, but a thought or an answer that the model is writing is cut off and begun again. A question to the person stays open, and the words come after the answer (all tried with 0.178.0). Codex refuses when another turn runs than `expectedTurnId`, or none; the follow-up then goes into the queue as usual. The same `clientUserMessageId` sent twice arrives twice, so when the answer is lost the follow-up says that it may have arrived. `thread/loaded/list` tells which sessions are in the server; a working one that is not there is looked for again every 30 seconds. |
| OpenCode | `delivery: "steer"` |
| Copilot in VS Code | `kind: "steering"`. When the person stops the turn, VS Code throws such a message away, and it ends as one that can still arrive |

What another agent session of the same person writes goes the same way by itself ([decision 0012](adr/0012-ask-a-session.md)). "First" means first in the queue, for after the turn:

| Session | `tell` and the notice of `--notify` |
|---|---|
| Claude Code with the add-on, or run by AgentMind | into the turn |
| Codex in its shared server, or run by AgentMind | into the turn |
| Codex in a program of its own | first |
| OpenCode, Copilot in VS Code | into the turn |
| Antigravity, Kiro and Grok Build, run by AgentMind | into the turn |
| Copilot in a terminal, run by AgentMind | into the turn when its hello offers steering, else first |
| Cursor | first: a second prompt ends its turn |
| Cline | never, it takes no messages |

### A finished session

| Agent | What starts it again |
|---|---|
| Claude Code | `claude -p --resume` in a program of its own, [as below](#the-direct-line-to-claude-code) |
| Codex | `codex app-server` in a program of its own, [as below](#the-direct-line-to-codex), with the rights the session had |
| OpenCode | The same request. When no server runs, `opencode service start` starts one without a window, only when a follow-up goes out. It does not when the person switched the service off |
| Copilot in VS Code | The same action. The host loads the old chat by itself, but only while VS Code runs. With VS Code closed the follow-up waits. `code agent host` is no way around that: it keeps other sessions and has no login |
| Copilot in the terminal, Antigravity's `agy`, Kiro 3, Grok Build 1, and sessions of Cursor and Grok Build 2 that began in AgentMind | Their program [with the protocol](#over-the-agent-client-protocol). `workspace.yaml` beside Copilot's transcript tells one of the terminal from one of VS Code, whose `client_name` is `vscode-agent-host` |

### Who has a session open

[Continue here](adr/0034-continue-here.md) needs proof that no other program has it (`crates/messaging/src/here.rs`).

- **Claude Code:** `claude agents --json --all` names a `pid` only for a session that runs. Each account has a list of its own, and `--resume <path>` opens a session under any of them, so all are asked.
- **Codex:** a session in the shared server keeps its lock for as long as the server runs, so it can never be closed by the person. `thread/loaded/list` tells it from one in a program of its own, and only that one gets the button.
- **Copilot in the terminal, Kiro 3, Antigravity and Grok Build 1:** AgentMind does not list those that are open elsewhere. It finds out when a message goes, and the button stands at that message.

### Why nothing is sent to Cline

`cline --acp` is a server for the Agent Client Protocol, but by its source and open reports of December 2026 it cannot be relied on:

- [It takes only a login of Cline or ChatGPT](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/apps/cli/src/acp/auth.ts), not a key that the person saved. Cline's own accounts end on [15 January 2027](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/docs/joining-replit.mdx).
- After `session/load` the next prompt [can end without an answer](https://github.com/cline/cline/issues/14045), and the session [forgets its model](https://github.com/cline/cline/issues/15932).
- A change of the mode [has no effect](https://github.com/cline/cline/issues/13040), and our MCP server and pictures [are dropped](https://github.com/cline/cline/issues/15716).

`cline --json` starts a task but cannot go on with one, and approves every tool by itself. So its sessions are only shown. When these reports are closed, `crates/messaging/src/acp/provider.rs` is the place for it.

### After a stop, an error or used-up credit

The queue of the session pauses, so that no follow-up is lost to the same error. The agent's own rows say why a turn ended, and `crates/graph/src/turns.rs` keeps it. A named time of new credit lets the queue go on by itself a minute later. Else the person does, with "Continue" or, after a stop or an error, by writing something new. "Continue" also works before the named time: a person who signed in to another account with the agent's own program goes on in the same session. With "Continue after a limit resets" in Settings, a session with nothing in its queue gets the word "Continue" at the named time, once for each time that the credit ran out (`crates/messaging/src/resets.rs`). Claude Code 2.1.358 also does this by itself for a session that is open in a terminal: it says "Continuing automatically at 1:02am", and about 50 seconds after the reset it writes a row with the origin `auto-continuation`. AgentMind waits for 60, and sends nothing to a session that works (tried with the real program and a stand-in for the server, `limit` and `limit-closed` of `examples/real_terminal`). That an agent took the words does not mean that it works: on 27 December 2026 a Claude Code session in the background took a follow-up a minute after the reset, began a request and wrote no answer, and Claude Code closed it an hour later. So a session that is free and has not answered after five minutes gets "Continue" again. After three follow-ups without an answer a failed one says so to the person. AgentMind never touches a login, and cannot see that the account is another one. In VS Code both also repeat a failed turn, because nothing else moves its queue.

| Agent | Out of credit | Time of new credit | Stopped by the person |
|---|---|---|---|
| Claude Code | a row with `isApiErrorMessage` and the error `billing_error`, or `rate_limit` with `quotaLimits.status` `rejected`. `rate_limit` alone is a server that is busy for a moment | `quotaLimits.resetsAt` | a row that begins with `[Request interrupted`. The mod knows it earlier: `agentmind claude-ended` |
| Codex | the turn's error is `usage_limit_exceeded` or ends with `_spend_limit_exceeded` | `resets_at` of the full limit in the last `token_count` | `turn_aborted` with the reason `interrupted` |
| OpenCode, version 2 | an `idle` message with one of seven error types (`NO_CREDIT` in `crates/graph/src/opencode.rs`) | `retryAfterMs` | `idle` with the outcome `interrupted` |
| Copilot | `session.error` of the type `quota`, or the code `user_weekly_rate_limited` | none | `abort` with the reason `user_initiated`, `remote_command` or `user_abort`. A "no" to a question ends the turn in the same way, right after `permission.completed` with `denied-interactively-by-user`, and is no stop |

**The words of an error.** The reader keeps what OpenCode (`error.message` of the `idle` message) and Copilot (`message` of `session.error`) say about it, once, in the row of `turn`. When AgentMind gave that session its last words, "Continue" stands in its queue as failed, with these words and "Send again" (`tell_errors` in `crates/messaging/src/silent.rs`). A used-up limit has its own words and gets none.

**OpenCode without a connection** tries again: ten times in about a minute and a half when the model's server refuses, and up to an hour when there is no network ([`model-retry.ts`](https://github.com/anomalyco/opencode/blob/v2.6.7/packages/core/src/model-retry.ts)). `session.retry.scheduled` comes before each try, and the page says "No answer from the model, try 3".

**When OpenCode's server was killed,** the session shows as Finished. The next start of the server goes on with the turn by itself, and a follow-up waits behind it (tried with 2.6.7).

**Copilot in the terminal, while a person has it open:** nothing goes there. Both routes were tried in a real terminal session with a stand-in model:

| Route | While it works | While it is idle | Catch |
|---|---|---|---|
| An extension that calls `session.send` with `mode: "enqueue"` | sent after the turn | sent at once | JavaScript, only with `--experimental`, and Copilot asks before it starts one |
| The `agentStop` hook, answering `{"decision":"block","reason":"<text>"}` | sent after the turn | not sent until another turn ends | stored as if the person typed it |

The extension is the one to build, once Copilot no longer calls extensions experimental.

**Following a session live** (`listen` in `crates/messaging/src/lib.rs`): VS Code sends thinking, words, tools and times to whoever stays subscribed to a chat, also from the middle of a turn. OpenCode does the same with `GET /api/event`, but replays nothing.

Claude Code has no stream of its own for a session that is open in a terminal, but the mod hears each piece in `turn.step` (`crates/messaging/src/claude/live.rs`). The page listens on a port of this computer and names it in `claude/<id>.live`, with two random words by which the page and the mod's child know each other. The child connects, and the mod passes thinking, words and tools on through it. A page that opens in the middle of an answer gets that answer from its beginning. Each page has a line of its own there, because the same session can be open here and on another device; when one more begins to listen, all of them get the present answer from its beginning. The file goes when the last page closes, and without a page nothing is passed on. Sub-agents are left out: for them only the transcript is read.

### Over the Agent Client Protocol

`crates/messaging/src/acp` runs one program for each session, see [ADR 0022](adr/0022-agent-client-protocol.md). **Tried with a real program: only Cursor's first messages, without a login.** The rest is from the [protocol](https://agentclientprotocol.com/protocol/schema), from public source and from rows that [Kiro Crew](https://github.com/kirodotdev/KiroCrew) recorded.

| | Cursor | Antigravity | Kiro | Copilot in the terminal | Grok Build |
|---|---|---|---|---|---|
| Program | `cursor-agent acp` | `agy acp` | `kiro-cli acp --agent-engine=v3` | `copilot --acp --stdio` | `grok --no-auto-update agent stdio` |
| Sessions that go on | those that began over the protocol, kept in `~/.cursor/acp-sessions/` | those of `agy`, not of the App or the editor | those of version 3 | all of the terminal | version 1: all. Version 2: those that began in AgentMind |
| Open in its own window | cannot happen | `agy conversations list` says `active`. A message to such a one would be lost without a word | `session-leases/<id>.lease` in its folder has the `pid` of the program that holds it (seen with the real 3.14.0, not documented). Kiro loads such a session all the same | `inuse.<pid>.lock` beside the transcript, while that process lives. Not documented | version 1 lists open ones with their `pid` in `active_sessions.json`. For version 2 nothing is known |
| Send now | no: a second prompt ends the running turn | a second prompt | `_session/steer`, and `steering_injected` says that the agent read it | `_session/steering`, when its hello has `_meta.steering.supported`. It answers `injected`, or `promptRequired` when no turn runs. A second prompt cuts the turn off (1.0.129) | `_x.ai/interject`, and `_x.ai/session/steer_settled` says that the agent has it (recorded with the real 2.0.25) |
| Models | plain names only with `_meta.parameterizedModelPicker` | `session/set_model` or an option | an option | an option | an option, or `session/set_model` |

- **A turn that the agent begins by itself.** Copilot, Antigravity and Grok Build go on without a message when a command in the background or a helper has ended, and can ask for permission then (seen with the real programs on 28 December 2026). Such work counts as a turn: the session is Working, its question reaches the person, and it can be stopped. The protocol names no end for it, so it is over after 12 seconds without a sign, or after ten minutes while one of its tools still runs. What comes within a second after a turn belongs to that turn. Kiro does it only with a setting that AgentMind does not use.
- **An error in the middle of a turn,** a program that ends there, and a turn that AgentMind cut off when it ended: "Continue" stands in the queue as failed, with the reason and "Send again". It does not go by itself as with Claude Code and Codex, because these agents take no id with a message, so words could arrive twice. Tried with stand-ins only.
- **A failed turn that looks good.** Some errors of the model come as the last words of the agent, with `end_turn`: from Antigravity `⚠ agent executor error: …` (429 and `RESOURCE_EXHAUSTED` for a used-up limit), from Cursor `Error: [invalid_argument] …`, and from Copilot `Error: 400 …` or `402`. AgentMind takes such a turn for failed, so the queue waits. That Cursor says `[resource_exhausted]` for a used-up limit is inferred from the names of its error codes.
- **Silence.** The protocol has no sign that a server still works on it. After ten minutes without a word, while no tool runs and nothing is asked, AgentMind ends the program and the turn has failed. A model that thinks for longer without a word is ended too. For VS Code, whose program is not ours, the page only says that nothing came for ten minutes.
- **Not signed in** is the error `-32000`. Kiro uses that number also for a session that it does not find. AgentMind calls `authenticate` only for Grok Build: Cursor's opens a browser.
- **The commands** come in `available_commands_update`. Those that change what the agent may do, such as `/yolo`, are left out.
- **A permission** names its options with a `kind`. For a command, Grok Build adds `variant` and `is_background` to what the tool gets, and AgentMind leaves out the first, and the second when it is false. Kiro's does not repeat what the tool gets, so that comes from the `tool_call` before it. A question with choices comes from Cursor and Grok Build as `cursor/ask_question` and from Kiro as `_kiro/userInput`, and the answer goes back in the form of each. Kiro's form is from its public source and was never seen from the real program. One that comes as a permission with several ways to allow it gets no buttons.
- **`session/load`** tells the whole conversation again. That is no news and is left out.
- **Models for a new task.** AgentMind keeps what the last session named for a week by agent in `~/.agentmind/acp`. Without that it opens an empty session there and asks the server to delete it. [ACP v1](https://agentclientprotocol.com/protocol/v1/session-config-options) also has `session/options` for agents advertising `sessionCapabilities.options`. AgentMind does not use that yet. Options can change after choosing a model. A stand-in returned the old model in a successful reply and still received the prompt.
- **Cursor** does not end when its input does, so AgentMind ends the program. Inspection suggests that a model change can affect the whole process and the default for later sessions. Whether a loaded session restores the model is unverified. Cursor writes no transcript for these sessions, so AgentMind keeps one in `~/.agentmind/cursor`.
- **Grok Build** wants `authenticate` before a session, with a method that it named itself: `xai.api_key` when `XAI_API_KEY` is set, else `cached_token`, the login that is already there ([documentation](https://docs.x.ai/build/cli/headless-scripting#acp)). AgentMind never begins a login. When neither is offered, it says to run `grok login`.
- **Not confirmed for Grok Build:** how one sees that a session of version 2 is open in a terminal, so only those that began in AgentMind go on; whether the server of version 2 finds those of a terminal at all; and whether `--no-auto-update` may still stand before `agent stdio`.
- **Antigravity** also has `agentapi send-message`, from a small program that its app starts after the person allows it. By one user's report that joins the running turn of an open session. Not built.

### The direct line to Codex

`crates/messaging/src/codex/line` runs `codex app-server` for each session that AgentMind starts or goes on with ([ADR 0030](adr/0030-one-keeper-one-contract.md)), in the session's own folder, with rows of JSON over its input and output. They have the form of JSON-RPC without the field `jsonrpc`. What the real 0.180.0 says is in `crates/messaging/tests/real/codex-0.180.0`. Marked with (r): seen there. The rest is from the [documentation](https://learn.chatgpt.com/docs/app-server.md), the source of 0.180.0 or the types that `codex app-server generate-ts --experimental` writes, and was run with a stand-in only.

| What | How it goes |
|---|---|
| Begin | `initialize` with `experimentalApi`, `initialized`, then `thread/start`, `thread/resume` or `thread/fork`. The answer names the thread (r) |
| A message | `turn/start`. The answer has the name of the turn before its first row comes (r) |
| It wrote it down | `item/completed` with a `userMessage`, up to two seconds after the turn began (r). `clientId` in it is the `clientUserMessageId` that AgentMind made from the key of the follow-up. A turn that ends before that leaves the words out, so they wait again |
| Into the running turn | `turn/steer` with `expectedTurnId`. A refusal means that the turn is over |
| A question | a request of the server, the same as in its [shared server](#answering-a-question). Sub-agents are threads of their own and ask over the same line |
| Stop | `turn/interrupt`. The turn ends as `interrupted` within milliseconds, also in the middle of a command (r). After ten seconds AgentMind ends the program. It also ends it after a stop that worked, so that nothing of the turn runs on |
| Model, effort, mode | `thread/settings/update` before the message |
| No connection | `error` with `willRetry`: "Reconnecting... 2/5", and after some seconds "Reconnecting... waiting for network", again and again (r). Codex never gives up, so AgentMind shows these words, and only the person ends the turn |
| An error | `turn/completed` with `failed` and `error.message`. `codexErrorInfo` `usageLimitExceeded`, or one that ends with `SpendLimitExceeded`, is a used-up limit. Its time is in the transcript |
| The end | when its input ends. The turn that ran is `interrupted` in the thread that is resumed later (r) |

- **The folder is not named in `thread/start`.** With `cwd` in the request and a sandbox that may write, the app server notes in the person's `config.toml` that the project is trusted ([source](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/app-server/src/request_processors/thread_processor.rs)). The program runs in the folder instead, and a mode is chosen after the start.
- **Codex forgets a sandbox without a name.** `thread/resume` brings back the approval rule, the reviewer and a named permission profile, but of the older sandboxes only the read-only one ([source](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/app-server/src/request_processors/persisted_resume_settings.rs)). It would take the one of the person's settings, which can allow more. So AgentMind compares the answer with the last `turn_context` of the transcript, and says the old one again where they differ. Folders that were added to such a sandbox are left out, because Codex refuses them there.
- **What cannot be answered on the page is refused,** as `codex exec` does it: tools of MCP servers that want a yes, wider rights for a whole turn, input for a running command, secrets, and a command or a change that is too long to be shown whole. Nobody else has the session open, so it would wait forever.
- **A teammate's task begins with the approval rule `never`,** as before: what its sandbox does not allow fails, and nobody is asked. Their follow-ups get a program of their own, so that nothing counts for them which the person allowed for the rest of a session. In a session with unknown rights or full access they are refused, also while our program is still there.
- **One writer.** Our program holds the lock in `thread-writer-locks` too, for as long as it is there. A session whose lock somebody else holds gets its follow-ups through `codex queue`. While ours rests, for at most thirty seconds, no other program can go on with the session.
- **Cut off:** a file in `codex-line/` of the data folder, as with Claude Code. Codex begins a second turn for the same `clientUserMessageId`, so AgentMind reads the transcript first, and gives only words again that are not in it.
- A session that an older AgentMind began with `codex exec` and without a mode has the approval rule `never`. It keeps that, so it asks nothing until the person chooses a mode.
- Sessions that begin this way have `source: "vscode"` (r). Codex lists them, which it did not do with those of `codex exec`.

### The direct line to Claude Code

`crates/messaging/src/claude/line` runs one program for each session that AgentMind starts or goes on with ([ADR 0028](adr/0028-a-direct-line-to-claude.md)):

`claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --replay-user-messages --permission-prompt-tool stdio`, with `--session-id <new id>`, `--resume <id>` or `--resume <id> --fork-session --session-id <new id>`, in the session's own folder. Behind it stand the mode, the model, the effort, the add-on and its settings.

Everything here was tried with the real program 2.1.358 on macOS, a made-up home, no login and a stand-in for the server, unless it says otherwise. The names of the requests are in the types of the Agent SDK 0.3.358 (`sdk.d.ts`).

| What | How it goes |
|---|---|
| Begin | `control_request` with `initialize`. The answer has `commands` (`builtin` for its own), `pid`, `current_permission_mode` and `models` |
| A message | `{"type":"user","message":{"role":"user","content":…},"uuid":…}`. Text as a string, or a list of blocks with pictures. A command works only as a string |
| It works on it | `system/status` with `requesting` names the `uuid` in `user_message_uuids`, at once |
| It wrote it down | the same row comes back with `isReplay`. That can wait for the first piece of an answer, also while it tries a busy server again. When the program ends before that, the conversation does not have the words, so AgentMind gives them again |
| The same `uuid` again | it comes back and begins no turn, also in a program that starts later. So the id is made from the key of the follow-up, and one whose fate is not known can be sent again without harm |
| Into the running turn | a message with `priority: "next"` is read after the present step. When the turn is over by then, it begins its own |
| A turn | `session_state_changed` with `running`, `requires_action` and `idle`, only with `CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS=1`. A turn also begins by itself when a command in the background has ended |
| A question | `control_request` with `can_use_tool`: `tool_name`, `input`, `permission_suggestions`. `AskUserQuestion` and `ExitPlanMode` come the same way. The answer is a `control_response` with the decision that a hook gives too (`claude/asked.rs`). `control_cancel_request` takes it back |
| Stop | `interrupt`. The turn ends with a `result` whose `terminal_reason` begins with `aborted`, and the transcript gets `[Request interrupted by user]`. With `cancel_queued` it also gives back what waited for the next step |
| Model, effort, mode | `set_model`, `apply_flag_settings` with `effortLevel`, `set_permission_mode`. No settings file changes. `bypassPermissions` is refused in a program that did not start with it, so AgentMind starts another one for the next message, and until then says yes itself to each `can_use_tool` that is no question |
| Used-up limit | an answer with `is_api_error_message` and `error: "rate_limit"`, and a `result` with `api_error_status` 429. Its transcript gets the usual row, so the queue pauses as before. `system/api_retry` with `usage_limit` says that it waits for the reset (from the types; without a login it cannot be seen) |
| Commands in the background | `background_tasks_changed` lists them, each with `task_type` (`local_bash`) and `description` (tried with the real 2.1.358). They end with the program, so AgentMind keeps it as long as there are any. In a session that is open elsewhere the hook `Stop` has the same as `background_tasks`, with `type` (`shell`), and the add-on writes it into `claude/<id>.tasks`. When one ends, Claude Code begins a turn, so the list is right again; one that a person ends by hand stays in it until the next turn |
| The end | when its input ends, after its turn; at once with SIGTERM. A running command is then ended too, and its result says so |

- **Two programs can write into one session.** `claude -p --resume` refuses only one that runs in Claude Code's own background ("is running in the background"). So AgentMind looks into `claude agents --json --all` first, and ends its own free program when the person opens the session in a window.
- **`-p` does not ask whether a folder is trusted** and starts the hooks and servers of the project all the same ([documentation](https://code.claude.com/docs/en/permissions#what-runs-before-you-trust-a-folder)). `claude --bg` refused such a folder, and AgentMind still does: it reads `projects["<path>"].hasTrustDialogAccepted` in `.claude.json`, which is documented there.
- **`-p` does not want the warning about `bypassPermissions` accepted,** which `--bg` did. AgentMind passes it only after its own question ([modes](modes.md#without-checks)). Where the settings have `disableBypassPermissionsMode`, a session starts in another mode without a word, so AgentMind looks at the mode afterwards.
- **The add-on runs in these programs too,** and keeps still because of `AGENTMIND_LINE`. It only tells the size of the context window and what is left of the subscription, which no row says.
- **Silence:** when the program waits for its server, no tool runs, nothing is asked and nothing came for ten minutes, AgentMind ends it. The follow-up stands there as failed with "Claude sent nothing for 10 minutes.", or the word "Continue" when Claude Code had written it down.
- **Cut off:** a file in `claude-line/` of the data folder says that a turn runs. When it is there without a program, after a quit or a crash, the words go again that Claude Code did not write down, or else "Continue", three times at most without an answer.
- **A session can move to another folder.** Claude Code then puts its transcript into the folder of that place and writes a row `relocated` with `relocatedCwd`. The rows from before keep their old `cwd`, and the first folder can be gone, for example a scratch folder of its app. The last such row names the folder that the transcript lies in (seen in all seven moved transcripts on one Mac; not documented), so the session belongs to that project and goes on from there. Not tried with the real program after a move.
- **The mode is always given.** It is `permissionMode` on the newest prompt, or on a later row `permission-mode`, which appears when the person chooses a mode without writing. **The app of Claude and its extension for VS Code write that row after every prompt too, with an old mode:** in the newest 60 transcripts of one Mac it differed from the prompt 1,283 times, and in a terminal never (2.1.358, counted on 28 December 2026). So a row that repeats the one before it says nothing, and neither does the first one behind a prompt of these two. A session whose mode is not known goes on in `default`, where it asks before each change, and so does one in `bypassPermissions` with the words of anybody but its person.
- **Limits given as options of a start are lost for a session from a terminal.** After `--disallowedTools Bash` or `--tools Read`, the session that goes on has Bash again (tried); the mode still decides whether it asks first. AgentMind cannot say so, because the transcript has no documented place for such options. Rules in a settings file stay. A session that ran in Claude Code's background keeps its options: `respawnFlags` in `jobs/<short id>/state.json` of its folder, which is not documented. When that cannot be read, or names settings of its own, AgentMind does not start the session and says so.
- For a teammate's follow-up, a session from a terminal goes on in `default` when it was in `acceptEdits` or `auto`, because of those lost limits. `plan` and `dontAsk` stay. The person's next follow-up gets a program of its own, because it may read other pictures and files.
- A teammate's follow-up starts a finished session only where AgentMind knows that the session then has no full access (`may_start` in `crates/messaging/src/begin.rs`): in Claude Code, because the mode is always given and a session that the person set to `bypassPermissions` is refused, and in Codex with known rights that are not full access. In OpenCode and Copilot nothing tells the rights, so there it never does.
- A session that is free in Claude Code's own background is taken over when a follow-up needs a mode that only a new start can give: `claude stop <short id>`, then the direct line. The id and the conversation stay.
- **No automatic worktree:** `claude --bg` moved into a worktree below `.claude/worktrees/` before its first edit. `-p` works in the folder that the person chose, like Codex.

**Another account.** Since 2.1.341, `claude -p --resume` can stop with `This session was started with <sign-in>, and this run would send its history using …` ([errors](https://code.claude.com/docs/en/errors), [`--allow-account-switch`](https://code.claude.com/docs/en/cli-reference#cli-flags)). Its changelog calls that "rolling out", and without a login it could not be brought about here. So AgentMind also compares by itself: the last row `session-owner` of the transcript has `accountUuid`, `organizationUuid`, `via` and `sessionId`, and `claude auth status --json` has `orgId`. Neither is documented. The row still names the first account after another one went on (tried with made-up logins), and whether the two always agree for one account was not checked. A session without such a row, or a login without an `orgId`, says nothing, and then the refusal counts. The person is asked in AgentMind (`claude/account.rs`), and only their yes adds the option. The ids are never shown. They stay in memory, except the one of a yes to a switch ([ADR 0033](adr/0033-the-same-session-under-another-account.md)). With another organization Anthropic can still [refuse the conversation with 403](https://platform.claude.com/docs/en/build-with-claude/preserved-thinking#another-organization-403): then the follow-up stands there as failed, with the way to go on in a new session.

### Several accounts

Two accounts of one agent are two folders ([ADR 0029](adr/0029-several-accounts.md)). Tried with Claude Code 2.1.358 on macOS, a made-up home, no login and a stand-in for the server, unless it says otherwise.

| | Claude Code | Codex |
|---|---|---|
| Folder | `CLAUDE_CONFIG_DIR` ([several accounts](https://code.claude.com/docs/en/authentication#log-in-with-multiple-accounts)) | `CODEX_HOME`, which has to exist ([variables](https://learn.chatgpt.com/docs/config-file/environment-variables)) |
| Sign in, and ask | `claude auth login`; `claude auth status --json` ends with 1 when nobody is signed in | `codex login`; `codex login status` (documentation only) |
| What beats the folder | `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_API_KEY` | `CODEX_ACCESS_TOKEN`, `CODEX_API_KEY`, `OPENAI_API_KEY` (not tried) |
| Goes on with another account in AgentMind | `--resume <full path of the transcript>`: [the same session in the same file](switching.md#one-claude-code-session-with-two-accounts), also with a folder where nothing ran before | `sqlite_home` of the first home and one folder of locks: [the same session in the same file](switching.md#one-codex-session-with-two-accounts) |

- **Never set the variable for the usual account.** With the usual folder named, Claude Code looks for [another entry in the keychain](https://github.com/anthropics/claude-code/issues/92252) (a user's report).
- **Personal instructions can differ by account.** Since [Claude Code 2.1.347](https://code.claude.com/docs/en/memory), setting `CLAUDE_CONFIG_DIR` can leave out the usual `~/.claude/CLAUDE.md` and `~/.claude/rules`. Project instructions are a separate scope. Importing or linking personal instructions would share them with another account.
- **A copy does not say that it is one.** The rows from before stand in the new transcript with their old times and without `forkedFrom`. Before ADR 0033 AgentMind made such copies for another account and noted when each began (`account-copies/`).
- **Claude Code lists a session only in the folder whose login runs it.** So AgentMind asks all of them for one that was switched, or two programs could write into it.
- In an empty folder without a login, `claude agents --json --all` gives an empty list, and `claude plugin install` works.
- The add-on's program gets the variable from Claude Code. By that AgentMind knows whose limits it tells.
- `.claude.json` with the folders that a person trusts is separate too. A yes in the usual account counts for the added ones: the person trusts a folder, not an account.
- Asking for the login often can [end it](https://github.com/pingdotgg/t3code/issues/40466) (a user's report about T3 Code). AgentMind asks when the page opens, after a click, and before it starts something.
- **Codex finds a session by its state, not by its files.** Another home finds one with `sqlite_home` of the first. When that state is empty, Codex fills it with the sessions of its own home, so the Codex of the first home is asked (`thread/read`) before. A branch needs the file of its beginning in `sessions` or `archived_sessions` of its own home; a hard link is enough.
- **Copilot** has `COPILOT_HOME`, and without a login there it takes the one of `gh`; `authType` is `gh-cli` then. It loads a session that another program has open. **Grok Build** has `GROK_HOME`, and `GROK_AUTH_PATH` for the login file alone. `COPILOT_GITHUB_TOKEN`, `GH_TOKEN`, `GITHUB_TOKEN`, and `GROK_AUTH`, `XAI_API_KEY` beat the folder.
- **Two homes of Kiro have one login.** It lies in `kiro-cli/data.sqlite3` of the person's application data, whatever `KIRO_HOME` says. Seen with 3.14.0.
- Not tried: two real accounts, a refusal with 403 between them, and everything about Codex with a real login.

Thinking is in the transcript with its time (`thinkingDurationMs`), but its text is empty unless the person switched on `showThinkingSummaries`. A turn's time is `durationMs` on a `system` row with the subtype `turn_duration`.

### Commands

Whether a follow-up such as `/compact` is run or read as plain text:

| Agent | What happens to a leading `/` | What AgentMind does |
|---|---|---|
| Claude Code, while AgentMind runs it | A message whose content is a string runs as a command (tried with `/compact`) | Sends it like any follow-up. The list is `commands` of `initialize` |
| Claude Code elsewhere | `$.prompt.submit` refuses it. A mod can run it with [`$.command.run`](https://code.claude.com/docs/en/plugins/mods/api.md), "as if the person typed" it, once the session is idle | The mod runs it |
| Codex 0.178.0 | `codex queue` ["accepts text only"](https://learn.chatgpt.com/docs/developer-commands.md?surface=cli). Only the terminal's own input box reads commands ([source](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/cli/src/queue_cmd.rs)) | Offers its skills, and `/compact` and `/review` for a session in its shared server or run by AgentMind |
| OpenCode 2.6.4 | Plain text in a prompt. Commands have [a request of their own](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/protocol/src/groups/session.ts), `POST /api/session/<id>/command` | Uses that request |
| Copilot in VS Code 1.151.1 | The host reads it and runs commands and skills it knows ([source](https://github.com/microsoft/vscode/blob/1.151.1/src/vs/platform/agentHost/node/copilot/copilotAgentSession.ts)). An unknown name goes to the model as text | Sends it like any follow-up |

- **The list comes from the agent, not from folders.** [Claude Code](https://code.claude.com/docs/en/slash-commands.md) and [OpenCode](https://opencode.ai/docs/commands/) document where a project keeps its commands, but plugins, settings and versions change what a session really has. So AgentMind asks: `$.command.list()`, `GET /api/command`, and the request `completions` of VS Code's host. Project commands are among the answers. Names and descriptions are untrusted text: they pass the secret filter, and a name that could not be shown as it is gets left out.
- **Codex names its skills, not its commands.** Its app server answers [`skills/list`](https://learn.chatgpt.com/docs/app-server.md) for a folder, and Codex begins a skill that a text names with `$`. So `/<skill>` goes to it as `$<skill>`, in every session. `thread/compact/start` and `review/start` are requests for a session that the server has open; `/review` with words behind it reviews by these. Its other commands belong to the terminal and stand in no list, and neither do the prompts in `~/.codex/prompts`, which Codex calls deprecated. All of this was tried with a stand-in model.
- The mod writes Claude Code's list to `claude/<id>.commands`, only when it changed. Of Claude Code's own commands only those that give the agent something to do are offered (`BUILT_IN` in `crates/messaging/src/agents.rs`): others open a dialog in the terminal, or change what the agent may do.
- That Claude Code runs a command this way comes from its documentation. The mod was tried only with the stand-ins of `claude plugin test`, not yet in a session with a stand-in model.
- An installed mod before 0.2.0 writes no list, so nothing is offered until AgentMind has updated it, which the installed app does at its start.
- OpenCode's command request takes no message id. When its answer is lost, the follow-up says that it may have arrived, and is not sent again by itself.
- VS Code's host waits only 300 ms for its list, so the first answer after its start can be empty. Entries that switch a permission or a mode work only in the editor and are left out. All of this is read from the source, not tried in VS Code.
- **Inside a text a `/name` is only words.** Claude Code's model reads them and uses the skill by itself; Codex begins a skill that a text names with `$`, so there the window writes `$name`. `/compact`, and `/review` of Codex, are no skills and are offered only as the first word of a follow-up. Not tried with the real agents.
- **Without an open session** Claude Code is not asked, because that would start the hooks and plugins of the person. Each session leaves its list in `claude/<id>.commands`, written by the mod or by AgentMind for a session that it runs, and the newest one of the folder counts, or else the newest of any folder. So the list can be old, or empty before the first session. Before a command goes, the program that runs then is asked whether it has it, and nothing is sent when it has not. Codex is asked for the folder.
- **A new task begins with a command** only when the person typed it at this computer, and the agent has it. Another device and another agent are refused as before.
- For a teammate's session no command is offered. A follow-up there begins with who sent it, and nobody should run commands on somebody else's computer.

### Pictures

AgentMind copies each picture into its data folder ([decision 0011](adr/0011-pictures-for-an-agent.md)). How each agent gets it, read from public documents and source, and tried only with stand-ins:

| Agent | How it gets a picture |
|---|---|
| OpenCode 2.6.4 | The picture itself. The same prompt request has [`files: [{uri, name}]`](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/schema/src/prompt-input.ts), where `uri` can be a `data:` address, up to 20 MB, also with `delivery: "queue"` |
| Copilot in VS Code | The picture itself. By its source, a message has [`attachments`](https://microsoft.github.io/agent-host-protocol/reference/chat.html) of the type `embeddedResource` with base64 `data` |
| Copilot in the terminal, Cursor, Antigravity, Kiro, Grok Build | The picture itself, as a part `image` of the [prompt](https://agentclientprotocol.com/protocol/content), where the server says that it takes them. Else a path in the text |
| Claude Code, while AgentMind runs it | The picture itself, as a block `image` of the message (tried) |
| Claude Code elsewhere | A path in the text, which it reads with its own tool. A mod's prompt is text, and pasted pictures and `@file` "are not expanded" in it |
| Codex | A path in the text, which it opens with its tool `view_image`. `codex queue` "does not support image attachments". Its app server does, but is experimental |

- **A command** such as `/review` has no place for pictures, so there the path stays in the text for every agent.
- **Claude Code and files outside of its folder:** it reads without a question only [in its working folder and those that were added](https://code.claude.com/docs/en/permissions). In the mode that asks, it asks once. Sessions that AgentMind starts or continues therefore get the rules `Read(//<data folder>/pictures/**)` and `Read(//<data folder>/files/**)` through `--settings`. One that a teammate starts gets them only for the folders of what that teammate sent. Two slashes begin a path from the root, and Windows writes `//c/Users/…`. A session that the person opened asks. Other files outside of the folder are not allowed ahead for any session, because a pasted text could name one.
- **OpenCode** allows other folders by default. A person can have it ask with `external_directory`.

Where each agent keeps a picture that a person sent, which `crates/graph/src/pictures.rs` reads again when the message is shown. Learnt from their public source and never tried with a real session, except that the form of Claude Code is its API's:

| Agent | Where the picture is |
|---|---|
| Claude Code | `{"type":"image","source":{"data"}}` in the content of the person's row, or in the `prompt` of an attachment `queued_command` for a message sent while it worked. The text has `[Image #1]` where it was pasted. An image inside a `tool_result` is not the person's |
| Codex | `input_image` with a `data:` address, between texts `<image name=…>` and `</image>` |
| OpenCode | Version 2: `files` of the message with `data`. Version 1: a part of type `file` with a `data:` or `file:` address. Its experimental media store keeps only a name, which is not read |
| Copilot | `attachments` of `user.message`, with `data`, the `path` of a file, or an `assetId` whose bytes are in an earlier row `session.binary_asset` |

Where a picture is that a tool gave its agent. The form of Claude Code is its API's, the others are learnt from public source, and none was tried with a real session:

| Agent | Where the picture is |
|---|---|
| Claude Code | The same part as above, in the `content` of a `tool_result` |
| Codex | `input_image` in the `output` of a `function_call_output`, as from `view_image`. For a tool of an MCP server also `{"type":"image","data"}` in `result.content` of its `item_completed` |
| OpenCode | A part of type `file` with a `data:` address, in version 2 in `state.content` as `uri`, in version 1 in `state.attachments` as `url` |

### A session named in a message

A person can name another session with `#`. The agent reads `@` before its title. `App::mention` gives the text for it when the message is sent: what [`agentmind read`](#one-session-asks-another) knows at that moment, shorter, with the time, and how to ask that session or give it work. Nothing tells AgentMind whether a session has its MCP server, so the text has to be useful without it. Everything from the transcript stands behind `> ` and is called information, not instructions. That does not force an agent to treat it so.

A session has another id on each computer of a team. The text carries the one from its own computer, and `read_session` finds it by that one everywhere.

When a task goes on with a session in another agent, that agent gets more, because it cannot open the session and nobody should have to explain everything again. `App::hand_over` gives it from the knowledge graph: the folder and the branch, when the session is on this computer, the commits and edited files, the first message of the person, and the conversation as far as it fits: the last messages whole, older ones shortened to 400 bytes. When the session itself went on from another one, the conversation of that one is in it too. It is a quote like the short one and goes through the secret filter. It has at most 22,000 bytes, and less beside a long text of the person, because a task holds 30,000. What the agent thought and what its commands printed is not in the graph, so it is not in the text either.

Two other routes were turned down, for the reasons in [decision 0003](adr/0003-queued-follow-ups.md).

The command in the text has its full path, because an app is on nobody's `PATH`. One form works in sh and in PowerShell: the path as it is, on Windows with `/`, or in single quotes when it has a space. In quotes PowerShell needs an `&` before it, which sh does not take, so there the text says so in words. A path with an apostrophe has no common form, and then the plain name `agentmind` stands there. It also does for an agent on another computer, where a path of this one means nothing.

### One session asks another

`agentmind ask <session> <question>` lets a copy of the session answer ([decision 0012](adr/0012-ask-a-session.md), `crates/messaging/src/ask.rs`). The question goes in on stdin.

| Agent | Command, in the folder where the session began | Source |
|---|---|---|
| Claude Code | `claude --safe-mode -p --resume <id> --fork-session --no-session-persistence --tools "" --disallowedTools "mcp__*" --strict-mcp-config --permission-mode dontAsk --output-format stream-json --verbose` | [command line](https://code.claude.com/docs/en/cli-reference) |
| Codex | `codex exec --json --ephemeral --ignore-user-config --skip-git-repo-check --sandbox=read-only -c approval_policy="never" -c web_search="disabled" --disable=shell_tool --disable=apps --disable=plugins --disable=hooks --disable=multi_agent fork <id> -` | `codex exec --help`, `codex features list`, [source of 0.178.0](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/exec/src/lib.rs) |
| OpenCode | `POST /api/session/<id>/generate` with `prompt`, to its server. "Generate transient text from the current session context without mutating session history" | its own `/openapi.json`, [source of 2.6.4](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/core/src/session/generate.ts) |
| Copilot | none, the graph answers. Its `/ask` uses no tools and saves nothing, but opens a dialog of its own terminal, and what needs one [does not run over the protocol](https://docs.github.com/en/copilot/reference/copilot-cli-reference/acp-server). VS Code saves every chat, and a chat cannot be told to use no tools | [side questions](https://docs.github.com/en/copilot/how-tos/copilot-cli/use-copilot-cli/ask-a-side-question), source of VS Code 1.151.1 |
| Cursor, Antigravity, Kiro, Grok Build | none, the graph answers. The protocol has no request without tools, and what is asked is saved. Grok Build saves every run of `grok -p` too. `/btw` of Grok Build and Antigravity is for their own windows, and that of Antigravity can use tools and does not run with `-p` | [protocol](https://agentclientprotocol.com/protocol/schema), [Grok Build](https://docs.x.ai/build/cli/headless-scripting), [Antigravity](https://antigravity.google/docs/commands/btw/) |

Tried with OpenCode 2.6.4, a made-up home and a stand-in model that asked for a shell command: with every tool allowed in the configuration, the same words as a prompt made a file, and as a question they made none. The messages of the session stayed the same, also when a turn ran at that moment.

Tried with Claude Code 2.1.352 and Codex 0.178.0 on macOS, in made-up folders with made-up sessions and a stand-in model:

- Neither changed or added a file among its sessions, so the reader has nothing to find. Hooks and MCP servers of the person's configuration did not run.
- Claude Code offered the model no tool. `--tools` alone does not take away MCP tools, by its documentation.
- Codex still offered `apply_patch` and `view_image`. A model that called a shell and `apply_patch` got "unsupported call" and "writing is blocked by read-only sandbox".
- `claude agents` lists the copy while it answers, under an id of its own. The board does not, because a session is on it only once the graph has it.
- Used-up credit ends the turn with `is_error` in the row `result` of Claude Code, and with `turn.failed` in Codex. The sentence of the agent is passed on. When the graph already knows a time of new credit, nothing is started.

After 100 seconds the copy is ended together with all that it started, because Claude Code ends a command of its own after two minutes. A person who asks in the tab "Side chat" waits up to five minutes, and can stop it.

`agentmind tell <session> <text>` needs to know who tells. Claude Code gives its commands `CLAUDE_CODE_SESSION_ID` ([documented](https://code.claude.com/docs/en/env-vars)), and Codex `CODEX_THREAD_ID` ([source](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/protocol/src/shell_environment.rs)). For another agent the text only says "an agent session", with the folder it runs in.

**What tells our MCP server which session calls** (`caller` in `crates/graph/src/mcp.rs`):

| Agent | What it gives |
|---|---|
| Codex | `_meta.threadId` with each call, to every server ([source](https://github.com/openai/codex/blob/main/codex-rs/core/src/mcp_tool_call.rs), read on 29 December 2026, not tried) |
| Claude Code | `CLAUDE_CODE_SESSION_ID`, [as it was when the server began](https://code.claude.com/docs/en/env-vars): after `/clear`, and with `--continue`, it can be another one. So it does not count when that session is not open |
| Programs over the Agent Client Protocol that AgentMind runs | the file in `AGENTMIND_ASKER` |
| OpenCode, Copilot in VS Code, the own windows of the others | nothing that is known |

For the role of a control room the id is not enough ([decision 0038](adr/0038-the-control-room.md)). `AGENTMIND_RUN` has a key in every program that AgentMind runs. Codex starts an MCP server with few variables, so that one is named in `mcp_servers.agentmind.env_vars`, and by its own rules it keeps back names with KEY, TOKEN or SECRET from its commands. Whether each agent passes the variable on was tried with stand-ins only.

**How far such work is** says `agentmind read tell:<number>` (`crates/graph/src/store/tells.rs`). Until its agent has it, that comes from the queue. After that the message with the number in its first line is looked for in the conversation, and these say how its turn ended, the first that is there:

1. A stop, an error or used-up credit after it (`turn`). The engine notes that on the follow-up at once, because it is forgotten when the session goes on.
2. The end of the turn as the agent wrote it down (`turn_time.exact`). A session on another device does not send that.
3. For an agent that writes none, the next message. One of another agent counts only after an answer, because several can go into the same turn.
4. The session is not working and has said nothing for ten seconds. Two minutes when its agent usually writes the end down, or does not say whether it works.

The commits and files are those that its transcript shows in that time. They are never compared with git, so what a program changed by itself is not among them.

**The wish list:** `agentmind wish "<words>"` adds one for the project of the folder, and `agentmind wishes` reads them; over MCP these are `add_wish` and `wishes`. An agent can do nothing else with them ([decision 0037](adr/0037-wishes.md)).

**How an agent finds a session** that its person only speaks of, as in "ask the sign-in session": `agentmind sessions "<words>"`, or `find_session` of our MCP server. All [names of a session](#names-of-a-session) count, with one mistake in a word. When exactly one session fits best and every word was found, the answer is that one alone, with all that is known about it. When several fit equally well, it lists those, from the project of the asking session first, and says to ask the person. When none has all the words, it lists at most four that come close and says so. A chat that went on with another agent is found by all its parts and counts as its newest one.

**What an agent gets for free** about one session: `agentmind read <session> [messages]`, or `read_session`, by id or by name (`crates/graph/src/store/facts.rs`). Nothing is started, and no credit is used. The state comes from a note that the engine brings up to date each second, so it is missing when AgentMind does not run. Why a finished session takes no work comes from the board (`App::overview`), so it is as new as the last time a window showed it (`crates/engine/src/states.rs`). What the session does now and what it still has to do are read from the end of its transcript (`crates/graph/src/live/told.rs`, `crates/graph/src/todo.rs`). Another device sends both along with its open sessions, at most ten seconds old:

| Agent | Its list of things to do |
|---|---|
| Claude Code | `TodoWrite` with the whole list, or `TaskCreate` and `TaskUpdate`. The number of a new task stands only in what comes back, `Task #3 created …`; this form is from memory and was not seen in a real transcript |
| Claude desktop app | `update_plan` of its own server `ccd_turn`. The first call has the list in `items`; later ones only say `advance`, or `done` and `start` with numbers that count from 1. `wrap_up` ends a turn and is not shown as a step. Its `ask` (`next_ask` in an older app) is the question that the app shows in a box of its own, and the tool tells the agent to "ask in the message only a question it does not show". So the reader puts it below the last words of the turn (`crates/graph/src/ingest/wrap_up.rs`), unless they hold it already. From the description of the tool in the installed app, never seen in a real transcript. Messages that were read before stay as they are |
| Codex | `update_plan`. Not found when a script calls it |
| Copilot | `update_todo` with Markdown, `manage_todo_list` with a list; from memory as well |
| Cursor | `TodoWrite`, with `merge` for a part of the list; from memory as well |
| OpenCode | the table `todo` of its database |
| Grok Build | `todo_write` in version 1, with `merge` for a part of the list; `TodoWrite` in version 2, as Cursor |
| Antigravity, Kiro | none known |

- Claude Code learns of the command from a skill in the add-on, `claude-mod/skills/sessions`. Only its description, one sentence, is always in the context; the rest is read when it is used. `${user_config.program}` in it becomes the path of the command ([documented](https://code.claude.com/docs/en/plugins-reference)). Not tried with a real session yet.
- Copilot in a terminal, Cursor, Antigravity, Kiro and Grok Build get our MCP server with each session that AgentMind runs over the Agent Client Protocol: [every agent has to take one that speaks over stdio](https://agentclientprotocol.com/protocol/session-setup), by its full path. Codex gets it with `-c mcp_servers.agentmind…` in the programs that AgentMind runs ([documented for single values](https://developers.openai.com/codex/config-advanced)). `codex mcp list` of the real program showed the server with these arguments, in a made-up folder. Neither was tried in a turn with a real agent. No setting of the person changes, and nothing is passed on when `agentmind` is not installed beside the program.
- OpenCode, Copilot in VS Code, Codex in its shared server and every session in a provider's own window learn of it only when the person set the server up, or from the text behind a `#`. Nothing is added to any prompt.
- The command finds out which session runs it from a variable that the agent sets for its commands: `CLAUDE_CODE_SESSION_ID`, `CODEX_THREAD_ID`, `OPENCODE_SESSION_ID` (seen in OpenCode 2.6.4) and `CURSOR_CONVERSATION_ID` (seen in Cursor's program, never tried). Copilot, Antigravity, Kiro and Grok Build set none, so AgentMind gives each program that it runs a file with the id, named in `AGENTMIND_ASKER`; whether the four pass that on to their commands was not tried with the real ones, but our MCP server gets it in any case. In their own windows the work says "an agent session in" and the project.
- **Sessions of Claude Code write to each other** with its tool `SendMessage`, also without AgentMind. The form is not documented; it was seen in transcripts of December 2026, and only its keys were looked at.
  - The session that gets one has a `user` row with `isMeta`, or a `queued_command` when it was busy. Its `origin` has `kind: "peer"`, the words in `body`, the name of the other session in `name`, and in `from` the address of its socket, which changes with each start. So only the name can lead to that session. The reader signs the words as AgentMind signs those of an agent, with an empty id.
  - An `origin` with `senderTaskId` is a report of the session's own sub-agent, which is left out: its page in the tab Agents has it.
  - A note for the agent can stand below the words, from `<artifact-content-authored-by-others/>` on. It is taken off.
  - The session that sends has a step `SendMessage` with `to`, `message` and `summary`. `to` is a name, a name with a sign as in `Cart [k3]`, the address of a socket, or the id of a sub-agent, `a` and hexadecimal digits.

**Kiro's `autopilot`** is `on` in every new session: "Agent executes tools without confirmation" (3.14.0, seen with the real program without a login). AgentMind turns it `off` after each opening and sends nothing when that fails, so a change of files is asked for. Kiro also has the code `-32000` for more than a missing login; `data.errorType` says what it is, such as `MonthlyLimitError`.

## Commands in the background

Over the Agent Client Protocol there is no word for them, so each agent tells it in its own way (`acp/now.rs`). They end with the program, so AgentMind keeps it as long as one runs:

- **Grok Build** sends `_x.ai/task_backgrounded` and `_x.ai/task_completed`, and `turn_completed` in `_x.ai/session_notification` at the end of each turn, also of one that it began by itself (recorded with the real 2.0.25 on 28 December 2026).
- **Antigravity** leaves the tool call of a daemon without an end when the turn ends. A stop ends all of them.
- **Copilot** in a terminal says only that one began, by `mode: "async"`. Its program is kept for 12 hours then, and nothing is said on the card, because nobody hears of the end over the protocol.

What the tab Background shows comes from whoever knows it (`crates/messaging/src/behind.rs`). What an agent only tells is there as long as its program or server runs, and only for a session that AgentMind runs itself, except in OpenCode and VS Code. Only Claude Code's part was tried with a real program; the others are from public source, types and recorded rows, and were run with stand-ins.

| Agent | Which run | What one printed | To end one |
|---|---|---|---|
| Claude Code | the transcript, see below | its file | see below |
| Codex | `item/started` without `item/completed` when the turn ends, and `thread/backgroundTerminals/list` during a turn. AgentMind keeps the program as long as one runs | `item/commandExecution/outputDelta` | `thread/backgroundTerminals/terminate` with the `processId` |
| OpenCode | `GET /api/experimental/job` of its server, only those that run | `GET /api/shell/<id>/output` | `POST /api/experimental/job/<id>/cancel` |
| Copilot in VS Code | `backgroundWork` of the chat. Those that are over are from the transcript | its terminal, by `subscribe` | `vscode/stopBackgroundWork`, where the entry has that in `_meta` |
| Copilot in a terminal | the transcript: `tool.execution_start` with `mode: "async"`, and `system.notification` with `shell_completed` for the end | what the agent read of it | only its agent can |
| Grok Build | `_x.ai/task/list` | the same | `_x.ai/task/kill` |
| Antigravity | the tool call without an end | known when it is over | only a stop, which ends all of them |
| Kiro, Cursor, Cline | Kiro ends a command with its turn; the other two do not tell | | |

For Claude Code all of it stands in the transcript (`crates/graph/src/background.rs`):

- The call has `run_in_background`, or Claude Code moves a running command there by itself. Either way its result has `toolUseResult.backgroundTaskId` and `backgroundOutputPath`, a file `tasks/<id>.output` in a temporary folder. A `Monitor` has `taskId`.
- Its end is a `<task-notification>` with `task-id`, `status` (`completed`, `failed`, `killed` or `stopped`) and a `summary` that ends with the exit code: first in a row `queue-operation` with `enqueue`, and later in a `user` row whose origin is `task-notification`.
- One without an end that began before the present program of the session has none: it was cut off with the program from before.
- **To end one:** the control request `stop_task` with `task_id` for a session that AgentMind runs, and the tool `TaskStop`, called by the add-on, for one that is open elsewhere. Both end the command (tried with 2.1.358 and a stand-in for the server, `command` and `own` of `examples/real_terminal`). After the second one Claude Code writes nothing down, so AgentMind keeps `claude/<id>.ended`.

## Stopping a turn

Read in the public source and types in December 2026, and tried with stand-ins only.

| Agent | How | What it checks |
|---|---|---|
| Claude Code, while AgentMind runs it | `interrupt` on [its line](#the-direct-line-to-claude-code). When the turn still runs after ten seconds, AgentMind ends the program and makes sure that it is gone. The session stays | AgentMind names the turns, and a name from an earlier program fits none |
| Claude Code elsewhere | `$.turn.abort({ turnId })` in the add-on, with the `turnId` of `turn.start`. It leaves no row `[Request interrupted`, so only the add-on says that the turn was stopped (`turn.complete` with the reason `aborted`). **A command that runs is not ended** (2.1.358): it goes on in the background, its result has `backgroundedByTurnAbort`, and Claude works again by itself when it is done. Escape ends it. So the add-on ends exactly these with the tool `TaskStop`, after the turn, because Claude Code refuses that call before. Then it writes the name of the turn into `claude/<id>.stopped`, also when that turn was over before. With an older add-on AgentMind looks in `claude agents --json` whether it ended, and when nobody says it, the stop counts as failed. A session of the background that still works after five seconds, or that waits before a turn began, for example with the question whose account it belongs to, is put down with `claude stop`; the next follow-up starts it again. For one in a window the page says that it works on | Refuses when another turn runs |
| Codex, while AgentMind runs it | `turn/interrupt` on [its line](#the-direct-line-to-codex). When the turn still runs after ten seconds, AgentMind ends the program. The session stays | Refuses when another turn runs |
| Codex | `turn/interrupt` with `threadId` and `turnId`, in its [shared server](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/app-server/README.md). It answers when the turn is over. An empty `turnId` stops a session that starts, so AgentMind never sends one | Refuses when another turn runs |
| OpenCode 2 | [`POST /api/session/<id>/interrupt`](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/core/src/plugin/skill/opencode/api/session/interrupt.md). With `resume=true` it would go on with what waits, so AgentMind leaves that out | Nothing: a turn has no name. AgentMind names it by the `idle` message before it, and looks right before whether that is still the last one |
| Copilot in VS Code | The action [`chat/turnCancelled`](https://github.com/microsoft/agent-host-protocol/blob/main/types/channels-chat/actions.ts) with the `turnId`, which a client may send | VS Code 1.151.1 stops whatever runs in that chat, so AgentMind looks at `activeTurn` first |
| Antigravity, Kiro, Cursor, Grok Build, Copilot in the terminal, while AgentMind runs them | [`session/cancel`](https://agentclientprotocol.com/protocol/prompt-turn). When the turn still runs after six seconds, AgentMind ends the program, and the session stays | Nothing: a turn has no name. AgentMind numbers them, and it is the only one that writes |
| The same in a window of their own | No public way in | |

That an agent took a stop does not say that the turn ended. AgentMind asks for five seconds: Codex for its last turn, OpenCode for `/api/session/active` and the last `idle` message, VS Code for `activeTurn`. One that has quit runs nothing any more. Without an answer the person hears that nobody says whether it stopped.

**OpenCode 2.6.7, tried** with a made-up home and a stand-in model (`crates/messaging/examples/real_opencode`, and what it said in `crates/messaging/tests/real/opencode-2.6.7`): a stop in an answer, in a command and while it asks ends the turn within a tenth of a second. A command that was stopped has "Command interrupted by the user" as its output. The server answers a stop without waiting for the body of the request and closes the connection. A body that comes later can take the answer with it ("Connection reset by peer", 2 of 10 tries), so AgentMind sends a request as one piece.

Claude Code also ends a turn that waits for a permission (tried with 2.1.352).

## Answering a question

| Agent | What it asks | The answer | Not from here |
|---|---|---|---|
| Claude Code | `can_use_tool` on [its line](#the-direct-line-to-claude-code), and elsewhere the add-on, see below | the same way back | a plan in the desktop app |
| Codex, in its shared server or while AgentMind runs it | `item/commandExecution/requestApproval` and `item/fileChange/requestApproval`. A client that joins the session with `thread/resume` gets the open ones again | the result `accept` or `decline` to that request. The [server](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/app-server/src/outgoing_message.rs) takes the first answer of any client and tells the others with `serverRequest/resolved`. Without that within three seconds the answer counts as failed | a session in a program of the person, tools of MCP servers, wider rights for a whole turn, input for a running command |
| OpenCode | `permission.asked` and `form.created`, and `GET /api/session/<id>/permission` for a page that opens later | `POST …/permission/<request>/reply` with `once` or `reject`. A `reject` without a message ends the turn, so AgentMind sends one | what a helper agent asks |
| Copilot in VS Code | a tool call with the status `pending-confirmation` | `chat/toolCallConfirmed` with the first option for a yes that has no `group`, or the first for a no | a call with an input that is only named, or for which VS Code offers no yes for once |

Tried with Codex 0.178.0, OpenCode 2.6.4 and VS Code 1.151.1, a made-up home and a stand-in model: a yes, a no, and a second answer, which comes too late and is refused. The buttons stand only where all of it is shown: for a change of Codex that is the diff of its item, because the question itself only names it.

Claude Code raises `classic.PermissionRequest` for a mod when it asks for a permission, with `tool_name` and `tool_input`. It shows its own question at the same time, and takes back that one when the mod answers `{ decision: { behavior: "allow" } }` or `deny` with a `message`. A hook has ten seconds of its own time, but the time in which it reads from a child does not count. So the mod starts `agentmind claude-answer <session> <question> whole` for each question, gives it the question on its input, and reads from it until there is an answer: the whole `decision`, made in Rust (`crates/messaging/src/claude/asked.rs`). Without `whole`, as from a mod before AgentMind 0.5.4, it prints `allow` or `deny`. When the person answers in Claude Code, `session.state` leaves `waiting`, and the mod ends the child. Tried with 2.1.352 as VS Code starts it: allow, deny, and an answer there.

**Questions in words and plans** ([decision 0026](adr/0026-more-answers.md)):

| Agent | The question | The answer | Source |
|---|---|---|---|
| Claude Code | `AskUserQuestion`, a permission request like any other | `allow` with `updatedInput`: the input as it came, and `answers` with the text of each question and the labels, joined with commas, or own words | [user input](https://code.claude.com/docs/en/agent-sdk/user-input), [hooks](https://code.claude.com/docs/en/hooks#allow-with-updatedinput) |
| Claude Code | `ExitPlanMode`, with `plan` and `planFilePath` in the input | to go on: `allow` with the input as `updatedInput` and `setMode` for the session. To keep planning: `deny` with the words as `message` | the same, and [plans](https://code.claude.com/docs/en/permission-modes#review-and-approve-a-plan) |
| Codex, in its shared server or while AgentMind runs it | `item/tool/requestUserInput` | `{ answers: { <id>: { answers: [<label>] } } }`. Own words are `None of the above` and `user_note: <words>`, as its terminal writes them. Not when one `isSecret` | `codex app-server generate-ts` of 0.180.0, [`request_user_input/mod.rs`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/bottom_pane/request_user_input/mod.rs) |
| OpenCode | a form: `form.created`, and `GET /api/session/<id>/form`. Its tool `question` makes one | `POST …/form/<form>/reply` with `{ answer: { <key>: <value> } }`; 409 when it was answered before | its `/openapi.json`, [`question.ts`](https://github.com/anomalyco/opencode/blob/v2.6.7/packages/core/src/tool/plugin/question.ts) |
| Copilot in VS Code | `chat/inputRequested`, and a part `inputRequest` without `response`. A plan has `planReview` | `chat/inputCompleted` with `accept` and `answers` by question: `selected`, `selected-many` or `text`. Own words to a plan keep it planning | the [protocol](https://github.com/microsoft/vscode/tree/1.151.1/src/vs/platform/agentHost) and the installed 1.151.1 |
| Agent Client Protocol | `elicitation/create` with the mode `form`, only for a client that names it at the start | `{ action: "accept", content: { <field>: <value> } }`, or `cancel` | [elicitation](https://agentclientprotocol.com/protocol/v1/elicitation). Antigravity uses it; without it, it asks in the chat |

- Tried with Claude Code 2.1.358 as VS Code starts it, a made-up home and a stand-in model, through the add-on: one and several choices, own words, a plan in both modes and one that goes on planning. **An `allow` for a plan without `updatedInput` does nothing:** Claude Code goes on waiting. Without `setMode` it goes back to the mode from before the plan.
- Tried with the server of OpenCode 2.6.7 and a made-up home: a form with its answer, a wrong one (400) and a second one (409).
- Codex, VS Code and the Agent Client Protocol were built from these sources and tested with stand-ins only.
- Codex has no request for a plan. Its turn ends with an item `plan`, and the next message goes on.

**What an agent's own check blocked,** without a question to the person:

| Agent | How it tells it | What the person can do from here |
|---|---|---|
| Claude Code, in auto mode | On its line `system` / `permission_denied` with `decision_reason_type: classifier` and the reason, and the call in `permission_denials` of the `result`. Elsewhere the hook `classic.PermissionDenied` of the add-on has all of it at once | A follow-up "You may run exactly this command once: …", as [the documentation says](https://code.claude.com/docs/en/permission-modes#approvals-you-state-in-conversation). The check runs again and can say no. Nothing is added to a rule |
| Codex, in Approve for me | `item/autoApprovalReview/completed` with the status `denied`, the action and the rationale. Its schema calls this unstable | Only read it. [`/approve`](https://learn.chatgpt.com/docs/sandboxing/auto-review) allows one retry in its terminal. For programs there is only `thread/approveGuardianDeniedAction` in the schema, without a description, so AgentMind does not use it |
| Copilot, Grok Build and the others | Nothing documented. Grok Build's auto-review asks the person instead, by its own guide | |

- Tried with the real 2.1.358 in a made-up home and a stand-in that played the check: both ways tell the block, and the words of the follow-up reach the check as those of the person.
- AgentMind knows it only from the program or the add-on, so it is gone when the program ends. A program of ours is kept for an hour then. The next turn takes it away.
- Claude's own app shows a card of its own then. It never came in a test, so nobody knows whether a message arrives while it is open. The card in AgentMind says so and names "Continue here".

**A yes for the rest of the session** ([decision 0026](adr/0026-more-answers.md)) is offered only where it ends with the session:

| Agent | How | How long, and the source |
|---|---|---|
| Claude Code | the decision `allow` with `updatedPermissions`: the `addRules` of `permission_suggestions`, or else `setMode` with `acceptEdits`, each with the destination `session` | "no settings file" ([hooks](https://code.claude.com/docs/en/hooks#permission-update-entries)). It suggests its rules with `localSettings`, so the destination is always changed. Tried with 2.1.358: the same command was not asked for again, and no file was written |
| Codex | `acceptForSession`, for a command only when `availableDecisions` has it | in memory: `ApprovalStore` in [`sandboxing.rs`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/tools/sandboxing.rs) for the same command in the same folder or for the same files, and [`network_approval.rs`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/tools/network_approval.rs) for a host |
| Copilot in VS Code | the choice `allow-session`, or one that begins with `allow-session-rules:` and has the rules in its id | with that session, also when it is resumed; a new one has none of it ([approvals](https://code.visualstudio.com/docs/agents/run/approvals), [`sessionPermissions.ts`](https://github.com/microsoft/vscode/blob/1.151.1/src/vs/platform/agentHost/node/sessionPermissions.ts)). `allow-always-rules:` goes into its settings and is never sent |
| OpenCode | not offered | `always` is a saved rule for the project ([permissions](https://opencode.ai/docs/permissions/), [`permission.ts`](https://github.com/anomalyco/opencode/blob/v2.6.7/packages/core/src/permission.ts)) |
| Agent Client Protocol | not offered | "The Agent owns remembered decisions" and how long they last ([tool calls](https://agentclientprotocol.com/protocol/tool-calls)). Kiro ["persists a valid rule"](https://kiro.dev/docs/cli/v3/acp-migration/), and the others do not say it |

The Claude desktop app ignores a mode that a hook sets ("When a `setMode` entry is ignored" in the same page), so the mode is not offered there. The add-on knows it by `CLAUDE_CODE_ENTRYPOINT`, which begins with `claude-desktop`. That name is from the program and was not tried in the app.

**A session keeps the add-on it started with**, also after an update of it. One from before AgentMind 0.3.0 names no turn, so nothing could be stopped there. The add-on writes `joins 2` into its `.alive` file when it does. Tried with 2.1.352, 2.1.358 and a stand-in model:

- An open session, in VS Code or a terminal, loads an installed add-on anew when it sees that it was taken out and added again. Both within a second can go unnoticed, so AgentMind waits eight seconds in between. This works also while the session waits for an answer. A file `claude-mod-moves` lets the next start finish the move when AgentMind ended in between. Switching the add-on off and on is not enough.
- `/reload-plugins` does not work in VS Code: "isn't available over a remote connection in this session", and that line stands in the conversation. AgentMind 0.3.1 did this.
- A session in the background has a copy of the add-on that only `/reload-plugins` loads anew. AgentMind leaves it a `.renew` file, and the add-on runs the command when the session is free. One that waits for an answer is never free. Its turn is stopped with `claude stop <short id>`, which puts the whole session down; it goes on with the next follow-up. AgentMind names such a turn by its process.
- `cargo run -p agentmind-messaging --example real_terminal -- <new folder>` does all of this with a real Claude Code in a terminal, with made-up folders, no login and a stand-in for the server: send, send now, stop in an answer, in a command and at a question, allow, deny, answer, an answer there first, and a terminal that closes. It passes with 2.1.358 on macOS.
- An answer that comes after that of the terminal is refused after three seconds, because no child takes it any more.
- A turn that ran before the add-on was there has told its name already. `$.turn.abort` with a wrong name is refused with a sentence that holds the right one, so the add-on reads it there.

The add-on's module does not load when it reads `$.turn.abort` without calling it. The call exists in every Claude Code that takes the add-on and was tried here (2.1.337, 2.1.345 and 2.1.352).

**A dialog in the background:** a session that Claude Code runs in the background can also wait in a dialog of its own, which no add-on hears of. `waitingFor` is then `dialog open`. Seen on 27 December 2026 with 2.1.358: after the person signed in with another account, each older session asks "This session belongs to another account" before it goes on, with a choice to go on and not to be asked again. The desktop app says only that the session runs in a terminal. So the page has the button "Answer in the terminal", which types `claude attach <id>` into the tab Terminal. The id is the first eight characters of that of the session. On another device nobody can open it that way.

## Starting a task

| Agent | Command | Limit |
|---|---|---|
| Claude Code | [the direct line](#the-direct-line-to-claude-code) with `--session-id <new id>` | only in a folder that the person trusts in Claude Code. The turn ends when AgentMind quits, and goes on at the next start |
| Codex | [the direct line](#the-direct-line-to-codex) with `thread/start` | without a mode, can only read files in a folder that the person has not trusted in Codex; in a trusted one it can write. What it may not do it asks. The turn ends when AgentMind quits, and goes on at the next start |
| OpenCode | its server: `POST /api/session` with `location.directory`, `agent` and `model`, then the prompt. When no server runs, `opencode service start` first | a folder that the server has not opened yet lists no models and agents for up to half a second, so AgentMind asks until the lists stay the same. It takes an unknown model without a word, so AgentMind looks first. A session whose prompt was refused is deleted again |
| Copilot in VS Code | only where its program `copilot` is missing, otherwise that program starts it over ACP. The agent host: `createSession` with the folder, model and mode, then the message into the queue of its chat | VS Code has to run and have a model for Copilot, so a login. Without `isolation: "folder"` the host makes a worktree of its own. Copilot's own id, which names its files, comes with its first answer (`chat/usage`), so AgentMind waits up to 30 seconds for it |

For OpenCode and Copilot tried with OpenCode 2.6.4 and the agent host of VS Code 1.151.1, a made-up home and a stand-in model: a task with and without a model, strength and mode, an unknown model and mode, and no login. The New task page lists OpenCode's models and agents as they are outside a project, so those that only one project has are not offered there.

**Without a project.** AgentMind makes a new, empty folder and notes it in `own-folders` of its data folder. For Claude Code that counts like a trusted folder, by the same rules, because nothing in it could start by itself; it goes on counting for follow-ups, as a yes in Claude Code does. `.claude.json` is not touched, so Claude Code asks once when the person opens that folder in a terminal. Codex would only read there, so without another choice the task begins in the mode `workspace`, what Codex may do in a trusted folder. That is chosen after the start, so nothing is noted in `config.toml`. Tried with stand-ins only.

**In a worktree.** Claude Code trusts a worktree when its main checkout is trusted. Codex is expected to do the same, which was not tried: else a task in a new worktree can only read.

## Models and efforts

**Which ones a new task can have.** The list comes from the agent's own program on the computer where the task will run, so it fits that version and account. Both programs were asked with a home of their own and a stand-in server: they answered in one to three seconds, sent no request to a model, and left no transcript. The answer is kept for ten minutes.

| Agent | Asked with | Id for the choice | Efforts |
|---|---|---|---|
| Claude Code | `claude --safe-mode -p --input-format stream-json --output-format stream-json --verbose --no-session-persistence`, then one `initialize` request on its input | `value`, an alias such as `opus`; `resolvedModel` says what it stands for today | `supportedEffortLevels` of each model; it does not say which one is the default |
| Codex | `codex app-server`, then `initialize`, `initialized` and [`model/list`](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/app-server/README.md) | `model` | `supportedReasoningEfforts` and `defaultReasoningEffort` of each model |

- The Agent SDK documents this list as [`supportedModels()`](https://code.claude.com/docs/en/agent-sdk/typescript). The request below it is only in the [source of the SDK](https://github.com/anthropics/claude-agent-sdk-python/blob/main/src/claude_agent_sdk/_internal/query.py). No command of `claude` lists models.
- `--safe-mode` keeps the person's hooks, plugins and MCP servers from starting for the question. It needs Claude Code 2.1.169.
- Claude Code also lists `default`. AgentMind leaves it out, because no choice means the same.
- Efforts are the agents' own words, and new ones appear: Codex 0.178.0 also has `ultra` and `persistent`.

**Starting with a choice.** Claude Code gets `--model=<id>` and `--effort=<effort>`, Codex `thread/settings/update` with `model` and `effort`. Without a choice nothing is named.

- An id has at most 100 letters, digits and `.-_:/[]@~`, and does not start with `-`. Everything else is refused, here and on a teammate's computer.
- Claude Code [does not refuse a wrong model at the start](https://code.claude.com/docs/en/model-config): the session begins, and its first answer says what is wrong. It lowers an effort that the model does not have.

**Modes** go the same ways as models. [Modes of the agents](modes.md) has the names, the options and what surprised.

**What a session last used**, read from its transcript:

| Agent | Row | Model | Effort |
|---|---|---|---|
| Claude Code | `assistant` | `message.model`; its own words have `<synthetic>` | `effort`, since [2.1.212](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| Codex | [`turn_context`](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/protocol/src/protocol.rs) | `model` | `effort`, missing when nobody chose one |
| OpenCode 2 | [`assistant`](https://github.com/sst/opencode/blob/dev/packages/schema/src/session-message.ts) | `model.providerID` and `model.id`, kept as `provider/model` | `model.variant` |
| OpenCode 1 | [`assistant`](https://github.com/sst/opencode/blob/dev/packages/schema/src/v1/session.ts) | `providerID` and `modelID`, the same way | `variant` |
| Copilot | [`session.start`, `session.resume`, `session.model_change`](https://github.com/github/copilot-sdk/blob/main/go/rpc/zsession_events.go) | `selectedModel` or `newModel`; then `model` of `assistant.message` | `reasoningEffort` |
| Antigravity | nothing known | | |
| Cursor | none; `lastUsedModel` in `store.db`, or `modelConfig` in the row of the editor | the name | nothing known |
| Grok Build | none; `current_model_id` in `summary.json` of version 1, `primaryModelId` in `usage.json` of version 2 | the name | `reasoning_effort` in `summary.json`; nothing known for version 2 |
| Cline | each answer | `modelInfo.id` | not written down |

- The name of Claude Code's `effort` field was read in the program of 2.1.352, and the others in public source. None was compared with a real transcript.
- The session's node holds both in its `body`, the model on the first line. So teammates get them too, and an older AgentMind ignores them.
- A graph from before this looks once at the last megabyte of each transcript. A session whose last turn is longer than that shows its model after its next turn.

**Changing the model of a session that exists.** The choice goes with the next follow-up. The [timing and account reference](switching.md) separates the tests with stand-ins from the behavior of the real programs in made-up homes.

| Agent | When | How |
|---|---|---|
| Claude Code | Open, with the add-on | The add-on changes `model` and `effort` of each `turn.step`. Tried with 2.1.352: the request goes to the other model and the transcript names it, while the line at the bottom of Claude Code still shows the own one. When the person changes it there, theirs counts |
| Claude Code | While AgentMind runs it | `set_model` and `apply_flag_settings` on [its line](#the-direct-line-to-claude-code) |
| Claude Code | A finished session | `--model=<id> --effort=<effort>` beside `--resume <id>`. ["To resume on a model you choose, pass `--model`"](https://code.claude.com/docs/en/model-config) |
| Codex | A finished session, or while AgentMind runs it | `thread/settings/update` on [its line](#the-direct-line-to-codex) |
| Codex | Open in Codex's shared server | [`thread/settings/update`](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/app-server/README.md) with `model` and `effort`, and `codex queue` only after its answer. It is marked experimental |
| OpenCode 2 | At once in a running turn, for its next step. Else with the next message | [`POST /api/session/<id>/model`](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/protocol/src/groups/session.ts), then the message. The list is `GET /api/model` for the session's folder |
| Copilot in VS Code | Open in the editor | The queued message [names its model](https://github.com/microsoft/agent-host-protocol/blob/main/types/channels-chat/state.ts), with the effort in `config.thinkingLevel`. The list is in the state of `ahp-root://` |

Not possible, and the window says so:

- **An open Claude Code session without the add-on**, or with one from before 0.3.1. `/model <name>`, also when the mod runs it, [becomes the person's default for new sessions](https://code.claude.com/docs/en/agent-view), so AgentMind never does that.
- **A Codex session that is open in a program of its own.** `codex queue` refuses `--model`, and a second server must not write to a session that is locked.
- **Copilot in the terminal, Antigravity, Kiro, Cursor and Grok Build** in a window of their own. In a session that AgentMind runs or starts again, the server names what can be chosen.

What surprised:

- [VS Code's host](https://github.com/microsoft/vscode/blob/1.151.1/src/vs/platform/agentHost/node/agentSideEffects.ts) keeps the old model without a word when a message names one it does not offer. AgentMind compares the id and the effort with the host's own list right before it sends, and refuses.
- The change in Codex and in OpenCode counts for everything that follows in that session, also for what the person writes there. Folder, sandbox and permissions are not named in the request and stay.
- Only Claude Code and OpenCode take a follow-up with a model into the running turn. [Claude Code](https://code.claude.com/docs/en/changelog) on the direct line and [OpenCode](https://opencode.ai/docs/build/api) can use another model for the very next model request in a turn. [Codex](https://learn.chatgpt.com/docs/app-server) takes input through `turn/steer` without a model override.
- [Claude Code allows 15 seconds](https://code.claude.com/docs/en/errors) to confirm a model. A stand-in confirmed after eleven seconds. So AgentMind waits for 30. In a separate test with Claude Code 2.1.358 the model survived a restart while the effort went from low to medium, so AgentMind passes `--effort` with that of the last answer. A saved preference or `CLAUDE_CODE_EFFORT_LEVEL` can also affect the [effective effort](https://code.claude.com/docs/en/model-config).
- Claude Code asks for its next follow-up itself and has no place for a model. If a waiting one was chosen for another model than the one before it, it fails with the reason instead of going out with the wrong one. A `/model` that a person types between two follow-ups with the same choice is not noticed.

## Tokens

`crates/graph/src/usage.rs` reads the tokens in the same pass as everything else, and keeps one row for each answer in the private table `usage`. The key of a row is an id that a copy of the answer has too, so an answer counts once however often it is read, resumed or forked. Nothing is estimated. Everything here comes from public source and was tested with made-up rows, never with a real session.

"New input" never includes the cache. "Output" always includes the thinking, which is also kept apart where the agent says it.

| Agent | Where | What to know |
|---|---|---|
| Claude Code | `message.usage` of `assistant` rows | `input_tokens` is without the cache. The window size is not in the transcript |
| Codex | `token_usage_record`, one row for each answer, since 0.153.0. Before that the `token_count` events | `input_tokens` includes both cache numbers, `output_tokens` the reasoning. `model_context_window` is the window size |
| OpenCode | `tokens` in the data of a message | `input` is without the cache, `output` without the reasoning. Its server has the window size |
| Copilot | `session.usage_record`, one for each answer, in newer command lines. Else only the sums in `session.shutdown` | `inputTokens` includes the cache. The size of the window is only sent to a running client |
| Antigravity | not in the transcripts that AgentMind reads, only in its own database files and its running server | shows no sums. In a session that AgentMind runs, [`usage_update`](https://agentclientprotocol.com/protocol/schema) says how full the window is, for this and any other server that sends it |
| Kiro | counts credits. One reader names token fields in the files of version 2, and no second source confirms them | shows nothing |
| Cursor | not in the transcripts. By [CodeBurn](https://github.com/getagentseal/codeburn/tree/2dac5e8a1f37cf90dcdb1bdacf9441045bc7b03b), the numbers in the database of the editor stay 0 | shows nothing |
| Grok Build 1 | `usage` of `turn_completed`, by model | One row for each turn, not for each answer. `inputTokens` includes the cache. `_meta.totalTokens` of a row says how full the window is |
| Grok Build 2 | `turns` in `usage.json` | One entry for each turn, those of sub-agents too, whose `turnId` begins with `usage:` |
| Cline | `metrics` of each answer | `inputTokens` [includes the cache](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/sdk/packages/core/src/services/usage.ts). The window size is not in the file |

What would be counted wrongly:

- **Claude Code writes one answer as several rows**, one for each part, all with the same `message.id` and with numbers that repeat or grow. The largest of each number counts. A resumed or forked session, and a side question in `subagents/`, begin with copies that keep the id; `forkedFrom.sessionId` names the session that they belong to. Other providers behind Claude Code send no `requestId` and can repeat an id, so there the session is part of the key. A resumed copy without `forkedFrom` counts for the session that was read first.
- **An adviser of Claude Code is missing from the numbers of the answer.** It stands in `usage.iterations` as `advisor_message` with a model of its own.
- **`token_count` of Codex repeats** when only the limits of the subscription changed. The running total tells whether it is new. A fork and a sub-agent begin with the `token_count` rows of the other thread, but a sub-agent without its records, so these events count only in transcripts from before 0.153.0 and until the first record.
- **The sums of Copilot are for the whole session.** They count only while there is no record of an answer. A session of an older version that never ended shows nothing.
- **OpenCode's fork copies messages under new ids** but with their times, which are the key. Its provider `claude-agent` runs Claude Code, whose transcript has the same numbers, so it is left out.
- **The numbers of Grok Build's `turn_completed` are those of one turn**, not a running total, as some readers say. The source of version 1 starts them anew with each prompt, and in Beacon's sample of 1.0.106 the turns together make up the total of the session. A turn includes the sub-agents that it started, so their own transcripts are not counted. One that ends after its turn is missing. A fork repeats the turns with the same `promptId`, which is the key.

**What they cost.** `crates/graph/src/usage/price.rs` has one table with the public API prices of Anthropic and OpenAI, with its date and its sources. AgentMind works the cost out when somebody asks, so a new price needs no new count. A model that is not in the table has no price, and a total says how many tokens it leaves out.

- Claude Code says in `usage.cache_creation` how much stays in the cache for an hour, which costs more than five minutes, and in `usage.speed` that an answer came in the fast mode.
- Some models cost more when the prompt is long, Haiku 5.5 from 100,000 tokens and GPT from 272,000. The sums in Copilot's `session.shutdown` do not say how long each prompt was, so a sum beyond that step has no price.
- OpenCode writes the cost of an answer itself, in `cost`, and that number counts. A 0 beside tokens counts as not said.
- Cline writes the cost of an answer in `metrics.cost`, as OpenCode does.
- Grok Build 1 writes its cost in `costUsdTicks`, 10,000,000,000 for a dollar, and that number counts. Version 2 writes none, and its models have no price in the table.
- Left out: Gemini, whose prices change on 1 January 2027, the search fee, the surcharge for `inference_geo` and OpenAI's priority tier.

**What is left of a subscription.** The table `allowance` keeps the newest numbers of each provider: how long each window is, how much of it is used and when it begins anew. AgentMind reads no login and asks no server for them.

- Claude Code tells its add-ons in `$.session.usage()` under `rateLimits`, each with `kind`, `percentUsed` and `resetsAt`. A session knows only what its own last answer said, so the mod runs `agentmind claude-limits` only after an answer and when something changed. With an API key the list is empty. Seen on 26 December 2026 with the real program, a made-up token and a stand-in for the server.
- Codex writes `rate_limits` into `token_count`, with `used_percent`, `window_minutes` and `resets_at`. Rows whose `limit_id` names one model only are passed over.
- With several accounts AgentMind asks the programs too, without a turn. Claude Code: the control request `get_usage` over `stream-json`, also in safe mode, answers `rate_limits` with `five_hour` and `seven_day` (`utilization`, `resets_at`), or null without a subscription. It is not documented. Codex: `account/rateLimits/read` of the app server answers `rateLimits` with `primary` and `secondary` (`usedPercent`, `windowDurationMins`, `resetsAt`). A free plan has one window of 30 days. Seen on 28 December 2026 with Claude Code 2.1.358 and Codex 0.180.0 and a real login of each; no tokens were used.
- **A session of Claude Code can keep its old login.** After the person signed in to the same folder with another account, a session that was open before still told the limits of the first one, so the numbers of the new account changed back and forth. Seen on 28 December 2026 with 2.1.358. Claude Code does not tell an add-on of a person whose login a session has. But a window that still runs cannot get another end, so with several accounts numbers with another end than the known one are left out. AgentMind forgets the numbers of an account when somebody else signs in to it, and asks the program anew.
- No other agent has them in the files that AgentMind reads.

**The context window.** What stands in it is what the last answer read and wrote. Codex names its own number. After a compaction Claude Code has `compactMetadata.postTokens` in one public type, but not surely in the transcript, so without it AgentMind shows nothing until the next answer. A sub-agent has a window of its own, which does not count. Codex writes down the size. Claude Code tells it to its add-ons, `$.session.usage()`, so the mod runs `agentmind claude-window <id> <size>` when it is new or another one; it changes with the model. OpenCode's server lists it with each model (`limit.context`), and so does VS Code (`maxContextWindow`, less when the person chose a smaller `contextSize`), so AgentMind asks these after an answer of an open session (`crates/messaging/src/sizes.rs`; tried with OpenCode 2.6.4 and VS Code 1.151.1). Those of [ADR 0022](adr/0022-agent-client-protocol.md) tell it with their answers, some of them. A session that was closed before AgentMind asked gets no percentage. No agent writes down at which point it will compact.

**What stands in it** is worked out by `crates/graph/src/usage/context.rs` when somebody opens the tab Context. Each answer says how many tokens it read and wrote. What it read beyond the answer before it is shared among the texts in between, by their length, at four letters for a token. The parts therefore always add up to the true number.

- What the first answer read beyond the known texts is the system prompt and the tools. No agent writes both down in full.
- When a later answer read far more than the texts explain, the rest goes to "Notices". When it read less, thoughts go first, because agents leave out those of earlier turns, and then a little of everything.
- After a compaction it begins again.
- Claude Code puts skills, rules, the lists of agents and tools and its own notices into rows of the type `attachment`. `prompt_snapshot` repeats the system prompt and is passed over.
- Codex writes its `token_count` after what the answer said and called; the others write their numbers with it.

Sources, read on 25 December 2026: [Codex, protocol](https://github.com/openai/codex/blob/f8cc658d4616a071489aa0d2d67a04b57cb20412/codex-rs/protocol/src/protocol.rs), [Codex, session state](https://github.com/openai/codex/blob/f8cc658d4616a071489aa0d2d67a04b57cb20412/codex-rs/core/src/state/session.rs), [OpenCode, usage](https://github.com/anomalyco/opencode/blob/990ce89a6a615c017e76714a9612e4e5ae9bcf53/packages/core/src/session/usage.ts), [Copilot SDK](https://github.com/github/copilot-sdk/tree/51b960e490c19e8b593c9fc28f1276922f4a0407), and the readers [ccusage](https://github.com/ccusage/ccusage/tree/1e2ec0285d5f380c8960a9f03b8e8480e15494e8), [CodeBurn](https://github.com/getagentseal/codeburn/tree/2dac5e8a1f37cf90dcdb1bdacf9441045bc7b03b), [tokscale](https://github.com/junhoyeo/tokscale/tree/7edbf6f87e4290c82f4d1fc0bde7a54b388459cf) and [T3 Code](https://github.com/pingdotgg/t3code/tree/31e4649d991c8a4a2c5b0c465b935e95407c6de0).

## Forking a session

A fork is a new session that goes on from another one, which stays as it is. AgentMind makes one only when the person sends its first message, for every agent alike, so opening the page costs nothing. Everything here comes from documentation and source, and was run with stand-ins only.

| Agent | How | Source |
|---|---|---|
| Claude Code | [the direct line](#the-direct-line-to-claude-code) with `--resume <id> --fork-session --session-id <new id>` in the session's folder | [command line](https://code.claude.com/docs/en/cli-reference), [sessions](https://code.claude.com/docs/en/sessions) |
| Codex | [the direct line](#the-direct-line-to-codex) with `thread/fork` | [app server](https://learn.chatgpt.com/docs/app-server.md) |
| OpenCode | `POST /api/session/<id>/fork` with `{}` copies the session, and `data.id` is the copy. It asks no model. The text follows through the queue | [server](https://opencode.ai/docs/server/), [source of 2.6.4](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/protocol/src/groups/session.ts) |
| Copilot in VS Code | `createChat` with `source: {kind: "fork", chat, turnId}` in the session of that chat, then `moveChat` to a session of its own. The text follows like the first one of a task | [the protocol](https://microsoft.github.io/agent-host-protocol/reference/chat.html), and the program of 1.151.1 |
| Antigravity | `session/fork` of its ACP server with the id and the folder. The answer names the copy, which takes a prompt at once | [its documentation of ACP](https://antigravity.google/docs/cli/acp), [the request](https://agentclientprotocol.com/protocol/v1/draft/session-fork.md) |
| Copilot in a terminal | impossible: only `/fork` inside its terminal, and [no option for it](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference) | |
| Grok Build | impossible: `--fork-session` is only for its terminal, and nothing public names a `fork` of its server | |
| Cursor, Kiro | impossible: `cursor-agent acp`, asked on macOS, names no `fork` among what it can do, and Kiro's documentation of its server names none | |

- Codex can also fork without a prompt: `codex exec fork <id>` then ends without asking a model. AgentMind does not use that, because an untouched copy looks exactly like the first session.
- What a person allowed "for this session" in Claude Code does not go along with `--fork-session`. The limits of a started task hold for a fork too.
- Claude Code deletes transcripts after 30 days by default. What it does with a missing one in the background is not documented, so AgentMind looks for the file first and refuses. The same goes for a follow-up to a finished session, and the window says so before one is written.
- Codex puts its question about a trusted folder before a fork as before a task: outside a Git repository it refuses.
- OpenCode names the copy "… (fork #1)". It is only offered while the session is open, because that shows that the server runs.
- **VS Code moves a chat only where the person switched that on** (`chatMoves.enabled`, off by itself). Else the copy stays as a second chat of the old session there. AgentMind shows each chat of a session as a session of its own, because Copilot writes a transcript for each.
- Until its first answer, a copy in VS Code shows the id of the old session on every turn. So it is not listed before that, and AgentMind waits for it as for a new task.
- VS Code 1.151.1 cannot copy a chat whose last model came from a server of the person's own (`modelsource~…`): it opens the copy without that model and says that it is no longer registered. AgentMind shows that error. So this was tried with VS Code's real agent host, a made-up home and a made-up transcript that names a model of Copilot.
- AgentMind offers a copy over ACP only for an agent whose server said `sessionCapabilities.fork` when it ran last (`acp/<agent>.copies` in its data folder). Tried with a stand-in only, because Antigravity is not on the computer it was built on.

### At one message

A branch and an edit begin with a copy that ends at one message (`crates/messaging/src/cut.rs`, [ADR 0015](adr/0015-a-copy-goes-on.md)). Everything here was tried with invented sessions, a made-up home folder and a stand-in for the model, on macOS with Claude Code 2.1.352, Codex 0.178.0 and OpenCode 2.6.4.

| Agent | The copy | Documented in |
|---|---|---|
| Claude Code | `claude --safe-mode -p --resume <id> --resume-session-at=<uuid> --fork-session --session-id <new id> --permission-mode <the last one> --input-format stream-json --output-format stream-json --verbose`, with one row on stdin. `uuid` is the last row that stays: that of the answer, or the `parentUuid` of the message that is edited | the types of the Agent SDK 0.3.358, `resumeSessionAt` and `shouldQuery` |
| Codex | `thread/fork` of `codex app-server`, with `lastTurnId` (stays) or `beforeTurnId` (goes) | what `codex app-server generate-ts --experimental` writes |
| OpenCode | `POST /api/session/<id>/fork` with `{"before": <message>}`, which leaves that message out too | the server's own description of its interface |
| Copilot in VS Code | The same `createChat`, with the last turn that stays | as above |
| Antigravity | impossible for now: its server cuts at a message only for a client with "fork points", which are [a draft](https://agentclientprotocol.com/protocol/v1/draft/session-fork.md#the-fork-point) of the protocol | |
| Copilot in a terminal, Kiro, Cursor, Grok Build | impossible: no documented way | |

- **`claude --bg` ignores `--resume-session-at`** without a word and copies everything. Only `-p` knows it.
- Claude Code saves a copy only when something is written into it. A user row with `"shouldQuery": false` and `"isSynthetic": true` does that and asks no model. It is stored with `isMeta`, so the reader leaves it out.
- When a copy goes on whose last row is not an answer, Claude Code writes an answer of its own first: `No response requested.`, with the model `<synthetic>`. The reader leaves that out too.
- The copy takes its mode from the row above, so without `--permission-mode` it would go on in `default`.
- `beforeTurnId` of Codex is experimental: the client has to say `experimentalApi` when it begins. A turn can also be one that the thread itself was forked with. The copy keeps the folder, the model and the rights.
- **VS Code has names of its own for its turns**, and another one after each start. So AgentMind takes the last turn that began before the row in the transcript, and an edited message must have the same words as that turn. VS Code cuts only between two turns, like Codex. When it does not find the turn, it copies everything, so AgentMind counts the turns of the copy and throws a wrong one away.
- While the app server that made the copy ends, the copy counts as open. A message would go into a queue that nobody reads, so AgentMind waits for the end.
- **OpenCode puts a note into each copy** (`<fork-notice>`). A first message with `"delivery": "queue"` waits until the model has answered that note alone. With `"steer"` both go into one turn, so AgentMind sends the first message to a copy that way.

## On Windows

- npm installs Codex as `codex.cmd`, a script for cmd.exe. That refuses line breaks, stops at 8,191 characters and, when Node is not in npm's own folder, runs a `node.exe` that lies in the project. AgentMind reads which file the script starts and starts that itself. Any other kind of `.cmd` is refused.
- The Claude Code mod asks for `USERPROFILE` before `HOME`, because Git Bash can set `HOME` to a folder that `agentmind` does not use.
- Claude Code runs its commands in Git Bash there, which writes `C:\Users` as `/c/Users`. The reader turns that back to find the repository of a commit.
- Codex puts a patch in its transcript as it is or inside JSON, where every backslash of a Windows path is doubled.
- When a Codex installed with npm does not answer in time, AgentMind ends the Node program it started. The Codex program behind it can go on, also on macOS and Linux.

- OpenCode's folders on Windows are taken to be the same as on Linux, and VS Code's local connection to be a named pipe or a port. Neither was tried there. A read from a pipe has a time limit. A write has none, but the questions are small and fit into the pipe.

## Rules for testing

A real agent can be tried without an account: give it a stand-in model on this computer and folders of its own. Claude Code takes one through `ANTHROPIC_BASE_URL`, with `CLAUDE_CONFIG_DIR` for the folder and `--plugin-dir` for the mod. OpenCode takes one as a provider in `opencode.json`, Copilot in the terminal through `COPILOT_PROVIDER_BASE_URL`, and VS Code through the action `root/modelSourceRegisterRequested`. Several of the surprises above only showed that way.

Use stand-in programs, as `crates/messaging/tests/` does. A test must never reach a real session: it would spend someone's agent credit and could change their code.
