# Another agent goes on with a session on the person's other device, there

[Decision 0018](0018-another-agent-goes-on.md) let another agent go on with a session of this computer only. Now the prompt box also offers it for a session on another device that the person called theirs ([decision 0017](0017-my-other-computer.md)). The new session starts on that device, in the folder of the old one, and both are one chat on every device.

- **The device that has the session decides.** It starts the agent only when its person called the device that asks theirs. It looks at that for each request, and a teammate gets a refusal. So the person says "My device" on both.
- **The request names the session, never a folder.** That device finds the folder itself, also a worktree, which New task does not offer.
- **The words come from the device where the person writes.** It has the whole conversation of the old session, so it writes the same quote as for its own sessions. Only the folder and the branch are missing there, and the new agent starts in both.
- **The agents are those that New task offers for that device.** While it is offline there is no choice, and a request never waits: an agent that starts hours later on its own is not what somebody expects who changed the agent.

## Considered options

- **The request of New task, with the folder in it:** rejected. A teammate may send that one, and it takes only the folders that the device offered.
- **Asking the other device for the quote:** rejected. That is one more thing to ask for, and it would say the same.

## Consequences

- An older AgentMind there does not know the request. It is asked first, and the menu says in one sentence to update it.
- A message that was said there a moment ago and has not arrived here yet is missing in the quote. The new agent can read it with `read_session`.
