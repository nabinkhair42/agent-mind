# Follow-ups and live view: OpenCode and GitHub Copilot

Checked 25 December 2026. OpenCode 2.6.4, VS Code 1.151.1 (its host runs Copilot SDK runtime 1.0.125), Copilot in the terminal 1.0.129 (not installed, so documentation only).
Marks: **T** tried here with a made-up home and a stand-in model on macOS, **D** documented, **R** read in public source, **G** guess. Windows and Linux were not tried.

Sources, all pinned:
- **OC** = https://github.com/anomalyco/opencode/blob/v2.6.4/packages/
- **VS** = https://github.com/microsoft/vscode/blob/5333c1dd678257d8b3d71cbd683e0923ad2d3d0d/src/vs/platform/agentHost/
- **ACT** = VS`common/state/protocol/channels-chat/actions.ts`
- **CL** = https://github.com/github/copilot-cli/blob/main/changelog.md, **SDK** = https://github.com/github/copilot-sdk/blob/v2.0.9/docs/
- **GH** = https://docs.github.com/en/copilot (command reference, "Steering a session from another device", "ACP server", "Create an extension")

## 1. Why the owner saw no thinking and no streaming

Both programs offer a full live stream to a second program. AgentMind uses neither: `crates/messaging/src/vscode.rs` connects anew for each question and leaves, and `opencode.rs` asks single questions. The transcript cannot replace the stream: Copilot writes an answer only when it is finished (T).

### Copilot in VS Code: what follows after `subscribe` (T)

Each message is a notification `{"method":"action","params":{channel, serverSeq, origin?, action}}`. One follow-up gave, in this order:

| Action | Holds | Use |
|---|---|---|
| `chat/pendingMessageSet` | our id and text | it arrived (41 ms after sending) |
| `chat/turnStarted` | `turnId`, `startedAt`, `message`, `queuedMessageId` = our id | the agent started on it (about 10 ms later) |
| `chat/activityChanged` | short status text | status line |
| `chat/responsePart`, part `reasoning` | part `id`, `startedAt`, **first piece** of the thinking | open a thinking block |
| `chat/reasoning` | `partId`, next piece; the last one has empty content and `duration` in ms | grow it, then "Thought for 2 s" |
| `chat/toolCallStart`, `toolCallDelta`, `toolCallReady`, `toolCallContentChanged`, `toolCallComplete` | name, input, sentence before and after ("Ran `...`"), output | tool step |
| `chat/responsePart`, part `markdown`, then `chat/delta` | first piece, then the next pieces of the answer | words |
| `chat/usage` | tokens, and Copilot's own session id | usage |
| `chat/turnComplete`, `chat/turnCancelled` or `chat/error` | `duration` in ms | turn end |

Example: `{"type":"chat/reasoning","turnId":"...","partId":"...","content":"apples**\n\n"}`. Definitions: ACT lines 51, 85, 114, 144, 411, 441, 470, 657, 685.
- **Title:** there is no title field. It is the first bold line of the thinking text, here "Counting apples" (T; that VS Code does the same is G).
- **Duration:** use the host's number. The protocol forbids working it out from our clock (ACT:417, `state.ts`:1145).
- **First snapshot:** `result.snapshot = {state, fromSeq}`. `state.turns` holds finished turns, `state.activeTurn.responseParts` everything of the running turn so far, thinking included. Joining in the middle of a turn gave the complete part answer (T). `view:{turns:1}` limits the history. We send no `view` today and load all of it.
- **Lost connection:** open a new socket and call `reconnect` with the **same** `clientId`, the last `serverSeq` and the subscriptions. The five missed actions came back, then live ones (T). The host keeps 1,000 actions for all sessions together; after a longer gap it sends a snapshot instead (R, VS`node/protocolServerHandler.ts`:168, 1685). After a host restart: `initialize` and `subscribe` again.
- **Cost of staying subscribed (R, VS`node/agentSessionResidency.ts`, `node/agentService.ts`):** it does not start the agent and does not mark the chat as read. It keeps that session loaded (the host otherwise keeps about 10) and keeps it "in use", so a Copilot terminal that opens the same session is warned. So: subscribe only to the session on screen, and `unsubscribe` when leaving it.

### OpenCode: `GET /api/event` (T)

One stream (server-sent events) for all sessions and folders, `?types=` narrows it. Order for one follow-up:
`session.inbox.enqueued`, `session.execution.started`, `session.inbox.delivered` (about 10 ms later), `session.step.started`, `session.reasoning.started`, `session.reasoning.delta`, `session.text.started`, `session.text.delta`, `session.reasoning.ended` and `session.text.ended` (both with the full text), `session.step.ended` (tokens, cost), `session.execution.succeeded` (or `.failed`, `.interrupted`).
Tools: `session.tool.input.started/delta/ended`, `session.tool.called`, `.progress`, `.success`, `.failed`. Also `permission.asked` and `permission.replied`.
Example: `data: {"type":"session.reasoning.delta","data":{"sessionID":"ses_...","assistantMessageID":"msg_...","ordinal":0,"delta":"apples**\n\n"}}`. Pieces come about every 100 ms.
- **Middle of a turn:** `GET /api/session/<id>/message` holds the words so far, but the thinking is **empty** until it ends (T). Show "Thinking" without text until `session.reasoning.ended`.
- **Lost connection:** nothing is replayed ("events during disconnection are missed", OC`protocol/src/groups/event.ts`:77). Open the stream first, then read the messages again. A reader that falls 4,096 events behind is cut off (R, OC`server/src/event-feed.ts`).
- The route `/api/experimental/session/<id>/log` looks like a replay but returned nothing useful (T).
- No side effect of listening was found (R).

