# The same session goes on under another account with every provider that can

[Decision 0033](0033-the-same-session-under-another-account.md) did it for Claude Code. The owner's rule is that every feature is the same for all providers. Since 29 December 2026 Codex, GitHub Copilot in a terminal and Grok Build do it too: an added account, a choice for a new task, and "Switch account" with the same question and the same words. The session keeps its id and its one transcript. AgentMind never reads, copies or moves a login file.

## How it behaves

- **Codex.** The session stays in the home where it began, and the program has the home of the other account (`CODEX_HOME`) with `sqlite_home` of the first one, so it finds the session by its id.
  - **Never two that write.** Codex locks a session with a file in `thread-writer-locks` of its home. In every added home that folder is a link to the one of the usual home, so there is one lock for all, taken by Codex itself. When a program dies, the system frees it. AgentMind makes the link when an account is added, before its first task and before a session moves, and never while a session of that account is open.
  - **A branch** only names the transcript with its beginning, and Codex looks for that in the home of the login. AgentMind gives it a hard link in `archived_sessions` there. Nobody lists it as a session.
  - Memories are off while a session is lent, because they are made from all sessions of that state.
- **Copilot in a terminal.** The folder of the session, `session-state/<id>`, is a link in the home of the other account (`COPILOT_HOME`). Copilot's note of who has it open lies in it, so AgentMind sees it from both sides. Without a login in that home Copilot would take the one of `gh`, so AgentMind asks first and refuses.
- **Grok Build.** The program keeps the home of the session (`GROK_HOME`) and gets the login file of the other account (`GROK_AUTH_PATH`).
- **On Windows the links are junctions,** which need no special rights.
- **When a server refuses what the model thought for another organization,** the follow-up fails and says that nothing is lost. The button beside it begins a new session with a quote, with the account that the session has now.
- **OpenCode, Cursor, Antigravity, Kiro, Copilot in VS Code and Cline** have one account at a time. Settings > Providers and the menu of a session say so, and Settings says what works instead. [Why, for each](../switching.md#accounts-and-conversation-history).

## Considered options

- **AgentMind holds the lock of the first home while the other one works:** rejected. When AgentMind dies and its Codex does not, both homes can write.
- **Linking `sessions` or the transcript into the other home:** rejected. The locks stay apart, and two programs wrote into one session.
- **Linking or copying `auth.json`:** rejected. Codex replaces the link, and AgentMind would handle logins.
- **Leaving the encrypted reasoning out of the transcript:** rejected. Codex has no option for it, and AgentMind never writes a transcript.
- **A second home for Kiro:** rejected. Two homes have one login.

## Consequences

- Settings, skills and MCP servers are those of the account. With Grok Build they are those of the folder where the session began.
- In a terminal a moved session of Codex is found with the usual login only.
- Codex can still be refused by its server ([report 53713](https://github.com/openai/codex/issues/53713)). Whether that happens between two ChatGPT logins was not tried.
- `thread-writer-locks` and `session-state` are not documented. When Codex locks in another way, two writers are possible again: a new version has to pass the check in [switching](../switching.md#one-codex-session-with-two-accounts).
- Tried with the real programs in made-up homes on macOS, without a login. Windows was only read.
