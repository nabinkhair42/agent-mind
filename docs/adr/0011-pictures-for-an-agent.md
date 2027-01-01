# A picture for an agent is copied, and the text names the copy

> Changed by [decision 0013](0013-files-between-computers.md): pictures and other files go to another computer, and a session that a teammate starts may read what that teammate sent.

A person can put pictures into the prompt box. Each one, also a file that is already on the disk, is copied to `pictures/` in AgentMind's data folder, under a random name and with rights for this person only. The text for the agent ends with a line `Picture: <path>` for each. Every agent can open a file by its path, so this needs no protocol. OpenCode and Copilot in VS Code take pictures themselves, so they get the bytes in place of the lines.

The lines are part of the text in the draft, in the queue and at the agent. So a restart, an edit and a refused message keep the pictures without anything else to store. The graph and the window turn such a line into `[Picture]` (decision 0010), and the secret filter leaves out the path wherever else a text has it, so it never reaches a teammate.

## Considered options

- **Naming a picture where it is, and copying only pasted ones:** rejected. A screenshot is often moved or deleted before a waiting message goes out, and Claude Code would ask for each folder. Other files are named where they are, because they can be large and the agent may have to change them.
- **`--add-dir` for Claude Code:** rejected. It also lets the session change files there. Sessions that AgentMind starts or continues get one rule that allows only reading that folder. It is not in the person's settings.
- **Letting the mod approve the reading:** rejected. It would go past what the person has blocked.
- **Sending pictures to another computer:** not now. The row in the menu says so.

## Consequences

- Claude Code asks once before it reads the copy in a session that the person opened in a terminal in the mode that asks. The same holds for any file outside of the session's folder.
- The rule holds for the whole folder and as long as the session lives. A teammate who writes to that session later could have the agent describe a picture there, if they knew its random name or had it list the folder. A session that a teammate starts does not get the rule.
- Copies are deleted 30 days after they were made, when AgentMind starts. Messages of Claude Code and Codex then say "Not shown", and a message that waited longer has lost its picture. A text that was not sent yet keeps its copies as long as the text is there: the window marks them as new before the clean-up, for every draft and every saved wish.
- No agent takes the HEIC photos of an iPhone, so the copy is a JPEG. macOS makes it with `/usr/bin/sips`. A decoder of our own is out: libheif is LGPL, and HEVC has patents. On Windows and Linux a sentence says that such a photo opens only on a Mac.
- The copy of a photo stands upright. As the camera wrote it, it can lie on its side with only a note about that, which few programs read.
- Crossing a picture out leaves its copy until then.
