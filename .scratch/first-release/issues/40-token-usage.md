# 40: Tokens that the agents used

**What to build:** The owner sees how many tokens the agents used, with T3 Code as the example: how full a session is while it is open, and sums in Settings.

**Blocked by:** None (can start immediately)

**Status:** ready-for-human

- [x] Researched how each of the six agents records tokens, with sources: [Working with the agents](../../../docs/agents.md#tokens)
- [x] Reads them in the same pass as everything else, and counts each answer once, also when a session is resumed, forked or read again
- [x] Counts old sessions once, in the background, after everything else
- [x] The engine tells the usage of one session, and sums by day, agent, model and project
- [x] A ring in the prompt box with a card, and the page Usage in Settings, in dark and light
- [x] Teammates get the numbers with the session
- [ ] Compared with a real session of each agent. Only made-up transcripts were used

**Left out on purpose:** prices; estimates for Antigravity and Kiro; the point at which an agent will compact, which none writes down; a chart by day, although the engine has the numbers.

**For the owner:**

1. Open a Codex session: the ring fills. In Claude Code, OpenCode and Copilot it is dashed, because they do not write down the size of the window. Is that clear, or should the ring be there only for Codex?
2. Compare one session with what the agent itself says: `/context` in Claude Code, `/status` in Codex.
3. The screenshot of T3 Code can decide the size of the ring and what stands in its card. Both are in `ring` in `crates/desktop/src/ui/composer.rs`.
