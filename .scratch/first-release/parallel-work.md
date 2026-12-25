# Work for other sessions

> Finished on 24 December 2026 and kept for the record. What is in work now stands in the [to-do list](todo.md).

Each section below is one task for one session. Every session works in its own copy of the code, so that several can run at the same time.

## Rules for every task

- Read `AGENTS.md`, `docs/continue.md`, `docs/product.md` and `docs/architecture.md` first, and follow `AGENTS.md` exactly.
- **Use your own copy.** From the project folder, run `git worktree add ../new-feature-<task> <branch>` with the branch your task names. If the folder already exists, another session has the task: stop and say so. Work only there. Never edit or commit in the project folder itself, and leave all other branches alone.
- Commit after each finished step. Merge `main` into your branch before you report.
- Never credit an AI in a commit: no co-author line and no "generated with" line.
- Do not push, publish, or merge into `main`. The session that leads the project reviews your branch first.
- Use made-up data and stand-in agents. Never read or write `~/.agentmind`, `~/.claude`, `~/.codex` or the data of any other agent, and never send to a real session. Point `AGENTMIND_HOME`, `CLAUDE_CONFIG_DIR` and `CODEX_HOME` at folders of your own.
- Write the least code that fully works. No new dependency without a reason in the commit.
- Leave `crates/desktop/src/ui` alone. Another session rebuilds it.
- Use at most 12 GB of disk for builds, and delete your build folder when you are done.
- Do not touch Docker, except in the Linux task.
- Report shortly: what works and how you proved it, what does not work, what you could not check, and your last commit.

## Task: more-agents

**Branch:** `more-agents`

**Goal:** sessions of OpenCode, then GitHub Copilot, then Antigravity appear in the knowledge graph and on the board. OpenCode and Copilot in VS Code also take follow-ups.

Do issues 13, 14 and 15 in that order. Each has its own list of what done means. The research behind them is in `more-agents-research.md`, next to this file. The issues say they wait for 06; what they need from it is finished, so start now.

- Read `docs/agents.md` first. Follow how `src/ingest.rs` reads Claude Code and Codex, and how `crates/messaging` sends.
- Much of the research was not tested. Try the real program where that is possible without signing in, without a model, and with its data in a temporary folder. Write what you find in `docs/agents.md`.
- A follow-up must wait until the agent is free, and never interrupt it. If you cannot prove that for an agent, read its sessions only, and say so.
- Never open tables or files that hold login tokens. A server password or token must never reach a log, the graph or an error message.
- The board needs a name and an icon for each agent. Icons come from Lobe Icons, in one color, as in `crates/desktop`. Only add what the new agents need there.

## Task: packaging

**Branch:** `packaging`, which holds a draft that was never reviewed

**Goal:** one command makes a Mac app that a person can drag to Applications and open with a double click.

1. Read `packaging/README.md` and all scripts critically. The draft was written before `crates/engine` and team sync existed. `@STATUS@` in the README is an unfinished place.
2. Make the disk image, and run `packaging/macos/check.sh`. Correct what fails. The app must open like Finder opens it, with a short PATH.
3. Check on the packaged app that closing the window keeps it working, that opening it again brings the window back, and that Quit ends it. Do not use System Events or other screen scripting.
4. Make the license file again for today's dependencies.
5. Read the Windows and Linux scripts for mistakes, and say plainly that they did not run.

Do not install anything into `/Applications`, do not sign with a real certificate, and do not make up an app icon: say what is needed.

## Task: speed

**Branch:** `speed`

**Goal:** AgentMind stays fast with a very large history. The owner wants no lag at all.

1. Write a small generator of made-up history as an example or test helper: 5,000 sessions, 500,000 messages, 200 projects, and a team of five computers. Keep the data itself out of git.
2. Measure in a release build: the first scan, a scan without changes, `App::overview`, `detail`, `messages`, `search`, memory, processor use when idle, and how long one call can hold up another.
3. Fix what is slow, the worst first. Targets: `overview` under 50 ms, any other read under 30 ms, a scan without changes under 100 ms. Look at the comments that begin with `shortcut:` in `crates/engine` and `src`; some name limits this size will reach.
4. Give a table of before and after. Put a target on the product page only when it is met.

Results must stay the same: show that with a test for each query you change. The database of a person who updates must keep working.

## Task: review

**Branch:** none. Read only: change nothing, and make no copy.

**Goal:** find what the people who wrote the code missed. They reviewed their own work, so do not trust their reports or comments. Read the code of `main`.

Look for, in this order:

1. **Lost or wrong data:** a session, commit, edited file or follow-up that is lost, stored twice, sent twice or sent to the wrong session.
2. **Security:** what a computer in the team, a removed computer, a stranger on the network, a repository from the internet or text inside a transcript can do. `docs/adr/0004-direct-team-sync.md` lists what is accepted on purpose.
3. **Things that hang or stop for good:** locks, threads, programs that never answer, a full disk, a damaged database.
4. **What breaks on an update,** or on Windows and Linux.
5. **Code that can be deleted.**

Prove each finding with a small test or exact steps, in a temporary folder outside the project. Leave out matters of taste. Report at most 15 findings, the worst first: the file and line, what happens to a person, the proof, and the smallest fix.

## Task: lead

**Goal:** lead the project: finish the Mac app, and check and merge the work of the other sessions. One session does this at a time. It is the only one that works in the project folder on `main`, and the only one that talks with the owner about the whole app. The rule about `crates/desktop/src/ui` does not apply to it.

**Read first:** `docs/continue.md`, above all what the owner wants and what to ask before.

### 1. Finish the Mac app, so that the owner can look at it

Branch `window`, already checked out in `../new-feature-window`. Nothing in it is unfinished. Do the issues in this order: **21 (the Codex look), 17 (Settings), 22 (New task)**. Commit after each part. Show the owner screenshots after each issue, in light and dark, with few words, and open the real app with made-up data for them. How to do both is in `.local/window/README.md` in the project folder, which is not in git.

### 2. Merge the other sessions

These run at the same time, on the owner's Max plan, each in its own copy:

| Session | Branch and folder | Does |
|---|---|---|
| Linux | `linux`, `../new-feature-linux` | builds and tries the app and the window on Linux, and the checks for each change |
| Speed | `speed`, `../new-feature-speed` | measures a very large history and fixes what is slow |
| More agents | `more-agents`, `../new-feature-more-agents` | OpenCode, GitHub Copilot, Antigravity |
| Packaging | `packaging`, `../new-feature-packaging` | a Mac app to install with a double click |
| Review | none | looks for bugs and security holes, changes nothing |

Never work in their folders. The owner pastes each report into this session. For each one: read the whole change, merge `main` into it, run all tests and clippy, try the riskiest claim yourself, and only then merge it into `main`. Then remove its copy and branch. `speed` and `window` both changed `crates/engine/src/graph.rs`, so look closely there. Turn each real finding of the review into an issue, and fix the worst first.

### 3. After that

- Issue 20: show the agents that a session started. The owner asked for it.
- Issue 06: everything together, then one commit for formatting.
- Issue 09: the owner's Windows PC.
- **Known and not fixed:** if Codex installed with npm answers too late, AgentMind gives up but Codex can keep running, and trying again can start the same task twice.

Several builds run on this Mac at the same time and its disk is nearly full: check the free space before a build, and use one build folder.
