# Research: out of credit (23), Kiro (16), Antigravity (15)

25 December 2026. No agent was started, no transcript of the owner was opened, nothing was built.

Marks:

- **D** documented by the maker
- **S** seen in public source, or in the installed program where that is said
- **R** only reported by users
- **I** my conclusion from the facts, not tried

Source links are pinned to the commit that was read. Where "same in the installed version" is said, the file of the version named in `docs/agents.md` was compared too (Codex 0.178.0, OpenCode 2.6.4, VS Code 1.151.1).

---

## 1. Out of credit

### Overview

| | Claude Code | Codex | OpenCode 2 | Copilot |
|---|---|---|---|---|
| Row in the transcript | yes, with the time (R, field names S) | yes, with the time (S) | yes, often without a time (S) | yes, without a time (S) |
| Form of the time | Unix seconds | Unix seconds | a waiting time in ms, only if the provider sends one | ISO date, only in VS Code's live state |
| Follow-up at the limit, as AgentMind sends today | tried, stays in the conversation unanswered | tried, stays unanswered; all waiting ones are used up one after another | tried, stays unanswered; at least the next one is tried too | VS Code keeps it, but does not start it |
| Goes on by itself after the reset | yes, in an open session, within conditions | no | no | not found |

In every case AgentMind marks the follow-up `sent` today, because "accepted by the agent" is all it checks (I).

### Claude Code

**What it shows**

- Text: `You've hit your session limit · resets 3:45pm`, `weekly limit · resets Mon 12:00am`, `Opus limit`, `Sonnet limit`. Newer versions say `5-hour limit`. Money without a reset: `Credit balance is too low`, `You've hit your monthly spend limit`. D: https://code.claude.com/docs/en/errors.md#youve-hit-your-session-limit
- Session and weekly limits count for all models. The Opus and Sonnet limits count for that family only. D: same page.
- Hook `StopFailure` runs instead of `Stop`. Its `error` is `rate_limit`, `billing_error` and others. It has no field for the reset. D: https://code.claude.com/docs/en/hooks.md
- `rate_limit` alone is not proof of an empty account: "Server is temporarily limiting requests" uses it too. D: errors page.
- Transcript row: `type: "assistant"`, `isApiErrorMessage: true`, `error: "rate_limit"`, and
  `quotaLimits: { status: "rejected", rateLimitType: "five_hour", resetsAt: <Unix seconds> }`.
  R: https://github.com/anthropics/claude-code/issues/97975 (20 rows compared with the shown time, all equal), confirmed in https://github.com/anthropics/claude-code/issues/94222 and, for `isApiErrorMessage`, in https://github.com/anthropics/claude-code/issues/103820.
  S: the installed 2.1.352 lists `quotaLimits`, `error` and `apiErrorType` among the fields of a stored message. The values were not seen there.
- Exact time for a mod: `(await $.session.usage()).rateLimits` holds `{ kind, percentUsed, resetsAt? }`, `resetsAt` as ISO 8601. The end of a failed turn is `turn.complete` with `reason: "error"`, which does not say which error. S: https://github.com/anthropics/claude-code/blob/main/mods/types/claude-code.d.ts (`SessionRateLimit`, `TurnCompleteReason`)
- `claude -p` ends with a non-zero exit code. D: https://code.claude.com/docs/en/headless.md. One report says that the reason is then missing on stdout and stands only in the transcript. R: issue 103820.

**Follow-up and going on**

- An open session signed in with a claude.ai subscription waits and continues the task by itself (from 2.1.234). Not when: the reset is more than 24 hours away, the setting is off, Remote Control, three continuations in a row are used up, or Claude Code was closed. After more than 30 minutes of sleep it needs Enter. D: https://code.claude.com/docs/en/interactive-mode.md#wait-for-a-usage-limit-to-reset
- "You send a prompt: Claude Code sends your prompt instead of waiting. If your prompt hits the limit too, it stays in the conversation and Claude Code starts the wait again." D: same place. So it is neither lost nor refused, only unanswered.
- Switching accounts with `/login` ends the wait without continuing. The conversation stays, and the next prompt goes on with the new account. D: same place.
- Not documented: whether a prompt from a mod counts as "you send a prompt", and whether `$.session.info().state` says `idle` during the wait. If it does, AgentMind would send into the wait today (I).

### Codex

Source: https://github.com/openai/codex/tree/1c48bf80c58773e3fd012667fa450b66cd5092c0

**What it shows**

