# A task lasts until its end was heard, and the one that gave it hears all of it once

The owner saw one control room with nine task sessions for a night (31 December 2026, issue 83). Work was called over while its tests still ran, the answer was cut at 2000 letters, the end came twice in a long frame, and nobody heard that a session waited for its person. "It is not only about messaging, it is about proper communication, task handling."

So work that one session gives another is a task with true states, and what comes back by itself is short and whole.

- **It goes on as long as anything of it does:** a turn of the session, more words of the same work in its queue, or a command that it began in the background. The end is that of the last turn before somebody else wrote. Where only the time without a sign tells it, it "seems done".
- **The one that gave it hears by itself, each once:** that it needs its person, with the question, and its end. Not that it began. The end has the last words up to 8000 letters and one line of facts. When the session reported with `reply`, the end carries none of its words. Several for one session come as one message.
- **The frame is two lines,** who it is from with its number, and that no person typed it. The rest stands in the skill and the MCP instructions, which an agent always has.
- **A look at all of them is free:** `agentmind tasks`, also as a tool. `tell --from` gives one to another session with what was done so far.
- **The window says five words** for a task in Talks and the session panel: Waits, Works, Needs you, Done, Failed. A stop, a refusal and a removal are Failed, and the sentence below says which. The graph and the commands keep their words, so an older AgentMind on another device reads them as before.
- **How many that one session started may work at once is the person's choice,** 4 until they choose, up to 12, in Settings, General.

## Considered options

- **A table of its own for tasks:** rejected for now. The row in the queue with its number already travels to other devices, and an AgentMind before 0.9.0 knows it.
- **`--after <task>`, which holds a task until another is over:** not now. The hold would have to be kept and looked at on the device with the session, also for one that comes from another device.
- **New words in the commands too:** not now. Agents and older devices read today's words, and the window is where a person reads them.

## Consequences

- A command in the background is known only of Claude Code and Copilot on this device. Claude Code's sub-agents in the background are not counted.
- A session that stays Working after its turn ended, as the engine says, holds the end back until it rests.
- A session rests in the moment when its program writes its last words, and the reader takes them in a little later. So an end that only the time tells waits until the transcript is read up to its end, or the words before would count as its answer.
- The question of a session is heard once for each wording of it. The same question again after an answer is not heard twice.

This changes [decision 0036](0036-two-sessions-talk.md) where the end is reported, [decision 0038](0038-the-control-room.md) for what a control room hears, and [decision 0039](0039-an-agent-starts-a-session.md) for the four at the same time.
