# The graph knows of a picture, but does not have it

> Changed by [decision 0013](0013-files-between-computers.md): a teammate who opens the message gets its pictures from the computer that has them.

A picture that a person sent with a message is not stored in the graph and never goes to a teammate. The secret filter cannot read a picture, and one is easily several MB. The message only says that it had one: its text in the graph begins with a line `[Picture]` for each. The window reads the pictures themselves from the agent's own record when the message comes near the screen.

This is hard to change later, because the text of a message is copied to every computer of a team.

## Considered options

- **A relation or a kind of its own for pictures:** rejected. An older AgentMind refuses a row with a relation it does not know, and a message with only pictures would be empty there. With the line in the text, an older version shows "[Picture]", which is true.
- **Small copies in the graph:** rejected, for the two reasons above.

## Consequences

- When the agent deletes its record, its pictures are gone here too. The message says "Not shown".
- On a teammate's computer the message says "Picture on Ana's Mac".
- A person who types `[Picture]` as the first line of a message gets an empty place for a picture.
- A graph from before gets the lines when a session is opened, once for each.