- Text: `You've hit your usage limit. … or try again at 3:45 PM.`; on another day `Dec 26th, 2026 3:45 PM`; without a time `try again later`. Workspaces have their own words without a time (out of credits, spend cap). S: `codex-rs/protocol/src/error.rs` 914-1070
- Transcript, two rows of type `event_msg` (S: `codex-rs/rollout/src/policy.rs`, `protocol/src/protocol.rs` 1604, 2523, 2772, 2815; same in 0.178.0):
  1. `payload.type: "token_count"` with `rate_limits.primary` and `.secondary`: `{ used_percent, window_minutes, resets_at }`, `resets_at` in Unix seconds; and `rate_limits.rate_limit_reached_type`. It is written at the limit when the server sent the numbers (`core/src/session/turn.rs`, arm `UsageLimitReached`).
  2. `payload.type: "task_complete"` (also accept `turn_complete`) with `error: { message, codex_error_info: "usage_limit_exceeded" }`.
  - The separate `error` event is not written to the transcript.
  - Money limits have their own words: `api_key_spend_limit_exceeded`, `project_…`, `organization_…`, `gateway_spend_limit_exceeded`. `rate_limit_exceeded` and `server_overloaded` are temporary.
- App server: `usageLimitExceeded` and `account/rateLimits/read` with `resetsAt` in seconds. D: https://developers.openai.com/codex/app-server.md
- `codex exec`: exit code 1; `--json` carries only the text of the error. S: `codex-rs/exec/src/lib.rs` 1656-1868, `event_processor_with_jsonl_output.rs`
- No hook for a failed turn. S: `codex-rs/hooks/src/events/`. D: https://developers.openai.com/codex/hooks.md lists none.

**Follow-up and going on**

- `codex queue` only writes to a stored queue, so exit code 0 says nothing about credit. S: `cli/src/queue_cmd.rs`
- An open session takes the next message whenever it becomes idle, and only an interruption by the person stops this. A failed turn counts as idle. The row leaves the queue as soon as its turn starts. S: `codex-rs/ext/queue/src/service.rs` (`on_thread_idle`, `dispatch_if_idle`); Codex's own test sends `ThreadIdleCause::Failed` and expects an empty queue (`ext/queue/tests/queue_service.rs` 585-622); same in 0.178.0.
- So at the limit every queued message is started, refused and gone from the queue (I). Users see exactly this in the desktop app. R: https://github.com/openai/codex/issues/60318
- A session that is not open keeps the message until somebody opens it (S).
- Nothing continues by itself after the reset. Open wishes: https://github.com/openai/codex/issues/48392, https://github.com/openai/codex/issues/21073 (R). The next message goes on with the same conversation.
- A sign-in made in another program is not noticed until the running one reloads it: "External modifications to stored credentials will NOT be observed until `reload()` is called". S: `codex-rs/login/src/auth/manager.rs`, comment on `AuthManager`. Whether a running session picks up a sign-in made elsewhere at its next message was not traced.

### OpenCode 2

Source: https://github.com/anomalyco/opencode/tree/1df3dca34ca83a4894fb6c1bf90c84ebbb2cf3ac

**What it shows**

- The assistant message gets `error: { type, message, status?, response?, retryAfterMs? }`. S: `packages/schema/src/session-error.ts`, `session-message.ts`
- Types that mean "no credit" (S: `packages/core/src/session/to-session-error.ts`): `provider.quota`, `provider.go-limit`, `provider.free-limit`, `provider.budget-limit`, `provider.model-budget-limit`, `provider.chatgpt-limit`, `provider.chatgpt-workspace-limit`. All seven are in 2.6.4 as well.
- `provider.rate-limit` is temporary and is tried again up to 10 times. While it waits, the message has `retry: { attempt, at, error }`. Out of credit is not tried again unless the provider asks for it. S: `packages/core/src/model-retry.ts`, `packages/ai/src/schema/errors.ts`
- Time: `retryAfterMs`, "counted from when the failure was recorded", only if the provider sent it. For OpenCode's own plan, `GET /api/experimental/usage/limits` names `resetsAt` in ms and `limited`. S: `packages/protocol/src/groups/usage.ts`, `packages/schema/src/usage-limits.ts`. The route is called experimental.

**Follow-up and going on**

- `POST …/prompt` accepts the message at the limit too; it "returns once the message is queued". D in the API text: `packages/protocol/src/groups/session.ts` 384-412
- After a failed run a new one starts if work is waiting. S: `packages/core/src/session/run-coordinator.ts` (`settle`) and its test "starts one follow-up when a wake races with failure". So at least the next queued message is tried. Whether all further ones follow was not settled.
- `resume: false` adds a message without starting the agent. D: same API text. Not needed below.
- Nothing starts by itself after the reset (nothing found in the source).
- A limit belongs to a provider, so another model in the same session can still work (I).

