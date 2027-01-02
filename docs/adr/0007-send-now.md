# A waiting follow-up can be sent now, into the running turn

A follow-up still waits until its session is free. New is "Send now" on one waiting follow-up: the agent reads it after its present step. Nothing is cut off, and it is never the default. This replaces "never" in [decision 0003](0003-queued-follow-ups.md); the rest of that decision stays.

The owner decided this on 25 December 2026, with Codex as the model. Nearly every product that was looked at offers both ways, and "I cannot correct it while it works" is a repeated complaint. Waiting stays the default because a wrong word in a running turn costs more than a wait, and because our follow-ups can come hours later, from a computer whose person does not see the running step.

**Changed on 28 December 2026.** What the person writes on another device that they called theirs here ([decision 0017](0017-my-other-computer.md)) goes into the running turn by itself, where the agent can take it. The owner wrote from their PC to a session on their Mac, and the message waited until all its sub-agents were done, because there was no "Send now" on the PC. The device with the session decides it when the message goes, so it waits again once "My device" is taken back. A message with another model or mode waits, because the running turn keeps its own.

On the same day the owner decided the same for the device with the session: Enter sends into the running turn, as in the Codex terminal, and Cmd+Shift+Enter lets the text wait. A session whose sub-agents work for an hour counts as busy all that time, so waiting had become the wrong default.

**Changed on 29 December 2026.** What another agent session of the same person writes with `agentmind tell`, here or on "My device", goes there by itself too, and so does the notice of what came of work: [decision 0012](0012-ask-a-session.md). It goes behind what the person sends now.

**Changed on 31 December 2026.** "I think it should queue it generally", the owner decided: while the agent works, Enter puts the message into the queue, on the device with the session and on every other one, and Cmd or Ctrl+Shift+Enter sends it into the running turn. This takes back the choice of 28 December. A queue shows what will be said, and there it can still be changed, moved and removed. Settings > General has "While the agent works, Enter" with Queue and Send now, because Codex has [such a choice](https://learn.chatgpt.com/docs/reference/settings) too.

What had led to the other default must not come back: a message that waits an hour for sub-agents, and nobody sees why. So the first row that waits says whose work it waits for, with the number of agents, and each row has "Send now" where the agent can take it, also on another device. The device with the session tells that its turn takes words (`joins`), and hears "Send now" as a question of its own (`Ask::Now`). An older AgentMind says neither, so there is no button for its sessions, and it still takes the words into its turn by itself. What a session writes with `agentmind tell` goes on as before.

**The keys changed on 1 January 2027.** Cmd+Enter on a Mac and Ctrl+Enter elsewhere, in place of Cmd or Ctrl+Shift+Enter, which goes on working. The owner wanted the keys that people know from other agents. Where Enter queues, these are the most common ones: [Claude Code](https://code.claude.com/docs/en/interactive-mode), [Cursor](https://cursor.com/docs/agent/overview), [Grok Build](https://docs.x.ai/build/keyboard-shortcuts), [OpenCode](https://github.com/anomalyco/opencode/blob/dev/packages/desktop/crates/opencode-ui/src/keymap/mod.rs) and [T3 Code](https://github.com/pingdotgg/t3code/blob/main/packages/shared/src/keybindings.ts) (read on that day). Codex differs: its extension has [Cmd or Ctrl+Shift+Enter](https://learn.chatgpt.com/docs/ide/settings/). On a Mac Ctrl+Enter works too, as in the terminal of Claude Code.

**Added on 2 January 2027.** A message that waits can always be sent now. The owner had to stop a turn by hand for a prompt that the turn could not take: "That new prompt cannot be forcefully submitted, right? There was a Send Now button for the queued prompt, right?" Where a row has no "Send now", because the running turn cannot take it (another mode, model or effort, a command, or an agent that takes nothing into a running turn), it has "Stop and send" in the same place. Its tooltip names the cost, and no question comes before it, because "Continue" lets the turn go on. It goes by what [the stop](0014-stop-one-turn.md) says, as "Switch now" does: once the turn is over the message goes first, with its own mode and model, and the pause of that stop ends for it and for those behind it. Nothing goes when the stop fails. Where AgentMind cannot stop the turn, or the open session takes nothing after a stop, there is no button. No key does it, so a key never stops a turn by accident.

## Considered options

- **Sending into the running turn by default**, as in the Codex terminal: rejected at first for the reasons above, and chosen from 28 to 31 December 2026.
- **One button that joins where it can and interrupts where it cannot**: rejected, because users of other products report lost work from exactly that. "Stop and send" is a button of its own, with its own name, and stands only where "Send now" cannot.

## Consequences

- It is offered only where the agent has a supported way to join without stopping a tool. Elsewhere the button is not there.
- "Nothing is cut off" means tools. Codex breaks off the thought or the answer that it is writing and begins it again with the new message (tried with 0.178.0); a running command ends first. That is how Codex itself does it.
- A teammate's follow-up always waits, also one that their agent wrote. The sender's window says that the other device does not call theirs "My device".
- A follow-up that was sent now stands in the conversation at its own place, with the work after it below.
