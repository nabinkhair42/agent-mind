# Computers in a team connect directly

Computers in a team exchange the knowledge graph directly through iroh, encrypted from one computer to the other, and every computer keeps a full copy. A central server would be simpler to reason about, but someone would have to run it, pay for it and be trusted with everybody's conversations.

## Who may write what

- **A computer sends only its own rows, directly to each teammate.** The receiver takes the owner from the encrypted connection, never from the data, and keeps the rows under that computer's number, as in `session:@2/<id>`. So nobody can change or delete what another computer wrote.
- **Projects with a git remote, and their files, are the same on every computer.** They are never sent. Their label and time follow from the sessions that name them, so nobody can rename or delete them.
- **Every member may invite a computer and remove one.** There are no roles.
- **A removal is permanent for that key and always wins,** in whatever order the news arrives, with one exception that "After a theft" names. To come back, a computer needs a new invite, and it makes itself a new key.

We considered signing every row, so that teammates could pass on each other's rows. It needs much more code, for the one gain that history also arrives while its owner is away.

## Consequences

- Two computers exchange changes only while both are awake.
- History of a teammate arrives only while that teammate is awake, and stays missing for a new computer if that teammate is gone.
- A computer that comes back with a new key is a new computer. Teammates see its earlier sessions twice.
- When a direct connection is impossible, a relay passes the encrypted data along. It cannot read it.
- The public servers of iroh help in two ways: they know where a computer is now, and they relay. Computers of a team that can reach each other directly also work without them, as "Without the public servers" says.
- Something shared with a team cannot reliably be taken back, because every computer has a copy.
- Members learn each other's last network addresses, also before they meet and while a computer is closed. An address can tell roughly where a computer is, such as at home or in the office, and a removed member keeps those it knew.
- One computer can send at most 4 GB of history and 1,000 follow-ups and tasks a week. A computer keeps at most 1,000 members and 1,000 removed ones that it knows only from others. An invite always lets its computer in, and a known computer can always be removed.

## Without the public servers

Every computer remembers where the others were last, keeps its own port, and tells its team where the members it has met are. A member can say anything about others and about itself, so that is only a place to look, and the key proves who answers. A computer calls no other relays than the ones it would use itself, and no ports of well-known services. It calls at most eight computers that it never met at a time, at four addresses each, and less and less often, down to once in ten minutes.

| Works without the servers | Needs them |
|---|---|
| Making and using an invite on the same network | An invite for a computer on another network that lets nothing in |
| Everyone finds everyone, however they joined | |
| Coming back after a restart, sleep, or a new address | Two computers that both got a new address, or lost their port, while neither was on, and no third member that is on has met both since |

A team of two without internet has no third member. When both moved, one of them needs a new invite from the other. It keeps its key, so it stays the same computer.

## After a theft

**Remove the lost computer on every computer of the team.** One removal spreads by itself, but only as computers meet, and these gaps stay open on purpose:

- Until a teammate knows of the removal, the lost computer can still act as a member there. It can read, send follow-ups, and remove others. Those join again with a new invite.
- It can invite a second computer before it is removed. That one stays until a person removes it too.
- It can name computers that do not exist, until the 1,000 places for computers that are known only from others are full. A new computer still joins with an invite, but the others may not take it in when they hear of it. They tell it that it connects by itself, which is not true then. An invite made directly on each of them helps.
- It can also name made-up computers as removed, until the 1,000 places for removed ones are full. The removal of a computer that is not known here yet is then not kept. If a member that has not heard of the removal names that computer, it gets in here, until this computer syncs with one that knows.
- With only Ana, Ben and a stolen computer: if the stolen one removes Ana at Ben first, Ben refuses Ana and never hears that Ana removed the stolen one. This ends when Ana joins Ben again, when Ben removes the stolen computer, or when Ben meets another computer that knows.
