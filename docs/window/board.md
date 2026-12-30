# Board

[The rules](../design.md) hold here too. One card for each session, in the column of its state. The cards of sessions move by themselves and cannot be dragged. The page has no search, filter or main button: those are in the sidebar.

| Column | On the card | In its footer |
|---|---|---|
| Needs you | what the agent asks | what it wants to do, "Wants to run cargo test", in blue |
| Working | what it does now, and how many of its agents work | the next follow-up |
| Ready | its last message | files and lines changed |
| Finished | one panel with a row for each session: its commits, or how many follow-ups wait | "Older sessions", beyond 7 days |

- As soon as a session of another device is there, every card names its device, this one too.
- **Out of credit** stands in the footer in quiet grey, with the time that the agent named, and below it "Continue with" for each other account that has something left. A click on the card opens the session, where the menu of the prompt box also has the other agents.
- **"Stopped with an error"** is red, and goes as soon as the session works again.
- A session that waits while its agents still work stands in Working, because nobody has to do anything yet. It still takes a follow-up. When it asks something, it stands in Needs you.
- A command in the background is a quiet line on the card, which stays in Ready. So is "Waits for Speed up search" or "Awaited by Fix the cart", when two sessions talk. There is never more than one such line.
- An empty column shows nothing below its name.
- Where the columns do not fit, the board scrolls sideways, and a part of the next column always shows, so that nobody misses it.
- The first picture of the window has the sessions. Until an agent has answered, its sessions stand in Finished with "Looking for it".
- The first start says how far the reading is, "1,204 of 5,000 files", and new cards come meanwhile. "No sessions yet" comes only when all was read.
