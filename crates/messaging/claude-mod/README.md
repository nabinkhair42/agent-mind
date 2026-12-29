# AgentMind add-on for Claude Code

Claude Code calls it a plugin with a mod inside. AgentMind calls it an add-on.

It runs inside an open Claude Code session and does this for AgentMind, on this computer only:

- It asks the `agentmind` command for the next follow-up when the session is ready, and submits it. A follow-up never interrupts a turn. One that you send "now", or that another of your sessions sends, is read after the present step.
- The Stop button of AgentMind ends the turn that ran when you clicked it, with the command that it runs.
- When you choose another model in AgentMind, it sends each step of this session with it and leaves your default as it is.
- While a page of AgentMind shows the session, it passes on what Claude thinks, writes and does.
- After an answer it tells how much of your subscription is used.
- The skill `sessions` tells Claude how to find another session when you speak of one. It adds one sentence to the context.

One `agentmind` program runs beside each session. A finished session and a new task need no installation: AgentMind gives them a copy of the add-on.

It needs Claude Code 2.1.333 or later. By Claude Code's documentation it also runs in the Code tab of the desktop app, except in WSL and SSH sessions, and in the VS Code extension.

## Install

In the installed app, click "Add it" above the box of an open Claude Code session, or in Settings > Providers. "Remove the add-on" there takes it away. By hand, with the full path of `agentmind`, because apps opened from the Dock do not see your shell's PATH:

```bash
claude plugin install agentmind --marketplace /path/to/agentmind/crates/messaging/claude-mod --config program=/full/path/to/agentmind
```

This changes your Claude Code settings (`~/.claude/settings.json`). Open sessions load it within seconds. Before Claude Code 2.1.339 you have to type `/reload-plugins` in them.

## Uninstall

```bash
claude plugin uninstall agentmind@agentmind
claude plugin marketplace remove agentmind
```

## Test

```bash
claude plugin test /path/to/agentmind/crates/messaging/claude-mod
```