### What the transcripts keep

| | OpenCode (`session_message.data`) (T) | Copilot (`events.jsonl`) (T) |
|---|---|---|
| Thinking | full text as the model gave it: `content[]`, `type:"reasoning"`, `text` | full readable text: `assistant.message`, `data.reasoningText`. Real models can add `reasoningOpaque` and `encryptedContent` (R, SDK types) |
| Time of a thought | `time.created`, `time.completed` | **none**, only in VS Code's host |
| Time of a turn | the `idle` row's time minus the user row's time | row times of `user.message` and the last `assistant.turn_end` |
| Unfinished answer | words yes, thinking no | nothing |

OpenCode's end of a thought can be too late: with the stand-in it was written as 3.8 s where the thinking took 1.7 s (T). Use the start of the first text or tool if that is earlier.

### Where a secret can be split

In every stream of pieces: between two deltas, **between the first piece in `chat/responsePart` and the first delta**, in tool input deltas, in command output, and at the end of a mid-turn snapshot.
Never filter a single piece. Keep the whole part, filter it again on each change, hold back the last unfinished word (a key block: until its end line), and redraw from the filtered whole. At `.ended` or `turnComplete` filter the full text once more. Never keep or show `reasoningOpaque`, `encryptedContent` or OpenCode's `native`.

## 2. Finished sessions (issue 37)

**OpenCode: works, also when no server runs.** Terminal, desktop app and editor extension share one background server (R: OC`cli/src/services/server-connection.ts`, OC`desktop/apps/desktop/src/workspace/servers/sidecar/mod.rs`; the extension only opens a terminal with `opencode`). `opencode service start` started it without a window, and an old session then took a prompt (T, also after stopping and starting the server). Folder, agent, model and permission rules are the session's own (R), so it gets no new rights.
Not reachable: `opencode --standalone`, `--server <address>`, and a person who disabled the service (R).

**Copilot in VS Code, VS Code open: works.** The host loads the old chat on `subscribe` and runs the message at once (T, 0.7 s after a host restart). Only our one-day rule stops it.

**Copilot in VS Code, VS Code closed: no silent route.** `code agent host` starts a host without a window (T, 0.3 s; the first start took 12 s and downloaded a server of about 546 MB), but it does not help:
- It keeps its sessions in its own server folder; the editor keeps them in the editor's folder (R, VS`node/agentHostBootstrap.ts`:127-131; T for the standalone path). It would not list the editor's sessions.
- The host holds the GitHub login in memory only, handed over by a client (R, VS`node/agentHostAuthenticationService.ts`:114). AgentMind would have to hand over the person's token. Not advised.

So AgentMind must open VS Code on the session's folder. The host starts once a window with chat has loaded (R, comment at the top of `agentHost.contribution.ts`). The follow-up can wait in our queue until the host's entry appears.

**Two programs, one transcript:** OpenCode has one server, so no clash. VS Code asks inside the chat, or refuses: "This session is open in another Copilot CLI process." (R, VS`node/copilot/copilotAgent.ts`:10580).

## 3. The other questions

| | OpenCode | Copilot in VS Code |
|---|---|---|
| Counts as | the person's words; a separate `synthetic` route exists for others (R) | the person's words, with `origin.kind:"user"` |
| Open window shows it live | yes, same server and stream (R) | yes, same host state (R) |
| Queue or steer | `delivery` `queue` / `steer`; can be switched later | `kind` `queued` / `steering` (T) |
| List, take back | `GET` / `DELETE .../inbox[/<id>]` (T) | `state.queuedMessages`, `chat/pendingMessageRemoved` (T) |
| Change text, reorder | no: take back and send with a new id (R) | same id replaces it; `chat/queuedMessagesReordered` (T) |
| Can it arrive twice | no, same id is safe | **yes**: the same id sent again after it started runs a second turn (T) |
| Approve | `POST .../permission/<id>/reply {"decision":"once"\|"always"\|"reject"}` (T) | `chat/toolCallConfirmed` with one of the offered `options` (T). One command asked twice: first web access, then the command |
| Answer a question | `POST .../form/<id>/reply {"answer":{"q0":"Green"}}` (T) | `chat/inputRequested`, then `chat/inputCompleted` (T) |
| Stop a turn | `POST .../interrupt` (T) | `chat/turnCancelled` (T) |
| After a stop | waiting ones stay; the next message starts them, **oldest first** (T) | the same (T) |

