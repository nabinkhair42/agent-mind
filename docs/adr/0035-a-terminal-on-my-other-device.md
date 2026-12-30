# A terminal can run on the person's other device

> Changed by [decision 0045](0045-one-kind-of-connected-device.md): every connected device gets a terminal, not only the person's own.

The tab Terminal of a session on another device of the same person shows a shell that runs there, in the folder of the session. The owner wants every feature on every device, without another question. Whoever controls a device that is called "My device" can have the agents here run anything, so a shell gives it no new power, only a shorter way ([decision 0017](0017-my-other-computer.md)). The question that a person answers with "My device" now says that this device can then run commands here.

## How it behaves

- **Only the device with the shell decides.** It opens one only for a device that its person called theirs, and looks that up at each opening. When the person takes that back, disconnects the device or removes it, its shells end at once, with all that runs in them. A teammate never gets one.
- **It is a normal shell of that device,** started as for its own terminals ([decision 0023](0023-terminal.md)), with its system and its programs. AgentMind sends the keys that the shells of that system know.
- **What it prints comes as it is, and the asking device draws it.** Only that one has the screen and its history, and answers what a program asks of a terminal.
- **A stream of its own.** Each shell has one connection for itself, encrypted as all of them, so nothing else waits for it. Input, output and sizes are numbered or repeated, so after a break both sides go on exactly where they were: nothing is lost or typed twice.
- **At most 256 KB wait** until the other device says that it has them. Then the shell stands still, as behind a slow `ssh`. So `yes` fills no memory, and while the other device is away, a program that prints much waits as well.
- **It ends** with its own `exit`, with the cross of its tab, with AgentMind there, and when the asking device was away for ten minutes. That also happens after AgentMind was quit on the asking device, because its screen is gone then. A device has at most six at once; when it opens one more, one that it left behind makes room.
- **The tab says on whose device it is,** and in one line when that is offline. An older AgentMind, and one that does not call this device its own, is named with what to do about it. Keys do nothing while the device is away.
- **Nothing of it is stored, put into the graph or logged,** and the secret filter does not touch it: that would tear a screen apart. It is the person's own output on the way to the same person. What Run sends to the agent does pass the filter.
- **Run** at a block of code runs there too, while that device is online.

## Considered options

- **`ssh`:** rejected. It needs an account, an open port and a setup on each device, and Windows has none by default.
- **Send the finished screen instead of the output:** rejected. It loses the history and the selection, and the other device would have to know the colors and the size of the window.
- **Drop output while the other device is away:** rejected. The screen would be wrong after that, and nobody would know.
- **A question for each device or each terminal:** rejected by the owner.

## Consequences

- Devices that were called "My device" before this version get it as well.
- `Live::system` says that a device can do it. An older AgentMind says nothing, and nothing else changes for it.
- A build that prints more than 256 KB while the laptop that shows it sleeps goes on when it wakes up, or ends after ten minutes.
