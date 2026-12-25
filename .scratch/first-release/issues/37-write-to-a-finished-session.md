# 37: Write to a finished session

**What to build:** Whoever opens a finished session writes a follow-up and the session goes on, without opening it in the agent first.

**Blocked by:** the research of [35](35-smooth-follow-ups.md), for the right command of each agent

**Status:** claimed

On 25 December 2026 the owner opened a Codex session in the installed app and read "This session is finished. Open it again to send a follow-up." They do not see why. The rule is ours: `sending` in `crates/desktop/src/words.rs` refuses every finished session, whichever agent it is.

- [ ] A follow-up to a finished session starts it again as the same session, in its own folder, for each agent that can do that
- [ ] Two programs never write one transcript: AgentMind is sure that nobody has the session open, or does not start it
- [ ] It is said what the continued session may do: only read, or change files. It never gets more rights than the person gave it before
- [ ] The person can open it in the agent afterwards and sees everything
- [ ] The same for a finished session on a teammate's computer
- [ ] Where an agent cannot do it, the box says so in one true sentence and offers "Open in"

Codex, on branch `codex-sessions` (25 December 2026): the first four points and the fifth are written in the engine and tested with a stand-in agent. The box of `prompt-window` shows `goes_on`, `rights` and `blocked`. A teammate's session does not say its rights, only when full or unknown rights keep it for the person there. OpenCode and VS Code are open.

Claude Code, on branch `claude-sessions` (25 December 2026): the same points, tested with a stand-in agent and tried with Claude Code 2.1.352 and a stand-in model. It goes on in the mode it had last, and the next follow-ups go through a copy of the mod that comes along. It does not go on, and says why, when its folder is gone or not trusted, when it is open somewhere else, when background sessions are switched off, or when Claude Code would give it more rights than it had. `rights` is empty for the modes that are neither "only read" nor "change files": Manual, Auto and "don't ask".

## Facts

- Claude Code documents `claude --resume <id>` with a prompt, and `claude --bg --resume <id>`. Two programs on one session can lose messages, says its documentation.
- Codex has `codex exec resume`. From 0.174.0 on it keeps the rights the session had, also full access (tried). The box says which they are.
- OpenCode and VS Code can continue any session. AgentMind calls one finished a day after it last changed. That day is our own rule, so the refusal is wrong there. Tried on 25 December: OpenCode goes on with an old session also after its server was started again, and VS Code's host loads an old chat and runs the message. With VS Code closed there is no way without opening it.
- A Codex session that is open in the Codex app holds the same lock, so AgentMind sees it as open. Until 25 December it was refused for another wrong reason: see [the research](../follow-ups-research/codex.md).
- A teammate's follow-up runs with the rights of the session, because a team has no permission system. It starts a finished session only where AgentMind knows that this gives no full access: Claude Code, and Codex with known rights. Everything else fails with "Only the person at that computer can go on with this session." and holds up nobody else's follow-ups. AgentMind does not know which computers belong to one person, so the limit also holds between your own.

## Accepted limits, for the owner to decide

- **"Open" does not always mean that a person is there.** A Claude Code session in the background and a Codex session in its shared server count as open without a window. A teammate's words then go to it without the check of a finished session, and it works with the rights it has.
- **A teammate's new task starts with this computer's defaults.** Those can be full access.
