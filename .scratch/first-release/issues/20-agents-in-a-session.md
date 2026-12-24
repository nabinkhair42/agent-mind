# 20: Show the agents a session started

**What to build:** When a session leads other agents, a person can see all of them in AgentMind: what each one does, which ones still work, and what each one said and changed.

**Blocked by:** 04, 13 (both change the same code)

**Status:** resolved

- [x] A card on the board says how many agents its session has working
- [x] The session page has a tab Agents beside Changes and Commits, with each agent's task, state, time and number of edited files
- [x] Agents started by another agent are shown below it
- [x] Opening one shows its conversation, read only
- [x] A session with hundreds of agents stays fast: working ones first, finished ones folded
- [x] It works for a teammate's session too

## Facts

- Claude Code writes one transcript for each agent, in `<session>/subagents/`, with a `.meta.json` beside it. Its fields include `description`, `agentType`, `finished`, `spawnDepth` and `toolUseId`. They are not documented. `finished` is missing in some files.
- In real history, half of the sessions that used agents started 14 or more, and one started 238.
- Today the reader adds an agent's edits and commits to the session that started it, and skips what the agent said. That must stay true for the session's own numbers.
- OpenCode has `parent_id` for the same purpose. Codex writes a transcript for each sub-agent, with its parent in the first row. `docs/agents.md` has the rest.

## Left out

- Sending a follow-up to one of these agents. The session that started it leads it.

## Comments

Built for Claude Code and OpenCode, in the engine and in the window, and tried in the window on macOS with made-up sessions: a session with 300 agents, agents that started others, a teammate's session, a narrow window, and both looks. `docs/design.md` describes the tab, the opened agent and the card.

- `App::sub_agents(session)` gives all of them, and `complete`, which is false until this computer has read every transcript once since it started. Until then the tab stays, also without any, and says that there may be more.
- At the first start after the update, all old sub-agents are read again, once: about 20 seconds for 3,000 of them on the owner's Mac. Meanwhile the board, the conversations and follow-ups work as usual.
- A session that waits itself while its agents work stands in Working. Nobody has to do anything yet, and it goes on by itself.
- "Unfinished" is the window's word for an agent whose end was not recorded.

Not done: Codex's sub-agents still show as sessions, and Copilot's helper agents are still skipped. `App::changed_files` and `App::diff` do not take a sub-agent's id, so an opened agent names its files, and a click on one opens it in the session's changes.
