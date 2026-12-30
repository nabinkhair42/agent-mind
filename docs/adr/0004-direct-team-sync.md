# Computers in a team connect directly

> Changed by [decision 0045](0045-one-kind-of-connected-device.md): every connected device can do everything on the others, also with pictures and files.

Computers in a team exchange the knowledge graph directly through iroh, encrypted from one computer to the other, and every computer keeps a full copy. A central server would be simpler to reason about, but someone would have to run it, pay for it and be trusted with everybody's conversations.

## Who may write what

- **A computer sends only its own rows, directly to each teammate.** The receiver takes the owner from the encrypted connection, never from the data, and keeps the rows under that computer's number, as in `session:@2/<id>`. So nobody can change or delete what another computer wrote.
- **Projects with a git remote, and their files, are the same on every computer.** They are never sent. Their label and time follow from the sessions that name them, so nobody can rename or delete them.
- **Every member may invite a computer and remove one.** There are no roles.
- **A removal is permanent for that key and always wins,** in whatever order the news arrives, with one exception that "After a theft" names. To come back, a computer needs a new invite, and it makes itself a new key. "Two that removed each other" has the rest.

We considered signing every row, so that teammates could pass on each other's rows. It needs much more code, for the one gain that history also arrives while its owner is away.

## Thoughts and steps are asked for, never synced

At first a teammate saw only the messages, and "Thoughts and steps are only on the computer where the agent ran" in place of the rest. The owner watched from a PC what an agent did on a Mac, saw nothing for minutes, and decided on 25 December 2026 that a teammate sees the steps too.

- **They stay on the computer where the agent ran,** in its transcript. A teammate's window asks for those of the page that a person looks at, and that computer reads, cleans and sends them. Neither side stores them, so they are not in search or in the graph, and a teammate who was offline has nothing to catch up on.
- **Only a member of the team gets them,** through the same check as every question. A removal ends a page that is open.
- **Pictures stay out.**
- The price: without that computer there are only the messages. We did not sync the steps, because they are many times larger than the messages, and what is shared cannot be taken back.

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

## Two teams never become one

A computer that has a team can invite only computers without one. Uniting two teams could not be undone: to separate them, each computer must be removed, and a removal is permanent for its key. The computer that joins says how many others would come along, and the one that invites refuses when both have a team. This protects against accidents, not against somebody who changed their AgentMind. Whoever has a valid invite gets in anyway.

- **Two of one team are recognized** when the one that invites knows the other, or the one that joins has met it. Two that know each other only through a third computer must wait until that one has told both.
- **Not counted** are computers that no longer know this one, and those that it only heard of and that answered that they do not know it. Such a computer is not passed on either, or the old team of a removed computer would get into the next one.
- **The former team gets nothing.** Once somebody new has joined a removed computer, that computer no longer answers or calls those that refused it, whatever they say later. It keeps them on its own list, and tells nobody that they are removed. An invite between the two ends this. So does a teammate that names them, but only after this computer has a new key.
- **A refusal from before the invite does not count after it.** The new key can call before the invite arrives, and is rightly refused then. Counted after the join, that would shut out the computer that just took this one in.
- **A computer that was removed, and has another team now, keeps its key and that team.** It needs a new key to come back, and its present team would not know it with that one.

- **While a computer joins another one, it lets nobody in.** Otherwise it could bring two teams together, because each one saw it without a team. When the answer is lost, the other one has stored it already. So both sides count again at the next try.

To move a team into another one, its computers leave it one by one.

## Two that removed each other

Each of the two shuts out the key of the other for good, and that stays so. They connect again when both get a new key, and that takes something from both persons: one makes the invite, the other one uses it. With the code, both look for computers, and one types it.

- **The one that makes the invite gets a new key first**, if it has no team and knows that a computer it removed shuts it out too. It knows that when it was refused before it removed the other one. Otherwise it asks that computer when a person uses its invite here. Such an invite never works, and the window says to make one on this side.
- **The one that uses the invite** gets its new key as after every removal.
- **A computer that has a team keeps its key**, because its team knows only that one. The window says what to do: another computer of the team removes it and takes it in again with an invite. That works only once every computer of the team has told it of the removal, because one that has not still counts. Then it has a new key and its team.

**Asking shows this computer's network address to the one that was removed,** and that it is on. So it asks only when a person used its invite, this computer has no team, and the answer is not known yet. Whoever has a stolen computer can see that address once, if it gets somebody without a team to use its invite. An invite with a new key would show it the same, because joining contacts whoever made the invite. Never asking would mean a new key on a guess: then a computer that removed another one, and tries the wrong direction first, stays in the list of the other one twice, with its sessions.

We did not take back the removal instead. A removal that can be undone would need news about it, and whoever has a stolen key could send that, or an invite under a name that everybody knows.

So the two are new computers for each other. They see each other's earlier sessions twice, and follow-ups that waited for the old one stay failed.

## Disconnect and Reconnect

