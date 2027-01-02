# Working with the agents

AgentMind depends on how other companies' programs behave, and each update can change that. This page holds what is true for every provider. **Open the page of the provider you touch, too:** [the list, and what works with which](providers/README.md). When something stops working after an update, start there.

Two topics have pages of their own: [tokens](tokens.md), and [sessions that ask each other](between-sessions.md).

## Rules

- **Tests use stand-in agents**, as `crates/messaging/tests/` does. A real session would spend somebody's credit and could change their code.
- A real program can be tried without an account, with a stand-in model and folders of its own. Claude Code takes one through `ANTHROPIC_BASE_URL`, OpenCode as a provider in `opencode.json`, Copilot in the terminal through `COPILOT_PROVIDER_BASE_URL`, VS Code through the action `root/modelSourceRegisterRequested`. Most surprises only showed that way.
- **No row format is a promise.** Read defensively and skip what is unknown.
- Never keep or show `encrypted_content`, `reasoningOpaque`, `signature` or `native`. They are for the model's maker only.
- Ask each agent on a thread of its own. One that hangs takes ten seconds, and Claude Code up to thirty.
- AgentMind never signs in and never opens a login file. It says which command does it.
- Write down where a fact comes from: tried, documented, public source, or another reader. With the version and the date.

## One test for all

`crates/messaging/tests/contract` drives the same 18 checks for every provider with stand-ins, such as a task, a stop, a question, a used-up limit and a program that is killed. **Its table `ELSE` has all that does not work, with the reason that the window shows.** A change of it fails the test. When you add something, add it for every provider, or its reason there.

## Transcripts

- The graph keeps that there was a thought, that a tool was used and when a turn ended. The words are read from the transcript when somebody opens the line.
- One session can have several transcripts. Try all (`steps::transcripts`).
- Agents often commit in git's quiet mode, which prints nothing. So the output alone misses commits.
- When git no longer tells the changes of a session, they are read from its edits (`edits.rs`): Claude Code, Codex and Copilot. What a command changed is not among them.
- A session has more than one name, and a person uses the one they remember. The graph shows the name of the provider's own list and keeps every other one in the table `called`. Codex, Antigravity and Copilot have only the first line of the first message.

## What a session does

