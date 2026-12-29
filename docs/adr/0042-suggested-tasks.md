# A suggested task is a card in the conversation, and starts once

A session can suggest a task for a session of its own. Claude's app shows it as a card with "Start session", and AgentMind showed only the words "the cards above". On 29 December 2026 the owner asked for these cards here, for every provider, with what each started session does.

- **The card stands below the last words of the turn that suggested the tasks.** Each has its title, the first line of its goal, "Start session" and "Dismiss", and opens to the whole brief and to how it would start. There is "Start all" when more than one can start.
- **Claude's own cards are read from the transcript** (`crates/graph/src/suggested.rs`) into a private table, so opening a session reads no transcript for them. [What the record says](../providers/claude-code.md#suggested-tasks).
- **For every other provider, and for Claude Code in a terminal,** the card is the question of [decision 0039](0039-an-agent-starts-a-session.md), as long as it can be answered. After the yes the card stays and shows the session.
- **No dialog while the page of that session is on the screen,** because the card there is the same question. It comes everywhere else, and also when the person leaves that page before they answered. The control room decided this on 29 December 2026, and the owner can still say no.
- **It starts with what its session has:** the provider, the account, the model, the effort, the mode and the folder. The call can name another model or effort, and ask for a new worktree. The brief goes as the first message of an [exchange](0036-two-sessions-talk.md), so the new session says "Started by", and both can write.
- **Never a higher mode.** A mode without checks is not taken over, and one that is not known is not guessed: the new session then has the first mode of its provider, which asks. A question of decision 0039 shows its mode, so there the yes covers it.
- **It is a click of the person,** so nobody asks a second time, and the limits of decision 0039 for agents do not hold it up.
- **It starts once.** The click is a row in the graph of the device with the session (`crates/messaging/src/suggestions.rs`), written before anything starts. The person's other devices show the cards of that device and send it their click, so nothing has to be merged. A start that AgentMind did not see to its end says so, and only another click tries again.
- **The session that suggested it hears of the start,** with the app's id of the task, so that it takes its own card away. That uses credit, as each message does.
- **What the app did counts.** One that was started or dismissed there has no button here, and one for the cloud, another computer or another folder starts only there: the closed card would not say where it goes. After seven days it is over, as in the app.
- A brief is the text of an agent: it goes through the secret filter and is shown as plain text.

## Considered options

- **Read the cards when somebody opens the session, like its steps:** rejected. The whole transcript would have to be read, because a card can be far above its end.
- **Tell every device of a click, as with wishes:** rejected. Only the device with the session can start it, so a click elsewhere needs that device anyway.
- **The dialog also on the page of the session:** rejected. It covered the card, so nobody could use that.

## Consequences

- While that device is offline, the others show no cards of it. A teammate never sees one.
- **Two clicks at the same moment in AgentMind and in Claude's app can start it twice.** Neither program hears of the other before the next message.
- The app says which session it started only [once that one ended a turn](../providers/claude-code.md#links-to-sessions). Until then AgentMind finds it by its title, and says "Started in Claude's app" when none or several have it.
- A person's "Dismiss" in Claude's app is not known to leave a mark in the transcript, so such a card can still have its button here.
