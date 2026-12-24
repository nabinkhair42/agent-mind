# 20: Show the agents a session started

**What to build:** When a session leads other agents, a person can see all of them in AgentMind: what each one does, which ones still work, and what each one said and changed.

**Blocked by:** 04, 13 (both change the same code)

**Status:** claimed

- [ ] A card on the board says how many agents its session has working
- [ ] The session page has a tab Agents beside Changes and Commits, with each agent's task, state, time and number of edited files
- [ ] Agents started by another agent are shown below it
- [ ] Opening one shows its conversation, read only
- [ ] A session with hundreds of agents stays fast: working ones first, finished ones folded
- [ ] It works for a teammate's session too

## Facts

- Claude Code writes one transcript for each agent, in `<session>/subagents/`, with a `.meta.json` beside it. Its fields include `description`, `agentType`, `finished`, `spawnDepth` and `toolUseId`. They are not documented. `finished` is missing in some files.
- In real history, half of the sessions that used agents started 14 or more, and one started 238.
- Today the reader adds an agent's edits and commits to the session that started it, and skips what the agent said. That must stay true for the session's own numbers.
- OpenCode has `parent_id` for the same purpose. Codex writes a transcript for each sub-agent, with its parent in the first row. `docs/agents.md` has the rest.

## Left out

- Sending a follow-up to one of these agents. The session that started it leads it.

## Comments

The engine side is built for Claude Code and OpenCode, also for a teammate's sessions. The window is missing, so no box is ticked. What it can use:

- `Session::agents_working`: how many work now, for the card.
- `App::sub_agents(session)`: all of them, working ones first and then the latest. Each has `task`, `role`, `state` (Working, Finished or Unknown), `started`, `at` (last activity), `files`, `commits`, and `parent`, the id of the sub-agent that started it.
- `App::messages(&agent.id, place)`: its conversation, in the same pages as a session's. `App::detail(&agent.id)` gives its files and commits.
- `App::changed_files` and `App::diff` do not take a sub-agent's id.

Not done: Codex's sub-agents still show as sessions, and Copilot's helper agents are still skipped.
