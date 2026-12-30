# Cline

AgentMind only reads Cline's sessions. All of this is from the [public source](https://github.com/cline/cline/tree/9989d14323e87ca176c90916100e9437751b9129) of 16 December 2026 (command line 3.0.77, extension 4.1.30), and was **never tried with a real Cline**.

## Transcript

`~/.cline/data/sessions/<id>/<id>.messages.json`, with `<id>.json` beside it. `CLINE_DIR`, `CLINE_DATA_DIR` and `CLINE_SESSION_DATA_DIR` move it.

- **A conversation is one JSON document, written anew after every step.** Half a document cannot be read, and is tried again. `cline.rs` turns it into rows, so a place in the transcript is one in these rows and not in the file.
- `<id>.json` has the title, the folder, the state and the process. It can change alone. `status` and `pid` say that a turn runs, but not whether it waits for a permission. An idle session shows as Finished, because Cline's background program keeps it after its window is closed.
- A sub-agent's file is empty until it has ended. One that failed stays "unfinished".
- `parentSessionId` is for a sub-agent. No mark of a session that another one began was found. The code of its teams was not read.
- One call can run several commands, and each shows as a step.
- **Cline can [import sessions](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/sdk/packages/core/src/services/session-import/service.ts) of Claude Code, Codex and OpenCode.** Of such a session only what was said after `importedAt` counts.
- Nothing says that the person stopped a turn, or what runs in the background.
- `inputTokens` includes the cache, and `metrics.cost` is Cline's own number and counts. The window size is missing.
- No command and no request says who is signed in. Only its own screen `/account` shows it.
- Not read: tasks of the extension's older code (`tasks/<id>/api_conversation_history.json`), searches of the model's maker, attached files, and folders given with `--data-dir` or `--config`.

## Why nothing is sent

`cline --acp` speaks the [Agent Client Protocol](acp.md), but cannot be relied on (December 2026):

- [It takes only a login of Cline or ChatGPT](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/apps/cli/src/acp/auth.ts), not the person's own key. Cline's accounts end on [15 January 2027](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/docs/joining-replit.mdx).
- After `session/load` a prompt [can end without an answer](https://github.com/cline/cline/issues/14045), and the session [forgets its model](https://github.com/cline/cline/issues/15932).
- A change of the mode [has no effect](https://github.com/cline/cline/issues/13040). Our MCP server and pictures [are dropped](https://github.com/cline/cline/issues/15716).

`cline --json` starts a task but cannot go on with one, and approves every tool by itself. When these reports are closed, add it to `crates/messaging/src/acp/provider.rs`.
