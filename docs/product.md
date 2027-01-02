# AgentMind product

AgentMind puts every coding agent session of a team in one window, whichever computer it runs on, so that nobody explains the same thing twice. People open a session, read its changes and send the next instruction. One session can lead the others, and agents ask what other sessions already did. [The vision](vision.md) has the four main uses. AgentMind runs no model and no agent of its own: it only organizes the sessions of the agents that people already use. The [glossary](../GLOSSARY.md) has the words.

**The problem:** each new session starts at zero, and what one session learned is gone when it ends. So people explain the same thing to each agent, or stay in one session until it is full. They run several agents at once on several computers, and lose track of which one waits for them. Teammates cannot see each other's sessions, so two agents solve the same problem.

**For:** a developer with several sessions, a small team that wants to know what was done today, and an agent that should know what others decided before it starts.

## What exists

Every line here is built and has passing tests, unless it says "planned". Tests use made-up sessions and stand-in agents. What was tried with a provider's real program is on [the page of that provider](providers/README.md). Most of the window was looked at on a Mac only. The owner uses each version on a Mac in a team with a Windows PC.

### Board and sidebar

- One card for each session, in the columns Needs you, Working, Ready and Finished (the last 7 days).
- [Needs you](window/needs-you.md): one page with a card for each session that asks, where the person answers it with the card of its own page, or learns why not and opens it. *Built and tested with made-up sessions only; never looked at in a window, in no look, and not with 30 cards.*
- The board is there with the first picture of the window. The first start asks which agents may be read, and then says how far the reading of old sessions is.
- A sidebar on every page, with projects, pins, an archive, unread marks and a card on rest. Sessions that another one began stand below it and can be folded, also those that Claude's app or Codex began by itself, and also on a connected device. A session can have a name of its own, and can be moved to another project. [Name, moved project and archive](adr/0046-what-belongs-to-a-session.md) are the same on every connected device, and pins, unread and folding are of this computer. A name and the archive that the person sets also stand at Codex and OpenCode, and the tooltip of Rename and Archive says "Only in AgentMind" for the others ([the table](providers/README.md#a-name-and-the-archive-at-the-provider), issue 82). *Tried with stand-ins only, never with a real Codex or OpenCode.* *The sharing was tried with made-up devices only.*
- A tab for each open session. [After Quit, an update or a crash](window/sidebar.md#tabs) AgentMind opens where the person left it, with the same tabs. *Tried only in tests.*
- [One chat](adr/0020-one-chat.md): a conversation that went on with another provider is one row in every list.
- Sessions in worktrees stand under their project with the branch, also when the worktree is gone.
- Search over sessions, messages, commits and files, and commands such as New task, which stand first when a word of theirs begins with what was typed (0.9.2).
- [Export](window/sidebar.md#what-a-person-does-with-a-session) a conversation as a Markdown file, without keys. *The dialog was tried on no system yet.*
- [Delete a session](adr/0021-delete-a-session.md) from AgentMind, here and for the team.
- Light, dark and system looks, and six accents.
- Menus of the app on macOS and Windows. Linux has none on purpose.
- [A status bar](window/sidebar.md#status-bar), on at first since 0.9.2: what is left of the limits, who needs the person and who works, devices online, whether this computer is kept awake, and an update that is ready. *Filmed with made-up data on a Mac only.* Since 0.9.3 (issue 149) Settings has a page Appearance, divided from General, with Look as three small pictures, Accent color and the status bar, whose limits, sessions and devices can be switched off one by one. *Seen in tests only, not yet by a person in the real window.*
- Notifications when a session finished, stopped or needs the person. *No real one was seen yet on any system.*
- A number on the app icon: sessions that need the person and unread finished ones, with a switch in Settings, General (issue 141). *0.9.2 never showed it on a Mac (the owner saw no number with the switch on): the window library asked macOS for alerts and sounds only, and AgentMind now asks for badges too, in the first number or message. What a scratch app saw: the question is answered once per bundle id, a second request with Badge added came back at once without a question, and `badgeSetting` went from notSupported to enabled. The owner saw a red 8 in a real Dock after answering "no" to messages (test app, macOS 27, 3 January 2027), so the number shows whatever was answered. Who updates from 0.9.2 with a yes gets the same second request: likely, not seen. Not seen yet: AgentMind itself in a Dock, and any taskbar or Linux dock.*

### Reading a session

- The conversation, with its steps, thoughts, commits, files, tables, links, and pictures from people and tools.
- [The session panel](window/session.md#session-panel): agent, account, device, folder, branch, usage, changes, what runs in the background and tasks, with a chosen model or account from the click on, as a column that stands there by itself where there is room, or as a card. *Tried only in tests, and not looked at by a person.*
- The turn as it happens, piece by piece where the agent has a stream, also for a teammate's session. *Not tried between two real computers.*
- What the page says the session does is what the sidebar, the board, Stop and Enter say: while a page is open, its reading of the transcript counts for all of them.
- Steps that open to the command and what came back. They are read at that moment and never stored.
- The agent's list of things to do.
- Sub-agents with their task, state, conversation and files, for all but Antigravity.
- Commands in the background, with a button that ends one, for every provider that tells of them, also on the person's other device.
- All changed files in one scroll: since the branch left the default one, uncommitted, or against another branch. When the folder is gone or has no git, the changes of the session alone. *"Compare against" was not tried between two real devices.*
- The session's commits, with whether each is on GitHub, and its folder as a tree with each file to read, also on another computer and with what git ignores.
- A person makes, renames, moves, copies, trashes and edits a file below the folder of a session, never an agent ([decision 0053](adr/0053-files-can-be-changed.md)), also on a connected device. *Filmed with made-up files on a Mac: the menu of the Files tab, the editor, a new file in new folders, dragging with Undo, Duplicate, and one file that went to the Trash. Cut, Copy and Paste ran only in tests, because they would have written into the clipboard of that Mac. The trash of Windows and Linux was never run, and nothing of this between two real devices. Unsaved text is kept when AgentMind ends, but not after a crash.* *The owner has made a new file with it; the rest no person has used yet.*
- Videos and sound files of this device play in Files, [with the player of the system](adr/0043-the-players-of-the-systems.md). *Tried on a Mac with an MP4, a video filmed sideways and an MP3. Never played on Windows and Linux. The Linux packages recommend GStreamer and its usual plugins; whether they install them was not tried.*
- [A terminal](adr/0023-terminal.md) with the person's own shell, also [on their other device](adr/0035-a-terminal-on-my-other-device.md). *Not tried on Windows and Linux, nor between two real devices.* The terminal of a device with [chosen projects](adr/0055-share-only-chosen-projects.md) is [held in the folder of its session](adr/0035-a-terminal-on-my-other-device.md#a-held-terminal): on macOS with the system's sandbox, on Linux with bubblewrap, on Windows not at all (no terminal for such a device). It runs the programs of the person's login PATH, all of git included, and never one in the home folder, above it or at the top of a disk. *Tried on macOS with made-up folders and two made-up devices; the Linux tests were never run.*
- Run at a block of shell code in an answer: it runs in that terminal. Agents that take follow-ups can get the output. *Tried with zsh and bash 3.2; fish, PowerShell and newer bash were not run.*
- How full the context window is, and with what. Where the agent gives no breakdown, Context shows the token count or window use it does report.
- A card for a pull request or an issue, through the person's own `gh`. *Never tried with GitHub itself.*
- Photos of an iPhone (HEIC) on a Mac only.

The session page is for reading. It does not edit, stage or undo changes. Only "Bring work back" changes files of a project.

### Follow-ups and tasks

- Send a follow-up to an open or a finished session, here and on another computer. It waits until the session is free, keeps its order and is sent at most once. It can be changed, moved and removed until it goes, and shows its pictures. *Pictures in the queue were not looked at in a real window.*
- Where the program of an agent is there more than once, the newest runs, and an update is seen without a restart. A Codex before 0.149.0 has no `codex queue`: a message for a session open in a terminal waits and says so. No usage error of an agent's program and no error in JSON stands in a row: only a plain sentence (issue 143). *Tried with stand-ins on macOS, not on Windows.*
- A message to a free session stands in the conversation from Enter on as it will once the record has it, with "Working" below it. In the conversation no words stand below it, also after "Send now"; what waits says why on the tray. Only a start of the agent that hangs says after 30 seconds that it takes longer than usual. New task does the same: it shows its message and an empty box where the page of the new session will have them, until that opens. *Tried in a real window with made-up agents only.*
- A finished Claude Code session starts its program when the person begins to write, so a message arrives without waiting for the start. *Tried in a real window with a made-up agent only.*
- It counts as sent only when the agent's own record shows it. One that fails keeps its reason and goes again only when the person asks. One that was given up on and arrives after all counts as sent, and lets those behind it go on.
- While the agent works, Enter puts a message into the queue, and [Send now](adr/0007-send-now.md) sends it into the running turn, also for a session on another device. Where the running turn cannot take a message, its row has "Stop and send": the turn stops, and that message goes first once it is over. *Tried with tests and stand-in sessions only.* Enter again on the empty box sends the last message that only the work holds back, not within half a second and not while the key is held (issue 151). General can turn that around. A picture for Kiro or Grok Build always waits for the next turn.
- [Stop](adr/0014-stop-one-turn.md) one turn. If only AgentMind runs the session and a question has no usable answers, the tray offers Stop.
- [Allow or deny](adr/0019-answer-a-question.md), [answer questions, approve plans, and allow for the session](adr/0026-more-answers.md).
- See what Claude Code's auto mode blocked, and allow exactly that once. What the review of Codex denied is only shown.
- [Continue here](adr/0034-continue-here.md): a session that is open in another program goes on in AgentMind once the person closed it there. "Let go" is the way back. Until then a message goes where it is open, [whichever login it has there](adr/0033-the-same-session-under-another-account.md). *Not tried with a real app.*
- Trust a folder for Claude Code from the window, where a follow-up or a task fails without its yes. Only the person's click says it, on the device of the folder. *Not tried with a real Claude Code.*
- After a stop, an error or used-up credit the queue waits. With a switch in General, sessions go on by themselves when credit is back. *Not tried with a real limit.*
- A session whose agent took a message and gave no answer for five minutes says so.
- Choose the model, the effort and the [mode](agents.md#modes), and see the choice on all of the person's devices. When the account or provider changes, the next agent gets a mode [it can take](providers/README.md), also in New task. Auto becomes Interactive in Copilot. Grok Build 1 takes no mode. *Tried with stand-ins and in tests only.*
- [Bring back with Up what the person wrote before](window/prompt-box.md#earlier-messages), with its files, sessions and pictures. *Not tried between two real devices.*
- Send `/commands` and skills, name files with `@` and sessions with `#`, and send pictures and files. [Skills work with every agent](providers/README.md#skills) that takes messages, also in New task and after a change of the provider, and a click opens their `SKILL.md`. Resting on a skill, in a message or in the step "Used the skill ...", shows its [card](window/session.md#links-files-and-tables) with what it does and its folder, and a step that only reads a `SKILL.md` is that step for every agent (issue 147). [A long pasted text is a tile](window/prompt-box.md#lists-chips-and-pictures) and goes as a file (issue 123). *Tried in tests with made-up folders only, never with a real agent.*
- Start a task on this or another computer: in a project, in any folder, [without a project](adr/0032-tasks-without-a-project.md), or in [a new worktree](adr/0008-worktrees.md). Bring the work of a worktree back, remove it, restore it. Every agent that is installed on the chosen device can start there, and one that cannot says why before Enter. *Tried between stand-ins only.*
- Fork a session, branch from an answer, and [edit something the person wrote](adr/0015-a-copy-goes-on.md), also in a session of another device. *Not tried on Windows, and between two devices with stand-ins only.* Kiro's copy ends with the turn of a prompt, and was never tried with a real Kiro.
- [Another provider goes on](adr/0018-another-agent-goes-on.md) with a session. From the choice on, the page [speaks of the one that gets the next message](window/prompt-box.md#model-mode-and-agent), and says before Enter when it cannot start. *Tried in a real window with made-up agents only.* [What gets lost](agents.md#another-agent-or-another-account).
- [Several accounts](adr/0029-several-accounts.md) of Claude Code, Codex, Copilot in a terminal and Grok Build on this device, each called what [its login](providers/README.md#whose-login-it-is) is called. An added account of Claude Code has the person's own skills, commands, agents, output styles and instructions, but not the plugins of the usual one. [The same session goes on](adr/0040-the-same-session-for-every-provider.md) with another one. The accounts stand beside their agent in the menu of the prompt box and of New task, a chosen one shows in the session panel at once, and while a turn runs "Switch now" stops it and lets the chosen account or agent go on, where the turn left something to go on with (issues 128, 130). New task proposes the account with the most left where the one chosen last has less than a tenth, and says why (issue 134). For a Grok Build 2 session that began outside AgentMind, the other account gets a summary in a new chat. *Two real logins were never tried, and neither were Windows and Linux.*
- *Planned:* send to a Copilot session that is open in a terminal, once Copilot's extensions are no longer experimental.

### Agents and other sessions

- [Ask a session](adr/0012-ask-a-session.md): it answers itself when it is open, or a copy of it does, or the graph.
- [Two sessions talk](adr/0036-two-sessions-talk.md): both can ask back and answer, also late and between devices. The tab Talks shows it on both sides. What one of them writes is one quiet line in the conversation from the first moment, never a row on the person's tray, and it counts in no queue of theirs and stops nothing of it (issue 118). A line that really waits says why, and has Remove, or "Send again" when it failed. *The session panel counts none of them.*
- Side chat: a person asks a session on the side, also with `/btw`, and a copy answers. It takes pictures, text files and skills, whose words go along, in the box of the prompt with only the `+` and send (issue 129). "Ask in side chat" below an answer puts it above that box, and the question goes with it (issue 140). *Tried with stand-ins only.*
- Read a session for free, and find one by what a person calls it.
- Give a session work with `agentmind tell`, and hear by itself, once each, that it needs its person and its whole end, with the reason when its turn failed, also on another device, where the end is the one its agent wrote down. A finished task from another device goes away by itself, and every session here whose folder is gone for ten minutes goes to the archive (issue 142, only with made-up folders), and words for it that begin with a skill it lacks say so. It goes into the running turn where the agent can take it. When the account is known to be at its limit it sends nothing, and says until when. A session without checks takes all of it as one with checks does, also from a connected device, and the turn runs in its mode ([decision 0016](adr/0016-modes.md), issue 139). *Not tried with a real limit, and without checks only with stand-ins.*
- `agentmind tasks` lists all work that a session gave, and `tell --from` gives one to another session with what was done so far ([decision 0048](adr/0048-a-task-until-its-end-was-heard.md)). The session panel lists them as Tasks, and a control room folds its done sessions in the sidebar. *Tried with stand-ins only; `--after` and answering a question from the panel are not there.*
- [The control room](adr/0038-the-control-room.md): one session leads the others, in every mode and on every connected device. Only a click gives the role, on any of them. A control room can change the effort alone with `change_session` or `agentmind model`. It puts finished sessions away with `agentmind archive`, as every session can with those that it began. *Tried with made-up sessions.* A task that another session began [goes to the archive by itself](between-sessions.md#a-finished-task-goes-away-by-itself) ten minutes after its work is over. *Tried in the window with made-up sessions only.*
- [An agent starts a session](adr/0039-an-agent-starts-a-session.md) with `agentmind start`, after the person saw the task and said yes.
- [Tasks that a session suggests](adr/0042-suggested-tasks.md) are cards in its conversation, with "Start session" and "Start all", and then say what each started session does. Those of Claude's app are read from its transcript. *Tried with stand-ins only.*
- [A session works through its own wish list](adr/0041-wishes-of-a-session.md): when a turn ended well, the top wish goes to it by itself. A person can change, pause and reorder the list on all connected devices. An agent can add one with `agentmind wish`, which starts only after the person allowed it. The field of a wish takes pictures, files, sessions and the agent's commands as the prompt box does. *Tried with stand-ins only, never with a real session.*

*All of this was tested with stand-ins and made-up devices, not between real sessions.*

### Knowledge graph

- Reads the sessions of Claude Code, Codex, OpenCode, GitHub Copilot, Antigravity, Kiro, Cursor, Grok Build and Cline, and picks up only what is new, of the agents that the person said yes to in the question at the first start or in Settings, Import ([decision 0049](adr/0049-ask-before-the-import.md)). A session begun or continued in AgentMind is always read. Remove in Settings, Import takes what was imported of one agent out again, here and on connected devices, until it is switched on. *Tried with made-up transcripts and two made-up devices.*
- A git that does not answer holds up only the sessions of its project, and a session that was started here comes in at once, under its folder until git names its project. *Tried with a stand-in for git, not with a real git that hangs.*
- Stores messages, commits, edited files and projects. A secret filter cleans everything before that, and cleans an older graph again when it improves.
- Answers agents through MCP.
- Goes on without a window, and as `agentmind run` without a screen. *Not tried on a real Windows computer.*
- Usage: tokens by time, type, agent, account and model, what they would cost at API prices, and what is left of each subscription on every device. *Not tried with two real devices.*
- Diagnostics: what AgentMind did for each session in the last 14 days, without any words of a conversation.
- Keeps the computer awake while an agent works, when the person turns that on. A session that waits for an answer does not count, also when its sub-agents go on. *Not tried on Windows and Linux.*

### Team

- Computers [connect directly](adr/0004-direct-team-sync.md) and encrypted, with a six-digit code on one network or an invite from far away. Used between a Mac and a Windows PC on one network. *Through a relay it was tried only on one computer.*
- See sessions on another computer, send to them, stop them, and start tasks there.
- [A connected device can do everything here](adr/0045-one-kind-of-connected-device.md) that a person can do at this one: write, answer, stop, delete, copy and change a session, open a terminal, switch the account, and give or allow the control room. Names, moved projects and the archive are the same on all of them, and pins, unread and folding stay of each device. *Tried with made-up devices only.*
- [Share only chosen projects](adr/0055-share-only-chosen-projects.md) with a device: it gets everything, or a list of projects, and a new device nothing until its person chooses. What is sent and what is asked holds to the list on the computer that shares. The window asks once by itself for each new device, and each row in Settings > Devices says what it gets and has "Shared projects". A device that gets nothing yet says so on the other side. *Tested with made-up devices and a made-up graph; not yet seen on two real computers (issue 138).*
- Disconnect and reconnect a computer, or remove it for good.
- Follow-ups for a computer that is off wait for 7 days.

### Updates

AgentMind [finds, downloads and installs new versions](adr/0009-updates.md) by itself, from the menu of the user control, and from Settings > General. [One window](window/settings.md#the-window-for-updates) says what is new and has the next step, and opens by itself once after an update. *That window was tried only in tests, and not by a person.* One button at the bottom of the sidebar stands for a newer AgentMind or provider, with a blue dot until the person looked (0.9.2, issue 145; the providers' rows come with issue 144). Whoever has 0.8.7 or older installs one more package by hand. On Linux it only says that a version is out, and with which command the package is updated.

Settings > Providers says beside the version of each of the nine agents when [a newer one is out](providers/README.md#updates), where its maker publishes that, and updates each with the command of the way it was installed, or checks for one where nothing publishes it, after a click and never as administrator. Where each version has a folder of its own (Claude Code, Codex and Cursor on a Mac and Linux) it neither waits for sessions nor lets any go; a run that stays behind npm says so quietly and is not offered again until npm names a later version; an older copy in another folder of the PATH is named in the row. A session that waits for a newer agent has the same Update button (issue 144). *Tried with stand-ins and in tests only, never with a real update.*

Tried on 30 December 2026 with two real packages, a key for the test and a list on the same computer. On a Mac with the packaged app, from both places, by itself, and with what can go wrong: no list, a wrong signature, another version, a lost connection, a full disk, a folder that cannot be changed, Quit during the download, and a package installed by hand meanwhile. For Windows in Wine, with the installer and the same code but without the window, because that needs graphics which Wine on a Mac does not have. With GitHub itself a Mac went from 0.8.8 to 0.8.9 on the same day, and from 0.8.9 to 0.9.0 on the next. *Whether a Windows PC did the same by itself is not known.*

The packages [are built on GitHub](adr/0047-packages-built-on-github.md), started by hand, and only signed on the owner's computer.

### Website

`site/` has one landing page, an about page, a privacy page and a changelog with the notes of every version, built into plain files with Astro; the license opens in a dialog. The landing page follows the layout the owner chose: the name, the sentence and the download with the real board below it; an agent that asks another and the control room, each with three pictures of the 0.9.1 window that a click on a point shows; what else it does as nine cards that go by sideways, each with a real picture; worktrees with a picture of New task; questions and the download again, in the colors of the app under the names and parts of shadcn/ui and in the type of GitHub's Copilot page (Mona Sans), and with made-up sessions only. It picks the Mac (Apple chip) or Windows (64 bit) download for the visitor's system, names the requirement before the click and shows the first-launch steps after it. Linux, phones, unknown systems and browsers without JavaScript go to the install part of the README. The early-access form is gone; `https://api.hitchai.chat/api/early-access` stays as it is and keeps the addresses that were asked for. `am.hitchai.chat` still shows the page for early access from 29 December 2026: the new one can go online now, because version 0.8.9 is public and has its two downloads.

## Platforms

| System | State |
|---|---|
| macOS | the owner uses it. The app is signed ad hoc, so a Mac warns |
| Windows | the owner uses it |
| Linux | everything builds and passes its tests on Ubuntu 24.04, and the window opens on X11 and Wayland on virtual screens. No real desktop has run it. The [packages](../packaging/README.md) install, start and go away again on Debian, Ubuntu, Fedora, openSUSE and Arch in containers. The window stays empty on X11 without a driver for the graphics card with an old Mesa, as in Debian 12 (22.3) and Ubuntu 22.04 (23.2); on Wayland it is fine there |
| iPhone and Android | on hold |

## Limits we accept

- **Everyone in a team can do everything on its computers**, and sees everything there that AgentMind shows. There are no roles and no private sessions. Files open only below the folder of a session, and a terminal of a device with chosen projects is held there. Even so, what somebody writes into a shared project, git's settings and hooks too, can run later when its person works there.
- **Connected devices learn each other's last internet addresses**, also of those that they never met and of one that is closed. An address can tell roughly where a device is, and a removed one keeps those it knew ([why](adr/0004-direct-team-sync.md#without-the-public-servers)).
- **The secret filter cannot recognize every secret**, and cannot read a picture or a file.
- The graph can miss files that an agent changed through shell commands, and commits whose message is not in the command.
- **Quitting AgentMind ends the turns that it runs.** Closing the window does not. Those of Claude Code and Codex go on at the next start, with the rights of whoever began them.
- A session that AgentMind runs waits at a question until someone answers it.
- A session of Copilot, Cursor, Antigravity, Kiro or Grok Build that is open in a window of its own shows as Finished, and nothing goes into it before it [goes on here](adr/0034-continue-here.md).
- When OpenCode's background server or VS Code ends in the middle of a turn, the session says so and its queue waits for the person. AgentMind starts neither by itself.
- An OpenCode or VS Code session counts as open for a day after it last changed, because those programs never close one.
- A sub-agent that never wrote how it ended shows as "unfinished".
- A new worktree has what git keeps and what `.worktreeinclude` lists. No setup script runs, and files of Git LFS are short stand-ins.
- A new task for Copilot needs its program `copilot`, or a VS Code that runs.
- Costs are API prices and not a bill. A new model has no price until an update.
- **Whoever leads has the rights of all that it leads.** A page or a file that misleads the control room can make a session without checks do harm.
- Two teams never become one. A computer that was removed comes back only as a new one, and its earlier sessions show twice.
- Two computers that are never on at the same time never get each other's sessions. New tasks do not wait for a computer that is off.
- An invite made without internet works only on the same network.

## Quality targets

| Measure | Target |
|---|---|
| First screen after opening the app | under 1 second |
| Opening another session | under 100 ms |
| Drawing one frame | under 8.3 ms, for 120 frames a second |
| What a session of this computer does, in the list | under 1 second, but [not every provider says it](agents.md#how-soon) |
| A new message on every computer of a team | within 2 seconds |
| Reading the whole board again, with 9,000 sessions | under 50 ms |
| Reading a session's page, or its commits and files | under 30 ms |
| Looking for new transcript text when there is none | under 100 ms |

All were met on one Mac in December 2026. Windows, Linux and real networks were not measured. Search has no target: with 180,000 messages the slowest took about 100 ms. To measure again, run the examples `window_speed` in `crates/desktop`, `big_history` in `crates/engine` with the scale 5, and `team_cost` and `how_soon` there.

## Out of scope

- Running a language model, or using a person's credit to build the graph.
- Storing logins or passwords for any agent.
- A server that the team or the project has to run.
- Being an editor. A person can change a file ([decision 0053](adr/0053-files-can-be-changed.md)), but the agent writes the code, or the person in their own editor.

[The decisions](adr/) say why it is this way.
