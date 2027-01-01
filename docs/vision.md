# Vision

**Nobody explains the same thing twice.** Not to a second session, not to another agent, not to a teammate's agent.

This is what the owner described on the first day, 23 December 2026, before any code existed, and said again more clearly on 2 January 2027. A plan, an issue or a review is checked against this page first. [Product](product.md) says in detail what exists today.

## The problem

People no longer work with one agent. They lead several at once, on several computers, in several accounts and with agents of several makers. Each new session starts at zero. So a person either stays in one long session, because they are afraid to lose what it knows, until it is too full to work well. Or they begin a session for each task, and explain the project, the decisions and the reasons again each time. In both cases the person carries what one agent knows to the next by hand, and loses details on the way.

## The answer: agents as a team

Think of colleagues in a company: a junior who does not know something asks the senior who does. A marketing session on one computer asks the engineering session on another "what did we ship today?" and gets the answer from the agent that built it.

There are four main uses, in the owner's order. The first two are two ways of working, and **neither is the better one**. AgentMind has to be good at both.

| | For whom | What AgentMind does |
|---|---|---|
| 1. **Control room** | Whoever wants to run everything in one place | One session keeps the goals and gives out the work. It starts a task session for each piece, instructs it and hears the result. The work itself stays out of its context, so that it does not fill up and the goals are not lost |
| 2. **Agents ask each other** | Whoever starts a new session for each task | The person names a session that knows it already, and AgentMind talks with that one for them. The new session gets the answer from the one that did the work |
| 3. **All accounts and providers** | Whoever has more than one | The same conversation goes on with another account or another agent, when credit ends or whenever the person wants, without explaining it again for Claude Code, Codex or OpenCode |
| 4. **The whole team in one place** | People who work on different parts of one project | Everyone reaches the sessions of all others, and learns from them what was done and why, without asking a person |

Two things hold for all four:

- **Everything in one app.** A person should not have to go back to the program of a provider because something is missing here. What the providers' own apps can do is the measure, for every provider.
- **Very fast.** A slow window would be one more thing to wait for.

## What it must do

| # | In the owner's sense | Status |
|---|---|---|
| 1 | **One screen with every running session**, of every agent, on every computer, grouped by project | Built for Claude Code, Codex, OpenCode, GitHub Copilot, Antigravity, Kiro, Cursor, Cline and the command line of Grok Build. New chats of Grok Build's app are not read yet |
| 2 | **It does not matter where a session began**: any terminal, an editor or its extension, or AgentMind | Built |
| 3 | **The same session in both places.** What is typed in the terminal shows in AgentMind, and what is sent from AgentMind arrives in the terminal | Built where the agent has a supported way in. Sessions of Antigravity, Kiro, Cursor and Copilot that are open in a window of their own can only be read; AgentMind starts others and goes on with finished ones |
| 4 | **A follow-up runs on the computer of its session**, and waits in a queue while the session is busy | Built, with pictures and files. A running session can also be stopped from another computer |
| 5 | **One agent asks another**, only when it needs to know something. Nothing is sent around unasked, and work is never interrupted | Built for Claude Code, Codex and OpenCode, with a [copy that answers](adr/0012-ask-a-session.md). Used between real sessions of Claude Code on one Mac |
| 6 | **One agent gives another a task**, and that one starts, or does it after its present work | Built. It goes into the running turn where the agent can take it, else first into the queue. Used every day on one Mac with Claude Code and Codex |
| 7 | **When the asked session has no credit, the knowledge graph answers.** No local model takes part: the asking agent reads the graph | Built |
| 8 | **The queue knows about credit.** Tasks wait until there is credit again and then go on by themselves | Built, where the agent names the time |
| 9 | **Work goes on elsewhere when credit ends**: the same session under another account that the person signed in to, or another agent, without explaining again | Built. Another agent is in the menu of the prompt box. After a new sign-in, "Continue" in the queue goes on. Not tried with real sessions yet |
| 10 | **Independent of account and maker.** Two people with two accounts work in one shared team | Built. Every connected computer is trusted like this one |
| 11 | **Computers connect in one room and between houses**, without a server that the project runs and without anybody else able to read | Built, and used between a Mac and a Windows PC. Between two houses it was not tried yet |
| 12 | **A knowledge graph that updates in the background** and joins projects, sessions, commits, files and what was said | Built. It does not know features or decisions as things of their own |
| 13 | **Agents that a session started are visible too** | Built for all but Antigravity |
| 14 | **Removed secrets**, so that sharing is safe | Built. It cannot recognize every secret |
| 15 | **macOS, Windows and Linux**, later also phones as a remote control | Built for the three desktops. Phones wait |
| 16 | **One session leads the others** without filling up with their work, and never loses the goals | [Built](adr/0038-the-control-room.md), and AgentMind itself is built this way. **Not reached yet:** a control room that lives for weeks still loses the reasons behind the goals when its own conversation is summarized. They have to be kept outside it, as on this page |

## What it must not be

- Not a set of agents with roles or special skills. Skills belong to the sessions; what counts is what a session has worked on.
- Not a permission system. A team trusts its members, and everybody sees everything.
- Not a way around an agent's maker. It keeps no logins, never switches accounts by itself, and uses only supported ways in.
- Not a referee between people who work on the same code. Git and the people do that.
- Not a business. It is free and open under the MIT license, and nobody hosts anything.

## How it must feel

- Fast: written in Rust, without lag.
- Calm and clean: almost black and white, with blue as the only accent, in light, dark and system looks. The board comes first, and a session opens like a modern coding agent.

## Where the code differs today

- **The graph does not know a decision or a reason as a thing of its own.** It finds the words that were said. So "why is it like this?" depends on asking the right session.
- **A new session knows nothing by itself.** It learns only when the person names a session, or when its agent thinks of asking.
- **Asking does not wait.** The first idea was that a question waits until the busy session is done. A read-only copy of the session answers at once and disturbs nothing ([decision 0012](adr/0012-ask-a-session.md)). Work that one session gives another does wait.

## What came later

The owner asked for these while using the app. They are built, and the [product page](product.md) has the details: the mode of an agent beside the send button, editing a sent message, branching from an answer, a page with the tokens used, files of the session's folder in the side panel, and AgentMind going on when its window is closed.