### Copilot

Sources: event types https://github.com/github/copilot-sdk/blob/1aa97262615d2986f17021e813c7a34ac27ca903/nodejs/src/generated/session-events.ts ; VS Code https://github.com/microsoft/vscode/tree/37fc5ba5256bac94e4b5be1c9a0d8c2d7d1e9d6d/src/vs/platform/agentHost

**What it shows**

- `events.jsonl` row `session.error` with `data: { errorType, errorCode?, message, statusCode?, retryAfterSeconds? }`. `errorType` is among others `quota` or `rate_limit`. D: https://docs.github.com/en/copilot/how-tos/copilot-sdk/use-copilot-sdk/streaming-events. More detail S: HTTP 402 is quota, 429 is a rate limit with codes such as `user_weekly_rate_limited`; a session's own cap is `errorType: "session_limits"`.
- No field for the reset in that row. `retryAfterSeconds` is described for another case only.
- The reset date is in `assistant.usage` (`resetDateEpochMs`), which is "always transient and not persisted". VS Code passes it on in the chat's usage as `quotaSnapshots.<kind>.resetDate`, ISO 8601. S: `common/meta/vscode/agentUsageMeta.ts` 142-151. It comes with an answered call, so it can be missing for a turn that failed at once (I).
- Hook `errorOccurred` with `error.message`, `error.name`, `errorContext`, `recoverable`; no type and no date. D: https://docs.github.com/en/copilot/reference/hooks-reference

**Follow-up and going on**

- VS Code: a failed Copilot turn is marked `resumable`, and while the latest turn is such an error, no queued message starts. S: `node/copilot/copilotAgentSession.ts` (`onSessionError`) and `node/chatContributions/queueDrain/queueDrainContribution.ts` (`_tryConsumeNextQueuedMessage`); same in 1.151.1.
- **This concerns AgentMind today, for every `session.error`, not only for credit:** a follow-up is accepted, shown as sent, and then lies in VS Code until a person retries or writes there (I). The action `chat/turnResume { turnId }` reopens the failed turn without a new message (S: `common/state/protocol/channels-chat/actions.ts`); after its success the queue goes on.
- Whether VS Code keeps the queue across a restart was not checked.
- Terminal: "Rate-limited sessions now pause queued messages and automatically retry instead of dropping them." D: https://github.com/github/copilot-cli/blob/main/changelog.md. That is about rate limits, not used-up credits. AgentMind cannot send there anyway.

### Proposal: the smallest build

**1. The reader learns one thing per agent.** It returns "no credit since …, until … or unknown".

| Agent | Row | Until |
|---|---|---|
| Claude | `assistant` with `isApiErrorMessage: true`, `error: "rate_limit"` and `quotaLimits.status: "rejected"` | `quotaLimits.resetsAt` |
| Claude | the same row with `error: "billing_error"` | unknown |
| Codex | `event_msg` / `task_complete` or `turn_complete` with `error.codex_error_info` = `usage_limit_exceeded` or one of the `…spend_limit_exceeded` | from the last `token_count` before it in the same turn: the latest `resets_at` among the windows with `used_percent` of 100 or more; else unknown |
| OpenCode | assistant message with one of the seven `error.type` above | time of the message + `retryAfterMs`; else unknown |
| Copilot | `session.error` with `errorType: "quota"`, or `rate_limit` with `errorCode: "user_weekly_rate_limited"` | unknown |

- The end: the next normal answer in the same session removes the mark. Rows of sub-agents neither set nor remove it.
- Unknown words mean "no mark". A `rate_limit` without the fields above is temporary and gets no mark.
- Never take the time from the shown text: it is local, without a date, and changes with the version.

**2. One small table and one condition.** `no_credit(session, since, until NULL)`. Both ways out of the queue, `deliver_to` and `claude_next`, go through `claim` in `crates/messaging/src/lib.rs`. There a follow-up is held

- while `until` is unknown, or less than a minute has passed since it;
- after that, while one follow-up claimed after `until` has not been answered yet. So one goes first, and the others only follow when the account really works. Without this, Codex would use up the whole queue again.

The row stays `waiting` in AgentMind's own queue, so it can be changed and removed as now, survives a restart, and cannot be sent twice: nothing about `sending`, `sent` and the keys changes.

For Claude, the `.waiting` file must not lie there during the hold. Otherwise the mod starts `agentmind claude-next` every two seconds.

