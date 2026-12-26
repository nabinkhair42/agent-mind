# A conversation that went on with another agent is one chat

People who choose another provider in the prompt box expect the same conversation to go on. Since [decision 0018](0018-another-agent-goes-on.md) it did so in a second session with the first one above it, and both stood in every list. Now they are one chat: one row in the sidebar, one card on the board, one result in the search, one in every count.

AgentMind is no harness and gets no conversation format of its own. A chat is only a view:

- **The provider owns its session:** the words, the model, the rights and the limits. Each part stays a real session that can be resumed in that provider's own program.
- **AgentMind owns the order:** which session goes on with which, and what the person keeps for the chat, such as its pin and its name. The order is read from the first message of the later session, as in 0018, and stored nowhere else.
- **The newest session goes on.** What the person writes goes to it, and its model, mode, tokens and context window are those that the page shows.

## The rules

They stand once, in `crates/engine/src/graph/chats.rs`. Every list gets its sessions from there.

- The newest session stands for the chat, with the title of the first one. It can be any number of sessions, between any two providers, and also back to the first provider.
- An earlier session stands on its own again when the person wrote in it after another one went on. An answer that it still finishes does not count.
- When two sessions go on with the same earlier one, the later one has it and the other stands alone.
- The most urgent part tells the state: first what needs the person or was not delivered, then what works, then what waits, then the newest. The header of the page then has a button that shows the earlier session, because only there it can be answered or stopped.
- Commits, changed files, questions and search results are those of the whole chat.
- Pin, name, unread and the draft go over to the newest session. The archive ends, because work goes on.
- Only sessions of one computer form a chat.

## What it changes in 0018

- "Hiding the old session: rejected" no longer holds. The reasons against it were work and waiting messages that nobody would see, and people who go on in the old program. The rules above cover both.
- The new agent gets as much of the conversation as fits 22,000 bytes, and not only its beginning and its end: the last messages whole, older ones shortened.

## Considered options

- **One stored conversation of our own that every provider is fed from:** rejected. That is a harness, and no provider could resume it.
- **Each list hides the earlier sessions itself:** rejected. Six lists would have to agree.

## Consequences

- What waits in the queue of the earlier session is still delivered there. It is a message of the person, so that session then stands on its own again.
- An older AgentMind on another computer shows the sessions one by one, as before.