A removal cannot be undone, so there is a second action that can. **Disconnect breaks the connection between two computers until the person who pressed it presses Reconnect.** It needs no invite, because both keep each other's key, and it lasts after a restart.

- **Nothing goes in either direction,** follow-ups and tasks included. The engine enforces it: the computer that disconnected neither calls nor answers the other one, whatever the window shows. The other one is told that it was disconnected, so it stops calling, says so, and offers no Reconnect of its own.
- **It is between these two only.** Other computers of the team go on with both. Nobody else hears of it.
- **The sessions of a disconnected or removed computer leave the board, the sidebar and the search, on both sides,** as Codex shows none of a host that is switched off. They stay stored, so Reconnect shows them again at once. A page that is open stays, and says why nothing can be sent. Agents that ask the knowledge graph still find them.
- **Follow-ups that were already on their way** wait here as for a computer that is closed, 7 days at most, and go after Reconnect. New ones are refused. What the other computer had already received is still done there.
- **An invite or a comparison between the two also ends it,** because both people did that on purpose.

## Computers on the same network

After the button "Look for devices", a computer shows itself for ten minutes to everyone on its network and finds others that look too. A person presses Connect on one, the other one shows six digits, and the person types them on the first. Then an ordinary invite travels over that connection.

- **A key that is never saved does the finding,** on an endpoint of its own. Strangers never see the key that the team knows, and no server is asked before the code was right.
- **The code is typed, not compared.** Until 25 December 2026 both screens showed the same digits, and both people pressed "They match". The owner did not understand what that asks for, and whoever presses without looking lets a stranger in. A code that has to be typed cannot be skipped. Apple TV, WhatsApp and Magic Wormhole do it the same way.
- **Both sides prove that they know the code, without sending it** (SPAKE2, from the crate `spake2`). The two keys that talk are part of it, so passing messages on does not help. Each wrong code can be one guess of a stranger, and three end the looking. Somebody between two computers can guess at both, so the chance is six in a million for each looking.
- **A code appears without a click on that computer,** as on a TV. So while it looks, anyone on the network can make one appear, learns how many computers its team has, and can end the looking with three wrong codes. Nothing is shared by that. A caller that says nothing keeps others out until the person presses Cancel; after that nobody can call this computer until it looks again, and it can still call others.
- **Nothing that the other side wrote stands beside the code,** because a name can hold another code in words. Names in the list show no digits when they have four or more.
- **The crate `spake2` was never audited,** as its authors say. It is small, widely used, and only guards these ten minutes: everything after it uses the keys of iroh. Release builds stay on stable Rust, because the `curve25519-dalek` 4 below it has a known fault (RUSTSEC-2026-0620) in nightly builds.
- **Removals travel along,** as with every invite. A computer that one side removed before drops out of the team of the other, and the window names it.

**Two ways to find run at the same time,** because in the first test between a Mac and a PC the first one alone found nothing:

- **mDNS, on every network of the computer.** Before, the system chose one network, which on a PC with virtual machines can be the wrong one.
- **Small messages of our own on UDP port 28463** (`crates/sync/src/hello.rs`): to everyone at once every 2 seconds, to each of the 254 addresses around this computer every 15 seconds, and an answer to whoever asks. They reach networks that drop messages to many computers.

**One open firewall is enough.** A firewall lets in the answers to what its own computer sent. So a closed computer finds an open one by asking it. When the open one calls the closed one, it says so in its message, and the closed one sends something to the caller, which opens the way back. The same happens once more when the invite is used. Because both use the same port, two closed computers also find each other.

The messages say what mDNS said before: a throwaway key, a port, and the name that the page shows before the click. Answers go only to addresses in a network of this computer and are no larger than the question. The last looking writes `finding.log` into the data folder: which ways were tried on which network and what was heard, without names of computers, keys or whole addresses. The number 28463 must stay, or versions do not find each other this way.

Finding still fails on networks that keep devices apart, such as many guest networks. The invite stays for that, and for computers far apart.

## After a theft

**Remove the lost computer on every computer of the team.** One removal spreads by itself, but only as computers meet, and these gaps stay open on purpose:

- Until a teammate knows of the removal, the lost computer can still act as a member there. It can read, send follow-ups, and remove others. Those join again with a new invite.
- It can invite a second computer before it is removed. That one stays until a person removes it too.
- It can name computers that do not exist, until the 1,000 places for computers that are known only from others are full. A new computer still joins with an invite, but the others may not take it in when they hear of it. They tell it that it connects by itself, which is not true then. An invite made directly on each of them helps.
- It can also name made-up computers as removed, until the 1,000 places for removed ones are full. The removal of a computer that is not known here yet is then not kept. If a member that has not heard of the removal names that computer, it gets in here, until this computer syncs with one that knows.
- With only Ana, Ben and a stolen computer: if the stolen one removes Ana at Ben first, Ben refuses Ana and never hears that Ana removed the stolen one. This ends when Ana joins Ben again, when Ben removes the stolen computer, or when Ben meets another computer that knows.
