# AgentMind runs Claude Code itself for what it starts and goes on with

Until now a task for Claude Code, and a follow-up for a finished session, started a session of Claude Code's own background service (`claude --bg`). Nobody sees into that service. On 27 December 2026 three sessions of the owner stood still in it: two waited in a dialog about the account, and one took a follow-up and never answered. AgentMind said "sent", and its stop had nothing to stop.

So AgentMind runs `claude -p` with JSON rows on its input and output, as it runs Cursor and Kiro ([decision 0022](0022-agent-client-protocol.md)). Answers, questions, errors and silence come straight to it. T3 Code and the editors' extensions do the same. AgentMind stays no harness: Claude Code does all the work, with its own tools, rules, account and files.

## How it behaves

- **One program for each session,** and never two that write to it: a session that is open in a window of the person, or in Claude Code's own background, goes on through the add-on as before.
- **A stop is checked.** Claude Code is asked to stop. A turn that still runs after ten seconds ends with its program, and the session stays.
- **Silence is an error.** When Claude Code waits for its server and nothing comes for ten minutes, the turn has failed and the page says so.
- **Another account is a question of its own.** The record of a session names the account that it belongs to. When the person is signed in with another one, AgentMind asks once whether the session goes on with that, because its conversation then goes to the other account. After a yes it passes `--allow-account-switch`, which works only this way. A teammate cannot say yes.
- **Quitting AgentMind ends the turns that it runs.** Closing the window does not. At the next start a turn that was cut off goes on by itself, at most three times in a row.
- **It goes on with the rights of whoever began it** (issue 130, 2 January 2027), and so does one that ran out of credit, for Codex too. "Continue" for the work of another session or a teammate is signed as theirs and has their limits. A mode that the person gave that turn alone is over. Where nobody can tell who began it, it counts as the work of another session. Until then it went as the person's own words.
- **Rights stay as they are:** the mode as before, without checks only after a yes ([decision 0016](0016-modes.md)), and questions as in decisions [0019](0019-answer-a-question.md) and [0026](0026-more-answers.md).

## Considered options

- **More care around the background service:** rejected. Each repair found one more place where it waits for somebody who is not there, and it has no way to go on with another account.
- **Typing into a terminal of our own:** rejected. What stands on a screen is no interface, and it changes with every version.
- **Letting the program live on after AgentMind:** not possible. It ends when nobody reads its output. The owner took that in exchange for sessions that can be seen and stopped.

## Consequences

- Claude Code 2.1.341 or newer is needed to go on with a session of another account.
- Sessions that already run in the background service end there in their own time.
