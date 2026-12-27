# An account of a provider is a folder of its own

People have a login for work and one of their own with the same provider. Claude Code and Codex keep one login in one folder: `CLAUDE_CONFIG_DIR` and `CODEX_HOME` name another folder, and then login, settings, skills, MCP servers and sessions are separate. So an account in AgentMind is such a folder and a name.

## How it behaves

- **AgentMind knows an id, the agent, a name and the folder,** in `accounts.json` of its data folder. Never a login, a token or a password. It never opens a login file. The provider's own program signs in, in a terminal in Settings.
- **It also knows whose login it is,** in `logins.json` beside it, since 27 December 2026: the owner had "Work", "Work 1" and "Work 2" and could not tell them apart. The address comes from the provider's program (`claude auth status --json`, `account/read` of `codex app-server`), and the person's name from `.claude.json`; Codex does not say one. Both are shown in this window only. A person can give an account another name, and the address stays beside it.
- **The account that was there before has no folder.** For it AgentMind sets no variable: Claude Code looks for another entry in the keychain when the variable names its usual folder.
- **The folder of its transcript says which account a session has.** Nothing is stored for each session. Whoever starts, asks, stops or reads takes the folder from there, so two accounts can work at the same time and never mix.
- **A login in the environment beats every folder.** For an added account AgentMind takes such a variable out. For the usual one Settings names it.
- **Another account goes on only after a click,** and after the sentence that it gets the conversation. With Claude Code that is a copy in the other folder (`--resume <path of the transcript> --fork-session`), and both are one chat ([decision 0020](0020-one-chat.md)). Codex has no way between two folders, so there it is the hand-over of [decision 0018](0018-another-agent-goes-on.md).
- **Removing an account only forgets it.** The folder stays, and its sessions can still be read. A follow-up to one fails with the reason, and never goes to another account.
- **Accounts stay on this device.** Neither names, addresses nor limits of an added account go to another device, also not to the person's own. A teammate's task starts with the usual account.

## Considered options

- **Tokens in AgentMind that it hands to the programs:** rejected. It would have to keep logins, and Anthropic does not allow other programs to.
- **One folder in which only the login is another one, by links:** rejected. T3 Code does that for Codex, and Codex replaces the links with files.
- **Going on by itself with the account that has credit left:** rejected. The conversation would go to another organization without a word, and no provider's terms clearly allow it.
- **Several accounts of every provider:** not now. Kiro and Grok Build have such a folder too, but nobody has tried two logins there. Antigravity and Cursor have no documented way, Copilot only with a token, and OpenCode has one active account for the whole computer.

## Consequences

- A new account begins without settings, skills and MCP servers. When the usual account has AgentMind's add-on, the new one gets it too.
- Claude Code does not mark the rows that it copies. AgentMind notes when a copy began (`account-copies/`), and leaves out what is older.
- On Windows and Linux a login of an added account is a file below AgentMind's data folder, which the provider's program writes there.
- A person can sign in anew in the same folder, so an account is "this folder" and not proof of who paid.
