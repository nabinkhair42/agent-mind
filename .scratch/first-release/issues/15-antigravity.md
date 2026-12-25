# 15: Read Antigravity sessions

**What to build:** Antigravity sessions appear on the board and in the knowledge graph.

**Blocked by:** None (can start immediately)

**Status:** needs-info

- [x] Conversations of the app, the command line and the editor are read
- [ ] It is tested whether a follow-up waits while the agent is busy, before any is promised

## Facts

From antigravity.google/docs and what its files look like. Closed source.

- Sessions: `brain/<uuid>/.system_generated/logs/transcript.jsonl` in `~/.gemini/antigravity`, `antigravity-cli` or `antigravity-ide`. The path is documented, the rows are not. `transcript_full.jsonl` holds the same without shortening.
- Steps can repeat or come out of order: use `step_index` as the key.
- State: hooks in `~/.gemini/config/hooks.json`; `Stop` reports `fullyIdle`.
- Follow-up: `agentapi send-message`, from a background program that the person enables in the app.
- Its terms allow hooks, plugins and ACP, and forbid using its login tokens elsewhere.

## Comments

The reader is built and tested with made-up rows. Two things need a computer where someone is signed in to Antigravity:

- Whether rows of the agent's answers are really called `PLANNER_RESPONSE`. Several users report it independently, Google does not document it.
- Whether `agentapi send-message` waits while the agent is busy. Users report that it does not and joins the running turn, and that it reports success for unknown conversations too. AgentMind sends nothing to Antigravity yet.

Details and links: [the research of 25 December](../research-credit-kiro-antigravity.md).
