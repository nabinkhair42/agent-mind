# Kiro

What Kiro does that our code cannot tell you. AgentMind runs `kiro-cli acp --agent-engine=v3` over the [Agent Client Protocol](acp.md). The reader was **never tried with a real Kiro**. Of the program, 3.14.0 was started without a login.

## Transcript

| Written by | File |
|---|---|
| Editor and command line 3 | `~/.kiro/sessions/<hash>/sess_<id>/messages.jsonl` |
| Their sub-agents | `sub-executions/<id>.jsonl` in the folder of the session |
| Command line 2 | `~/.kiro/sessions/cli/<id>.jsonl` |

`KIRO_HOME` moves `~/.kiro`. Its maker documents no format. This is what the maker's own [Kiro Crew](https://github.com/kirodotdev/KiroCrew/tree/9700c37443b53ca9f913ddb15cedd02fc9efd279) shows, or what two of these readers agree on: [AWS Labs](https://github.com/awslabs/aidlc-workflows/tree/abc458999cd90147ebcefb9b8ea0dc492c2984be), [Atuin](https://github.com/atuinsh/atuin/tree/1c0ee691f91544d0debcaef1bf234ca9e5eb602d), [CodeBurn](https://github.com/getagentseal/codeburn/tree/2dac5e8a1f37cf90dcdb1bdacf9441045bc7b03b), [AgentsView](https://github.com/kenn-io/agentsview/tree/20dafb61a0734a8b20341431232968546725da2d) and [Tokscale](https://github.com/junhoyeo/tokscale/tree/9dd21d06bfb09594d9b6a2235a2602f382d513fd).

- The title and the folder are in the file beside the transcript. Kiro finds the title later, so a change of that file alone is read too.
- The `id` of a row can repeat, so a message is known by its place in the file.
- In version 2 only a prompt has a time. An answer carries that of its prompt.
- A `tool_call` is written when the tool has ended. So its commits are looked for from the last message on.
- **What was in a file never opens.** So `tool` in `crates/graph/src/steps/tools.rs` must know every tool of Kiro that reads one, also by its older names.
- The task and the end of a sub-agent stand in the transcript of the session, not in its own.
- Whether it marks a session that another one began is not known. Nobody has looked for it yet.
- Kiro can cut a long text in the middle of a word ([report](https://github.com/kirodotdev/Kiro/issues/12763)).
- From one source only, so not used: `denied` as the status of a call (a refused edit counts as an edit), rows that Kiro wrote for the user, and `pending_interaction`.
- Not read: older editors (`globalStorage/kiro.kiroagent`), older command lines (`data.sqlite3`), and the cloud.

## Sessions

- Those of version 3 go on. **Kiro loads a session that is open elsewhere all the same**, so AgentMind looks for `session-leases/<id>.lease` first (seen with 3.14.0, not documented).
- **`autopilot` is on in every new session: tools run without a question.** AgentMind turns it off after each opening, and sends nothing when that fails.
- **A branch and an edit are `session/fork` with `_meta.kiro.messageId`**, the `userMessageId` that Kiro gave a prompt. The copy keeps that prompt's whole turn ([T3 Code's recording](https://github.com/pingdotgg/t3code/tree/main/apps/server/testkit/fixtures/kiro_fork_from_turn)). AgentMind takes the `id` of the prompt's row in the transcript, which Kiro Crew's tests call the same id. Never tried. An edit of the first prompt begins a new session.
- "Send now" is `_session/steer`.
- **`/compact` is the request `_kiro/session/compact`**, offered where `initialize` names it in `_meta.kiro.extensionMethods`. Kiro does not list it among its commands and answers the words `/compact` as chat ([T3 Code](https://github.com/pingdotgg/t3code/tree/main/apps/server/testkit/fixtures/kiro_compaction)). It takes no words after it, and not in a running turn.
- `-32000` also means other errors. `data.errorType` says which, such as `MonthlyLimitError`.
- "Always" [is saved as a rule](https://kiro.dev/docs/cli/v3/acp-migration/), so it is never sent.

## Models, modes, account and tokens

- Modes: Default (`vibe`), Spec, Quick spec, Bug fix, Plan, and the person's own agents while AgentMind runs the session. Autonomous is not offered. Without checks: [`policyPreset`](https://kiro.dev/docs/permissions) when the session opens, never saved.
- When a model counts in a running turn is not known.
- **One account at a time:** two homes of Kiro have one login. It lies in `kiro-cli/data.sqlite3` of the person's application data, whatever `KIRO_HOME` says (seen with 3.14.0 and a made-up login). [A logout affects all workspaces](https://kiro.dev/docs/reference/cli-commands/).
- Kiro ends each command with its turn, so nothing runs in the background.
- `kiro-cli whoami` says who is signed in (documentation).
- Kiro counts credits and not tokens.
