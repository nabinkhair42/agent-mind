# An account of a provider is a folder of its own

> Changed by [decision 0045](0045-one-kind-of-connected-device.md): names, addresses and limits of all accounts go to the connected devices, and a task or a session there can use any of them.

People can have a work login and a personal login with the same provider. AgentMind gives each added account a folder of its own. It selects that folder with `CLAUDE_CONFIG_DIR` for Claude Code and `CODEX_HOME` for Codex. [Provider settings](../providers/README.md) can override where credentials and state come from.

Changed on 29 December 2026: a Claude Code session goes on with another account as the same session, and AgentMind remembers its account ([decision 0033](0033-the-same-session-under-another-account.md)). On the same day Codex followed, and Copilot in a terminal and Grok Build got several accounts ([decision 0040](0040-the-same-session-for-every-provider.md)).

Changed on 30 December 2026: an account has the name and the address of its login, also the one that was there before. The person gives it no name any more, because the owner wants the same name everywhere. A name from version 0.8.7 stays in the files and is never shown.

Changed on 2 January 2027: New task proposes the account with the most left when the one chosen last has less than a tenth left, and says so below the box (issue 134). This is no switch by itself: nothing starts before Enter, a click takes the other one, and a running session keeps its account.

## How it behaves

- **AgentMind knows an id, the agent and the folder,** in `accounts.json` of its data folder. Never a login, a token or a password. It never opens a login file. The provider's own program signs in, in a terminal in Settings.
- **It also knows whose login it is,** in `logins.json` beside it, since 27 December 2026: the owner had "Work", "Work 1" and "Work 2" and could not tell them apart. The address comes from the provider's program (`claude auth status --json`, `account/read` of `codex app-server`), and the person's name from `.claude.json`; Codex does not say one. Both are shown in this window only: an agent that names an account uses the name of the login or the id, and never hears an address. Since 28 December 2026 the same is kept for [every other provider whose program says it](../agents.md#another-agent-or-another-account), which has one account here.
- **The account that was there before has no folder.** For it AgentMind sets no variable: Claude Code looks for another entry in the keychain when the variable names its usual folder.
- **The folder of its transcript says which account a session has.** AgentMind stores no separate account choice per session. Whoever starts, asks, stops or reads takes the folder from the transcript path.
- **Environment credentials can override a login.** For an added account AgentMind removes the [token variables it knows](../../crates/messaging/src/accounts.rs). For the usual one Settings names the variable.
- **Another account goes on only after a click,** and after the sentence that it gets the conversation. With Claude Code that is a copy in the other folder (`--resume <path of the transcript> --fork-session`), and both are one chat ([decision 0020](0020-one-chat.md)). For Codex there is no verified way to resume across accounts, so AgentMind starts a new task as in [decision 0018](0018-another-agent-goes-on.md).
- **Removing an account only forgets it.** The folder stays, and its sessions can still be read. A follow-up to one fails with the reason, and never goes to another account.
- **The page Usage asks each account what is left of it,** since 28 December 2026, because one that nothing was sent to says it nowhere. AgentMind asks the provider's own program (`get_usage` of Claude Code, `account/rateLimits/read` of `codex app-server`), which costs no credit. Only when the person opens the page, and each account once in five minutes, because asking often can end a login.
- **One in which nobody signed in cannot be chosen.** It stands only in Settings > Providers, and "Add account" takes it again.
- **Accounts stay on this device.** Neither names, addresses nor limits of an added account go to another device, also not to the person's own. A teammate's task starts with the usual account.

## Considered options

- **Tokens in AgentMind that it hands to the programs:** rejected. It would have to keep logins, and Anthropic does not allow other programs to.
- **One folder in which only the login is another one, by links:** rejected. T3 Code does that for Codex, and Codex replaces the links with files.
- **Going on by itself with the account that has credit left:** rejected. The conversation would go to another organization without a word, and no provider's terms clearly allow it.
- **Several accounts of every provider:** deferred. Kiro and Grok Build have such a folder too. Copilot has saved accounts in its CLI and SDK. OpenCode activates one account per integration on its shared server. See the [evidence for each agent](../providers/README.md).

## Consequences

- A new account starts with its own settings, plugins and MCP servers. The person's own skills, commands, agents, output styles, rules and `CLAUDE.md` of Claude Code come along by links ([decision 0051](0051-the-persons-own-under-every-account.md)). When the usual account has AgentMind's add-on, the new one gets it too.
- Claude Code does not mark the rows that it copies. AgentMind notes when a copy began (`account-copies/`), and leaves out what is older.
- On Windows and Linux the provider can write a login file below AgentMind's data folder. [Codex can also use the operating system's credential store](https://learn.chatgpt.com/docs/auth).
- A person can sign in anew in the same folder, so an account is "this folder" and not proof of who paid.