**3. The follow-up that meets the limit first.** It is in the agent's conversation already. Never send it again. Show "Arrived, not answered: no credit". The next message, or Claude's own continuation, takes it along, because it is part of the conversation.

**4. The board.** A label on the card, no new column: `No credit until 14:00`; on another day `No credit until Mon 12:00`; without a time `No credit`. At the waiting follow-ups: `Will be sent after 14:00` or `Waits for credit`, and a button `Try now`.

`Try now` lets one follow-up through. It is also the answer to a new sign-in or bought credit: AgentMind cannot see either one, and the next normal answer removes the mark.

**5. Copilot in VS Code.** Before `chat/pendingMessageSet`, look at the latest turn. If it is a resumable error, send `chat/turnResume` first, or show that the session needs its person. This is worth its own small issue, since it concerns every error.

**6. Codex also loses follow-ups that were handed over before the limit.** AgentMind gives all of them to `codex queue` at once. Giving the next one only after `task_complete` of the one before limits this to one. The reader already sees `task_started`.

**What this leaves out:** the mark belongs to a session, not to an account, because AgentMind does not know accounts. A second session of the same account learns of the limit with its own first message. On another computer, the hold works where the session runs; its label has to travel with the shared live state.

**For the owner to decide**

- Send by itself after the reset? Recommended: yes when the agent named a time, only by `Try now` when it did not. The person already decided to send, and the first message tests the account.
- The third box of the issue (another account): Claude, documented. Codex, only if the person signs in inside the running program; signing in elsewhere is not noticed by itself.

**Before building, try with the stand-in model** (`docs/agents.md` describes it): a reply 429 for Claude, Codex and OpenCode. Three questions: does Claude's state say `idle` during its own wait; does a mod's prompt end that wait; does the reader find the rows above.

---

## 2. Kiro

**Place and format of the sessions**

- There are two stores, because Kiro CLI has two engines in use:
  - V3 and the IDE: `~/.kiro/sessions/<folder hash>/sess_<uuid>/` with `session.json` and `messages.jsonl`, sub-agents in `sub-executions/<uuid>.jsonl`.
  - V2: `~/.kiro/sessions/cli/<id>.jsonl` and `<id>.json`. A headless run still uses V2 unless told otherwise. D: https://kiro.dev/docs/cli/headless.md
