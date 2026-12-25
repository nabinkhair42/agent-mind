# A waiting follow-up can be sent now, into the running turn

A follow-up still waits until its session is free. New is "Send now" on one waiting follow-up: the agent reads it after its present step. Nothing is cut off, and it is never the default. This replaces "never" in [decision 0003](0003-queued-follow-ups.md); the rest of that decision stays.

The owner decided this on 25 December 2026, with Codex as the model. Nearly every product that was looked at offers both ways, and "I cannot correct it while it works" is a repeated complaint. Waiting stays the default because a wrong word in a running turn costs more than a wait, and because our follow-ups can come hours later, from a computer whose person does not see the running step.

## Considered options

- **Sending into the running turn by default**, as in the Codex terminal: rejected for the reasons above.
- **One button that joins where it can and interrupts where it cannot**: rejected, because users of other products report lost work from exactly that.

## Consequences

- It is offered only where the agent has a supported way to join without stopping a tool. Elsewhere the button is not there.
- "Nothing is cut off" means tools. Codex breaks off the thought or the answer that it is writing and begins it again with the new message (tried with 0.178.0); a running command ends first. That is how Codex itself does it.
- A teammate's follow-up always waits. Only the person at that computer sees what runs there.
- A follow-up that was sent now stands in the conversation at its own place, with the work after it below.
