# 26: The composer and the queued follow-ups

**What to build:** Writing a follow-up feels as good as in Codex, and a person sees at a glance what waits, what was refused, and what they can do about it.

**Blocked by:** None (can start immediately)

**Status:** resolved. Dragging rows was not tried by hand

The owner: the composer "is not that great", and the queued messages "don't look like that" in Codex.

- [x] How Codex and two other great coding apps show the composer and queued messages was looked up, with links and measured sizes, before drawing
- [x] Queued follow-ups sit apart from the box where a person writes, in their order, each on one line that can open
- [x] A waiting follow-up can be changed and removed until it is sent. One that is being sent cannot
- [x] A failed one says why, and can be sent again or removed
- [x] The box grows with the text up to a limit, then scrolls. The send button is clearly a button in every state
- [x] Working, needs you, cannot receive, offline and waiting each have one quiet, precise place, also for screen readers
- [x] The New task page uses the same composer
- [x] Works by keyboard, in both looks and in a narrow window
- [x] A follow-up that waits for an offline computer says so and until when. It can be changed and removed until it may have left, and then says why not
- [x] The box takes a new follow-up while the computer is offline, unless the last known state says that nobody can take it
- [x] When the session was closed before the computer came back, the queue, the quiet line and the board say that the follow-up waits until it is open again
- [x] `@` finds the files and folders of the project and the other sessions, and what was chosen is a chip in the sentence
- [x] One button on the New task page chooses agent, model and effort; a session names its model and effort
- [x] `+` offers what can be added, and says why something cannot
- [x] Waiting follow-ups change places by dragging and with the keyboard
- [x] `/` lists the agent's commands where they work from here

## Facts

- A row turns to `sending` when an agent takes it, so changing and removing happen only while it is `waiting`, in one step.
- The parts that the New task page shares are `shelf`, `field`, `writing`, `problem`, `known` and `send_button` in `crates/desktop/src/ui/composer.rs`, and `tray` and `OVERLAP` in `theme.rs`.
- When a computer took this one back, a follow-up that was sent again at once could show as failed although it had arrived. Now only what was there before is marked, once.
- A reason that leaves open whether a follow-up arrived must contain "may have arrived" or "can still arrive" (`words::unsure`), or the queue says "Not delivered". The board uses the same test.
- What was open on a computer when it was last online is known only after it was online once with this version. Until then its sessions take follow-ups, because nothing speaks against it.
- A closed session with waiting follow-ups stays in Finished, not in Needs you: at every start all sessions look finished for a moment.
- The chips are the kit's own `InlineToken`: one letter for the cursor, selection and undo, and `value()` is still the plain text that is sent. What a chip stands for is kept in `Drafts` by its words and written down with them, so a draft gets its chips back, also after a restart.
- What is sent about a session comes from `App::mention` and is put below the text only when it is sent (`drafts::whole`). When such a follow-up is changed, the box shows the sentence with its chip again and not these lines (`Drafts::sentence`).
- "Send now" is only shown where the engine says that the agent can take a message into its turn (`Session.joinable`), and never on a command. Tried in the window with a made-up OpenCode server: waiting, held while edited, Send now, Continue after a stop, an error and used-up credit, and a finished session that goes on. Not tried with Copilot.

## What was looked up

- Codex: <https://github.com/openai/codex/issues/34021>, a picture measured at 2x. The composer is 98 px high with corners of 20 to 22 px and a 28 px button 8 px from the edges. The tray is 14 px narrower on each side, a single row is 38 px high and further rows 32 px. Its actions are always visible. The [guide](https://learn.chatgpt.com/docs/prompting#steering-and-queuing) says what they do.
- Zed: <https://zed.dev/docs/ai/agent-panel>. The queue scrolls after 160 px.
- T3 Code: <https://github.com/pingdotgg/t3code>. A message that was sent while somebody edited it went out twice, so here saving fails when the row was taken.