**Issue 33, both parts confirmed for VS Code:**
- *Out of credit:* a 402 gives `chat/error` with `resumable:true` and `quotaExceeded`. A queued follow-up then stays waiting and nothing starts (T). `chat/turnResume {turnId}` repeats the failed turn and then runs the queue (T). `chat/turnStarted` instead of a queued message starts a new turn past the error (T). Errors with `resumable:false` block nothing (T).
- *Custom agent:* a message without `agent` **removes** the chosen custom agent for that chat (R, VS`node/agentSideEffects.ts`:2401, `copilotAgent.ts`:12068). We send none. Copy `agent` from the last turn's `message`. A missing `model` keeps the current one (R).

**Which VS Code chats are in the host** (D, https://code.visualstudio.com/docs/agents/concepts/agent-host and .../run/agent-harnesses): new chats with the Copilot harness in the chat panel, editor and Agents window; this is the default and needs no switch. Ask and Agent are roles inside it. Not in the host: the deprecated **Local** harness (removed February 2027) and chats from before the host. Cloud sessions run elsewhere. Terminal sessions are hidden by default (`showExternalSessions`: none, R). I could not make a copied session appear as one, so using VS Code to continue terminal sessions is unproven.

## 4. Copilot in the terminal

- **Extensions are still experimental** in 1.0.129 (D, GH). Easier than our docs say: since 1.0.120 one approval can cover all folders (CL). An extension can send (`enqueue` or `immediate`) and receives live thinking and words (D, SDK`features/streaming-events.md`).
- **Closed session:** `copilot -p "<text>" --resume=<id> --output-format=json` (D). Approvals given "for this session" are restored on resume, automatic ones are not (D). A session open elsewhere is refused with an error, its history intact (CL 1.0.108, 1.0.110). What happens to a tool nobody approved was not verified, so never add `--allow-all`.
- **ACP (`copilot --acp`):** public preview; its own process, not a way into an open terminal (D). Follow-ups during a turn since 1.0.125 (CL).
- **`--ui-server`:** lets SDK clients attach to an open terminal session, but the person must start Copilot with it. Only in the changelog, not in the documentation.
- **GitHub's remote control:** `/environments` then `/remote on`, through github.com with the same account (D). No documented interface for other programs. The old steering was removed in 1.0.110 (CL).

## 5. Best route per kind of session

| Session | Route |
|---|---|
| OpenCode: open, idle, busy, stopped | `POST .../prompt` as today, plus the event stream |
| OpenCode: finished, server running | the same |
| OpenCode: finished, no server | `opencode service start`, then the same |
| VS Code: open, idle, busy, stopped, finished | `chat/pendingMessageSet` as today, over one connection that stays, with `agent` copied |
| VS Code: out of credit | show it; on the person's click `chat/turnResume` |
| VS Code closed | keep it queued, open VS Code on the folder, send when the host appears |
| Either: waits for approval or answer | show the question and send the answer |
| Copilot terminal, closed | `copilot -p --resume` after a trial with a stand-in model |
| Copilot terminal, open | nothing yet; an extension once it is not experimental |

**What cannot work, and the sentence to show:**
- VS Code closed: "VS Code is closed. Open it and this follow-up is sent." with the button "Open VS Code".
- Local or old chat: "This chat runs inside a VS Code window. Continue it there."
- Terminal Copilot open: "Copilot is open in a terminal. Write there, or close it and send again."
- OpenCode missing or disabled: "OpenCode's background service cannot start here. Open OpenCode, then send again."
- Credit: "Copilot is out of credit. This follow-up waits until you try again."

## 6. Smallest changes to our code, in order of value

1. `vscode.rs`: keep one connection to the chat on screen: `subscribe` with `view:{turns:1}`, draw `activeTurn`, apply the actions of section 1, `reconnect` with the last `serverSeq`, `unsubscribe` on leaving. Use a client id that is unique per connection and kept for its reconnect; today all connections of one process share `agentmind-<pid>`.
2. `opencode.rs`: keep one `/api/event` stream, and read the messages again after each reconnect.
3. One shared buffer per part that filters the whole text (end of section 1), with a test that splits a made-up key at every position.
4. Reader: keep thinking and times from the table above.
5. `words.rs` line 60 and both lists: drop the one-day rule for **sending** in OpenCode and VS Code. Start OpenCode's service when none runs. Offer "Open VS Code".
6. Issue 33: copy `agent`; when the last turn ended in a resumable error, say so and offer "Try again".
7. VS Code, lost answer: before sending again, look for our id in `queuedMessages` and in `turnStarted.queuedMessageId`. That replaces "may have arrived".
8. Take back a waiting follow-up, stop a turn, answer approvals and questions.

**Corrections for `docs/agents.md`:** "VS Code can continue any session" holds only while VS Code runs. Add that a message without `agent` drops the custom agent, that a resumable error blocks the queue, and that one approval can cover all folders for a Copilot extension.

**Not found or not tried:** a real Copilot model and login; the editor's own host (only the standalone host was tried, same code); custom agents live; Windows and Linux; whether opening VS Code on a folder can also show the right chat.
