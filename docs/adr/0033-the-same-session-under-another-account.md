# The same session goes on under another account

Until now a Claude Code session that went on with another account became a copy in the folder of that account ([decision 0029](0029-several-accounts.md)). Claude's own app never lists that folder, so the original stood still there. The owner decided on 29 December 2026 that a session must not stay behind in Claude's own app after a switch.

So Claude Code now goes on with **the same session**: the same id and the same transcript, in the folder where it began. Only the login is another one. AgentMind starts the program with the folder of the account (`CLAUDE_CONFIG_DIR`) and names the session by its transcript, `--resume <path>`, without `--fork-session`. [That is documented](https://code.claude.com/docs/en/sessions#resume-a-session). No login is read, copied or moved.

## How it behaves

- **AgentMind remembers for each session with which account it goes on** and since when, in `session-accounts.json` of its data folder. It never leaves the device. The last choice counts, and else the folder of the transcript as before. Whoever starts, asks, stops or counts goes through `agentmind::accounts::of`.
- **Only after a click and a question.** The click is a yes for the organization that is signed in to that account then. When another one is signed in later, AgentMind asks again ([decision 0028](0028-a-direct-line-to-claude.md)).
- **What waited goes along,** then the words of the person. The model, the effort and the mode stay. **Changed on 31 December 2026** (issue 100): also a mode without checks, which it is in at the moment of the switch. An old note does not bring one back that the person left in the agent meanwhile.
- **Never two that write.** A session that is open in another program is not switched, and neither is one that works. AgentMind looks in the folders of all accounts, because Claude Code lists only what runs with its own.
- **A message goes where the person has the session open** (changed on 31 December 2026). When they opened it in Claude's app after the switch, its login is the usual one there, and the menu of the prompt box shows that login. The conversation is open under it already, so a message goes in. Only the words that the person wrote *with* the choice of an account stay with that account: they fail with its name, and "Send it there" takes the choice back. Nothing else waits because of them. Before, every message failed there, also the answer of a session to its control room, and nothing but closing the app helped.
- **A branch or an edit lies beside the session** and has the same account.
- **Tokens count for the account that the session had then.**
- **Removing an account drops its choices.** Those sessions belong again to the account from before.
- **Older copies stay** as they are: a session of the account in whose folder they lie, and one chat with the original.

## Considered options

- **Linking the transcript or the sessions folder into the folder of the account:** rejected. Both worked in the test, but Claude Code has a refusal for a transcript that is a link, links need special rights on Windows, and a linked folder would mix the sessions of two accounts.
- **Copying new rows back into the original:** rejected. AgentMind reads transcripts and never writes them.
- **Giving the token of the account to the usual folder:** rejected. AgentMind would have to handle logins.
- **The same for Codex:** not then, and since [decision 0040](0040-the-same-session-for-every-provider.md) with one lock for all homes. It finds a session only in its own home, also when the path is named. With a link it wrote the same file, but its lock against a second writer holds only inside one home: two programs wrote into one session at once. Codex's encrypted reasoning is [reported to fail](https://github.com/openai/codex/issues/53713) after a switch. So Codex still begins a new task with a quote.

## Consequences

- Settings, skills, add-ons, MCP servers, memory and personal instructions are those of the account and not of the original folder. The question says so when the usual folder has personal instructions and the account has none.
- Anthropic can still [refuse a conversation of another organization](https://platform.claude.com/docs/en/build-with-claude/preserved-thinking#another-organization-403). Then the follow-up fails with the way out. In another account the API leaves out earlier thinking.
- In a terminal the session is found by its id only with the usual login. With the login of the other account it has to be named by its path.
- Another provider cannot write into this record. AgentMind shows both parts as one chat, and the provider's own app shows only its part.
- Tried with made-up logins and a stand-in for the server. Two real accounts were not tried.
