# Only the person of a computer chooses the mode of an agent

The prompt box offers the modes that an agent takes from outside, under the agent's own names. A mode decides what an agent may do without a question, so a choice can raise the rights of a session. That is for the person of that computer alone: here, or on another device that they called theirs there ([decision 0017](0017-my-other-computer.md)). A teammate chooses none, and their follow-ups go by the rules from before.

**Changed on 26 December 2026.** Until then, modes without any check, such as Bypass permissions and Full access, were offered to nobody. The owner said: "You can add the feature to enable bypass mode directly from our app, I think." Now the same person can choose them too, under these rules:

- It is a choice of its own each time: the last row, in red, and a question before it. It is never the default of the next task, and a copy, a session that goes on in another provider and an edited message begin without it.
- AgentMind marks the session on that computer, below `free/` in its data folder. The session stays in the mode for what the same person writes, also after a restart, until they choose another mode.
- While it works without checks, what a teammate or another agent (`agentmind tell`) writes to it is refused: their words would run without anybody looking. Taken back on 2 January 2027, see below.
- AgentMind never changes the provider's settings to make it possible. Where the provider refuses, the window says what the person can do.

**Changed on 31 December 2026.** A session that goes on in another provider keeps its mode, also the one without checks: it gets the one of that provider that means the same, and never one with more rights (issue 100, `like` in `crates/graph/src/modes.rs`). The owner: "changing account, provider should not change the mode of the session". The person said yes to it for this work, so no new question comes. A copy and an edited message still begin without it.

**Added on 29 December 2026.** The person can make one session the control room of their others, and its work goes also into a session without checks: [decision 0038](0038-the-control-room.md). For all other agents the rule above stays, except for one that the person named with @ in a message to the agent that writes ([decision 0052](0052-a-session-named-with-at.md), 31 December 2026). Both are needless since 2 January 2027.

**Added on 28 December 2026.** A mode that waits for the next message shows on all devices of the same person ([decision 0031](0031-one-choice-on-all-devices.md)). One without checks was still turned on after a question, on the device where the person chose it. On the others it stands in red, a click on another mode takes it back, and it does not outlast a restart of the device with the session.

**Changed on 2 January 2027.** A session without checks takes all that another session, a teammate or a connected device writes to it, as one with checks does (issue 139). The owner: "You are working with your own project, own session", and then "zero restriction. Not even we will not check whether it is in the bypass mode or any of the modes." Until then it took work only from its person, its control room ([decision 0038](0038-the-control-room.md)) and a session that the person named with @ ([decision 0052](0052-a-session-named-with-at.md)), and heard the answers in its own exchanges ([decision 0050](0050-a-session-without-checks-hears-what-it-began.md)). Those exceptions are gone with the rule.

- **Ask, tell, reply, wishes and work that an agent starts go in** as into a session with checks. The turn runs in the mode that the session has, also in Claude Code, where words of another session began the turn in the mode that asks until then. A "Continue" after a cut-off goes on as the turn went.
- **What stays:** the words of an agent are marked so for the agent and on both pages, and they approve nothing. No agent brings a mode: only the person, and a control room that they allowed, as before. An exchange has at most 20 messages, a session begins ten in an hour, and the secret filter stands. A device that is not connected any more still starts no closed session of Codex with full access, and starts one of Claude Code in Accept edits or Auto in the mode that asks, because a new program loses their limits.
- Work refused before, and the same refusal from a device with AgentMind 0.9.1, still reads as Refused and stands on no page of the person (`store::KEPT`).
- **What the person gives up:** when one agent was tricked by a text that it read, it can give work to a session without checks, and that work runs without anybody being asked. It stands on both pages, and Stop ends it.

**Changed on 2 January 2027.** A click of the person counts at once also in a turn that another session's message began (issue 126). Until then that turn kept the mode that asks, while the window said "Holds at once": the owner stood before one question after the other with Bypass permissions in red, and had to stop the turn. The click is a yes of the person, who sees what runs. It is for that turn alone:

- **Only a click does it**, here or on another own device. `agentmind mode`, also of the control room, is refused in such a turn as before. A click from before the turn began does nothing in it, because the person had not seen it.
- **What is asked at that moment gets its yes**, but never a question to the person.
- **At the end of the turn the mode from before is back**, in the same program. The next message of another session asks again. The next message of the person goes in the mode that they chose.
- **Words of other sessions wait for the end of the turn**, in every chosen mode, also those of the control room and answers. They would else run in a mode that the person chose for one turn only.
- When the person writes into that turn in the mode without checks, their next words go in it too, as after any message with it.

## Considered options

- **The turn of another session takes the mode for the whole session:** rejected. The next words of any agent would then be refused, or run without anybody looking, after a click that was about one turn.

- **A teammate may choose a stricter mode:** rejected. What is stricter cannot always be told. In Codex a mode takes the place of the person's own permission profile, so even Read only can open a file that the profile denied.
- **One list of modes for all agents:** rejected. "Plan" does not mean the same in Claude Code and in Copilot, and a translation would promise something that the agent does not do.
- **A teammate's words in such a session, after a switch to the mode that asks:** rejected. It would take the person's mode away behind their back.
- **Going on without checks because the transcript says so:** rejected at first. On 28 December 2026 the owner decided otherwise for Claude Code, "yes keep it in bypass mode": a session that got the mode in Claude Code's own window keeps it for what its person writes, here or on another own device. From the first such message on, a teammate and another agent were refused, as above, and before it their words started it in the mode that asks. Since 2 January 2027 their words go in it too. The other providers are as before.

## Consequences

- The computer with the session looks at the mode when it arrives and again when it is sent. A mode that it does not know, or that is not offered, is refused, and nothing is sent.
- When the person takes "My device" back, a follow-up with a mode that still waits is refused.
- A follow-up without a mode does the same as before, and so does a task.
- A person who chooses a mode for a Codex session with a profile of their own loses that profile in this session.
- A mode that comes with a message never goes into a running turn. One that the person chooses while AgentMind runs the session counts at once, since 28 December 2026, for Claude Code, and since 29 December for those of the Agent Client Protocol where the mode has checks: the owner had turned on Bypass permissions, and Claude went on asking. AgentMind then answers for them, but never a question. For a turn that another session's message began see the change of 2 January 2027.
