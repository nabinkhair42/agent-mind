# Modes of the agents

A mode says what an agent may do without a question, or how it goes about its work. Each agent has its own, and AgentMind shows the names that the agent uses itself. Looked up on 25 and 26 December 2026.

| Agent | What the prompt box offers | [Without checks](#without-checks) | New task | Next follow-up |
|---|---|---|---|---|
| Claude Code 2.1.352 | Manual, Accept edits, Plan, Auto | Bypass permissions | yes | a finished session, and one in the background; in one that is open in a window only Plan |
| Codex 0.180.0 | Read only, Workspace, Approve for me | Full access | yes | a finished session, one that AgentMind runs, or one in Codex's shared server |
| OpenCode 2.6.4 | its agents, such as Build and Plan, also the person's own | none of its own | yes | yes, while its server runs |
| Copilot in VS Code 1.151.1 | Interactive, Plan, Autopilot | Allow all | yes, while VS Code runs, where the program `copilot` is not installed | yes, while it is open in the editor |
| Copilot in the terminal | Interactive, Plan | Allow all | yes | a finished session, and one that AgentMind runs |
| Antigravity | Default, Accept edits, Auto, Plan | Always proceed | yes | the same |
| Kiro 3 | Default, Spec, Quick spec, Bug fix, Plan | Allow all | yes | the same |
| Cursor | Agent, Plan, Ask | not offered | yes | the same |
| Grok Build 2.0.25 | Agent, Plan, Ask | Always approve | yes | the same |

"Tried" below means with the real program, a made-up home and a stand-in model. The rest is from the documentation or the source, and was run with stand-ins only.

## Without checks

The agent does everything without asking. The mode stands last in the menu, in red, and asks before it is turned on. Who can choose it, and what a teammate and `agentmind tell` can still do then, is in [decision 0016](adr/0016-modes.md).

| Agent | How AgentMind sets it |
|---|---|
| Claude Code | [`--permission-mode bypassPermissions`](https://code.claude.com/docs/en/permission-modes) at a start |
| Codex | [`danger-full-access` with approval `never`](https://learn.chatgpt.com/docs/agent-approvals-security), as the profile `:danger-full-access` |
| Copilot in VS Code | [`autoApprove`](https://github.com/microsoft/vscode/blob/1.151.1/src/vs/platform/agentHost/common/agentHostSchema.ts) of the chat, called ["Allow all"](https://code.visualstudio.com/docs/agents/run/approvals) there |
| Copilot in the terminal | its session option [`allow_all`](https://github.com/github/copilot-cli/blob/main/changelog.md) |
| Antigravity | `agy acp --dangerously-skip-permissions`; its own name for the mode is "always-proceed" |
| Kiro | [`policyPreset: ["allow-all"]`](https://kiro.dev/docs/permissions) when the session opens, never saved |
| Grok Build | [`_meta.yoloMode`](https://github.com/xai-org/grok-build/blob/2bdd1d6a/crates/codegen/xai-grok-pager/docs/user-guide/15-agent-mode.md) when the session opens |

- **Claude Code can refuse it.** Until the person accepted its warning once, it starts nothing, and AgentMind says which command shows the warning. Where `disableBypassPermissionsMode` is set, it starts in another mode without a word; the menu then says that the mode was switched off. Both tried.
- **OpenCode** has no such mode. What its agents may do is in the person's own rules.
- **Cursor** has `--force` for its command line, but `cursor-agent acp --help` names no such option, and its server refuses a mode `yolo`.
- **Grok Build:** the guide of version 2 has `yoloMode` for `session/new`, `session/load` and `session/resume`, that of version 1 for `session/new` only. With the real 2.0.25 it was seen for a new session, and one that went on without it asked again. Version 1 may therefore go on asking in a finished session.
- A Codex session copied from one with Full access begins in Workspace.
- All but Claude Code were tested with stand-ins only.

## Fewer modes than usual

A session can offer fewer modes than its provider has. The menu then ends with one quiet line that says why, such as "Open in Claude Code. Change other modes there with Shift+Tab." Below it stands [Continue here](adr/0034-continue-here.md). While the session waits for that, the menu has all modes, and the chosen one goes with the next message.

## Not offered

- **Autopilot** in Copilot's command line, where it also allows everything, and **Autonomous** in Kiro. A session that comes back in one is set to the mode that asks.
- **Don't ask** in Claude Code. It refuses all that the person has not allowed by a rule of their own, and [no menu of Claude Code has it](https://code.claude.com/docs/en/permission-modes).
- **Plan in Codex.** It is not a permission but a collaboration mode. Only the shared server takes it, and it wants the model with it.

## Claude Code

Its own windows show the mode [at the prompt box](https://code.claude.com/docs/en/permission-modes), and Shift+Tab changes it in a terminal.

- **Set:** `--permission-mode <mode>` (`claude --help`), at the start of [its own program](agents.md#the-direct-line-to-claude-code), and `set_permission_mode` while that runs. AgentMind writes `default` for Manual, as the transcript does.
- **At once:** in a session that AgentMind runs, another mode counts for the turn that runs too. Elsewhere it comes with the next message.
- **Read:** `permissionMode` on the newest prompt of the transcript, or on a later choice ([two apps write an old one behind it](agents.md#the-direct-line-to-claude-code)).
- **In Claude Code's own background:** when it is free, it is stopped there and goes on in a program of AgentMind in the other mode, as the same session.
- **Open in a window of the person:** the add-on can turn on Plan with `/plan` and nothing else (tried). Out of Plan, and into any other mode, only Shift+Tab leads. Closing the window to start the session again is no way.
- Without a choice, a task begins in the person's own default. Since 2.1.283 that is Auto until they choose another.

## Codex

The app and the editor have [a menu below the prompt box](https://learn.chatgpt.com/docs/agent-approvals-security), and the terminal has `/permissions`. The names here are those of the terminal's status line, and "Approve for me" is the one of the menu.

| Mode | `sandbox_mode` | `approval_policy` | `approvals_reviewer` |
|---|---|---|---|
| Read only | `read-only` | `on-request` | `user` |
| Workspace | `workspace-write` | `on-request` | `user` |
| Approve for me | `workspace-write` | `on-request` | `auto_review` |

- **Set:** [`thread/settings/update`](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/app-server/README.md) with `permissions` (`:read-only` or `:workspace`), `approvalPolicy` and `approvalsReviewer`, before the message, in a [program of AgentMind](agents.md#the-direct-line-to-codex) and in the shared server alike. Tried in the shared server; it refuses a profile that it does not know.
- **Read:** the newest [`turn_context`](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/protocol/src/protocol.rs) of the transcript.
- What the mode does not allow is asked, and the person answers in AgentMind. In "Approve for me" the [review](https://learn.chatgpt.com/docs/sandboxing/auto-review) decides. A task that a teammate starts asks nobody: what its sandbox does not allow fails.
- **A mode takes the place of the person's own [permission profile](https://learn.chatgpt.com/docs/permissions).** Tried: after Read only, a session could read a path that the own profile denied. So only the person chooses a mode, never a teammate. For a session with an own profile AgentMind shows no mode.

## OpenCode

[Its agents are its modes](https://opencode.ai/docs/agents/), and Tab changes them. The list is `GET /api/agent` for the folder of the session: those with `mode` `primary` or `all` that are not hidden.

- **Set:** [`POST /api/session/<id>/agent`](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/protocol/src/groups/session.ts) before the message. It counts from the next answer on.
- **Read:** `agent` of the session.

## Copilot

- **In VS Code** a session of the agent host has [`mode`](https://github.com/microsoft/vscode/blob/1.151.1/src/vs/platform/agentHost/common/agentHostSchema.ts) in the settings of its chat. AgentMind changes it with `chat/configChanged`, looks at the chat once more, and sends the message only when the mode is there. `autoApprove` is a setting of its own. It changes only when the person turns "Allow all" on, or chooses another mode after it.
- Ask, Edit and Agent belong to the editor's own chats, which AgentMind does not see.
- **In the terminal** [Shift+Tab and `--mode`](https://docs.github.com/en/copilot/concepts/agents/copilot-cli/about-copilot-cli) change it. AgentMind sets it as below. Of a session that it does not run, it takes the mode from the last `session.mode_changed`.

## Over the Agent Client Protocol

Copilot in the terminal, Antigravity, Kiro, Cursor and version 2 of Grok Build name their modes when a session opens. AgentMind offers those, also one that it does not know, under the name that the server gives it. One whose id or name says that it asks nothing, such as "yolo" or "Run everything", is left out. It sets one with [`session/set_config_option`](https://agentclientprotocol.com/protocol/session-config-options) or, where the server has the older form, [`session/set_mode`](https://agentclientprotocol.com/protocol/session-modes). A mode that the server does not have fails before anything is sent. Setting one was tried with the real Cursor 2026.11.22 and Grok Build 2.0.25 without a login, the rest with stand-ins.

- **At once:** in a session that AgentMind runs, another mode is set when the person chooses it, also while a turn runs or a question is open, as [the protocol allows](https://agentclientprotocol.com/protocol/session-modes). The open question stays. A server that refuses it gets the mode with the next message. Into and out of the mode without checks it always comes with the next message.
- **A new task and a finished session** offer AgentMind's own list, because no server runs that could name more.
- **Version 1 of Grok Build** names no modes. One that was chosen for a finished session fails with "Grok Build does not offer this mode here, so nothing was sent."

- **Copilot** has a second option `allow_all`, which stays from an earlier run. AgentMind switches it off before it sends anything, unless the person turned it on here for this session.
- **Kiro** shows `vibe` as Default. The person's own agents are modes there too, and are offered while AgentMind runs the session.
- Of a finished session AgentMind does not know the mode. Without a choice it goes on as the server opens it.

## Another computer

[Decision 0016](adr/0016-modes.md): a mode goes only to a computer that calls this one "My device". That computer looks at it again when it arrives and when it is sent. What is chosen for the next message, a mode or a model, shows on all devices of the person ([decision 0031](adr/0031-one-choice-on-all-devices.md)), and the one without checks in red on each.
