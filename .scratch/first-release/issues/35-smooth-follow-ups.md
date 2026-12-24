# 35: Follow-ups and answers feel as smooth as in the agent itself

**What to build:** Whoever writes to a session in AgentMind sees the message arrive, the agent think and the answer grow, as in the agent's own window.

**Blocked by:** the research below; then `prompt-engine` and `prompt-window`, which change the same parts

**Status:** claimed

The owner sent two follow-ups to GitHub Copilot in VS Code from the installed app on 25 December 2026. Both arrived and were answered: the first real follow-ups. But it did not feel smooth. VS Code showed the thinking with a title and its time, let the words come one after another, and showed the time and duration of the turn. AgentMind showed only the finished answer.

- [ ] Research for each agent: the best way in for every kind of session, and whether its thinking and words can be followed live
- [ ] Research: how the best other products do it, and what they show between Enter and the first word
- [ ] Our own path is measured from Enter to the agent's first word, and every way to lose a message is known
- [ ] A plan from it, which the owner sees before it is built
- [ ] Thinking is shown for every agent that gives it: one quiet line with its title and time, which opens
- [ ] Words appear as they come, where the agent allows a second program to follow. Elsewhere the page says that the agent is at work
- [ ] The time and duration of a turn are shown
- [ ] Streamed text passes the secret filter too, also when a secret comes in two pieces

## Facts

- No code reads thinking today, for any agent.
- The window reads transcripts only. An agent writes a piece there when it is finished, so words cannot appear one by one.
- AgentMind already connects to VS Code's agent host to send a follow-up, but does not stay to listen.

Related: [33](33-follow-ups-after-an-error.md), [34](34-follow-ups-to-claude-without-effort.md), and [32](32-what-the-agent-did.md) for how steps look.