[The keeper](architecture.md#engine) decides. Where it hears it from:

| Session | Source | The words while they are written |
|---|---|---|
| Run by AgentMind | its program | yes |
| Claude Code with the add-on | `claude agents --json`, corrected by the add-on | yes |
| Claude Code without it | `claude agents --json` and the transcript | no, whole messages |
| Codex in its shared server | that server | yes |
| Codex elsewhere | its lock file and the transcript | no, whole messages |
| OpenCode, Copilot in VS Code | their server | yes |
| Cline | the file beside the transcript | no, whole steps |
| The others in a window of their own | nothing. They show as Finished until a page reads their transcript | no |

- **An agent that does not answer is unknown, not finished.** That holds after two questions without an answer or 60 seconds, and also before the first answer. A program that has quit refuses the connection, and that is an answer.
- OpenCode and VS Code never close a session. One counts as open for a day after it last changed. That is our own rule, and only for what is shown.
- A session of Copilot or Antigravity in a window of its own counts as done after two silent minutes, or after an hour while a tool has no answer.
- **A secret can be cut in two by any piece of a stream.** So each text is cleaned as a whole each time, and its unfinished end is held back.
- A call begins without its input. Until that is there, a step has a kind and no text.
- When the transcript is more than five seconds ahead of a stream, the page shows the transcript.
- **While a page is open, its reading of the transcript says it for everybody.** Only a page reads a transcript as it grows, so what `keeper::works` found there is also the state in the list, on the board, for Stop and for Enter, and the page can no longer say "Working" while they say the agent rests. A reading older than ten seconds, and a page that was closed, say nothing.

### How soon

Our own programs and the add-on are looked at every 200 ms, transcripts every 600 ms while that is quick, and an agent that answers at once is asked as often. Only `claude agents` starts a program for each question, so it is asked every three seconds while a session works, and at once when the add-on or the end of a turn in a transcript gives a reason.

The longest time until the list knew it, measured on one Mac with stand-ins on 29 December 2026 (`how_soon` in `crates/engine/examples`):

| Session | New | Works | Needs the person | Ends |
|---|---|---|---|---|
| Run by AgentMind, every provider that it runs | 0.6 s | 0.6 s | 0.6 s | 0.4 s |
| Claude Code elsewhere, with the add-on | 0.7 s | 0.5 s | 0.5 s | 0.6 s |
| Claude Code elsewhere, without it | 0.7 s | 0.9 s | **2.5 s** | 0.9 s |
| Codex in a program of its own | 0.7 s | 0.6 s | it does not say so | 0.6 s |
| Cline | 0.7 s | 0.5 s | it does not say so | 0.4 s |
| The others in a window of their own | 0.7 s | nobody says it | nobody says it | nobody says it |

- Claude Code writes nothing down when it waits for the person. Only the add-on says it at once.
- OpenCode's database is looked at every hundred times as long as that takes, so with version 1 and thousands of sessions a new one can take longer.
- Not measured: real agents, sessions on other devices, and OpenCode or Copilot in VS Code when a window of theirs begins the turn.

## Follow-ups

- **"Given" is not "sent".** That an agent took a message does not say that it reads it. Only its own transcript does, by the words. An open Claude Code session is the exception: its add-on says so. A command has nothing to be found by, so there the acceptance counts.
- **The engine alone says which message of the record a follow-up became** (`delivery::link`, issue 110): after each import and on each delivery round, the first message of the person with its words, at or after its claim, that no other follow-up became. The message carries that row to the window in the same read, so the window takes it and guesses by words only where no link is there yet: for a session on another device, and for a moment after a delivery round read the record itself. The words of a sent follow-up stay until it is found, ten minutes at most; those of a command or of one for another device go at once. A message that is deleted or changes its words, as when a transcript is read anew, loses its link, and a follow-up on its way is found again.
- **A message has a key from Enter on**: the window gives it one, the row keeps it, and the window finds its row by it. Texts that left the box are kept with their keys, and after a restart only those that no row has come back into the box, so a Quit at the wrong moment sends nothing twice.
- Words that begin with `<` are never found, because tools write such rows and the reader leaves them out.
- A free session that has not started on a follow-up after two minutes counts as silent. The follow-up fails, and turns to "sent" when it is found within 7 days.
- **That an agent took the words does not mean that it answers.** On 27 December 2026 a session took a follow-up and wrote nothing. So a free session without an answer gets "Continue" after five minutes, three times at most, and then the person hears it.
- Nothing is sent to a session that waits for its person.
- **After a stop, an error or used-up credit the queue pauses**, so that no follow-up is lost to the same error. A named time of new credit lets it go on a minute later. Copilot names none. "Continue" works before that time too, because the person may have signed in to another account.
- **A turn that ended because its program closed is no stop**, but only Claude Code writes down which of the two it was ([how](providers/claude-code.md#stop)). Codex writes `interrupted` for both. For OpenCode and Grok Build nobody knows it. There the queue waits for the person, unless AgentMind ran the turn itself and goes on with it. Copilot has a reason of its own for a stop, and any other counts as an error, which holds the queue too.
- **The "Continue" that AgentMind sends by itself after a cut-off or a reset has the rights of whoever began the turn**, and is signed as theirs when that was another session or a teammate (`cut_off::continues`, [decision 0028](adr/0028-a-direct-line-to-claude.md)). One that failed stands there as the person's, because only they send it again. So does one that a session refuses because its person turned the checks off during that turn: it says so, and "Send again" lets it go on.
- Claude Code goes on by itself about 50 seconds after a reset, when it is open in a terminal. So AgentMind waits 60.

A follow-up starts a finished session again. Which ones can go on is on the page of each provider.

### Ready before Enter

Where AgentMind would hand the message of a Claude Code session to a program of its own, that program starts when the person begins to write, as Enter would start it, also without checks. It gets no words. The window asks again at most once a minute while the person writes, so a long text or an old draft has its program at Enter, and its rest counts from then. Then its start no longer stands between Enter and the answer: with a stand-in that takes 4 s to start, 4.1 s became 0.05 s (`a_program_is_ready_before_enter` in `crates/messaging/tests/claude_line`). It also saves the question to `claude agents` at Enter, which starts Claude Code and is the likely cause of the 0.3 to 0.6 s between "queued" and "handed" (not measured with the real program). The sender is woken at once, so no round is waited for.

- None starts while another agent or account is chosen for the next message. That one gets no program before Enter, because its session does not exist yet.
- None starts for a session that is open in another program or on another device, out of credit, in a folder without trust, without its folder, of another account than the one signed in, or before the person said yes to the import. Each would ask something before the person sent anything.
- At most two wait for words. A third ends the oldest one that has none.
- The mode, the model and the account at Enter count. Another account, or a choice of no checks in the prompt box, ends the waiting program and starts a new one, as without it. One that goes on without checks notes it as Enter would, so that the words of others stay out meanwhile.
- A message while it starts waits for that program (`ready::Starts`), so there are never two.
- Codex keeps its 30 s: its program holds the session, so the person's own Codex cannot open it meanwhile, and a new one starts in half a second. Why the others start nothing is in [the table](providers/README.md), note 28.

## Stopping a turn

A stop names one turn ([decision 0014](adr/0014-stop-one-turn.md)). That an agent took it does not say that the turn ended, so AgentMind looks for five seconds and says when nobody confirms it. Claude Code and Codex check the name of the turn themselves. OpenCode, VS Code and the protocol do not, so AgentMind compares it right before.

**A stop says what it did**: it cut the turn off, or the turn was over before it got there, and then nothing was cut off. Where only the agent of the session knows — the add-on of Claude Code takes the stop, and another device does not say it — the record tells it afterwards, with the pause that a cut-off turn leaves.

## Questions

Who may answer is in [decision 0019](adr/0019-answer-a-question.md), and what can be answered in [decision 0026](adr/0026-more-answers.md). The agent's own window shows the question too, and the first answer counts. A second one is refused.

## Commands and pictures

- **The list of commands comes from the agent, never from folders.** Plugins, settings and versions change what a session has. Names and descriptions are untrusted text.
- Inside a text a `/name` is only words. Claude Code uses the skill by itself, and for Codex the window writes `$name`.
- A new task begins with a command only when a person typed it. Another device lists those of its sessions and folders, and looks again when one arrives.
- A picture is copied ([decision 0011](adr/0011-pictures-for-an-agent.md)). OpenCode, Copilot, the agents of the protocol and Claude Code on the direct line get the picture itself. Codex and an open Claude Code get its path. A command has no place for a picture, so there it is always the path.

## Models and efforts

- The list comes from the agent's own program on the computer where the task will run, so it fits that version and account. It is kept for ten minutes.
- Efforts are the agent's own words, and new ones appear.
- A choice goes with the next follow-up. The running turn takes one only in OpenCode and in a Claude Code that AgentMind runs.
- **What the running turn has already is no change**, so a text with the same model and mode goes into it everywhere. For the model that is what the last text of the last minute went out with, else what the record says. For the mode see below.
- **A choice that cannot be used any more holds the message back**, and the box says why. That also holds when the list of models cannot be read.
- OpenCode and VS Code accept a model that they do not have, without a word. So AgentMind looks into their list first.

## Modes

A mode says what an agent may do without a question. AgentMind shows the agent's own names, from `crates/graph/src/modes.rs`. [Decision 0016](adr/0016-modes.md) says who may choose one.

- The mode without checks stands last, in red, and asks first. How each agent takes it is on its page.
- A mode that asks nothing is never offered as an ordinary one, such as Autopilot in Copilot's terminal and Autonomous in Kiro. A session that comes back in one is set to the mode that asks.
- A session can offer fewer modes than its provider. The menu then says why, and offers [Continue here](#a-session-that-is-open-elsewhere).
- **After a switch of account or provider the mode stays** (issue 100): first one chosen for the next text, else what the session has. Another provider gets its mode of the same kind: without checks, only reads, edits without asking, Auto, or asks first. Where it has none, the one that asks, and one that only reads gets one that only reads. Never one with more rights: the button says when it has fewer. So OpenCode gets its Plan for every mode with checks, because its Build may do more than any of them, and decides itself after one without checks: the person's rules there allow no more than that. Of OpenCode's own modes only Plan goes along to another provider. Grok Build 1 has no modes and decides itself, and New task says so. Cursor and OpenCode have no mode without checks, and the menu says so. Read only is the one of Codex that asks before each change, so it comes back to Claude Code and Antigravity as their mode that asks before each change, and to the others as one that only reads. Kiro has no counterpart for some modes, so there and back can end in a stricter one.
- **No text gets more rights than the person sees** (issue 113). Codex writes the mode of a turn down about five seconds after it began. So the mode of a session is that of the last text that went out after the last turn of its record, else that of the record. The window keeps what the turn began with apart from what the person chose after that, and asks again with each read of the record until that shows it. Every mode that the person picks goes with the next text, also one that the session seems to be in already: only a new answer of the session takes it away.
- A mode that the person chooses counts at once in a Claude Code session that AgentMind runs, and in one over the protocol where the mode has checks. Else it comes with the next message. [The table](providers/README.md#work) has each agent.
- **In a turn of Claude Code that another session's message began it counts only until that turn ends**, and only by a click of the person ([decision 0016](adr/0016-modes.md)). Such a turn has a program of its own, in the mode that asks. The choice stays for the person's next message. Over the protocol a session has one program and one mode for everybody, so there a mode with checks stays.

## Another agent, or another account

| Choice | What happens on Send | What gets lost |
|---|---|---|
| Another agent in the prompt box | A new session in the same folder, once the old agent is done, with the chosen account and model, and the mode that means the same there. Both are [one chat](adr/0020-one-chat.md) | It gets a filtered quote of at most 22,000 bytes, with older messages shortened. What waits in the queue stays with the old session |
| Another account of Claude Code, Codex, Copilot in a terminal or a [Grok Build session that can go on here](providers/grok-build.md#two-versions) | [The same session goes on](adr/0040-the-same-session-for-every-provider.md): the same id, transcript, queue, model, effort and mode, also without checks | In another organization the server can refuse the conversation |
| Another account for a Copilot session of VS Code or a Grok Build 2 session begun outside AgentMind | A new task with a quote, in the terminal program | As with another agent |

- Choosing sends nothing and uses no credit. Only "Continue with" on a session out of credit sends "Continue", after a question.
- A session that works or is open elsewhere is not switched.
- **The other providers have one account at a time.** Why, and what works instead, is on the page of each.
- AgentMind takes the credential variables that it knows out of the environment of an added account (`crates/messaging/src/accounts.rs`). Other settings of the provider can still beat a folder.
- **No test used two real logins.** Sharing a transcript sends its history to another organization.

**Whose login it is** ([what each one says](providers/README.md#whose-login-it-is)): AgentMind asks the provider's own program when Settings > Providers, its menu on New task or the one of the prompt box is open. A yes is good for five minutes. Nothing here starts a turn or returns a token. No server of the protocol offers `auth/status`.

## A name and the archive at the provider

A name or an archive that the person sets with a click or a key goes on to Codex and OpenCode, in the background, and nowhere else: see [the table](providers/README.md#a-name-and-the-archive-at-the-provider) and [decision 0046](adr/0046-what-belongs-to-a-session.md). `messaging::only_here(agent, change)` is the one answer for each agent, used by the window (the tooltip "Only in AgentMind: ...") and read by a test against that table. Codex is never asked in a thread that another program holds, its archive goes there only while nothing of the session works, the reader follows its file into `archived_sessions`, and a turn unarchives it first (see the table), and the archive of an agent or of AgentMind itself is never sent. A refusal leaves the name here and writes one line in the log of AgentMind.

## A session that is open elsewhere

"Continue here" needs proof that no other program has the session. [Decision 0034](adr/0034-continue-here.md) has the proof for each provider, and `crates/messaging/src/here.rs` looks for it right before each start. Copilot in the terminal, Kiro 3, Antigravity and Grok Build 1 do not say by themselves that a session is open elsewhere. AgentMind finds out when a message goes, so the button stands at that message.

## Commands in the background

`crates/messaging/src/behind.rs` asks whoever knows them: the transcript in Claude Code and in Copilot in a terminal, the server in OpenCode and VS Code, and else the program that AgentMind runs. So for Codex, Grok Build and Antigravity only a session that AgentMind runs has them. Kiro ends each command with its turn, and Cursor and Cline do not tell. Only Claude Code's part was tried with a real program.

They end with the program, so AgentMind keeps it as long as one runs.

The card names the same ones as the tab, except for Copilot in a terminal, where nobody hears of the end. A provider's server is asked for a session only when that session works, had one or changed (`names` in `behind.rs`).

## What an agent's own check blocked

Claude Code in Auto and Codex in "Approve for me" can refuse a command without a question to the person. AgentMind knows it only from the program or the add-on, so it is gone when the program ends. One of ours is kept for an hour then, and the next turn takes the card away. What the person can do is on the pages of [Claude Code](providers/claude-code.md#questions-plans-and-commands) and [Codex](providers/codex.md#stop-and-questions). No other provider documents such a block, and Grok Build asks the person instead, by its own guide.

## On Windows

- OpenCode's folders are taken to be the same as on Linux, and VS Code's connection to be a named pipe or a port. Neither was tried.
- A read from a pipe has a time limit and a write has none.
- Claude Code runs its commands in Git Bash, which writes `C:\Users` as `/c/Users`. Git Bash can also set `HOME` to another folder, so the mod asks for `USERPROFILE` first.
- Codex can put a patch into JSON, where each backslash of a path is doubled. [How it is started](providers/codex.md#on-windows).