- D: `~/.kiro/sessions/` is the session store, `KIRO_HOME` moves it (https://kiro.dev/llms-full.txt), and `~/.kiro/sessions/cli/` was the place that clients read before V3 (https://kiro.dev/docs/cli/v3/acp-migration.md). The export has the same file names, "one message per line" (https://kiro.dev/docs/ide/chat/chat-export.md). The session page still says only "database in `~/.kiro/`".
- The rows are **not documented**. Public readers agree on them:
  - AWS Labs reads `~/.kiro/sessions/<workspace id>/<session id>/messages.jsonl` for the IDE and CLI V3. S: https://github.com/awslabs/aidlc-workflows/blob/main/core/tools/aidlc-kiro-chat-record.ts
  - Kiro's own team describes the V2 pair of files. S: https://github.com/kirodotdev/KiroCrew/blob/main/docs/guides/transcript-reverse-migration.md
  - Atuin describes every V3 row. S of a third party: https://github.com/atuinsh/atuin/blob/main/crates/atuin-common/src/harnesstools/kiro/session.rs
  - Codeburn reads both. S of a third party: https://github.com/getagentseal/codeburn/blob/main/docs/providers/kiro.md
- V3 row: `{ id, timestamp, payload: { type, … } }`. `user` (`content`), `assistant` (`operationType`: `Say`, `Print`, `Reasoning`, `Summary`), `tool_call` (`toolCallId`, `toolName`, `args`), `tool_result` (`content`, `success`), `turn_start`, `turn_end` (`stopReason`), `sub_agent_start`, `sub_agent_complete`, `error`. Folder, title and model are in `session.json` (`workspacePaths[0]`, `title`, `modelId`). As of CLI 2.36 according to Atuin.
- V2 row: `{ version, kind, data }`.

**ACP and starting a task**

- `kiro-cli acp` speaks ACP: `session/new`, `session/load`, `session/prompt`, `session/cancel`, on V3 also `session/list`. D: https://kiro.dev/docs/cli/acp.md and the migration page. V3 needs `--agent-engine=v3`.
- The text of a prompt goes into `params.prompt`; the example on Kiro's page says `content`. S: note in https://github.com/kirodotdev/KiroCrew/blob/main/docs/reference/kiro-cli/acp.md
- A task can also start with `kiro-cli chat --v3 --no-interactive --output-format stream-json "…"`. Tools that need approval are refused there unless they are trusted. D: headless page. ACP asks the client instead, so it is the better way for AgentMind (I).
- Follow-up to an **open** session: no way found. A local session open elsewhere cannot be resumed (D, from 3.6: https://kiro.dev/docs/cli/chat/session-management.md), and a second program is refused with "loaded in another program" (R: https://github.com/kirodotdev/Kiro/issues/12853). A **closed** one can go on through `session/load`.

**Can a reader be built without a computer that has Kiro?** Yes for V3, IDE and V2: files, folders, texts and tool calls are known well enough for made-up test data. It should say "not tried with a real Kiro" until somebody runs it.

What stays a guess:

- the exact `args` of the tools that change files, so the list of changed files
- how a used-up limit looks
- whether a session is open or busy (locks exist, their file was not looked up)
- older IDE sessions in the editor's own folder (`kiro.kiroagent`), which have other formats
- everything on Windows

---

## 3. Antigravity

**Row names in `transcript.jsonl`**

- D: the path for app, CLI and IDE (https://antigravity.google/docs/hooks.md), and that failed and cancelled steps are written (https://antigravity.google/docs/changelog.md).
- The rows themselves are not documented. A user asked for it with a list of the fields (`step_index`, `source`, `type`, `status`, `content`, `tool_calls`, each argument encoded as JSON again). A collaborator of the project answered that the points about the transcript are still missing in the docs. https://github.com/google-antigravity/antigravity-cli/issues/2473
- Answers really are `source: "MODEL"`, `type: "PLANNER_RESPONSE"`. R, by several people independently:
  - rows quoted in https://github.com/google-antigravity/antigravity-cli/issues/1916 (CLI 1.5.18) and `USER_EXPLICIT` / `USER_INPUT` in https://github.com/google-antigravity/antigravity-cli/issues/2502 (1.5.29)
  - a count over 41 conversations with 1,024 rows (CLI 1.1.18): https://github.com/Kewton/CommandMate/blob/main/docs/design/antigravity-transcript-reader.md
- From that count: only `PLANNER_RESPONSE` rows carry an answer or `tool_calls`; other `MODEL` rows (`VIEW_FILE`, `RUN_COMMAND`, …) are output of tools; `SYSTEM` rows are inserted context. The person's text stands inside `<USER_REQUEST>…</USER_REQUEST>`, followed by other blocks that must not be shown as typed.
- `transcript_full.jsonl` is not shortened, but had lost its beginning in 1 of 41 conversations. The hook's `transcriptPath` can name either file (R: issue 2473).

Enough to answer the open question of issue 15 with yes. It stays "reported", not "documented".

**`agentapi send-message` while the agent is busy**

- D: only "Sends a message to an existing conversation", and that sidecars run in the app, not in the CLI. https://antigravity.google/docs/sidecars.md
- R: it does **not** wait. The message joins the running turn, also with `--as-user`; a wish asks for `--queue`. https://github.com/google-antigravity/antigravity-cli/issues/2397 (tried in the app on Linux). A second project says the same: an idle conversation starts a turn at once, a running one reads the message at its next step. https://github.com/backnotprop/plannotator/blob/main/packages/server/inbox-antigravity-wake.ts
- R, same project: exit code 0 comes even for a conversation that does not exist, so ask `get-conversation-metadata` first. Every call is a new message, there is no key against sending twice.
- R: on Windows, text with several lines is cut after the first one, with exit code 0. https://github.com/google-antigravity/antigravity-cli/issues/2788
- It needs an address and a token that Antigravity gives to sidecars and tool commands. S: https://github.com/google/artemis/blob/main/mcp_server/notifiers/agentapi.py ; without them "missing CSRF token" (R: https://github.com/kunchenguid/firstmate/blob/main/docs/verification/agy.md)

For AgentMind (I): follow the rule used for the other agents, hold the follow-up until the session is idle, and send then. `Stop` with `fullyIdle: true` is the documented sign. A small gap stays: the person can start a turn between the check and the message. Then it joins that turn.

New since the issue was written: `agy acp` is an ACP server (D: https://antigravity.google/docs/cli/acp.md). One ACP client could start tasks for Kiro and Antigravity alike. Users report turns that never end there (R: issue 1916).

---

## Not checked

- Nothing was tried with a running agent; every behaviour above is read, not seen.
- The rows of Claude Code at a limit rest on users' reports plus the field names in the installed program.
- Version 1 of OpenCode, Copilot's exact words at the monthly limit, limits of Kiro and Antigravity.
- Third-party readers were read, not run.
