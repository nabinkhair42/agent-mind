# A device gets everything, or only the projects that its person chose

Until now every connected device got all of a computer ([decision 0045](0045-one-kind-of-connected-device.md)). The owner wants a person in marketing to connect their computer to the team while it also holds their own projects (2 January 2027): "share particular folder instead of importing the entire system". Issue 138.

So the computer that shares keeps, for each other device, **everything** or **a list of projects**, also an empty one. The person chooses while connecting, and later in Settings > Devices. In a project on the list the device does what a connected device does today, with no other limit. A project that is not on it does not exist for that device.

## What it does

- **Kept only on the computer that shares**, in the table `share` of its graph, by the id that the connection of the device proves. Never trusted from the other side.
- **Closed by default.** A device that connects from now on gets nothing until its person chooses. A device without a row, and a row that cannot be read, get nothing. Devices that were connected before the update get everything, so the update takes nothing away.
- **What is sent** (`changes_for` in `crates/graph/src/team/rows.rs`): only the sessions of its projects, with their messages, sub-agents, commits and the links between them. A link to another project, a file of it or a sub-agent outside is left out, and the names of the accounts too. A row whose project is not known yet waits, and goes once it is known. A removal goes to nobody with a list, because it no longer says to which project it belonged.
- **A project added later brings its history,** and so does a session that comes into a shared project: their rows are logged as changed once more (`share_with`, the trigger `change_moved`). A device that gets everything gets them again, which changes nothing there. A session that moves to another project counts as in that one from then on.
- **What is asked** (`crates/sync/src/questions/gate.rs`): one gate before every question, which `reply` passes before anything is looked at. `named` says what each kind of `Ask` and `Deed` names here, in a match without a catch-all, so a new kind does not compile until somebody decides. The one question is whether each session, message, sub-agent, folder or approval belongs to the projects of the device. If not, the answer is the one for something that is not here, in the same words.
- **A session that the device began itself** counts as in its project until the graph puts it into one, by the reply to its request (`holds_for`). A new session stands in no project for a few seconds, and a follow-up or a stop meanwhile would fail for good.
- **A removal deletes the choice**, so a device that came back with the same key would get nothing. By [decision 0004](0004-direct-team-sync.md) it comes back with a new key anyway.
- **`Live` is cut down** to the sessions and folders of the projects, in `limit`, and says nothing of what it left out. Only `nothing_yet` says that the list is empty, so that the other side can show "Shares nothing with you yet"; with something on the list it is false, as with everything. What belongs to the computer and to no project, as agents, accounts, limits and models, is told as today.
- **Wishes** go to such a device only for the sessions of its projects.
- **The window's calls:** `App::sharing` (None until the person chose), `App::share`, `App::own_projects` and `App::shares_nothing_here` in `crates/engine/src/app/devices.rs`. The window asks by itself once for each device whose person has not chosen, and until then it gets nothing. "Share nothing" and Escape write an empty list, so the question does not come again.

## What it does not protect

- **Sharing hides the other projects, it does not lock them.** Whoever may work in a shared project can run an agent there, in every mode, and an agent can read the whole computer, also what is not shared, and send it back. So it is for people whom one trusts.
- **A terminal** of such a device is [held in the folder of the session](0035-a-terminal-on-my-other-device.md#a-held-terminal) by the system: there it works as the person's own, outside of it files are closed, and where the system cannot hold one (Windows, Linux without bubblewrap) none opens. What it writes into the project, git's settings and hooks too, can run later when its person works there. A device that gets everything gets a free one, as before.
- **What was sent stays there**, also after a project is taken away ([decision 0004](0004-direct-team-sync.md)).
- **Text inside a shared session** that quotes or names a private one goes along, as any text of it.
- **What a session here writes** to a session of that device, with `tell`, `ask` or the control room, goes with its title and project, whatever project it is in.
- **An older AgentMind on the computer that shares** knows no list and sends everything.
- **How busy the computer is:** the number of the last change goes to every device, and so does the number of the last change of the wishes. They say that something changed, not what.

## Considered options

- **A folder on the disk instead of a project:** rejected by the owner. Sessions belong to projects, and the same project is known on every computer.
- **Fewer rights in a shared project** (no follow-up, no mode without checks, a yes of the person for each message): built in part, and taken out by the owner on the same day: "If it is shared, there is no restriction, zero restriction."
- **Limiting the agents of such a device to its projects through our own server:** not built. An agent without checks would read the disk anyway.
