# Computers in a team connect directly

Computers in a team exchange the knowledge graph directly through iroh, encrypted from one computer to the other, and every computer keeps a full copy. A central server would be simpler to reason about, but someone would have to run it, pay for it and be trusted with everybody's conversations.

## Who may write what

- **A computer sends only its own rows, directly to each teammate.** The receiver takes the owner from the encrypted connection, never from the data, and keeps the rows under that computer's number, as in `session:@2/<id>`. So nobody can change or delete what another computer wrote.
- **Projects with a git remote, and their files, are the same on every computer.** They are never sent. Their label and time follow from the sessions that name them, so nobody can rename or delete them.
- **Every member may invite a computer and remove one.** There are no roles.
- **A removal is permanent for that key and always wins,** in whatever order the news arrives. To come back, a computer needs a new invite, and it makes itself a new key.

We considered signing every row, so that teammates could pass on each other's rows. It needs much more code, for the one gain that history also arrives while its owner is away.

## Consequences

- Two computers exchange changes only while both are awake.
- History of a teammate arrives only while that teammate is awake, and stays missing for a new computer if that teammate is gone.
- A computer that comes back with a new key is a new computer. Teammates see its earlier sessions twice.
- When a direct connection is impossible, a relay passes the encrypted data along. It cannot read it.
- Something shared with a team cannot reliably be taken back, because every computer has a copy.
- One computer can send at most 4 GB of history and 1,000 follow-ups and tasks a week. A team can have had at most 1,000 computers.

## After a theft

**Remove the lost computer on every computer of the team.** One removal spreads by itself, but only as computers meet, and these gaps stay open on purpose:

- Until a teammate knows of the removal, the lost computer can still act as a member there. It can read, send follow-ups, and remove others. Those join again with a new invite.
- It can invite a second computer before it is removed. That one stays until a person removes it too.
- With only Ana, Ben and a stolen computer: if the stolen one removes Ana at Ben first, Ben refuses Ana and never hears that Ana removed the stolen one. This ends when Ana joins Ben again, when Ben removes the stolen computer, or when Ben meets another computer that knows.
