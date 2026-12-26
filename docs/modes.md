# Modes of the agents

A mode says what an agent may do without a question, or how it goes about its work. Each agent has its own, and AgentMind shows the names that the agent uses itself. Looked up on 25 and 26 December 2026.

| Agent | What the prompt box offers | New task | Next follow-up |
|---|---|---|---|
| Claude Code 2.1.352 | Manual, Accept edits, Plan, Auto | yes | a finished session, and one in the background; in one that is open in a window only Plan |
| Codex 0.178.0 | Read only, Workspace, Approve for me | yes | a finished session, or one in Codex's shared server |
| OpenCode 2.6.4 | its agents, such as Build and Plan, also the person's own | yes | yes, while its server runs |
| Copilot in VS Code 1.151.1 | Interactive, Plan, Autopilot | yes, while VS Code runs, where the program `copilot` is not installed | yes, while it is open in the editor |
| Copilot in the terminal | Interactive, Plan | yes | a finished session, and one that AgentMind runs |
| Antigravity | Default, Accept edits, Auto, Plan | yes | the same |
| Kiro 3 | Default, Spec, Quick spec, Bug fix, Plan | yes | the same |
| Cursor | Agent, Plan, Ask | yes | the same |

"Tried" below means with the real program, a made-up home and a stand-in model. The rest is from the documentation or the source, and was run with stand-ins only.

## Not offered

- **Modes without any check:** Bypass permissions in Claude Code, Full access in Codex, and "Allow all" in VS Code. Nobody would stop a mistake. A session that is in one shows its name.
- **Autopilot** in Copilot's command line, where it also allows everything, and **Autonomous** in Kiro. A session that comes back in one is set to the mode that asks.
- **Don't ask** in Claude Code. It refuses all that the person has not allowed by a rule of their own, and [no menu of Claude Code has it](https://code.claude.com/docs/en/permission-modes).
- **Plan in Codex.** It is not a permission but a collaboration mode. Only the shared server takes it, and it wants the model with it.

## Claude Code

Its own windows show the mode [at the prompt box](https://code.claude.com/docs/en/permission-modes), and Shift+Tab changes it in a terminal.

- **Set:** `--permission-mode <mode>` (`claude --help`), at a start with `--bg` and beside `--resume <id> --bg`. AgentMind writes `default` for Manual, as the transcript does.
- **Read:** `permissionMode` on the newest row of the transcript that has one.
- **In the background,** so also each task that AgentMind started: when it is free, it is taken out of Claude Code's list and started again in the other mode, as the same session. [How, and when not](agents.md#models-and-efforts).
- **Open in a window of the person:** the add-on can turn on Plan with `/plan` and nothing else (tried). Out of Plan, and into any other mode, only Shift+Tab leads. Closing the window to start the session again is no way.
- Without a choice, a task in the background begins in the person's own default. Since 2.1.283 that is Auto until they choose another.

## Codex

The app and the editor have [a menu below the prompt box](https://learn.chatgpt.com/docs/agent-approvals-security), and the terminal has `/permissions`. The names here are those of the terminal's status line, and "Approve for me" is the one of the menu.

| Mode | `sandbox_mode` | `approval_policy` | `approvals_reviewer` |
|---|---|---|---|
| Read only | `read-only` | `on-request` | `user` |
| Workspace | `workspace-write` | `on-request` | `user` |
| Approve for me | `workspace-write` | `on-request` | `auto_review` |

- **Set:** `-c <key>="<value>"` for each of the three, at `codex exec` and at `codex exec resume`. Tried: the session keeps them at the next resume without options.
- **In the shared server:** [`thread/settings/update`](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/app-server/README.md) with `permissions` (`:read-only` or `:workspace`), `approvalPolicy` and `approvalsReviewer`. Tried; it refuses a profile that it does not know.
- **Read:** the newest [`turn_context`](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/protocol/src/protocol.rs) of the transcript.
- In `codex exec` nobody can answer. What needs a permission is refused in Read only and Workspace. The [review](https://learn.chatgpt.com/docs/sandboxing/auto-review) of "Approve for me" can allow it.
- **A mode takes the place of the person's own [permission profile](https://learn.chatgpt.com/docs/permissions).** Tried: after Read only, a session could read a path that the own profile denied. So only the person chooses a mode, never a teammate. For a session with an own profile AgentMind shows no mode.

## OpenCode

[Its agents are its modes](https://opencode.ai/docs/agents/), and Tab changes them. The list is `GET /api/agent` for the folder of the session: those with `mode` `primary` or `all` that are not hidden.

- **Set:** [`POST /api/session/<id>/agent`](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/protocol/src/groups/session.ts) before the message. It counts from the next answer on.
- **Read:** `agent` of the session.

## Copilot

- **In VS Code** a session of the agent host has [`mode`](https://github.com/microsoft/vscode/blob/1.151.1/src/vs/platform/agentHost/common/agentHostSchema.ts) in the settings of its chat. AgentMind changes it with `chat/configChanged`, looks at the chat once more, and sends the message only when the mode is there. `autoApprove` is a setting of its own and stays as it is.
- Ask, Edit and Agent belong to the editor's own chats, which AgentMind does not see.
- **In the terminal** [Shift+Tab and `--mode`](https://docs.github.com/en/copilot/concepts/agents/copilot-cli/about-copilot-cli) change it. AgentMind sets it as below. Of a session that it does not run, it takes the mode from the last `session.mode_changed`.

## Over the Agent Client Protocol

Copilot in the terminal, Antigravity, Kiro and Cursor name their modes when a session opens. AgentMind offers those of its own list that the server names too, and sets one with [`session/set_config_option`](https://agentclientprotocol.com/protocol/session-config-options) or, where the server has the older form, [`session/set_mode`](https://agentclientprotocol.com/protocol/session-modes). A mode that the server does not have fails before anything is sent. Not tried with the real programs.

- **Copilot** has a second option `allow_all`, which stays from an earlier run. AgentMind switches it off before it sends anything.
- **Kiro** shows `vibe` as Default. The person's own agents are modes there too. AgentMind shows the name of one that is on, and does not offer them.
- Of a finished session AgentMind does not know the mode. Without a choice it goes on as the server opens it.

## Another computer

[Decision 0016](adr/0016-modes.md): a mode goes only to a computer that calls this one "My device". That computer looks at it again when it arrives and when it is sent.
