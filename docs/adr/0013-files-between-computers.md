# Pictures and files go to the one computer that a message is for

A picture or another file in the prompt box goes along with a message to a session or a new task on another computer of the team. The pictures of a message in a session there show here. The owner wants this: a screenshot has to work across the devices, and so has any other file. This changes [decision 0010](0010-pictures-of-a-person.md) and [decision 0011](0011-pictures-for-an-agent.md), which kept pictures on one computer.

**Sending.** For a session on another computer, a file that is no picture is copied too, to `files/` beside `pictures/`, so it can wait with the message. On its way the text has a mark such as `attached:<id>` in place of each path. The files go first, over a connection of their own, and then the message. The other computer writes each file under a name of ours into a folder for the sender (`pictures/from-<computer>/`, `files/from-<computer>/`) and puts its own paths into the text. The id of a file is the same for each try, so one that arrived is not sent again, and a message is never there without its files.

**Seeing.** The computer of the session gives the pictures of one message when a teammate opens it. They stay in memory here, 100 MB at most, and never on the disk. The graph has only `[Picture]`, as before.

**What another computer may do.** It says a size, an id and a name. A picture can have 20 MB and is one by its first bytes, any other file 50 MB, a message ten of them and 100 MB, and all that one sender has here 1 GB. The id has to be 32 hexadecimal digits. Of the name only the last part stays, without anything but letters, digits, `.`, `_` and `-`, behind our own beginning. No file gets the right to be executed, and AgentMind opens none. A text can only name files of its own sender. A computer that was removed neither gives nor gets anything.

## Considered options

- **The bytes inside the request for the message:** rejected. A request has a limit of its size, holds up the connection and is written down whole.
- **Offering files to the whole team and letting each computer fetch them:** rejected. Only the computer that the message is for gets them.
- **Keeping the pictures of teammates on the disk:** rejected. Then nobody could say where copies of a picture are.

## Consequences

- An older AgentMind cannot take files. The box says "Needs the new AgentMind there" and sends nothing.
- Messages to one computer go one after the other, so a large file holds up the later ones for it. Everything else goes on.
- A file that was cut off begins anew.
- The secret filter cannot read a picture or a file. Who sends one sends it as it is. So is a long pasted text, which is a copy in `files/` too. Only its first words, in the line of the message that names it, went through the filter.
- The graph keeps the random number of a pasted text and not its path, because the window finds the copy by it, also in an older message. Who reads the conversation sees that number in its raw text.
- A session of Claude Code that the person starts from AgentMind may read `pictures/` and `files/`. One that a teammate starts may read only the folders of that teammate. What comes from [another computer of the same person](0017-my-other-computer.md) counts as started here.
- Copies are deleted 30 days after they came, on both sides.
