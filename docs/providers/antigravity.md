# Antigravity

What Antigravity does that our code cannot tell you. AgentMind runs `agy acp` over the [Agent Client Protocol](acp.md). **Never tried with a real conversation.**

## Transcript

`~/.gemini/<app>/brain/<id>/.system_generated/logs/`, where the app is `antigravity`, `antigravity-cli` or `antigravity-ide`. Google does not document the format. These readers of real transcripts agree on it: [CommandMate](https://github.com/Kewton/CommandMate/blob/c813e22766c46748b6808fa00bf4fd8ebe9c3a4c/docs/design/antigravity-transcript-reader.md), [AgentsView](https://github.com/kenn-io/agentsview/tree/20dafb61a0734a8b20341431232968546725da2d) and [Atuin](https://github.com/atuinsh/atuin/tree/1c0ee691f91544d0debcaef1bf234ca9e5eb602d).

- A step can be written again or out of order, so `step_index` is the key.
- **Only `PLANNER_RESPONSE` counts as the agent's words.** If its side of a conversation is missing, look there first.
- What came back from a tool names no call. The rows after an answer stand in the order of its calls. So a step opens by its place, once the turn is over. Whether it failed is not known.
- `transcript_full.jsonl` has more of the text and is read first. One user reports that it still cuts output at about 10 KB without a mark.
- No row names the folder. `conversation_summaries.db` does, or `conversations/<id>.meta` for one over the protocol (by CodeBurn alone). Else the folder of the first command counts.
- What a command in the background printed comes in a `SYSTEM` row, which is not read. Nothing is known about sub-agents.
- Whether it marks a session that another one began is not known. Nobody has looked for it yet.

## Sessions

- Only those of `agy` go on, not those of the App or the editor. **A message to one that is open would be lost without a word**, so AgentMind asks `agy conversations list`, and sends nothing without an answer.
- "Send now" is a second prompt. A stop answers it with `cancelled` and writes nothing down, so nobody can tell whether it was read. It waits for the person again, as with Codex, rather than stand still until it is given up on.
- A command in the background is a tool call that has no end when the turn ends. What it printed is known when it is over. None ends alone, and a stop ends all of them.
- `session/fork` makes a copy of a whole session ([documentation](https://antigravity.google/docs/cli/acp)), never cut at a message.
- `agentapi send-message` joins a running turn of an open session, by one user's report. Not built.

## Models, modes, account and tokens

- Modes: Default, Accept edits, Auto, Plan. Without checks ("Always proceed") only at the start, with `--dangerously-skip-permissions`.
- [A running turn finishes first](https://antigravity.google/docs/models), then another model counts. Whether a change over the protocol also changes the default, as `/effort` in the terminal does, is not known.
- **One account at a time:** [all its programs share one login](https://antigravity.google/docs/install) in the system store. To change it, sign out, then `agy login` (documentation). `agy login --status` says only whether somebody is signed in (documentation).
- Tokens stand only in its own database. The server tells those of a turn but not of the turns before, so AgentMind shows no sum.
