# Claude Code

What Claude Code does that our code cannot tell you. [Working with the agents](../agents.md) has what holds for every provider.

"Tried" means macOS, the real program, a made-up home, no login and a stand-in for the server. Unless a line says otherwise that was version 2.1.358 in December 2026.

## Three ways in

| The session | Way | Code |
|---|---|---|
| AgentMind started it, or goes on with it after it finished | The direct line: `claude -p` with JSON rows on its input and output ([decision 0028](../adr/0028-a-direct-line-to-claude.md)) | `crates/messaging/src/claude/line` |
| Open in a window of the person | The add-on, a mod inside the session | `crates/messaging/claude-mod` |
| In Claude Code's own background, free, and a follow-up needs a mode that only a new start gives | `claude stop <short id>`, then the direct line. The id and the conversation stay | `crates/messaging/src/claude/open.rs` |

The recordings of the real program are in `crates/messaging/tests/real/claude-2.1.358`.

## Transcript

`~/.claude/projects/<project>/<id>.jsonl`. `CLAUDE_CONFIG_DIR` moves `~/.claude`. Sub-agents are in deeper folders below that of the session.

- Claude Code writes the rows of one answer together, when the answer is done. So without the add-on a long thought shows nothing until it is over.
- **It runs the tools of an answer while that still streams**, so a step is over seconds before its `tool_use` is in the transcript: 6 to 8 s in a session of 31 December 2026, behind later `call-started` rows. A step opened in that time says that the agent has not written it down yet, and its text comes when the next news of the session comes.
- Not every `user` row was typed: summaries, interruptions and tool output use the same type.
- **Claude's app also writes prompts by itself**, such as `<side-sessions-event>` when other sessions ended. Its row has `hostSaysNotTyped` or `turnOrigin: "host_synthetic"`, but a `promptSource` like that of a person (seen on 29 December 2026). The reader leaves it out. No line stands in its place, because the form of its text is not known.
- The text of a thought is empty unless the person switched on `showThinkingSummaries`.
- Sessions in an editor, sub-agents and the direct line (`claude -p`, seen with 2.1.352 on 30 December 2026) write no `turn_duration`. AgentMind counts from the question to the last answer.
- Transcripts are deleted after 30 days by default. So AgentMind looks for the file before a follow-up or a fork, and refuses without it.
- **A session can move to another folder.** Its transcript then lies in the folder of that place, and the last row `relocated` names it. Earlier rows keep their old `cwd`, which can be gone (seen in seven moved transcripts, not documented).
- The app and the VS Code extension write a row `permission-mode` after every prompt, with an old mode: 1,283 times in 60 transcripts, and in a terminal never. So a row that repeats the one before it says nothing, and neither does the first one behind a prompt of these two.
- **Names:** `custom-title` and `agent-name` come from the person, `ai-title` from Claude Code. AgentMind takes them in that order. `claude -n <name>` writes the first two alike (2.1.352). Not known: whether `agent-name` can hold a name that Claude Code made up. That is why `custom-title` goes first.

Sub-agents, read in the program of 2.1.311 and never compared with real transcripts:

- `agent-<id>.meta.json` has the task and `finished`. That one is written only for agents in the background, after the last row, and goes away when the agent goes on. So a change of that file alone has to be read too.
- Other agents end with `stop_reason` `end_turn`. Older versions wrote `null`, so nothing says that those ended.
- Claude Code starts helpers for itself. They have no `.meta.json`, or are marked `isObserver`. AgentMind does not list them, but counts their edits.

Messages that sessions of Claude Code send each other (`SendMessage`) are not documented. Seen in transcripts of December 2026: `origin.kind` is `peer`, and `from` is the address of a socket that changes with each start. So only the name leads to that session. An `origin` with `senderTaskId` is a report of an own sub-agent, and is left out.

### Suggested tasks

Claude's app keeps each of its cards as a call of a tool of its own. The forms of 1 to 3 are from the record of one session of 29 December 2026, and the fourth was never seen:

