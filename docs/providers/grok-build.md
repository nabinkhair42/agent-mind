# Grok Build

What the command line of Grok Build does that our code cannot tell you. AgentMind runs `grok --no-auto-update agent stdio` over the [Agent Client Protocol](acp.md). The renamed app is on the page of [Cursor](cursor.md).

The reader was **never tried with a real Grok Build**. Its sources are the [public source of version 1](https://github.com/xai-org/grok-build/tree/2bdd1d6a), [Beacon](https://github.com/asymptote-labs/agent-beacon), which read files of 2.0.15, [CodeBurn](https://github.com/getagentseal/codeburn) and the [documentation](https://docs.x.ai/build/features/sessions). "Recorded" means what the real 2.0.25 said without a login, on 28 December 2026.

## Two versions

Both can be on one computer. `GROK_HOME` moves `~/.grok`.

| | Version 1 | Version 2 |
|---|---|---|
| Transcript | `~/.grok/sessions/<folder>/<id>/updates.jsonl` | `~/.grok/agent-host/projects/<project>/agent-transcripts/<id>/<id>.jsonl` |
| Its rows | what it tells over the protocol, a message in several rows | those of [Cursor](cursor.md), with the same gaps |
| Title, folder, model | `summary.json` | `agent-host/sessions/<id>/meta.json` and `usage.json` |
| Sessions that go on | all that `active_sessions.json` does not name as open | those that began in AgentMind, because nothing says whether another is open |
| Modes | none, including when switching from another agent | Agent, Plan, Ask, Always approve |

- **Not each prompt of version 1 is the person's.** It writes one when a command in the background or a sub-agent ended, marked by `hideFromScrollback`, `hostTurn` or the beginning of its `promptId`. They are left out.
- Messages that the person took back still show, and pictures in a prompt do not (version 1).
- `parent_session_id` in `summary.json` is for a fork, a sub-agent or a session brought back from elsewhere, so it does not say that another session began this one (source of version 1). Version 2 was not looked at.

## Sessions

- `authenticate` has to come before a session, with a method that the server named: `xai.api_key`, or `cached_token` for the login that is there ([documentation](https://docs.x.ai/build/cli/headless-scripting#acp)).
- "Send now" is `_x.ai/interject`, without pictures (recorded).
- Commands in the background tell their beginning and end, and each turn its end, in `_x.ai/` notifications (recorded).
- Without checks: [`_meta.yoloMode`](https://github.com/xai-org/grok-build/blob/2bdd1d6a/crates/codegen/xai-grok-pager/docs/user-guide/15-agent-mode.md) when a session opens. Version 1 has it only for a new one. AgentMind leaves the mode to version 1 even on a new task.
- `--fork-session` is only for its terminal.
- For a command it adds `variant` and `is_background` to what the tool gets. They are not shown.
- Not confirmed: whether the server of version 2 finds the sessions of a terminal, whether `--no-auto-update` may stand before `agent stdio`, and when a model counts.
- `grok whoami --format json` says who is signed in. Version 1 does not know that command.

## Accounts

A second account is another folder in `GROK_HOME`. `GROK_AUTH` and `XAI_API_KEY` beat its login. **The same session goes on** with the home where it began and `GROK_AUTH_PATH`, the login file of the other account, from its own guide. Tried with 2.0.25 in made-up homes: the id, the file and the history stay, and only the named file is written at a sign-in ([decision 0040](../adr/0040-the-same-session-for-every-provider.md)). Settings and skills are those of the first home. A version 2 session that began outside AgentMind stays there. Another account gets a summary in a new chat. Whether the model and the effort come back was not checked.

## Tokens

- Version 1 has one row for each turn, not for each answer. The numbers are those of that turn and include its sub-agents, whose own transcripts are therefore not counted. A fork repeats turns with the same `promptId`, which is the key.
- `costUsdTicks` is its own cost, 10,000,000,000 for a dollar. Version 2 writes none, and its models have no price in our table.
- Version 2 has one entry for each turn in `usage.json`, those of sub-agents too.

## Skills

- **Skills are not documented by its maker.** AgentMind takes `.grok/skills` and `.agents/skills` as its own, as guides of others say, and the [note with the path](README.md#skills) works anyway.
