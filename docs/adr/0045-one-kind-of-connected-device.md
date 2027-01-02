# A connected device can do everything here

> Changed by [decision 0055](0055-share-only-chosen-projects.md): a device gets everything, or only the projects that its person chose.

Until now a person could say of a connected computer that it is "My device" ([decision 0017](0017-my-other-computer.md)). Only then its words counted as typed here, and only then it answered questions, opened a terminal or saw the limits of the accounts. All others counted as a teammate's and could do less. The owner wants every feature from every device, without this choice and without a new one in its place (30 and 31 December 2026): "Everything should be shared between two devices. We will work on the restriction later."

So there is one kind of connected device, whether it came by the six digits or by an invite, and whoever sits in front of it. What a session can do on its own device it can do from every other one. The device with the session does the work and says when it cannot.

## What that means

- **Words from a connected device go to the agent as the person's own**, with the rights of the session, also into one without checks. The note "Sent through AgentMind, not typed by this computer's user" stays for what an agent wrote.
- **From there a person also** renames, moves and archives a session ([decision 0046](0046-what-belongs-to-a-session.md)), deletes it, copies it, branches from an answer, changes a message, makes it the control room, says yes to what an agent wants, lets a queue go on, uses the agent's commands, switches the account, and opens a terminal.
- **Names, addresses and limits of all accounts go to every connected device.** A login never does.
- **It is said where it happens, and nobody is asked again later.** Beside the code and beside the invite stands: "Whoever you connect can do everything on this computer: open a terminal, run agents, delete sessions."
- **Removing or disconnecting a device ends all of it at once.** What the device sent before and still waits here fails when it is removed.

## What another device still does not get

- **A file outside of the folder of the session.** "Outside of the shared folder" is the answer. `reach` in `crates/engine/src/files.rs` is the one place for this border. Until now "My device" could open a plan or a screenshot elsewhere, and that is gone.
- **The values in a file that can hold keys** ([decision 0044](0044-covered-values-can-be-seen.md)), and "Open in Finder" or another program, because the folder is not here.
- **A folder of its choice.** A new task begins only in a folder that this device offered.

Every question of another device passes `check` in `crates/sync/src/questions.rs` before anything here is looked at. A new limit belongs there.

## Considered options

- **Keep "My device":** rejected by the owner. It has to be said on both devices, and until then features are missing without a visible reason.
- **"Mine" or "a teammate's" as a question while connecting, or by the way of connecting:** rejected by the owner, as more to understand.
- **Hold a terminal and the agents in the folder of the session first:** put off by the owner until after the launch. Until then the border for files is no protection against somebody who opens a terminal.

## Consequences

- **Whoever is in a team can do on each of its computers what its person can do there.** Connect only with people whom you would let sit at your computer.
- **Devices that were connected before get everything with the update,** also those of other people. The notes of that version say so at the top, so that a person can remove a device first.
- Notifications and the question for a yes come on every connected device. The first answer counts.
- AgentMind before 0.9.0 still tells two kinds apart. It treats this device as before, and what it cannot do from here names the older version (`Live::does_all`).
- The narrower rights for the words of a stranger, in Claude Code, Codex and the agents of the protocol, are still in `crates/messaging`, for a sender that is not connected. No such words get into the queue now. They are kept for the border of the shared folder.

This changes the decisions [0004](0004-direct-team-sync.md), [0007](0007-send-now.md), [0012](0012-ask-a-session.md), [0016](0016-modes.md), [0019](0019-answer-a-question.md), [0021](0021-delete-a-session.md), [0022](0022-agent-client-protocol.md), [0024](0024-files-for-teammates.md), [0027](0027-another-agent-on-my-other-device.md), [0029](0029-several-accounts.md), [0031](0031-one-choice-on-all-devices.md), [0034](0034-continue-here.md), [0035](0035-a-terminal-on-my-other-device.md), [0037](0037-wishes.md), [0038](0038-the-control-room.md), [0039](0039-an-agent-starts-a-session.md), [0041](0041-wishes-of-a-session.md) and [0042](0042-suggested-tasks.md) wherever they give a teammate less than the person's own device.
