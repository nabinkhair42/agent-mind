# 21: Make the window look as good as Codex

**What to build:** The owner finds the interface "not that great" and named Codex as the reference. The board and the session page get its calm: smaller text, soft greys, few lines, more air.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

The owner's two Codex screenshots are in `.local/codex-screenshots/` on their Mac, with a README about the tools beside them. Colors below were measured there.

- [x] **Text:** the base size is 16 today, which makes everything big and heavy. Conversation 14 with a line height of about 22; sidebar, board and side panel 13; quiet details and code 12 to 12.5. Regular weight, medium only for page titles, card titles and column names
- [x] **Dark colors:** canvas `#181818`, also behind the side panel and changes; sidebar about `#1f2225`; selected row about `#313538`; composer `#343434`; cards and chips `#252525` to `#303030`; bubble about `#183e76`; sidebar titles `#d2d6d7`; labels `#909497`; lines `#252525` to `#2e2e2e`. Text keeps a contrast of 4.5:1, also the placeholder
- [x] **Light colors:** the same rules with matching light greys
- [x] **Lines:** hardly visible ones between sidebar, page and panel. No border on the composer, code blocks or selected rows
- [x] **Sidebar:** rows of 30 px, a folder icon for each project, sessions indented below it without the agent's icon. A mark at the right only for working, needs you and failed. Shortcuts show on hover
- [x] **Conversation:** one column in the middle, at most about 700 px, and the composer exactly as wide. 64 px above a person's message and 20 px below it, so that an answer stands closer to its question. Inline code as a small chip
- [x] **Composer:** floats over the end of the conversation. No line of status above it and no sentence below it: a short quiet line inside, only when there is something to say, that a screen reader can also read
- [x] **Side panel:** closed when a session is first opened, one button opens it, and the person's choice is remembered. A file under "Worked for" opens the panel at that file
- [x] **Changes:** softer fills, and a much weaker tint on changed words
- [x] **Board:** the owner likes the columns and what the cards say. Keep them, with the same sizes, greys and fewer lines
- [x] The text "Another computer" no longer squeezes the project name on a card
- [x] **Sidebar button:** one button at the top left that never moves. Closed, the sidebar is gone completely, and a blue dot on the button says that another session needs the person
- [ ] Screenshots at 1440 x 900, light and dark, were put beside the Codex ones and corrected, then shown to the owner. The comparison is done twice; the owner has not judged the last state yet

Most of this is `theme.rs`, a few shared sizes, and removing things. Correct `docs/design.md` where it says something else.
