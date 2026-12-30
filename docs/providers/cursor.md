# Cursor

What Cursor does that our code cannot tell you. AgentMind runs `cursor-agent acp` over the [Agent Client Protocol](acp.md). The reader was **never tried with a real Cursor**.

**The app is called Grok Build [since 30 November 2026](https://forum.cursor.com/raw/179623).** By CodeBurn alone, it keeps new chats in `~/.grok/agent-host-daemon/sessions/`, in another format that AgentMind does not read. If new chats are missing, look there first.

## Transcript

`~/.cursor/projects/<project>/agent-transcripts/<id>/<id>.jsonl`, in older versions without the folder. Sub-agents are in `subagents/`. The editor and the command line write the same rows.

Cursor documents no format, but says [on its forum](https://forum.cursor.com/t/accessing-the-full-agent-transcript-in-cursor/157311) that what came back from a tool is left out on purpose. The rest is what two of these readers agree on: [CodeBurn](https://github.com/getagentseal/codeburn/tree/2dac5e8a1f37cf90dcdb1bdacf9441045bc7b03b), [AgentsView](https://github.com/kenn-io/agentsview/tree/756fb07af4b263adfc6da8bf140f440d4ac94e7a), [CursorDump](https://github.com/lpalbou/CursorDump/tree/492ea3686ba13220564bceb4942e8eac42252c08), [vibe-replay](https://github.com/tuo-lei/vibe-replay/tree/4bd82afb1d004dea23b2c9e9ac1abaf1447d649d), [cursor-history](https://github.com/S2thend/cursor-history/tree/603bedfca45254eba4e936cdce3170f696b9d8c9), [xurl](https://github.com/Xuanwo/xurl/tree/24eedb2ff2b141b025efa1a1658fd7f3e88cdd01) and [Harness Notes](https://harnessnotes.com/session-transcripts/format?harness=cursor-agent).

- **No row has an id, a time, a model, tokens or a sign that a step failed.** A message is known by its place, an answer carries the time of its prompt, and a refused edit counts as an edit.
- The title, folder, model and times are in `~/.cursor/chats/<hash>/<id>/` for the command line, and in the editor's `state.vscdb`.
- **That database can have [97 GB](https://forum.cursor.com/t/state-vscdb-grew-from-3-1-gb-97-gb-macos/166013).** Look up one row by its key, and never search it.
- **Opening a closed SQLite database can write beside it, also read-only.** So without a `-shm` AgentMind opens it as `immutable`.
- `store.db` also holds a key for encryption. The query names two fields, so the key is never read.
- Without these files the folder comes from the name of `<project>`, in which one `-` stands for all that is no letter and no digit (read in 2026.11.22). Several paths can give one name, so AgentMind takes one only when exactly one fits.
- Nothing ties a sub-agent to the tool that started it.
- Whether it marks a session that another one began is not known. Nobody has looked for it yet.
- `turn_ended` comes only after some turns, so it is not used.
- Harness Notes alone says that Cursor writes a transcript anew after it compacts. The graph then forgets what the new one lacks.
- Not read: chats without a transcript, those of a person who [switched transcripts off](https://docs.grok.com/build/agents-window/hooks), `.txt` transcripts, chats over SSH, WSL or in a container, and the cloud. `CURSOR_DATA_DIR` is known from one source only.

## Sessions

- **Only those that began in AgentMind go on.** The server finds no others.
- Cursor writes no transcript for them, so AgentMind keeps one in `~/.agentmind/cursor`.
- **A second prompt ends the running turn**, so there is no "Send now".
- The program does not end when its input does, so AgentMind ends it.
- `authenticate` opens a browser, so it is never called.
- A permission with several ways to allow it gets no buttons.
- It does not tell what it runs in the background.
- `cursor-agent acp`, asked on macOS, names no `fork`.

## Models, modes and account

- Models have plain names only with `_meta.parameterizedModelPicker`.
- The installed program suggests that a model counts for the whole process and can become the default. When it counts and whether it comes back after a load was not verified.
- Modes: Agent, Plan, Ask. `--force` is not among the options of `acp`, and the server refuses `yolo`. So there is no mode without checks.
- `cursor-agent status --format json` says who is signed in (2026.11.22, tried signed out).
- **One account at a time:** the login lies in the system store or in a fixed folder, and `CURSOR_CONFIG_DIR` does not move it (read in 2026.11.22). `cursor-agent login` with another one changes it for all sessions. Passing a key can replace a stored login, so AgentMind never does that.
