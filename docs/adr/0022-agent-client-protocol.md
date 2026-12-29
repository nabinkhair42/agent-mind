# AgentMind runs Cursor, Antigravity, Kiro and Copilot over the Agent Client Protocol

These four have no server that several programs can share, as Codex and OpenCode have, and no add-on like the one for Claude Code. Each has a program that speaks the [Agent Client Protocol](https://agentclientprotocol.com) over its input and output: `cursor-agent acp`, `agy acp`, `kiro-cli acp --agent-engine=v3` and `copilot --acp`. One client in AgentMind (`crates/messaging/src/acp`) starts tasks with them, sends follow-ups, follows the answer, stops a turn and passes on what they ask. What differs between them is one table, `provider.rs`. Grok Build came later as the fifth, with `grok agent stdio`.

AgentMind stays no harness: the provider's own program does all the work, with its own tools, rules, account and files. AgentMind declares neither files nor a terminal to it.

## How it behaves

- **One program for each session.** It lives as long as the session works, and five minutes longer. After that, after a crash and when AgentMind quits, the session is a finished one, and the next follow-up starts a program that loads it.
- **A session is never written to twice at once.** Before AgentMind loads one, it looks whether the provider has it open. Kiro loads such a session all the same, so AgentMind looks whether the process of its lease in `session-leases` runs. Copilot leaves a lock file beside the transcript. Antigravity lists its open conversations, and when it does not say, nothing is sent. With Cursor, only AgentMind has the sessions that can go on. Version 1 of Grok Build keeps a list of what is open. Version 2 says nothing, so only those that AgentMind began go on.
- **A message goes once.** It counts as sent when the agent does something with it or refuses it. If the program ends or stays silent before that, the follow-up fails with "this may have arrived", and only the person sends it again.
- **Free of checks only after a yes.** The person can turn it on for one session ([decision 0016](0016-modes.md)); Antigravity's and Kiro's program is then started again, because they take it only at the start. Any other session that comes back in such a mode is set to the one that asks first, and Copilot's "allow all" is switched off.
- **Questions** go the way of [decision 0019](0019-answer-a-question.md). Only an answer that the server marks as "allow once" or "reject once" gets a button. "Always" is never sent.
- **Only the person** starts a task or a finished session, here or from "My device". A teammate cannot, as with OpenCode: nobody knows what rights the session would have.
- **AgentMind never signs in.** It says which command does.

## Cursor's transcript

Cursor writes no transcript for these sessions. So AgentMind writes one, in the form of Cursor's others, below `~/.agentmind/cursor`, after the secret filter. The reader needs nothing new, except that these rows also say what a tool printed. If Cursor ever writes its own, that one counts.

## Considered options

- **One program for all sessions of a provider:** rejected. Not every server says that it can do that, and a crash would end all of them.
- **The command line without a window** (`agy -p`, `cursor-agent -p`, `copilot -p`): rejected. It cannot ask, stop or tell its steps in a common form.
- **Letting the program live on after AgentMind:** not possible. It ends when nobody reads its output, and nobody could answer what it asks.
- **A crate for the protocol:** not needed. It is a few kinds of JSON rows.

## Consequences

- Quitting AgentMind ends the turns that run in these four. Claude Code and Codex go on. (Neither does any longer, since decisions [0028](0028-a-direct-line-to-claude.md) and [0030](0030-one-keeper-one-contract.md).)
- Sessions that Cursor's own windows began cannot go on here: its server finds only its own. The same holds for Antigravity's App and editor, and for version 2 of Kiro's command line.
- Copilot's lock files are not documented. If they go away, an open terminal session looks closed.
- All of it was built from documentation, public source and recorded rows, and tested with stand-ins. Only the first messages of Cursor were tried with the real program.