1. `mcp__ccd_session__start_session` with `initiation: "own_initiative"`, `title`, `prompt` and `background`, and sometimes `model`, `effort` and `use_worktree`. Other values of `initiation` start at once or ask at once, so they are no card. The result says `Proposed "<title>" (task_id: task_…)`. Without that the app did not take it.
2. When the person starts one, the next message to the agent has a reminder: `The user started your proposal task_… ("<title>") as session local_…`. That id is the app's own. [Which session it is](#links-to-sessions).
3. `mcp__ccd_session__dismiss_task` with the `task_id` takes a card away. After seven days it goes by itself.
4. The agent can start one with only its `proposal_id`, once the person said so. AgentMind counts it as started when the result names a `local_…`.

`target`, `host`, `preset`, `environment`, `repository` and `cwd` are for another place (from the description of the tool), so AgentMind does not start those.

### Links to sessions

An answer in Claude's app links a session as `[title](#local_<uuid>)`, or as `claude://claude.ai/epitaxy/local_<uuid>`. That id is the app's own. The record of the session with the link tells which session it is, in three places:

1. For certain, in the news that one ended: `The session "<title>" you started (local_…) finished a turn (branch "…"). Its Claude Code session is <uuid>.`
2. By the title only, in the reminder of a started card, and in the result of the tool: `Started session "<title>" (session_id: local_…, name: …)`.

