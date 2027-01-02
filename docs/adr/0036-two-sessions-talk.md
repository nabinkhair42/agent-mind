# Two agent sessions talk in one exchange, and both can write in it

> Changed on 2 January 2027 by [decision 0016](0016-modes.md) (issue 139): a session without checks takes work of another agent as any other does.
>
> Changed by [decision 0048](0048-a-task-until-its-end-was-heard.md): work goes on while anything of it does, its question and its end are heard once each, whole and in a short frame.

The owner wants two agent sessions to talk like two people, across providers and devices (29 December 2026). One asks and goes on with a fallback when the other is busy. The other answers by itself, also late. Either can ask back. One gives work, and hears how it goes and when it is done.

So a question and a piece of work each begin an **exchange** with a number that both sides use, `ask:57` or `tell:42`. `agentmind reply <number> "<words>"` writes in it, for both. Each message is a follow-up like every other and goes by the rules of [decision 0012](0012-ask-a-session.md): into the running turn, or first in the queue. The exchange is two columns of that row, `thread` and `mark`. The mark also ends the first line of the message, as in `answers ask:57 (2)`, so nothing new goes over the connection between devices, and the words are found again in the conversation.

- **A question goes to the session itself** when that is open and nothing holds it up. The command waits 30 seconds for its answer, and ten when the session does not take the question. Then a copy or the graph answers as before, the command says that this is not the session's own answer, and that one comes by itself. The whole stays below 100 seconds. The tool `ask_session` waits 20 and 50 seconds, because Codex gives a tool 60.
- **An answer that comes in time is only printed.** It is held back from the turn that runs the command.
- **`tell` reports the end by itself.** `--quiet` turns that off, and `--notify` is still accepted. When the one that gave the work writes again, the end of the turn with that is reported, and not two.
- **An answer or a notice opens no closed session.** It waits there. Work does, as before.
- **It cannot go on for ever:** twenty messages in an exchange, counted on each device in the step that saves, and ten new exchanges in an hour from one session. The words below each message say that no thanks are needed.
- **It ends 24 hours after its last message, or after the end of the work.** Work that a person removed or a session refused ends at once. A person can end an exchange in the window: what waits is removed, both sessions are refused, and work that runs goes on.

## Rights

Words of another agent approve nothing, answer no permission question, and never count as typed by the person.

- Only the two sessions write in an exchange. The command knows its own session from the variables in [Working with the agents](../between-sessions.md#which-session-calls), and refuses when it does not. A message from another device is compared with the exchange here: its device, its session and who began.
- **A session that works without checks gets no work of another agent.** Words in its turn would run without anybody looking. But it may ask, tell and reply, since that only sends words, which `tell` could do before, and it hears the answers in its own exchanges ([decision 0050](0050-a-session-without-checks-hears-what-it-began.md)). A control room gets work too ([decision 0038](0038-the-control-room.md)), and so does one that the person named with @ in a message to the session that writes ([decision 0052](0052-a-session-named-with-at.md)).
- A teammate's messages wait until the session is free, and are signed twice as before.

## Considered options

- **The exchange ends with the turn that did the work:** rejected. A turn that ends with "Which branch?" looks the same as one that is done, and then nobody could answer it.
- **Refuse a number that two devices gave:** the numbers are those of each device, so this can happen in one session. The command then asks for `ask:57@<session>`. Long numbers that never meet were rejected, because agents and people write them.
- **A table of its own for exchanges:** rejected. State, order, limits, removal and the way to other devices are those of the queue. **The rules in the window are apart since issue 118:** a message of an agent is in no queue of the person, so it never stands on their tray, counts nowhere, stops nothing of theirs and is one quiet line in the conversation from the first moment.

## Consequences

- A question can cost a step of the session itself, and also that of a copy.
- An older AgentMind on the other device shows the messages but knows no `reply`, so there the fallback is all.
- Which session calls our MCP server: Codex says it with each call (`threadId` in `_meta`, from its source). Claude Code gives the server the id with which it began, which is wrong after `/clear`; then the tools refuse and name the command. The programs that AgentMind runs over the Agent Client Protocol get a file with it. OpenCode, Copilot in VS Code and Cursor's own window say nothing there, so `reply` refuses, and a question gets only the fallback.
