# Pictures that a tool returned show like those of a person

A tool can give its agent a picture: a screenshot, or a picture file that the agent read. It shows in the opened step, small, and a click opens it large. The rules are those of [decision 0010](0010-pictures-of-a-person.md) and [decision 0013](0013-files-between-computers.md): it stays in the agent's transcript, is read there when somebody opens the step, and never gets into the graph. A teammate who opens the step gets it from the computer that has it.

Only bytes in the transcript count, 20 MB at most for each. A tool can name any address and any file of the computer, so AgentMind opens neither: such a picture says "Not shown".

A step says how many pictures came back. So a read picture opens, and any other file that an agent read still does not: its text is never given out.

## Considered options

- **Open the file that the agent read:** rejected. It can have changed since, it can be anywhere on the disk, and a teammate does not have it.
- **Keep these pictures from teammates:** rejected. What a command printed goes to them too, and a session with screenshots makes no sense without them.

## Consequences

- The secret filter cannot read a picture. A teammate sees a screenshot as it is.
- An older AgentMind says of no step that it has pictures, so nothing shows for a session on such a computer.
- Works for Claude Code, Codex and OpenCode. The transcripts of the others are not known to hold such pictures.
