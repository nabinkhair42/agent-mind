# Questions, plans and a yes for the session are answered in AgentMind

[Decision 0019](0019-answer-a-question.md) gave two answers to an agent that waits: Allow and Deny. The owner wants to handle a waiting session without leaving AgentMind, so there are more now. Who may answer stays the same: the person of the computer, there or on another device that they called theirs ([decision 0017](0017-my-other-computer.md)). A teammate sees the question without an answer, and the computer with the session refuses theirs.

## Allow for this session

A third button stands beside Deny and Allow where the agent offers a yes that ends with the session. The line above it says what it allows, in the agent's own rule, because that can be more than the one command: "For this session: Bash(npm run *)".

AgentMind never writes a lasting rule into the settings of an agent or into a project. So there is no third button where the lasting yes of an agent would be saved, or where nobody can find out how long it lasts.

- **Claude Code:** the rules that it suggests itself, with the destination `session` in place of its settings file. For a change of a file it suggests its mode Accept edits.
- **Codex:** `acceptForSession`, which its server keeps in memory.
- **Copilot in VS Code:** its choice "in this Session", which it keeps with that one session.
- **Not OpenCode:** its "always" is saved for the project, also for later sessions.
- **Not over the Agent Client Protocol:** the agent decides how long "always" lasts, and Kiro saves it.

## Questions in words

The choices stand as cards, one question after the other as in Codex, and own words where the agent takes them. A click answers a single question. Several are sent together with a button, because an answer cannot be taken back. With the keyboard a number or an arrow goes to a choice and Enter takes it, so somebody who only began to write answers nothing by mistake. The keyboard goes to the card by itself only when the box below is empty.

An answer names the places of the choices, never their words. The words on the page went through the secret filter, so the process that answers looks at the question of the agent again and takes its own values. Own words pass the same checks as a follow-up. An answer counts once, by the random name of the question, and one that comes too late is dropped without a message when the question is gone.

A question that has more than texts and choices, that wants a secret, or that does not fit on the page is only shown, with where to answer it.

## A plan

The card of a plan says in which mode the agent goes on, with only two modes for Claude Code: Accept edits and Manual. Its own Auto is left out, because not every account has it, and the one without checks is never offered here. Words in place of a choice keep it planning.

In the Claude desktop app a hook cannot set the mode, so nobody could say how the agent would go on. There the card only takes words, and the plan is approved in the app. For Copilot in VS Code, Autopilot is left out of the ways that it offers. Codex has no such request: its turn ends with the plan, and the next follow-up goes on.

## Considered options

- **JavaScript that puts the answer together:** rejected. The add-on hands the question to our program and passes on what that prints, so the rules stand in one place and are tested in Rust.
- **Asking for each answer on a page of its own:** rejected. The card, the menu row and the field were there.

- **"Always allow":** rejected. It would change what later sessions may do, and the agent's own window offers it.
- **A rule of our own that is narrower than the one of the agent:** rejected. The rule on the page would then be another one than the agent shows for the same thing.

## Consequences

- A session keeps the add-on it started with. One from before AgentMind 0.5.4 takes only Allow and Deny.
- Over the Agent Client Protocol AgentMind now says that it takes forms (`elicitation`). An agent can then ask in one where it asked in its text before. A form that cannot be shown is answered with `cancel` at once, so nothing waits for it.
- An older AgentMind on another device shows a question as before, and offers no answer for it.
- A rule longer than 300 characters gets no button, because nobody would read it.
