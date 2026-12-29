# Changing the model, provider or account in a chat

Checked on 28 December 2026 against AgentMind 0.8.3 (`eb1856ba`), and for accounts again on 29 December 2026. The [provider table](providers.md) describes what the app offers. This page separates what happens on Send from what each provider supports.

The first investigation ran Claude Code 2.1.358, Codex 0.180.0 and OpenCode 2.6.7 on macOS with temporary homes, simulated model servers and no login. Results for the other agents come from documentation, source inspection or linked reports. The [checks below](#checks-before-sending) used stand-ins for the agents themselves.

## What happens on Send

| Choice | Where the next message goes | What can be lost |
|---|---|---|
| Model or effort | The same session. The [prompt box](../crates/desktop/src/ui/composer/send.rs) attaches the choice to a follow-up. A turn of OpenCode, or of a Claude Code that AgentMind runs, takes it from its next step on, also without a message, and [Send now](../crates/messaging/src/queue.rs) works with a model in both. A message with a mode, or for another agent, waits. | Nothing. When the list of models fails to load, or no longer has the model or the effort, the box says so and keeps the text and the choice until the person decides. |
| Another agent in the prompt box | A new session in the same folder on the same device, once the old agent is done, with the chosen account, model and mode. The two sessions appear as [one chat](adr/0020-one-chat.md). | The new agent gets a [filtered quote](../crates/graph/src/store/goes_on.rs) with a budget of up to 22,000 bytes including metadata. Older messages can be shortened or omitted. The original queue stays behind, and the box says so. |
| Another saved account | The next message goes there once it is chosen in the prompt box or with "Switch account". Only "Continue with" on a session out of credit [sends `Continue`](../crates/desktop/src/ui/shell/asked.rs), after a question. [The same session goes on](../crates/engine/src/app/accounts.rs) in Claude Code, Codex, Copilot in a terminal and Grok Build. Choosing uses no credit. | [It keeps](../crates/messaging/src/begin.rs) the id, the transcript, the queue, the model, the effort and the mode, unless that one bypasses checks. A session that works or is open elsewhere is not switched. Whether Copilot and Grok Build restore model and effort was not checked. A Copilot session of VS Code goes on as a new task with a quote. When the other account does not have that model, nothing starts and the reason is shown. |

The prompt box [looks up models and starts the other agent](../crates/engine/src/app/begin.rs) with the account that was chosen last for a new task. [The destination stays with the draft](../crates/desktop/src/drafts.rs) over a restart, with its account, model and mode, except a mode without checks. The session menu also offers **Continue in another agent** through the separate New task page.

Selecting another model provider **inside OpenCode** still uses the same OpenCode session. Codex also has its own model providers. Neither is the same operation as moving from one agent to another in AgentMind.

## When a model change takes effect

The timing below starts when the provider receives a change. A step can include another model request during the same turn. An in-flight request has already picked its model. A terminal command, a provider SDK and the protocol used by AgentMind can have different behavior.

| Agent and route | When it can change | What survives or needs checking |
|---|---|---|
| Claude Code run by AgentMind | [`set_model`](https://code.claude.com/docs/en/changelog) can affect the next model request in the current turn. [`applyFlagSettings`](https://code.claude.com/docs/en/agent-sdk/typescript) can take until the next turn for effort when the model preserves the cache. | [Resume usually restores the model](https://code.claude.com/docs/en/model-config), subject to availability and overrides. An explicit low effort became medium after restarting 2.1.358 in a local test, so AgentMind gives the effort of the last answer again. AgentMind [closes an idle process after five minutes](../crates/messaging/src/claude/line/session.rs) unless it has work to keep alive. |
| Claude Code open elsewhere | The [add-on](../crates/messaging/claude-mod/hooks/register.js) overrides individual steps. It yields to changes it detects in Claude Code. | The app can use its own selection again, and the conversation then says that the model was changed outside AgentMind. The last answer is evidence of what ran on that step. It cannot confirm the next one. |
| Codex app server | [`turn/start`](https://learn.chatgpt.com/docs/app-server) accepts model and effort as defaults for this and later turns. `turn/steer` accepts input without these overrides. AgentMind uses [`thread/settings/update`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/app-server/README.md) before sending. | In 0.180.0 both settings survived resume in the local test. A different configured model provider can cause `modelProviderMismatch`. Codex documents returning to the saved provider or forking within Codex. That says nothing about moving between accounts. |
| OpenCode 2 | [`POST /api/session/{sessionID}/model`](https://opencode.ai/docs/build/api) applies at the next model call, including mid-turn. | The model survived resume in 2.6.7. The [provider ID, model ID and optional variant](https://opencode.ai/docs/models/) belong together. Two integrations can sell the same model. The session choice leaves the config file alone. |
| Copilot CLI | [`/model`](https://docs.github.com/en/copilot/how-tos/copilot-cli/use-copilot-cli/choose-a-model) applies when idle or after the turn and persists on resume. AgentMind uses [ACP](https://docs.github.com/en/copilot/reference/copilot-cli-reference/acp-server). | The terminal guarantee has not been verified over ACP. [Report 5363](https://github.com/github/copilot-cli/issues/5363) describes a new session reporting the wrong model. AgentMind sets a chosen model also when it is the reported one. |
| Copilot in VS Code | The [agent host](https://github.com/microsoft/agent-host-protocol/blob/47e5e83367002182b13cbd5acb6587790edda77a/types/channels-chat/state.ts#L948-L957) takes a model on the queued message. Omission lets the host choose. | [VS Code](https://code.visualstudio.com/docs/agent-customization/language-models) remembers settings per session. Effort and context size can also become the starting values for a new conversation with that model. |
| Cursor CLI | AgentMind uses [Cursor ACP](https://cursor.com/changelog/03-04-26) with a separate process per session. The [legacy CLI](https://docs.grok.com/build/agents-window/customize-cursor) and the Grok terminal are separate programs. | Inspection of the installed program suggests a process-wide choice that can change the default. Exact timing and restoration after load remain unverified. Only sessions started here can continue here. |
| Antigravity CLI | [A running turn finishes or is cancelled first](https://antigravity.google/docs/models). [ACP](https://antigravity.google/docs/ide/extensions/acp) offers model, thinking level where available, and mode. | The model persists between messages. [Terminal `/effort`](https://antigravity.google/docs/cli/commands/effort) also saves a default. Whether an ACP change affects that default is unknown. |
| Kiro CLI 3 | [ACP v3 migration guide](https://kiro.dev/docs/cli/v3/acp-migration/) specifies `session/set_config_option` with `model` or `effortLevel`. Use what the session offers. Mid-turn timing is unknown. | [Terminal `/model`](https://kiro.dev/docs/cli/chat/settings/) is session-specific. Effort chosen in that picker persists per model. Direct `/effort` is temporary. ACP effort restoration is unverified. |
| Grok Build | The [older agent guide](https://github.com/xai-org/grok-build/blob/main/crates/codegen/xai-grok-pager/docs/user-guide/15-agent-mode.md) describes `model` and `reasoning_effort`. The [current CLI](https://docs.grok.com/build/cli/reference) documents launch flags and resume. | The [current ACP example](https://docs.grok.com/build/cli/headless-scripting) does not establish when a live change applies or what v2 restores. AgentMind resumes v2 sessions it started. |
| Cline | AgentMind only reads these sessions. [CLI model and config flags](https://docs.cline.bot/cli/cli-reference) apply when launching Cline. | [Model restoration and switching](https://github.com/cline/cline/issues/15932) and [empty replies after load](https://github.com/cline/cline/issues/14045) are reported problems. [Other blockers](agents.md#why-nothing-is-sent-to-cline) remain. |

## Accounts and conversation history

AgentMind offers saved accounts for Claude Code, Codex, Copilot in a terminal and Grok Build on this device. [Decision 0029](adr/0029-several-accounts.md) identifies each account by the folder holding the transcript, unless the person chose another one for the session ([0033](adr/0033-the-same-session-under-another-account.md) and [0040](adr/0040-the-same-session-for-every-provider.md)). A login can change in that folder. A second folder or a saved login alone does not establish that a conversation can move between logins.

| Agent | What the provider supports | Limit for AgentMind |
|---|---|---|
| Claude Code | [Separate `CLAUDE_CONFIG_DIR` folders](https://code.claude.com/docs/en/authentication). [`--resume`](https://code.claude.com/docs/en/cli-reference) accepts a transcript path. If a sign-in change blocks headless resume, `--allow-account-switch` acknowledges it. | [The same file and ID](#one-claude-code-session-with-two-accounts) worked across two fake homes, and AgentMind does that. A real [organization mismatch can still return 403](https://platform.claude.com/docs/en/build-with-claude/preserved-thinking). Use the original organization or offer a new conversation with a reviewed summary. |
| Codex | [`CODEX_HOME`](https://learn.chatgpt.com/docs/config-file/environment-variables) scopes the default state. [Credential storage](https://learn.chatgpt.com/docs/auth) can use the system store. The [0.180.0 direct keyring implementation](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/login/src/auth/storage.rs#L432-L445) derives its entry from the home path. | In fake homes, a copied conversation resumed by ID. Passing a path across homes failed, and a fork failed after its source was removed. The [account session methods](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/app-server-protocol/src/protocol/common.rs#L1457-L1476) are experimental. [One session with two accounts](#one-codex-session-with-two-accounts) works with the state of the first home and shared locks, and AgentMind does that. |
| OpenCode | [Several saved logins per integration](https://opencode.ai/docs/cli/providers/). A CLI login selects the newest one. | One account at a time: activation belongs to the integration on the [shared server](https://opencode.ai/docs/cli/), so it changes all sessions. Instead: `/connect` or `opencode auth switch`, and every session goes on with the new login. Read, not run. Avoid [`GET /api/credential`](https://opencode.ai/docs/build/api), which returns secret values. |
| Copilot CLI | `COPILOT_HOME` moves settings, sessions and the list of logins (`copilot help environment`). Tokens lie in the system store by GitHub account. | Two homes, and [the same session in both](#copilot-and-grok-build). Without a login in a home Copilot takes the one of `gh`, so AgentMind does not start there. [Report 4791](https://github.com/github/copilot-cli/issues/4791) describes an error after `/user switch`, which AgentMind does not use. |
| Copilot in VS Code | [Account preferences](https://code.visualstudio.com/docs/setup/copilot) apply by workspace or profile. | VS Code owns the login, so it is changed there. An added account of Copilot goes on in the terminal program, in a new task with a quote. |
| Cursor CLI | One login: an entry in the system store, or `auth.json` in a fixed folder. `CURSOR_CONFIG_DIR` does not move it (read in 2026.11.22). | One account at a time. Instead: `cursor-agent login` with the other one, and the sessions go on with it. Do not use a key to emulate a second account. |
| Antigravity | [Local surfaces share authentication](https://antigravity.google/docs/install) in the system keyring. | One account at a time. Instead: sign out, then `agy login`. Documentation only. |
| Kiro CLI 3 | [`KIRO_HOME`](https://kiro.dev/docs/configuration/) moves sessions and settings. The sign-ins that its page names are those of MCP servers. [Logout affects all workspaces](https://kiro.dev/docs/reference/cli-commands/). | One account at a time: with 3.14.0 a made-up login in `kiro-cli/data.sqlite3` counted for two homes. Instead: sign in with the other one, and the sessions go on with it. |
| Grok Build | [`GROK_HOME`](https://docs.grok.com/build/settings/reference) covers authentication, sessions and config. Its own guide has `GROK_AUTH_PATH` for the login file alone. | Two homes, and [the same session with the other login](#copilot-and-grok-build). Version 1 does not say who is signed in. |
| Cline | [Separate config directories](https://docs.cline.bot/cli/samples/model-orchestration) can hold different providers, models and histories. | This does not establish continuity across accounts. Cline remains read-only here. |

A session that goes on with another provider is one chat in AgentMind, but each provider's own app shows only its part, because none can write into the record of another.

### One Claude Code session with two accounts

Tried on 29 December 2026 with Claude Code 2.1.358 on macOS, two made-up homes with a made-up login each, and a stand-in for the server. The session began with the first account. The second one went on with `CLAUDE_CONFIG_DIR=<its folder> claude -p --resume <path of the transcript>`.

| Question | What happened |
|---|---|
| Which file is written, and does the id stay | The original file, and the same id. The folder of the second account got no transcript. The first account then resumed by id and had every message |
| By the id alone | "No conversation found" |
| `--allow-account-switch` | Accepted, and it changed nothing here. The refusal "This session was started with …" never came, although the row `session-owner` named the first account. [The option is documented](https://code.claude.com/docs/en/cli-reference#cli-flags) for that refusal, so AgentMind passes it |
| Sub-agents | Their transcripts went beside the original, in `<session>/subagents` |
| Task lists and file history | `claude -p` offered no task tools and wrote no file history, so there was nothing to lose. In a terminal [both lie in the folder of the account](https://code.claude.com/docs/en/claude-directory) |
| The queue | It is AgentMind's own and belongs to the id, so it stays |
| Settings and skills | Those of the second account. The names of the first one's skills stay in the history |
| Personal instructions | [Documentation](https://code.claude.com/docs/en/memory) only: from 2.1.347 on those of the second folder. Claude Code reads none from a scratch folder, where this was tried |
| Signed thinking | It was sent along with the second login. [In another account the API leaves it out](https://platform.claude.com/docs/en/build-with-claude/preserved-thinking#account-bound-thinking) without an error. Not tried with the real API |
| Model and effort | The model stayed. The effort went from low to medium, as after any start, so AgentMind names it |
| `claude agents --json` | Lists the session only in the folder whose login runs it. A second program could write into it at the same time |
| A linked folder or a linked file | Both wrote the original. The program also has the sentence "this session's transcript is a symbolic link, which session storage does not read through" |

### One Codex session with two accounts

Tried on 29 December 2026 with Codex 0.180.0 on macOS, two made-up homes A and B without a login, and a stand-in for the server. The session began in A. B went on with `CODEX_HOME=B codex app-server -c sqlite_home="A" -c features.memories=false`, and `B/thread-writer-locks` was a link to that of A.

| Question | What happened |
|---|---|
| Which file is written, and does the id stay | The original file, and the same id. A then had every message |
| Two that write | Refused from both sides with "already has an active writer", also during a turn |
| After a crash (`SIGKILL`) | The other side went on at once |
| Without the shared locks | Both wrote into one session |
| Without `sqlite_home` | "no rollout found", also by path |
| A branch | "missing source rollout", until the file of its beginning was linked into `B/archived_sessions`. `thread/fork` works in A only, so AgentMind makes a copy there |
| New sessions of B | They lie in B |
| Windows | Only read: the lock is that of `File::try_lock`, and a junction needs no special rights |

**Encrypted reasoning.** The server answers `400` with the code `invalid_encrypted_content` when it cannot open the reasoning of another provider or organization ([53713](https://github.com/openai/codex/issues/53713), [13724](https://github.com/openai/codex/issues/13724)). Codex has no option to leave it out. OpenAI wrote that the key depends on the account signed in with, and a contributor reported that two ChatGPT logins went on without a refusal in 0.147.0. With a stand-in that refused it, the turn failed, the transcript kept the message, and A went on. So AgentMind says that nothing is lost, and offers a new session with a quote. Two real logins were not tried.

### Copilot and Grok Build

Tried on the same day in made-up homes with stand-ins for the servers.

| | Copilot 1.0.129 | Grok Build 2.0.25 |
|---|---|---|
| How | `COPILOT_HOME=B`, and `B/session-state/<id>` is a link to that of A | `GROK_HOME=A` and `GROK_AUTH_PATH=B/auth.json` |
| The same id, file and history | Yes, and A went on afterwards | Yes, and A went on afterwards |
| After a crash | A went on | A went on |
| Two that write | Copilot itself allows it. Its `inuse.<process>.lock` lies in the shared folder, and AgentMind refuses by that | The record of open sessions lies in `GROK_HOME`, which is the same |
| The login of A | Not touched. A made-up login of A did not count in B | Not touched. Sign-in and sign-out wrote only the named file |

### Whose login it is

Checked on 28 December 2026. AgentMind asks the provider's own program, in the background, when Settings > Providers is open, and for the chosen provider while its menu on New task is. A yes is good for five minutes. Nothing here starts a turn, opens a login file or returns a token.

| Agent | Asked | What it says | How it was checked |
|---|---|---|---|
| OpenCode | [`GET /api/integration`](https://opencode.ai/docs/build/api) of its running server, else [`opencode auth list --format json`](https://opencode.ai/docs/cli/providers/) with `--standalone`, which leaves no server behind | The providers of models with a login, and [the label of each](https://github.com/anomalyco/opencode/blob/a8fe768419b218adf18861efc1f11dd5c4de6dad/packages/schema/src/connection.ts). That is an address only with a few, such as Google. The active one comes first | 2.6.7 in a made-up home, signed out and with made-up keys |
| Copilot in the terminal | [`auth.getStatus`](https://github.com/github/copilot-sdk/blob/82226c0df8d1eef20b38c42a00b46869c9f3e6cc/nodejs/src/types.ts#L3928) of `copilot --headless --stdio`, as its public SDK does | The GitHub name in `login` | Source of the SDK and a stand-in. Not run |
| Copilot in VS Code | Nothing | VS Code owns the login. The [agent host](https://github.com/microsoft/agent-host-protocol/blob/47e5e83367002182b13cbd5acb6587790edda77a/docs/specification/authentication.md) has only an `accountId` without a meaning | Its specification |
| Cursor | [`cursor-agent status`](https://cursor.com/docs/cli/reference/parameters) with `--format json` | Name and address in `userInfo` | 2026.11.22 signed out in a made-up home. The rest was read in the installed program |
| Grok Build | `grok whoami --format json`. Its help says "the options and output follow `agent status`" | The same form as Cursor. Version 1 does not know the command, so AgentMind says that it does not tell | 2.0.25 signed out in a made-up home |
| Kiro | [`kiro-cli whoami`](https://kiro.dev/docs/reference/cli-commands/) | The way of signing in, and mostly the address | Documentation. Not run |
| Antigravity | [`agy login --status`](https://antigravity.google/docs/cli/reference) | Only whether somebody is signed in, by its exit code | Documentation. Not run |
| Cline | Nothing | AgentMind only reads its sessions | |

No server over the Agent Client Protocol was found that offers [`auth/status`](https://agentclientprotocol.com/protocol/v1/authentication).

**What a separate folder controls.** [AgentMind removes the credential variables that it knows](../crates/messaging/src/accounts.rs) when starting an added account. Check the remaining configuration before relying on a folder alone.

- Claude Code gives [cloud provider credentials](https://code.claude.com/docs/en/authentication#authentication-precedence) priority when Bedrock, Vertex or Foundry is enabled. [`CLAUDE_CODE_EFFORT_LEVEL`](https://code.claude.com/docs/en/model-config) takes precedence over a session choice. Since [2.1.347](https://code.claude.com/docs/en/memory) the added account can also miss the usual personal instructions and rules, and the question before a switch says so. Sharing those files with another account needs a separate decision.
- Codex lets [`CODEX_SQLITE_HOME` or `sqlite_home`](https://learn.chatgpt.com/docs/config-file/environment-variables) place the SQLite state outside the account's home. The config setting takes priority.

Sharing a transcript with another account can send history to another organization. A transcript copy can also put the same ID in two homes. No test used two real logins.

## Checks before sending

[ACP v1](https://agentclientprotocol.com/protocol/v1/session-config-options) allows changes while an agent works. Each agent determines when it uses them. Only agents advertising `sessionCapabilities.options` accept `session/options` and initial `configOptions`. Use the agent's option order. Setup can silently ignore an unavailable value. Read back the resulting choices, including any changes to the available efforts after a model change. [`auth/status`](https://agentclientprotocol.com/protocol/v1/authentication) is also optional. Its account list is for display only.

ACP treats categories as hints. [AgentMind looks up options by category](../crates/messaging/src/acp/now/offers.rs) and falls back to the older model and mode lists. This matters when a server omits categories and supplies no older list.

These checks used the 0.8.3 Rust code on macOS in an isolated copy with made-up sessions and stand-ins. The results describe AgentMind. No live provider was asked to reproduce a fault.

| Check | Result |
|---|---|
| Choose the same model through a different OpenCode integration, with unchanged effort | The [reader](../crates/graph/src/opencode/messages.rs) keeps the model ID without the provider. [Name comparison](../crates/desktop/src/task.rs) ignored the provider suffix, so [the draft](../crates/desktop/src/drafts/choices.rs) dropped the explicit choice. Since then the draft compares the ids, and keeps the choice when the record does not name the provider. |
| Change the model and choose Plan in one message | The [draft](../crates/desktop/src/drafts/choices.rs) compares the whole outgoing choice with one whose mode is empty. After the record shows the new model it can still be sent again. The model-only control cleared normally. Both are settled apart since. |
| Report the requested model on opening an ACP session while the worker uses a different one | [AgentMind skips the update](../crates/messaging/src/acp/now/offers.rs). The stand-in reported `small` and received the prompt on `big`. This simulates the risk in Copilot report 5363. Fixed on 29 December 2026: a chosen model and effort are always set. |
| Return the old model in a successful ACP option response | [AgentMind records the response](../crates/messaging/src/acp/now/offers.rs) and [still sends the prompt](../crates/messaging/src/acp/session.rs). The stand-in received it on the old model. This differs from a server falsely reporting that the requested model is active. Fixed on 29 December 2026: after all changes the reported model, effort and mode must be the chosen ones, or nothing is sent. |
| Omit only the optional category from the ACP model option | AgentMind refused the explicit model and withheld the prompt. With the category present the same selection and message succeeded. |
| Confirm a Claude Code model after 11 seconds | AgentMind reported failure after [10 seconds](../crates/messaging/src/agents.rs) and withheld the message. The stand-in confirmed a second later. [Claude Code allows 15 seconds](https://code.claude.com/docs/en/errors). An immediate confirmation delivered the message. Fixed on 29 December 2026: AgentMind waits 30 seconds. |
| Restart or refresh the list of models | A restart kept the text and the original session's pending model, but lost the other agent and its selection (kept since 29 December 2026). A list error suppressed the pending choice. An unavailable effort disappeared even when its model stayed. Since then both hold the message back with the reason. |
