# 34: Follow-ups to Claude Code without a manual installation

**What to build:** Whoever opens a Claude Code session in AgentMind can write to it, after one click at most.

**Blocked by:** `prompt-window`, which changes the same box

**Status:** claimed

The owner tried the installed app with real sessions on 25 December 2026. The board and the conversation updated live, and the sub-agents were there. But the prompt box only said "Install the AgentMind plugin in Claude Code to send follow-ups here." They ask why that is needed at all.

- [x] It is looked up again, with links, whether an open session can take a prompt from outside without anything installed, also one in the VS Code extension
- [x] It is known whether a closed session can go on without the mod: yes. AgentMind does that with [issue 37](37-write-to-a-finished-session.md)
- [x] Where the mod stays necessary, the box has a button instead of an instruction: it says in one sentence what changes in Claude Code, installs the mod from inside the app after the click, and can take it away again in Settings > Agents
- [x] After the click the box waits for the mod: open sessions load it by themselves in 5 to 9 seconds. Only Claude Code before 2.1.339 needs `/reload-plugins`, and then the box says so
- [ ] The mod is updated together with the app

The click runs `App::add_claude_mod`. It was tried with a stand-in `claude` only (`fake_agents.rs`), never with a real installation from the app.

## Facts

- [The research](../follow-ups-research/claude-code.md) tried all of this on 25 December 2026. An open session still needs the mod: the only other way in tells Claude that the words are not the person's.
- Only Claude Code needs this. Codex, OpenCode and Copilot in VS Code take follow-ups through ways they have themselves.
- Reading needs no mod. Only writing into a session that is open does. [Decision 0003](../../../docs/adr/0003-queued-follow-ups.md) names the two other ways and why they were rejected.
- The mod is part of AgentMind and lies inside the app. It is no other service, and sends nothing over the internet.
