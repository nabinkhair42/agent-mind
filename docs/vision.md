# Vision

What the owner described on the first day, 23 December 2026, before any code existed. A plan, an issue or a review is checked against this page first. [Product](product.md) says in detail what exists today.

## The idea

People no longer work with one agent. They lead several at once, on several computers, in several accounts and with agents of several makers. Today the person carries what one agent knows to the next by hand, explains everything twice, and loses details on the way.

AgentMind makes these agents a team. Think of colleagues in a company: a junior who does not know something asks the senior who does. A marketing session on one computer asks the engineering session on another "what did we ship today?" and gets the answer from the agent that built it.

## What it must do

| # | In the owner's sense | Status |
|---|---|---|
| 1 | **One screen with every running session**, of every agent, on every computer, grouped by project | Built for Claude Code, Codex, OpenCode, GitHub Copilot, Antigravity, Kiro, Cursor, Cline and the command line of Grok Build. New chats of Grok Build's app are not read yet |
| 2 | **It does not matter where a session began**: any terminal, an editor or its extension, or AgentMind | Built |
| 3 | **The same session in both places.** What is typed in the terminal shows in AgentMind, and what is sent from AgentMind arrives in the terminal | Built where the agent has a supported way in. Sessions of Antigravity, Kiro, Cursor and Copilot that are open in a window of their own can only be read; AgentMind starts others and goes on with finished ones |
| 4 | **A follow-up runs on the computer of its session**, and waits in a queue while the session is busy | Built, with pictures and files. A running session can also be stopped from another computer |
| 5 | **One agent asks another**, only when it needs to know something. Nothing is sent around unasked, and work is never interrupted | Built for Claude Code, Codex and OpenCode, with a [copy that answers](adr/0012-ask-a-session.md). Not tried with real sessions yet |
| 6 | **One agent gives another a task**, and that one starts, or does it after its present work | Built. It waits in the queue of that session. Not tried with real sessions yet |
| 7 | **When the asked session has no credit, the knowledge graph answers.** No local model takes part: the asking agent reads the graph | Built |
| 8 | **The queue knows about credit.** Tasks wait until there is credit again and then go on by themselves | Built, where the agent names the time |
| 9 | **Work goes on elsewhere when credit ends**: the same session under another account that the person signed in to, or another agent, without explaining again | Built. "Continue in another agent" is in the menu of a session. After a new sign-in, "Continue" in the queue goes on. Not tried with real sessions yet |
| 10 | **Independent of account and maker.** Two people with two accounts work in one shared team | Built. A person's own second computer can be called "My device", and is then trusted like this one |
| 11 | **Computers connect in one room and between houses**, without a server that the project runs and without anybody else able to read | Built, and used between a Mac and a Windows PC. Between two houses it was not tried yet |
| 12 | **A knowledge graph that updates in the background** and joins projects, sessions, commits, files and what was said | Built. It does not know features or decisions as things of their own |
| 13 | **Agents that a session started are visible too** | Built for all but Antigravity |
| 14 | **Removed secrets**, so that sharing is safe | Built. It cannot recognize every secret |
| 15 | **macOS, Windows and Linux**, later also phones as a remote control | Built for the three desktops. Phones wait |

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

- **Teammates and finished sessions.** A teammate's follow-up starts a finished session only where AgentMind knows that it has no full access. The vision asks for no permissions at all; this limit protects the computer of the other person, and the owner has not decided on it yet. The person's own second computer has no such limit once it is called "My device".
- **Asking does not wait.** The first idea was that a question waits until the busy session is done. A read-only copy of the session answers at once and disturbs nothing ([decision 0012](adr/0012-ask-a-session.md)). Work that one session gives another does wait.

## What came later

The owner asked for these while using the app. They are built, and the [product page](product.md) has the details: the mode of an agent beside the send button, editing a sent message, branching from an answer, a page with the tokens used, files of the session's folder in the side panel, and AgentMind going on when its window is closed.
