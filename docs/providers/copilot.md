# GitHub Copilot

What Copilot does that our code cannot tell you. [Working with the agents](../agents.md) has what holds for every provider. Copilot runs in two places, and they have little in common but the transcript.

"Tried" means a made-up home and a stand-in model, with the agent host of VS Code 1.151.1 or Copilot CLI 1.0.129 (December 2026).

## Transcript

`~/.copilot/session-state/<id>/events.jsonl` for both. `COPILOT_HOME` moves it. In `workspace.yaml` beside it, `client_name` is `vscode-agent-host` for one of VS Code.

- One file holds the session and all its sub-agents. Rows of a sub-agent have an `agentId` ([public types](https://github.com/github/copilot-sdk/blob/main/nodejs/src/generated/session-events.ts)). Never tried with a real sub-agent.
- Nothing was found that marks a session which another one began. `detachedFromSpawningParentSessionId` in `session.start` is for one that goes on with the context of its parent, such as at its shutdown ([public types](https://github.com/github/copilot-sdk/blob/0eca029279ab/nodejs/src/generated/session-events.ts), 30 December 2026). AgentMind does not read it.
- **Text that a hook adds at the end of a turn is stored like typed text.** AgentMind cannot tell them apart.
- `session.shutdown` ends the turn when Copilot is closed. After a crash in a tool the page shows the tool for an hour.
- Tokens: `session.usage_record` for each answer in newer versions. Older ones have only sums for the whole session in `session.shutdown`, which count only while there is no record. `inputTokens` includes the cache.

## In VS Code

VS Code's agent host speaks the [Agent Host Protocol](https://microsoft.github.io/agent-host-protocol/reference/chat.html). Its address and a token are in `agent-host/local-endpoint/entries/` in VS Code's user data. **The token is as secret as a password.** A host that quit can leave its file. Code: `crates/messaging/src/vscode.rs`.

- **It works only while VS Code runs.** Else a follow-up waits. `code agent host` is no way around that: it has other sessions and no login.
- The program calls the provider `copilotcli`, the documentation `copilot`.
- **The id of the transcript is only in an answered turn** (`usage._meta["vscode.modelCall"].sdkSessionId`, not documented). So a new session shows as Finished until its first answer, and AgentMind waits up to 30 seconds for a new task.
- The host also lists Claude and Codex sessions. AgentMind leaves them out.
- While somebody is subscribed, the host keeps the session loaded and warns whoever opens it in a terminal. So AgentMind unsubscribes when the page closes.
- An action to a chat that does not exist gets no error, so subscribe first.
- **The same message id sent again after it started runs a second time.** When an answer is lost, AgentMind looks into the chat, and else says that the message may have arrived.
- A message without an `agent` takes the person's custom agent away. AgentMind copies it from the latest turn.
- After an error such as used-up credit the host takes messages and starts none, without a word. AgentMind sends nothing then. `chat/turnResume` repeats the failed turn.
- When the person stops the turn, a "Send now" message is thrown away.
- A stop ends whatever runs in that chat, so AgentMind looks at `activeTurn` first.
- "For this session" is `allow-session`. `allow-always-rules:` goes into the settings and is never sent. A plan can be approved here, but Autopilot is left out.
- **An unknown model is ignored without a word** ([source](https://github.com/microsoft/vscode/blob/1.151.1/src/vs/platform/agentHost/node/agentSideEffects.ts)). So AgentMind compares the choice with the host's list right before it sends.
- Modes are Interactive, Plan and Autopilot. "Allow all" is a setting of its own, `autoApprove`. Ask, Edit and Agent belong to the editor's own chats, which AgentMind does not see.
- The host waits only 300 ms for its list of commands, so the first answer can be empty. Commands that switch a permission or a mode are left out (from the source).
- A new task without `isolation: "folder"` gets a worktree of the host's own.
- VS Code owns the login, so it is changed there. The request `getNetworkDiagnosticsInfo` has the GitHub user name in `account`, when the host knows it ([source of 1.151.1](https://github.com/microsoft/vscode/blob/1.151.1/src/vs/platform/agentHost/common/agentService.ts#L839), not tried, and not in the published protocol). **Its `proxyEnv` and `proxySettings` can hold passwords**, and it can ask GitHub. AgentMind does not use it yet.
- Commands in the background come from `backgroundWork` of the chat. One ends only where its entry names `vscode/stopBackgroundWork`. For the card a chat is read when it works, had one, or has a new `modifiedAt`, on the line that lists the sessions and for two seconds at most.
- **When VS Code ends in the middle of a turn, the session says so, and its queue waits for the person**, also after VS Code runs again. AgentMind goes by its own note that the turn ran and by the transcript, which shows the last answer, a stop or an error. The note goes away when the session works again. Tried only with a stand-in.

Forks in VS Code:

- A copy moves to a session of its own only where the person switched on `chatMoves.enabled`. Else it stays a second chat of the old session.
- Turns have other names after each start. So AgentMind finds the turn by its time and its words, counts the turns of the copy, and throws a wrong one away.
- A chat whose last model came from the person's own server (`modelsource~…`) cannot be copied. AgentMind shows the error.

## In the terminal

`copilot --acp --stdio`, over the [Agent Client Protocol](acp.md). All sessions of the terminal go on, once they are closed. A new Copilot task goes here, and to VS Code only where `copilot` is not installed. A finished session of the terminal on another device without that command says so from 0.9.2 on. An older AgentMind there does not tell it from one of VS Code.

- **Nothing goes into a session that is open in a terminal.** `inuse.<pid>.lock` beside the transcript says that one is (not documented). Two ways were tried:

| Way | While it works | While it is idle | Catch |
|---|---|---|---|
| An extension that calls `session.send` | sent after the turn | sent at once | JavaScript, only with `--experimental`, and Copilot asks first |
| The hook `agentStop` | sent after the turn | not before another turn ends | stored as if the person typed it |

  The extension is the one to build, once Copilot no longer calls extensions experimental.
- "Send now" is `_session/steering`. A second prompt would cut the turn off.
- Modes are Interactive and Plan. The option `allow_all` stays from an earlier run, so AgentMind switches it off before it sends anything, unless the person turned it on here.
- [Report 5363](https://github.com/github/copilot-cli/issues/5363) describes a new session that names the wrong model. So AgentMind sets a chosen model also when it is the reported one.
- A command in the background shows in the tab from the transcript, with what the agent read of it. Nobody hears of its end over the protocol, so the card says nothing, and the program is kept for 12 hours. **Only its agent can end one.**
- A "no" to a question ends the turn with the same `abort` as a stop, after `denied-interactively-by-user`. It is no stop, unless the same agent said or was allowed something in between. The reader looks back for it in the transcript, because it can come between the two rows.
- `/fork` works only inside the terminal.
- Whose login it is comes from `auth.getStatus` of `copilot --headless --stdio` (source of the SDK and a stand-in only).

Accounts, tried with 1.0.129 in made-up homes ([decision 0040](../adr/0040-the-same-session-for-every-provider.md)):

- A second account is another folder in `COPILOT_HOME`. Tokens lie in the system store by GitHub account.
- **Without a login in that folder Copilot takes the one of `gh`.** So AgentMind asks first and refuses. `COPILOT_GITHUB_TOKEN`, `GH_TOKEN` and `GITHUB_TOKEN` beat the folder.
- The same session goes on when `session-state/<id>` is a link in the other home. Copilot itself loads a session that another program has open. Its `inuse` file lies in the shared folder, and AgentMind refuses by that.
- `/user switch` changes the login inside the terminal, and [can end in an error](https://github.com/github/copilot-cli/issues/4791). AgentMind does not use it.
- Whether the model and the effort come back after a switch was not checked.
