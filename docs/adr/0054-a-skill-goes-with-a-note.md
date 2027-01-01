# A skill that an agent does not list goes with a note

Seven agents listed no skill in New task or in a finished session, and a chip of one that the person chose with another agent went out as a `/name` that the new agent did not know (issue 121, 1 January 2027). AgentMind now finds skills itself, in the folders that each agent reads and in those of the others ([the folders](../providers/README.md#skills)), and the person can name any of them to any agent that takes messages.

## What goes out

- A name that the agent lists itself goes as before. Its own list wins.
- Else a `/` before it at the very start becomes `$`, so that no agent reads it as a command it does not know and refuses it, or answers with nothing. Codex reads `$name` as its own sign.
- Below the text stands one note in a fixed form, with a line for each such skill: "is one of your skills. Use it. Its file: …" when the agent reads the folder of it, else "is not one of your skills. Read this file and follow it: …". The path is that of the `SKILL.md` that our list found on the device of the session.
- `crates/graph/src/skill_note.rs` writes the note and cuts it off again. Only that exact form at the very end is cut, so words that a person typed stay. The tray, the conversation, a copy, an edit and the graph never show it.
- Only the words of a person get one: a follow-up, a task, another agent or account that goes on, a fork, an edit of a sent message or in the queue, a wish. A message of an agent never does.
- A name of other signs than letters, digits and `- _ . :`, and a path with a line break or a control sign, get no line. A text that fits into 30,000 bytes without the note is never refused because of it: lines that do not fit are left out.
- A new note takes the place of an old one, so an edit or another provider never has two.

## Considered options

- **Link or copy the skill into a folder of the agent:** rejected by the owner. AgentMind writes in no folder of a person.
- **Send the text of the `SKILL.md` along:** rejected. It can be long, it would count against the 30,000 bytes, and an agent reads a file as well as it reads a message.
- **Send `/name` to every agent:** rejected. Several take a `/` at the start as a command, and refuse one they do not know.
- **Add the note in the window:** rejected. The list and the file are those of the device of the session, and the agent is known for sure only there. An older AgentMind on that device gets the text as before.

## What is hard to undo

Sessions keep the note in their transcripts. If the form changes, the old one has to stay known to `cut`, or old conversations show it.