AgentMind keeps these pairs for that one session (`app_session` in `crates/graph/src/suggested.rs`), so a link never leads to what the record of another session says. They also say [below which session one stands](../window/sidebar.md#sessions-that-another-one-began) (`app_starters`). A fork repeats the record, so there the session that AgentMind knew first counts. What any other tool printed does not count, because it can quote a record. `#terminal/…` is a tab of the app and leads nowhere here.

## Live state

- `claude agents --json --all` lists open sessions, whether each is busy, and what it waits for. Only one that runs has a `pid`. Each question starts the program, so a new line in a transcript is no reason to ask.
- **When the mod says `idle` and the list says `busy`, the mod counts.** The list calls a session busy as long as a command runs in its background.
- The event `session.state` does not come when a session starts. After an answer or an error `turn.complete` comes first and the state a few milliseconds later. After Escape it is the other way round.
- A session that was killed can look ready for 30 seconds. Its follow-up stays in the queue.
- The word beside Claude Code's star, such as "Calculating…", is only in the mod (`ui.render` of `Spinner`). Not checked for the desktop app and VS Code. It can hold any text, so it goes through the secret filter.

## The add-on

It is JavaScript because Claude Code requires that. It passes messages along, and the Rust code decides.

- **It needs Claude Code 2.1.333**, the first version that tells a mod whether its session is idle. Versions before 2.1.323 ignore the range in `engines`, so AgentMind compares the version too.
- After an installation open sessions load it by themselves, in 5 to 9 seconds, a working one after its turn (2.1.352). Before 2.1.339 the person has to type `/reload-plugins`.
- **A session keeps the add-on it started with**, also after an update of it. An open session loads it anew only when it sees that it was taken out and added again. Both within a second can go unnoticed, so AgentMind waits eight seconds in between. Switching it off and on is not enough.
- `/reload-plugins` does not work in VS Code, and its refusal stands in the conversation. A session in the background loads a new copy only that way, so there the add-on types it when the session is free.
- **Claude Code reads a mod from the folder given at the installation**, not from a copy. When that folder is gone, the mod is still listed as `enabled`, with the error `marketplace-load-failed`, and does not run (2.1.352).
- In WSL and over SSH in the desktop app no mod is loaded. Follow-ups wait until the session is closed, because a finished one needs no installed mod.
- The module does not load when it reads `$.turn.abort` without calling it.
- `asUser: true` is only for text that the person at this computer wrote. Without it Claude Code puts sentences of its own around the text, and the reader takes them off.
- `$.prompt.submit` refuses text that starts with `/`, and every prompt after a stop until the person writes again. The follow-up goes back to waiting.
- "Send now" is `$.prompt.submit` with `wait: false`. Claude reads it after the present step, which can take minutes, and the transcript has the message only then.

## The direct line

The names of the requests are in the types of the Agent SDK 0.3.358 (`sdk.d.ts`). What surprised:

- **The same `uuid` sent again begins no second turn**, also in a program that starts later. So the id is made from the key of the follow-up, and one whose fate is unknown can be sent again.
- The row comes back with `isReplay` once it is written down. That can wait for the first piece of an answer. When the program ends before, the conversation does not have the words.
- A turn also begins by itself when a command in the background has ended.
- `bypassPermissions` is refused in a program that did not start with it. AgentMind starts another one for the next message, and until then says yes itself to each tool, but never to a question.
- **Two programs can write into one session.** `--resume` refuses only one that runs in Claude Code's own background. So AgentMind looks into the list first, and ends its own free program when the person opens the session in a window.
- **`-p` does not ask whether a folder is trusted**, and starts the project's hooks and servers all the same ([documentation](https://code.claude.com/docs/en/permissions#what-runs-before-you-trust-a-folder)). AgentMind refuses such a folder, by `hasTrustDialogAccepted` in `.claude.json`, or [a yes in the window](../window/prompt-box.md#queue). A worktree is trusted when its main checkout is. Sessions of `-p` and the SDK never ask, so a folder can have sessions and no yes. **Claude Code never notes a yes for the home folder** ([documentation](https://code.claude.com/docs/en/permissions#project-allow-rules-and-workspace-trust)), so one of ours counts for that folder alone, not for what is below it.
- **Limits given as options are lost** when a session from a terminal goes on: after `--disallowedTools Bash` it has Bash again. The mode still decides whether it asks. Nothing documented says what the options were, so AgentMind cannot tell the person. Rules in a settings file stay. A session from the background keeps its options, from `respawnFlags` in `jobs/<short id>/state.json` (not documented). When that cannot be read, AgentMind does not start the session.
- **Silence:** nothing for ten minutes, no tool and no question means that the turn failed. AgentMind ends the program.

## Stop

- **`$.turn.abort` of the add-on does not end a running command.** It goes on in the background, and Claude works again by itself when it is done. Escape ends it. So the add-on ends exactly these with `TaskStop`, after the turn, because Claude Code refuses that call before. Such a stop leaves no row in the transcript, so only the add-on says that it happened.
- **A program that closes in a turn writes `[Request interrupted by user]` too**, as after Escape. Then the row has `interruptedByShutdown: true`, and the add-on hears `aborted` for both. So only a row without that mark holds the queue, and AgentMind waits up to two seconds for the row before it takes the word of the add-on for a stop. Read in the program of 2.1.311, and the name is also in 2.1.352. Never seen in a real transcript, and not known: whether Claude's app always closes it that way. Without the mark the queue waits.
- A session in the background that still works after five seconds is put down with `claude stop`. The next follow-up starts it again.

## Questions, plans and commands

- Claude Code shows its own question at the same time, and the first answer counts. A hook has ten seconds, but the time in which it reads from a child does not count.
- **An `allow` for a plan without `updatedInput` does nothing**: Claude Code goes on waiting. Without `setMode` it returns to the mode from before the plan.
- "For this session" always uses the destination `session`. Claude Code suggests `localSettings`, which would be saved ([hooks](https://code.claude.com/docs/en/hooks#permission-update-entries)).
- **The desktop app ignores a mode that a hook sets**, so there a plan takes only words. The add-on knows the app by `CLAUDE_CODE_ENTRYPOINT`, read in the program and not tried.
- The desktop app ends a turn with a question in a box of its own (`ask` of the server `ccd_turn`). The reader puts it below the last words. From the description of the tool, never seen in a transcript.
- **Auto mode can block a command without a question.** The direct line and the hook `classic.PermissionDenied` say what and why. "Allow once" is a follow-up in [the words that the documentation gives](https://code.claude.com/docs/en/permission-modes#approvals-you-state-in-conversation). The check runs again and can still say no, and no rule is added (tried). Nobody knows whether a message arrives while the desktop app shows its own card.
- A session in the background can wait in a dialog that no add-on hears of: `waitingFor` is `dialog open`. Seen on 27 December 2026 after a sign-in with another account. The button "Answer in the terminal" types `claude attach <id>`.
- A `/command` works on the direct line only as a string, not as a list of blocks. Elsewhere the mod runs it with [`$.command.run`](https://code.claude.com/docs/en/plugins/mods/api.md), which was tried only with the stand-ins of `claude plugin test`. Only commands that give the agent something to do are offered: the person's own first, then those of Claude Code that `system/init` names in `skills` and the six of `BUILT_IN` in `agents.rs` (`compact` and `init` are commands, no skills), never those in `terminal_slash_commands` or with a name that begins with `_` ([Agent SDK](https://code.claude.com/docs/en/agent-sdk/typescript)). That row comes only with the first turn of a program, so until then, and from an older Claude Code, only the six stand there. The add-on's `$.command.list()` is not documented: there only `BUILT_IN` counts of those with `source` `builtin`.
- Without an open session the program is not asked for commands, because that would start the person's hooks. The newest list that a session of the folder left counts, so it can be old.

## Commands in the background

- One without an end in the transcript, from before the present program, was cut off.
- When the add-on ends one with `TaskStop`, Claude Code writes nothing down.

## Pictures and files

- On the direct line a picture goes as a block `image`. Elsewhere its path stands in the text, because a mod's prompt is text.
- Claude Code reads [outside of its folder](https://code.claude.com/docs/en/permissions) only after a question. Sessions of AgentMind get rules that allow reading `pictures/` and `files/` of our data folder. Two slashes begin a path from the root, and Windows writes `//c/Users/…`.

## Models and efforts

- No command of `claude` lists models. The list comes from `initialize` in safe mode (2.1.169 or newer), documented as [`supportedModels()`](https://code.claude.com/docs/en/agent-sdk/typescript).
- [A wrong model is not refused at the start](https://code.claude.com/docs/en/model-config): the first answer says what is wrong. An effort that the model does not have is lowered.
- A change counts for the next request of the running turn. An effort can take until the next turn.
- Claude Code takes [up to 15 seconds](https://code.claude.com/docs/en/errors) to confirm a model. AgentMind waits for 30.
- **After a restart the model stays and the effort falls back**, from low to medium in a test. So AgentMind gives `--effort` of the last answer again. `CLAUDE_CODE_EFFORT_LEVEL` beats the choice.
- In an open session the add-on changes model and effort of each step. The line at the bottom of Claude Code still shows the old model. When the person changes it there, theirs counts.
- `/model` [becomes the person's default](https://code.claude.com/docs/en/agent-view), so AgentMind never runs it. Without the add-on an open session cannot change its model from here.
- Claude Code asks for its next follow-up itself and has no place for a model. One that was chosen for another model than the one before it fails with the reason.

## Modes

Manual (`default`), Accept edits, Plan and Auto. Bypass permissions stands last. Without a choice a task begins in the person's own default, which is Auto since 2.1.283.

- **In a window of the person the add-on can turn on Plan with `/plan` and nothing else.** Every other change needs Shift+Tab there.
- **Bypass can be refused.** Until the person accepted its warning once, Claude Code starts nothing, and AgentMind names the command that shows the warning. Where `disableBypassPermissionsMode` is set, it starts in another mode without a word, so AgentMind looks at the mode afterwards.
- "Don't ask" is not offered: it refuses all that no rule allows, and [no menu of Claude Code has it](https://code.claude.com/docs/en/permission-modes).

## Forks

- `--resume <id> --fork-session --session-id <new id>`. What a person allowed "for this session" does not go along, and neither does the mode.
- To cut at one message: `--resume-session-at=<uuid>`, which only `-p` knows. A copy is saved only when something is written into it, so AgentMind adds a row that asks no model (`crates/messaging/src/cut.rs`).
- When a copy goes on whose last row is not an answer, Claude Code first writes `No response requested.` The reader leaves that out.

## Accounts

A second account is another folder in `CLAUDE_CONFIG_DIR` ([decision 0029](../adr/0029-several-accounts.md), [documentation](https://code.claude.com/docs/en/authentication#log-in-with-multiple-accounts)). Two real accounts were never tried.

- **Never set the variable for the usual account.** Claude Code then looks for [another entry in the keychain](https://github.com/anthropics/claude-code/issues/92252) (a user's report).
- `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_AUTH_TOKEN` and `ANTHROPIC_API_KEY` beat the login of every folder. So do [Bedrock, Vertex and Foundry](https://code.claude.com/docs/en/authentication#authentication-precedence).
- For a key `claude auth status --json` says `"authMethod": "api_key"` and no address, and for a token in a variable only `oauth_token` (tried with a made-up key).
- Since [2.1.347](https://code.claude.com/docs/en/memory) an added account can miss the personal `CLAUDE.md` and rules of the usual one. **No documented setting shares skills, commands, agents, output styles or memory between two folders**: [`CLAUDE_CONFIG_DIR`](https://code.claude.com/docs/en/env-vars) moves all of them, `--add-dir` reads only `.claude/` below a project folder, and personal skills lie in the config folder ([skills](https://code.claude.com/docs/en/skills)). So the folder of an added account gets a link for each of these entries of the usual one ([decision 0051](../adr/0051-the-persons-own-under-every-account.md)). Not tried with the real program.
- **Another account goes on with the same session** ([decision 0033](../adr/0033-the-same-session-under-another-account.md)): `CLAUDE_CONFIG_DIR=<its folder> claude -p --resume <path of the transcript>`. Tried with two made-up logins:
  - The original file is written, sub-agents beside it, and the first account finds every message. By the id alone the second account finds nothing.
  - Settings and plugins are those of the second account, the person's own skills and instructions those of both. The model stays.
  - **Claude Code lists a session only in the folder whose login runs it.** So AgentMind asks all folders, or two programs could write into one session.
  - [In another account the API leaves out earlier thinking](https://platform.claude.com/docs/en/build-with-claude/preserved-thinking#account-bound-thinking), without an error (documentation).
  - Do not link the folder or the file: the program refuses a transcript that is a link.
- **Another sign-in in the same folder:** since 2.1.341 `--resume` can refuse, until [`--allow-account-switch`](https://code.claude.com/docs/en/cli-reference#cli-flags) is given. AgentMind also compares by itself: `organizationUuid` of the last row `session-owner` with `orgId` of `claude auth status --json`. Neither is documented, and the row still names the first account after another one went on. Only a yes of the person adds the option.
- A yes in the usual account to trust a folder counts for the added ones too: the person trusts a folder, not an account.
- With another organization Anthropic can still [refuse the conversation with 403](https://platform.claude.com/docs/en/build-with-claude/preserved-thinking#another-organization-403). Then only a new session helps.
- **An open session can keep its old login**, and then tells the limits of the first account (seen on 28 December 2026). A window that still runs cannot get another end, so numbers with another end than the known one are left out.
- Asking for the login often can [end it](https://github.com/pingdotgg/t3code/issues/40466) (a user's report about T3 Code).

## Tokens

- **One answer is several rows** with the same `message.id`, and numbers that repeat or grow. The largest counts.
- A resumed or forked session begins with copies that keep the id. `forkedFrom.sessionId` names the first session. Other makers behind Claude Code can repeat an id, so there the session is part of the key.
- An adviser is missing from the numbers of the answer. It stands in `usage.iterations` as `advisor_message`.
- The window size is not in the transcript. The add-on tells it, and it changes with the model.
- What is left of the subscription comes from the add-on (`$.session.usage()`). A session knows only what its own last answer said. With several accounts the control request `get_usage` is asked, which is not documented and uses no tokens.

## Try it with the real program

`cargo run -p agentmind-messaging --example real_terminal -- <new folder>` tries the add-on in a terminal: send, stop, answer, limits and background commands. `real_claude` tries the direct line. Both use made-up folders and a stand-in for the server.
