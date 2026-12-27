# The person answers what an agent asks from AgentMind

An agent that may not do something without asking stops and waits. A session that AgentMind started runs in the background, often on another computer, so nobody sees its question and it waits forever. The page of the session therefore shows the question with everything that would happen, and two buttons: Allow and Deny.

An answer is for one question, by a random name that only the page hears. It counts once. Claude Code asks in its own window at the same time, and the first answer counts.

Allowing is a right, like choosing a mode ([decision 0016](0016-modes.md)). Only the person of the computer answers, there or on another device that they called theirs ([decision 0017](0017-my-other-computer.md)). A teammate sees the question without the buttons, and the computer with the session refuses an answer from them.

## Considered options

- **"Always allow":** not now. Since 27 December 2026 a yes can hold for the session: [decision 0026](0026-more-answers.md). It would write a rule into the settings of the agent, and the agent's own window offers it.
- **Answers for a teammate's session:** rejected. A follow-up only asks an agent to do something, and an answer lets it.
- **Answering questions in words and approving plans here:** not now. Possible since 27 December 2026, see [decision 0026](0026-more-answers.md). The question and its choices are shown. Stop ends the turn, and a follow-up can say the answer.

## Consequences

- It works for Claude Code with the add-on of AgentMind 0.3.2 or later, for Codex in its shared server, for OpenCode, and for Copilot in VS Code. For the other agents the page still says where to answer.
- Where an agent offers only a yes that holds for longer, there are no buttons, and the page says where to answer.
- What does not fit into 8,000 characters has no buttons, because the person would not see all of it. A secret in it is hidden, as everywhere.
- A question that was open before the add-on was there cannot be answered here. The turn can be stopped.
