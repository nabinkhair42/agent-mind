# 35: Follow-ups and answers feel as smooth as in the agent itself

**What to build:** Whoever writes to a session in AgentMind sees the message arrive, the agent think and the answer grow, as in the agent's own window.

**Blocked by:** the research below; then `prompt-engine` and `prompt-window`, which change the same parts

**Status:** claimed

The owner sent two follow-ups to GitHub Copilot in VS Code from the installed app on 25 December 2026. Both arrived and were answered: the first real follow-ups. But it did not feel smooth. VS Code showed the thinking with a title and its time, let the words come one after another, and showed the time and duration of the turn. AgentMind showed only the finished answer.

- [x] Research for OpenCode and Copilot, tried with stand-in models: [the report](../follow-ups-research/opencode-and-copilot.md)
- [x] Research for Claude Code, tried with a stand-in model: [the report](../follow-ups-research/claude-code.md)
- [x] Research for Codex, tried with a stand-in model: [the report](../follow-ups-research/codex.md). It covers the best way in for every kind of session, and whether its thinking and words can be followed live
- [x] Research: how the best other products do it, and what they show between Enter and the first word: [the report](../follow-ups-research/other-products.md)
- [x] Research for Antigravity, Kiro and Replit, and for protocols that several agents share: [the report](../follow-ups-research/antigravity-kiro-replit-protocols.md)
- [x] Our own path is followed from Enter to the agent's first word, and every way to lose a message is known: [the report](../follow-ups-research/our-own-path.md). Read in the code; no time was measured
- [ ] A plan from it, which the owner sees before it is built
- [ ] The message is on the screen from Enter on, and stays until the agent has written it: "Given to Codex, not started yet"
- [ ] Enter always works and empties the box at once. When it fails, the text comes back. Drafts survive a restart
- [ ] The box is closed only when an agent can truly not take a message. An agent that did not answer once does not make its sessions "finished"
- [ ] A session that the person stopped in Claude Code says that it waits for them
- [ ] A session that becomes free gets its follow-up at once, and one slow agent holds up no other
- [ ] Thinking is shown for every agent that gives it: one quiet line with its title and time, which opens
- [ ] Words appear as they come, where the agent allows a second program to follow. Elsewhere the page says that the agent is at work
- [ ] **Sub-agents are as live as the session.** An open sub-agent shows its thinking, its words and what it does at the moment, and its row in the list says the step it is at. The owner asked for this on 25 December 2026
- [ ] The time and duration of a turn are shown
- [ ] Streamed text passes the secret filter too, also when a secret comes in two pieces

Claude Code, on branch `claude-sessions` (25 December 2026): a session with the mod passes thinking, words and tools on piece by piece, a waiting follow-up can go into the running turn, and a follow-up leaves as soon as the session is free. Sub-agents are left out of the stream.

## Facts

- Sending takes about a second. What a person feels is the silence afterwards: the message is nowhere on the screen until the agent has written it to its file.
- No code reads thinking today, for any agent. It is not to be stored: only its time is kept, and the text is read from the transcript when somebody opens it.
- The window reads transcripts only. An agent writes a piece there when it is finished, so words cannot appear one by one.
- AgentMind already connects to VS Code's agent host to send a follow-up, but does not stay to listen.
- The page of a sub-agent is read again only when its last message or its state changes, compared by the second (`take` in `crates/desktop/src/ui/agents.rs`). Sub-agents mostly run tools and seldom write, and tools are not shown, so the page seems to stand still.
- The live part is kept in memory for the page on screen only. It never reaches the graph, the search, agents over MCP or other computers' stores.
- VS Code's agent host lets a second program follow a chat live, with thinking, words, tools and times, also from the middle of a turn. It does so for Copilot, Claude and Codex inside VS Code. No protocol does it for a session in a terminal.
- Of the products looked at, none writes to a terminal session that is open already without one step before.

Related: [33](33-follow-ups-after-an-error.md), [34](34-follow-ups-to-claude-without-effort.md), and [32](32-what-the-agent-did.md) for how steps look.

## Send now

- Today a follow-up always waits until the agent is done. Nearly every other product also offers "Send now" for one message: the agent reads it after its present step, and nothing is cut off. The owner agreed on 25 December 2026: waiting stays the default, and a waiting message gets "Send now" where the agent supports it. See [decision 0007](../../../docs/adr/0007-send-now.md).
