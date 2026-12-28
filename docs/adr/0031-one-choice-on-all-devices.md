# What is chosen for the next message is the same on all of a person's devices

The model, the effort and the mode in the prompt box of a session were known only to the window in which they were chosen. The owner asked on 28 December 2026 that each of their devices shows them.

The device with the session holds the choice (`crates/engine/src/choices.rs`). The others tell it with `Ask::Choose`, and hear what stands in `Live::choices` with everything else about its sessions, also about finished ones. An older AgentMind says nothing there, is asked nothing, and works as before.

- **Only the person's own devices.** Both have to call the other one "My device" ([decision 0017](0017-my-other-computer.md)): the one with the session, to say it and to take it, and the other one, to ask and to believe it. What a device chose no longer counts once "My device" is taken back.
- **The newest choice wins,** for the model with its effort and for the mode apart. A device that was offline says how long ago it was chosen, because clocks differ.
- **Taking back names what is taken back.** So a device that is behind cannot remove a newer choice.
- **It goes away** when a message left with it and the session's record shows it, or shows nothing for two minutes. A model that a running turn took without a message stays until the record shows it.
- **The mode without checks** goes by [decision 0016](0016-modes.md): it is turned on after a question on one device, and shows in red under the name that the device with the session has for it. It is never written to the disk.
- **Not told:** the text in the box, another agent or another account that is to go on ([decision 0029](0029-several-accounts.md)).

## Considered options

- **Each device tells all others:** rejected. Two that were apart would have to agree on the newest one, and the device with the session has to know it anyway.
- **As rows of the graph that the team exchanges:** rejected. Teammates get those too, and they stay for good.
