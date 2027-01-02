# Needs you

[The rules](../design.md) hold here too. One page where a person who leads many sessions answers all of them, without opening each one.

- It has exactly the sessions of the board's column Needs you (`Column::of`), of all projects and devices, also a failed turn, the newest first. So the number in its row of the sidebar and on the page is that of the column.
- One card for each: the title, the agent, the project, the device as the board names it, and since when. Below it what the page of that session shows for the same thing, with the same part (`composer::Question`): a command to allow, a question with its choices and own words, a plan, what auto mode blocked. A failed turn says why, in the words of its row on the tray.
- What cannot be answered from here, because the agent takes no answer from AgentMind, its device is away or runs an older AgentMind, shows what the board's card says (`board::said`, at most three lines), below it only where to answer it or why not, in the words of the session's page, and has "Open". A click on the title opens the session too.
- An answer that did not arrive says so on its card, as below the prompt box.
- Only while the page is on screen, and only for the sessions that ask, does it read what the cards need, in the background, as the page of each session does. Then no open session reads it at the same time.

## Keys

- Up and down go from card to card. The chosen card has the ring and alone the blue button. Enter does that button, Escape goes back to the board. Tab leads into the chosen card: into the choices of a question or plan with the first one lit, or its own words, else to its first button. Shift+Tab leads to its last button. In a field and in the choices the keys belong to them (the arrows, Enter, space for several), and Escape leads from there back to the cards. These are bindings of the page (`ui::bind_others`), because the kit's root binds Tab and the shell Escape, and a binding comes before a key listener.
- **A card without the ring never has the keyboard.** When the keyboard comes into a card in any way, by Tab on from another card or by a click, that card becomes the chosen one at once, so the ring always stands around what Enter answers. A click beside its buttons gives the keyboard back to the cards.
- **Enter never answers what the person has not seen.** A card that comes never moves the chosen one and never becomes the chosen one. Coming to the page, a card that became chosen because another one went, and a chosen card that asks something else take no key for half a second (`needs_you::SEE`). An answer goes to the question that was shown, by its name: when the session asks something else by then, the agent refuses it. "Allow for this session" is never on Enter.
- An answered card goes, and the next one that was there before is chosen. When the last one goes, the page stays with one quiet line, and its row in the sidebar goes once the person leaves.
