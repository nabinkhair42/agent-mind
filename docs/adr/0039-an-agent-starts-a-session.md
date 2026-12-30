# An agent begins a session after the person said yes

> Changed by [decision 0048](0048-a-task-until-its-end-was-heard.md): how many work at the same time is the person's choice, 4 until they choose, up to 12.

An agent can begin a new session: `agentmind start "<task>"`, or the tool `start_session` (29 December 2026). What it leaves out is what the person chose last for a new task. It gets the session and a number such as `tell:42`. The task is the first message of an [exchange](0036-two-sessions-talk.md), so both can write in it, and the end of the work comes back as with `tell`. The header of the new session says "Started by" and which one.

**A new session costs credit, runs commands and may ask things, so the person decides.**

- **Every session is asked for in the window,** with the whole task, the provider, the account, the model, the mode, the folder and the device: "Start", "Not now" or "Always for this session". Nothing starts before the click. The command waits 90 seconds and the tool 45. After that the question stays for ten minutes, and the agent hears of the start with a message.
- **"Always"** ends in the menu of the session: "Ask before it starts sessions". It never holds for a mode without checks. For a session in a program that AgentMind did not start it is also the yes to that program, so it holds as long as the yes for a control room in [decision 0038](0038-the-control-room.md).
- **A control room with its key starts without a question,** in the projects that it leads, and without checks only when the person allowed that. In a folder where no agent has worked before the person is asked all the same.
- **Never for a teammate, and never on their device.** On the person's other device it starts like a task that they typed here. An account can only be named on this device, and a worktree only made here ([decision 0008](0008-worktrees.md)). `--worktree <name>` gives the new branch its name, which begins at the branch that is checked out.
- **Ten in an hour from one session, and four that work at the same time.** Those that work take memory and credit and want answers, so four is what protects the person. The ten only end a loop of short ones.

## Considered options

- **Every agent may start sessions, as it may start sub-agents:** rejected. A sub-agent lives in the rights and the sight of its session. A new session has its own.
- **Only the control room:** rejected. A person may well say yes once.
- **The question only in the conversation of the session that asks:** rejected. Nobody may have that page open. Since [decision 0042](0042-suggested-tasks.md) it stands there too, and while that page is on the screen the dialog does not come.

## Consequences

- `agentmind run` has no window, so there only a control room and an "Always" start something.
- When the window is closed, the question comes when it is opened again within ten minutes. No notice of the system tells of it.
- A task without a project has no folder yet. When that was chosen last, the folder of the session that asks is taken.

## With each provider

| Provider | On this device | On the person's other device |
|---|---|---|
| Claude Code | yes | yes |
| Codex | yes | yes |
| OpenCode | yes | yes |
| Copilot | yes. In VS Code while that runs, else in a terminal | yes |
| Cursor, Antigravity, Kiro, Grok Build | yes, over the Agent Client Protocol | yes |
| Cline | no: AgentMind starts no task with it ([why](../providers/cline.md#why-nothing-is-sent)) | no |

Each has to be installed and signed in there, and Claude Code has to trust the folder. Otherwise the agent hears the reason.
