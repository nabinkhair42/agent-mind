# 38: The same session in Codex and in AgentMind

**What to build:** The points where AgentMind is worse than Codex for one and the same session are gone.

**Blocked by:** none

**Status:** claimed

On 25 December 2026 the owner opened one finished Claude Code session in both apps, Codex having imported it, and sent a picture of each.

- [ ] **Changes of finished work.** The panel says "This session has not changed any files." beside "Commits 5". Its work was pushed, and `This session` compares only with the remote branch. It shows what the session changed, also after a push or a merge. If that cannot be found, it says so and leads to the commits, and never claims that nothing changed. Written in `6e5cfb9` on `large-changes`, not compiled. After a push it includes later work of others in the same files, and the menu says so
- [ ] **Projects without open sessions.** Fourteen closed folders fill more than half of the sidebar. They go behind one quiet row at the end, "14 more projects", which opens and closes them. A project with an open session, a pin or the page on screen always stands above it. Written in `ee6cfdb` on `session-menu`, not compiled
- [ ] **Writing to a finished session** is [issue 37](37-write-to-a-finished-session.md)
- [ ] **"Finished" stands twice,** in the header and in the prompt box. The header keeps it; the box shows the agent, and the model and effort where they are known
- [ ] **Time of a message.** Codex shows it below a message of the person. Ours shows it on hover and focus
- [ ] **What the agent did.** "Worked for 6 min" opens only when files or commits are known. The steps are [issue 32](32-what-the-agent-did.md)

## Better in AgentMind, to keep

- Codex shows the summary and the notes that Claude Code writes for itself as if the person had typed them. AgentMind leaves them out and shows what the person and the agent said.
- The length of the work and the number of commits and sub-agents are visible at once.
