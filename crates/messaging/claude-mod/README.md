# AgentMind add-on for Claude Code

Claude Code calls it a plugin with a mod inside; AgentMind calls it an add-on.

AgentMind keeps a queue of follow-ups for each session. This plugin runs inside a Claude Code session, asks the `agentmind` command for the next follow-up when the session is ready, and submits it. A follow-up never interrupts a turn: one that you send "now", or that another of your sessions sends, is read after the present step. Only the Stop button of AgentMind ends a turn, and only the one that was running when you clicked it, with the command that it runs. When you choose another model there, the plugin sends each step of this session with it and leaves your default as it is. While a page of AgentMind shows the session, the plugin also passes on what Claude thinks, writes and does, and the word that Claude Code shows meanwhile, on this computer only. After an answer it tells AgentMind how much of the subscription is used. One `agentmind` program runs beside each session and says when a follow-up is in the queue. Where that is not possible, before Claude Code 2.1.336, the plugin looks for one small file in `~/.agentmind/claude` every two seconds.

The skill `sessions` tells Claude how to find another session when you speak of one, as in "ask the sign-in session". It adds one sentence to the context.

A finished session needs no installation: AgentMind gives it a copy of this plugin when a follow-up starts it again. So do the sessions that AgentMind starts for a new task.

It needs Claude Code 2.1.333 or later: older versions do not tell a plugin whether the session is idle, so nothing would ever be sent. From version 2.1.323 on, Claude Code itself refuses to load the plugin when it is too old for it. Claude Code's documentation says that plugins like this one also run in the Code tab of the Claude desktop app, except in WSL and SSH sessions, and in the VS Code extension.

## Install

In the installed app, click "Add it" in the box of an open Claude Code session or in Settings > Providers. "Remove the add-on" there takes it away. An installed AgentMind takes over an add-on that came from another folder or an older version when it starts. By hand:

Use the full path of your `agentmind` command, because apps opened from the Dock do not see your shell's PATH.

```bash
claude plugin install agentmind --marketplace /path/to/agentmind/crates/messaging/claude-mod --config program=/full/path/to/agentmind
```

This changes your Claude Code settings (`~/.claude/settings.json`). Sessions that are already open load it by themselves within seconds. Before Claude Code 2.1.339 you have to type `/reload-plugins` in them.

## Uninstall

```bash
claude plugin uninstall agentmind@agentmind
claude plugin marketplace remove agentmind
```

## Test

```bash
claude plugin test /path/to/agentmind/crates/messaging/claude-mod
```
