# What works with which provider

The goal is "yes" everywhere. A "no" has its reason below. The table goes by the code: `crates/messaging/src/facts.rs`, `behind.rs`, `here.rs`, `ask.rs`, the keeper, and [one test with 18 checks](../agents.md#one-test-for-all) for every provider.

Read the page of a provider before you touch its code: [Claude Code](claude-code.md), [Codex](codex.md), [OpenCode](opencode.md), [GitHub Copilot](copilot.md), [Antigravity](antigravity.md), [Kiro](kiro.md), [Cursor](cursor.md), [Grok Build](grok-build.md), [Cline](cline.md). Copilot in the terminal and the four from Cursor to Grok Build also need [the Agent Client Protocol](acp.md). What was tried with a real program is there too.

A "yes" means a session that AgentMind can reach: one that it runs, a finished one, Claude Code with the add-on, Codex in its shared server, OpenCode, and Copilot in VS Code. A Codex session in a program of its own can be read and gets follow-ups. One of Copilot, Cursor, Antigravity, Kiro or Grok Build in a window of its own can only be read, until it [goes on here](../adr/0034-continue-here.md).

## Work

| Feature | Claude Code | Codex | OpenCode | Copilot in VS Code | Copilot in a terminal | Cursor | Antigravity | Kiro | Grok Build | Cline |
|---|---|---|---|---|---|---|---|---|---|---|
| Show its sessions, on every device | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| Follow an answer as it is written | yes | yes | yes | yes | yes | yes | yes | yes | yes | after each step |
| Start a task, here and on another device | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| Send a follow-up, a wish or the output of Run | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| Its program is ready before Enter | yes | no²⁸ | no²⁸ | no²⁸ | no²⁸ | no²⁸ | no²⁸ | no²⁸ | no²⁸ | no¹ |
| Go on with a finished session | yes | yes | yes | while VS Code runs | yes | yes² | yes² | yes² | yes² | no¹ |
| Send now, into the running turn | yes | yes | yes | yes | where it offers steering | no³ | yes | without pictures | without pictures | no¹ |
| Stop | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| Choose the model and the effort | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| Choose a mode | yes | yes | yes | yes | yes | yes | yes³² | yes³² | version 2 | no¹ |
| Another mode in the running turn | yes | no³³ | no³³ | no³³ | with checks³³ | yes | with checks³³ | with checks³³ | version 2, with checks³³ | no¹ |
| The mode without checks | yes | yes | no⁴ | yes | yes | no⁴ | yes | yes | version 2 | no¹ |
| Allow or deny what it asks | yes²⁹ | yes | yes | yes | yes²⁹ | yes²⁹ | yes²⁹ | yes²⁹ | yes²⁹ | no¹ |
| Allow it for the rest of the session | yes | yes | no⁵ | yes | no⁵ | no⁵ | no⁵ | no⁵ | no⁵ | no¹ |
| Answer its questions | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| Approve its plan | yes | no⁶ | no⁶ | yes | no⁶ | no⁶ | no⁶ | no⁶ | no⁶ | no¹ |
| Allow once what its own check blocked | yes | only shown⁷ | no⁷ | no⁷ | no⁷ | no⁷ | no⁷ | no⁷ | no⁷ | no¹ |
| Its own `/commands` | yes | skills, `/compact`, `/review` | while it is open | while it is open | while AgentMind runs it | while AgentMind runs it | while AgentMind runs it | while AgentMind runs it, with `/compact` | while AgentMind runs it | no¹ |
| [Skills](#skills) in a folder, in New task and every session | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| Pictures and files | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| An error or a used-up limit holds the queue | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| Goes on or says so when its program ends in a turn | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| Goes on by itself when credit is back | yes | yes | yes | no⁸ | no⁸ | no⁸ | no⁸ | no⁸ | no⁸ | no¹ |

## Go on elsewhere

| Feature | Claude Code | Codex | OpenCode | Copilot in VS Code | Copilot in a terminal | Cursor | Antigravity | Kiro | Grok Build | Cline |
|---|---|---|---|---|---|---|---|---|---|---|
| Continue here, when it is open in another program | yes | yes | not needed⁹ | not needed⁹ | yes | no¹⁰ | yes | yes | version 1 | no¹ |
| Several accounts, and the same session goes on | yes | yes | no¹¹ | no¹¹ | yes | no¹¹ | no¹¹ | no¹¹ | yes² | no¹ |
| [Says whose login it has](#whose-login-it-is) | yes | the address | each service | no²⁵ | the user name | yes | only whether | the address | version 2 | no |
| Another provider goes on with its chat | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| It goes on with the chat of another provider | yes | yes | yes | yes | yes²³ | yes | yes | yes | yes | no¹ |
| Fork | yes | yes | while it is open | while it is open | no¹² | no¹² | yes | version 3 | no¹² | no¹ |
| Edit a message, branch at an answer | yes | yes | yes | while it is open | no¹² | no¹² | no¹² | version 3³⁴ | no¹² | no¹ |

## See

| Feature | Claude Code | Codex | OpenCode | Copilot in VS Code | Copilot in a terminal | Cursor | Antigravity | Kiro | Grok Build | Cline |
|---|---|---|---|---|---|---|---|---|---|---|
| Its steps open | yes | yes | yes | yes | yes | yes¹³ | after the turn | after the turn | version 1¹³ | yes |
| Its sub-agents | yes | yes | yes | yes | yes | yes | no¹⁴ | yes | yes | yes |
| Its list of things to do | yes | yes | yes | yes | yes | yes | no¹⁴ | no¹⁴ | yes | no¹⁴ |
| Its commands in the background | yes | yes² | yes | yes | yes²² | no¹⁵ | yes² | no¹⁵ | yes² | no¹⁵ |
| End one of these commands | yes | yes | yes | yes | no¹⁶ | no¹⁵ | no¹⁶ | no¹⁵ | yes | no¹⁵ |
| Tokens | yes | yes | yes | yes | yes | no¹⁷ | no¹⁷ | no¹⁷ | yes | yes |
| Export its conversation, including talks | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| Break down the context by answer | yes | yes | yes | yes | yes | no¹⁷ | no¹⁷ | no¹⁷ | no¹⁷ | yes |
| How full its context window is | yes | yes | while it is open | while it is open | yes² | yes² | yes² | yes² | yes² | no¹⁷ |
| What is left of the subscription | yes | yes | no¹⁸ | no¹⁸ | no¹⁸ | no¹⁸ | no¹⁸ | no¹⁸ | no¹⁸ | no¹⁸ |

## Between sessions

| Feature | Claude Code | Codex | OpenCode | Copilot in VS Code | Copilot in a terminal | Cursor | Antigravity | Kiro | Grok Build | Cline |
|---|---|---|---|---|---|---|---|---|---|---|
| Another session asks it and gives it work | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| That goes into its running turn | yes | yes | yes | yes | where it offers steering | no³ | yes | yes | yes | no¹ |
| It finds, reads, asks and answers others by itself | with the add-on | yes¹⁹ | no¹⁹ | no¹⁹ | yes¹⁹ | yes¹⁹ | yes¹⁹ | yes¹⁹ | yes¹⁹ | no¹ |
| A copy answers: for another session, and in the Side chat | yes | yes | yes | no²⁰ | no²⁰ | no²⁰ | no²⁰ | no²⁰ | no²⁰ | no²⁰ |
| The Side chat takes pictures and text files | yes | yes | yes | no²⁰ | no²⁰ | no²⁰ | no²⁰ | no²⁰ | no²⁰ | no²⁰ |
| It writes back in an exchange, and can lead as the control room | yes | yes | yes | no²¹ | yes | yes | yes | yes | yes | no¹ |
| The control room changes its model, effort or mode³⁰ | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| Another agent starts a session with it³¹ | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹ |
| One that its own tool began stands below it in the sidebar | in Claude's app | yes | no²⁶ | no²⁶ | no²⁶ | no²⁶ | no²⁶ | no²⁶ | no²⁶ | no²⁶ |
| The session that began it, or the control room, archives it | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| A task it got Works while its commands in the background run | on this device | no²⁷ | no²⁷ | no²⁷ | on this device | no²⁷ | no²⁷ | no²⁷ | no²⁷ | no¹ |
| Its suggested tasks are cards in the conversation | yes | with `agentmind start`²⁴ | with `agentmind start`²⁴ | no²¹ | with `agentmind start`²⁴ | with `agentmind start`²⁴ | with `agentmind start`²⁴ | with `agentmind start`²⁴ | with `agentmind start`²⁴ | no¹ |

The terminal and Run belong to a project or a folder, so they work with every provider.

A task for another device can start with every agent that is installed there, also before its first session there. An AgentMind before 0.9.2 over there takes Claude Code and Codex only after that.

Fork, editing a message and a branch at an answer work the same on a session of another device, except that Copilot in VS Code can only be forked from there, and that only with 0.9.2 on its device.

The [wish list](../adr/0041-wishes-of-a-session.md) works wherever a follow-up works, so not with Cline. A session of Cursor, Antigravity, Kiro, Copilot or OpenCode gets the next wish only while it is open: these do not write down when a turn ends, and a closed one may have been cut off.

## A name and the archive at the provider

What the person sets in AgentMind with a click or a key also stands at the provider, where it documents a way and the person can undo it there ([decision 0046](../adr/0046-what-belongs-to-a-session.md), note of 3 January 2027). `only_here` in `crates/messaging/src/provider.rs` says it for each agent: the window shows its sentence as a tooltip on Rename and Archive after "Only in AgentMind:", and one test reads this table against it.

| Feature | Claude Code | Codex | OpenCode | Copilot in VS Code | Copilot in a terminal | Cursor | Antigravity | Kiro | Grok Build | Cline |
|---|---|---|---|---|---|---|---|---|---|---|
| A name set in AgentMind stands there too | no | yes | yes | no | no | no | no | no | no | no |
| The archive of AgentMind stands there too | no | yes | yes | no | no | no | no | no | no | no |

- **Codex** takes `thread/name/set`, `thread/archive` and `thread/unarchive` of `codex app-server`. Tried with the real Codex 0.180.0 in a made-up home, with a made-up rollout file, without login and model: `thread/name/set` works on a thread that is not loaded (it writes `session_index.jsonl`); `thread/archive` renames the file to `archived_sessions/<same name>` (same inode, size and time); `thread/resume` of an archived thread is refused with "session … is archived. Run `codex unarchive …`"; `thread/unarchive` puts the file back below its day in `sessions`. So:
  - A session that is known follows its file between the two places (`follow_moves` in `crates/graph/src/rollout.rs`, called before each look of the reader): its row keeps its place read up to, nothing is read or counted twice. A session that only Codex archived and AgentMind does not know stays out.
  - Before a turn to a thread whose file lies in `archived_sessions`, AgentMind asks `thread/unarchive` and then goes on.
  - Codex ends a thread that works before it archives it, and archives the agents that it started. So while the session works, or an agent that it started does, the archive stays in AgentMind only, and one line in the log says so. It is not sent later.
  - A thread that another program holds is asked in the shared server that has it, or not at all; a thread of AgentMind's own line is never asked.
- **OpenCode** takes `PATCH /api/session/<id>` with `{"title": ...}` or `{"archived": true|false}`, answer 204. Source: `packages/server/src/handlers/session.ts`, handler `session.update`, read on 3 January 2027. An empty `title` makes OpenCode write a new one, so AgentMind never sends it. Without a running server nothing is started for it. It does not refuse a message to an archived session: `archived` only sets `time_archived` (`projector.ts`), and no prompt or inbox code of `packages/core/src/session` looks at it, read on 3 January 2027.
- **Claude Code** takes `-n <name>` only when a session starts, and archives only in its picker by hand. **Copilot** takes `-n` at the start and `/rename` as a prompt. Neither is a way for a session that runs.
- **Cursor, Antigravity, Kiro and Grok Build** are ACP programs. `session/set_title` is sent only where `initialize` names `sessionCapabilities.title`, and none does (below), so there is nothing to send. ACP has no archive.
- **Cline** has `cline history update --session-id <id> --title`, but AgentMind only reads Cline, so the name stays here. Not installed here; from its [CLI page](https://docs.cline.bot/cline-cli/cli-reference).
- What AgentMind puts away itself (finished tasks, sessions whose folder is gone), and what another agent asks for with `agentmind archive`, does not go to the provider.
- A session of another device is set there: the mark goes to that device as before, and the AgentMind over there tells its provider. One before 0.9.3 does not, so the name stays in AgentMind only.
- If the provider refuses, the name or the archive stays in AgentMind, nobody is asked, and one line in the log of AgentMind says so.

### What the ACP programs name in `sessionCapabilities`

`initialize` of each, with a made-up home and an empty made-up project, no login, no prompt, 3 January 2027:

| Program | Version | `sessionCapabilities` |
|---|---|---|
| `agy acp` | 1.6.5 | `resume`, `close`, `load`, `list`, `additionalDirectories`, `fork` |
| `kiro-cli acp` | 3.14.0 | none (`{}`), and `loadSession: false` |
| `cursor-agent acp` | 2026.11.22 | `list` |
| `grok agent stdio` | 2.0.25 | `list`, `resume`, `close` |
| `copilot --acp` | not installed here | not known |

None names `title` or `delete`, so `session/set_title` and `session/delete` are not sent to any of them. `crates/messaging/src/acp/session.rs` (`forget`) sends `session/delete` without looking; that is for the second half, Delete.

## Skills

AgentMind finds a folder with a `SKILL.md` itself ([decision 0054](../adr/0054-a-skill-goes-with-a-note.md)): in the folder of the session and each one above it up to the root of the repository, then in the main checkout of a worktree, and in the home folder. The folders of the chosen agent come first, then `.agents/skills`, then those of the others. One that the agent lists itself wins.

| Agent | In the project | In the home folder | Its maker says so |
|---|---|---|---|
| Claude Code | `.claude/skills` | `~/.claude/skills` (`CLAUDE_CONFIG_DIR`) | [skills](https://code.claude.com/docs/en/skills) |
| Codex | `.agents/skills` | `~/.agents/skills`, `~/.codex/skills` (`CODEX_HOME`) | [skills](https://developers.openai.com/codex/skills) |
| OpenCode | `.opencode/skills`, `.claude/skills`, `.agents/skills` | `~/.config/opencode/skills`, `~/.claude/skills`, `~/.agents/skills` | [skills](https://opencode.ai/docs/skills) |
| Copilot | `.github/skills`, `.claude/skills`, `.agents/skills` | `~/.copilot/skills`, `~/.claude/skills`, `~/.agents/skills` | [agent skills](https://code.visualstudio.com/docs/agent-customization/agent-skills) |
| Cursor | `.cursor/skills`, `.claude/skills`, `.codex/skills`, `.agents/skills` | the same below `~` | [skills](https://cursor.com/docs/skills) |
| Antigravity | `.agents/skills`, `.agent/skills` | `~/.gemini/config/skills`, `~/.gemini/antigravity/skills` | [skills](https://antigravity.google/docs/skills) |
| Kiro | `.kiro/skills` | `~/.kiro/skills` (`KIRO_HOME`) | [skills](https://kiro.dev/docs/skills/) |
| Grok Build | `.grok/skills`, `.agents/skills` | `~/.grok/skills` (`GROK_HOME`), `~/.agents/skills` | not documented by its maker |
| Cline | none: it takes no messages | | |

Looked up on 1 January 2027. A skill that the agent does not read goes with the path of its `SKILL.md`, which can lie outside the folder of the session: Claude Code asks before it reads there unless its mode allows it, Codex reads anywhere in its sandbox, and for the others nothing is documented, so they may ask.

**A skill that was used is named in the conversation** for every agent (issue 147): a step that only reads `<folder>/SKILL.md`, by a tool for files or by `cat`, `sed`, `head`, `tail`, `less`, `more`, `bat`, `type` or `Get-Content` alone, says "Used the skill `<folder>`", and so does a tool that is a skill's own: `Skill` of Claude Code, `activate_skill` with `name` (documented for [Gemini CLI](https://geminicli.com/docs/tools/activate-skill), not for Antigravity) and Cline's `use_skill` (its docs name the tool, but not its fields, so only `skill` or `name` count). A step that changes a `SKILL.md`, reads another file as well or pipes it stays as it is. Copilot, Kiro, Cursor and Grok Build document no tool for it, so they show up only by their read of the file. **What an agent writes down nothing of is not shown**: one that holds a skill in its prompt without a read leaves no step. Only the read tools of the fixtures were tried, not a real skill of each agent.

## Whose login it is

AgentMind asks the provider's own program and opens no login file. Without a name the address stands in its place, and without both it says so.

| Provider | Name | Address | Asked with |
|---|---|---|---|
| Claude Code | yes, from `.claude.json` | yes | `claude auth status --json` |
| Codex | no | yes | `account/read` of `codex app-server` |
| OpenCode | the name of the login of each service | only where a service names its login so | [`GET /api/integration`, or `opencode auth list`](opencode.md#accounts) |
| Copilot in a terminal | the GitHub user name | no | `auth.getStatus` of `copilot --headless` |
| Copilot in VS Code | no²⁵ | no | nothing |
| Cursor | yes | yes | `cursor-agent status --format json` |
| Antigravity | no | no | `agy login --status` says only whether |
| Kiro | no. Without an address the way of the login, such as "IAM Identity Center" | mostly | `kiro-cli whoami` |
| Grok Build | version 2 | version 2 | `grok whoami --format json` |
| Cline | no | no | [nothing](cline.md) |

A login by a key is called "API key" in Claude Code, Codex and OpenCode.

## Updates

Settings > Providers and the window for updates show for each agent the version that AgentMind uses, the newest where its maker publishes one, and a button. The newest comes from `https://registry.npmjs.org/<package>/latest`, asked when the page opens, at most every six hours while AgentMind runs, with the system's `curl` and nothing but the address. Where nothing says the newest version, the button is "Check for update": it runs the same command, and the row says "Up to date" or "Updated to …" afterwards.

A click runs one command of a fixed list in `crates/messaging/src/update.rs`, chosen by the place of the program: npm, pnpm and bun by their folders (`node_modules/<package>`, pnpm's global folder, `~/.bun`), a Homebrew cask by `Caskroom/<name>` where its maker names that cask, else the agent's own command where it updates that place. WinGet only gets the command to copy, because it may ask for an administrator. Any other place gets no button, and the tooltip says why. It runs without a terminal, with no `sudo` and no question of an administrator: when the command refuses for want of rights, the row gives it to copy. It waits while a session of the agent works, on Windows also while one is open in a terminal, and first lets go of the resting sessions that AgentMind runs. Not where the real file of the program lies in a folder of the version that it says, as `claude/versions/2.1.0`, `packages/standalone/releases/0.180.0-<target>` and `cursor-agent/versions/<version>`: there the new version goes beside the one that runs, on a Mac and Linux. Windows waits always. Where an older copy than the one that runs lies in another folder of the PATH, the row says "An older one, 0.146.1, is still in <folder>. Your terminal may start that one." The session that a too old program blocks ("Update it.") has the same "Update" button, with its state while it runs, and "Copy the command" only where the row of Settings would give the command to copy; on a session of another device there is none. The tooltip of the button names the command, and the output goes through the secret filter before "Show what it said" shows it.

| Provider | Version from | Newest from | Own command, and where | Source |
|---|---|---|---|---|
| Claude Code | `claude --version` | npm `@anthropic-ai/claude-code` | `claude update`, for the native installer: `~/.local/share/claude/`, `claude/versions/`, `~/.local/bin/claude.exe`. Casks `claude-code`, `claude-code@latest`; WinGet `Anthropic.ClaudeCode` | [setup](https://code.claude.com/docs/en/setup) |
| Codex | `codex --version` | npm `@openai/codex` | `codex update`, for the standalone installer: `packages/standalone/`; [before 0.126.0 its installer](codex.md#updates). Cask `codex` | [CLI](https://developers.openai.com/codex/cli), [Codex's own list](https://github.com/openai/codex/blob/main/codex-rs/tui/src/update_action.rs) |
| OpenCode | `opencode --version` | npm `@opencode/cli` from 2.0, `opencode-ai` before | `opencode upgrade`, for its curl installer: `~/.opencode/bin/` | `opencode upgrade --help` of 2.7.0, [source](https://github.com/anomalyco/opencode/blob/dev/packages/cli/src/commands/handlers/upgrade.ts); not on [its page](https://opencode.ai/docs/cli/) any more |
| GitHub Copilot | `copilot --version` | npm `@github/copilot` | `copilot update`, for its script: `~/.local/bin/copilot`. Cask `copilot-cli`; WinGet `GitHub.Copilot` | [commands](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference), [install](https://docs.github.com/en/copilot/how-tos/set-up/install-copilot-cli) |
| Antigravity | `agy --version` | nothing | `agy update`, wherever it lies | `agy update --help` of 1.6.5 ("Update CLI") |
| Kiro | `kiro-cli --version` | nothing | `kiro-cli update`, wherever it lies | `kiro-cli update --help` of 3.14.0 |
| Cursor | `cursor-agent --version` | nothing | `cursor-agent update`, wherever it lies | `cursor-agent update --help` of 2026.11.22 |
| Grok Build | `grok --version` | nothing | `grok update`, wherever it lies | [installation](https://cursor.com/docs/cli/installation), `grok update --help` of 2.0.25 |
| Cline | `cline --version` | npm `cline` | none: npm, pnpm or bun only. Its extension updates in the editor | [npm](https://www.npmjs.com/package/cline) |

Looked up on 2 January 2027; the `--help` was run with a made-up home folder on a Mac, and no update was run. **Not confirmed:** a page of its maker for the commands of Antigravity, Kiro and Cursor; whether they, `opencode upgrade` or `copilot update` ask a question when there is no terminal (then they fail, and the row says why); whether the Homebrew cask of each has the version that npm names. `kiro-cli update --check` and `grok update --check` would say the newest version, but they ask the maker's server with the person's own settings, so they are not used.

How [T3 Code](https://github.com/pingdotgg/t3code) (MIT) does it, read on 2 January 2027: it runs the program with `--version`, follows its path to the real file, and decides by that path how it was installed ([`maintenanceResolver.ts`](https://github.com/pingdotgg/t3code/blob/main/packages/provider-core/src/server/maintenanceResolver.ts)): the agent's own updater for its own installer's folder, else `npm install -g`, `pnpm add -g`, `bun i -g`, `brew upgrade` by the Cellar or Caskroom in the path. The newest version comes from npm's registry, or Claude Code's own channel at `downloads.claude.ai/claude-code-releases/latest`, and from `brew info` for Homebrew. WinGet, Chocolatey, MacPorts and Nix only get the command to copy. The page says "current → latest" with "Update now", and the state of the run. No code of it is in AgentMind.

## Why not

- ¹ AgentMind only reads Cline: [its server cannot be relied on](cline.md#why-nothing-is-sent).
- ² Only in sessions that AgentMind can run itself: those of Cursor and Grok Build 2 that began in AgentMind, those of Antigravity's `agy`, of Kiro 3 and of Grok Build 1. For Codex, a session that AgentMind runs.
- ³ A second message ends Cursor's running turn. So it waits, and that of another session stands first.
- ⁴ OpenCode has no such mode, because the person's own rules decide. Nothing public says how to set Cursor's for its server.
- ⁵ OpenCode and Kiro save an "always" for later sessions, and the others do not say how long theirs lasts.
- ⁶ Codex, OpenCode and the protocol have no request for a plan. The next message goes on after it. Cursor has one of its own, `cursor/create_plan`, which AgentMind declines at once so that the turn does not hang.
- ⁷ Codex allows a retry only in its own terminal. AgentMind can only show the result of the review. The others document no such block.
- ⁸ They name no time of new credit. The person clicks Continue.
- ⁹ Their server is made for several programs, so nobody has to close anything. The same holds for Codex in its shared server.
- ¹⁰ Cursor opens the sessions of its own window for no other program, and Grok Build 2 does not say whether one is open.
- ¹¹ One account at a time: OpenCode has one login for its whole server, VS Code owns its login, and Cursor, Antigravity and Kiro keep one for the device. Sign in with another one there, and the sessions go on with it.
- ¹² No public way from outside. Antigravity copies only whole sessions.
- ¹³ Cursor's own transcripts leave out on purpose what came back, and so do those of Grok Build 2. In sessions that AgentMind runs with Cursor it is there.
- ¹⁴ Nothing is known about how they write it down.
- ¹⁵ Kiro ends each command with its turn. Cursor and Cline do not tell what they run.
- ¹⁶ Only Copilot's own agent can end one. Antigravity ends them all together, with a stop.
- ¹⁷ Cursor and Antigravity do not write tokens into their transcripts, and Kiro counts credits. Cline's files do not say how large the window is. Grok Build counts whole turns. Without a breakdown, Context shows the known totals and window use.
- ¹⁸ Only Claude Code and Codex tell it.
- ¹⁹ In sessions that AgentMind runs, through our MCP server. OpenCode, Copilot in VS Code and every session in a window of its own need the server set up by the person, or the text behind a `#`.
- ²⁰ Such a copy must use no tool and leave nothing behind, and no public way offers that. For another session the knowledge graph answers instead. Side chat suggests a follow-up only where one can go.
- ²¹ The control room is dimmed for VS Code. It tells neither a command nor our MCP server which session calls. The same holds for Copilot, Antigravity, Kiro and Grok Build in a window of their own. A session without a key of AgentMind is asked for [in the window](../between-sessions.md#which-session-calls) before it leads.
- ²² In the tab only. Nobody hears when one ends, so the card says nothing.
- ²³ Auto becomes Interactive. Copilot in a terminal would allow everything in Autopilot.
- ²⁴ Only Claude's app has cards of its own. For the others the card is the question of `agentmind start` or `start_session`, for ten minutes. A session in a window of its own needs our MCP server, or a command that says which session calls.
- ²⁵ VS Code has its own login. Its agent host says the GitHub user name in an answer that can also hold the password of a proxy. AgentMind [does not ask it yet](copilot.md#in-vs-code).
- ²⁶ No mark of it is known. The page of each provider says how far anybody looked. One that began through AgentMind stands there with every provider.
- ²⁷ Its transcript does not say it the same way, so its turn decides, and where it writes no end the time without a sign: then the task "seems done". Claude Code's sub-agents in the background are not counted either.
- ²⁸ The program of a Claude Code session starts when the person begins to write ([agents.md](../agents.md#ready-before-enter)). Codex is there in half a second, and while its program waits no other one may open the session. OpenCode's server and VS Code's host belong to the person, and a service that AgentMind starts stays. `session/load` of the protocol tells the whole conversation again, some agents ask for a login at the start, and little was tried with real ones.
- ²⁹ A permission too long to show in full or without a single yes and no can leave a turn waiting. In a session that only AgentMind runs, Stop ends the wait.
- ³⁰ An effort alone keeps the model. Where a change needs a message, the control room sends both with `tell_session` or `agentmind tell`.
- ³¹ A control room can start work within the scope the person gave it. Other sessions need permission to start without asking.
- ³² “Default” is a mode of the agent. The first row leaves the choice to the agent.
- ³³ Codex takes a mode only before a turn. To OpenCode and VS Code AgentMind gives it with the next message. Over the protocol most servers turn the checks off only when they start, so the mode without checks comes with the next message, and so does the way back. Claude Code takes it only at a start too, but there AgentMind answers for the person.
- ³⁴ Kiro copies up to the end of a prompt's turn. So a branch at an answer keeps the rest of its turn, and none begins at a question. That Kiro forks at the id of the prompt's row in its transcript comes from [Kiro Crew](https://github.com/kirodotdev/KiroCrew/tree/9700c37443b53ca9f913ddb15cedd02fc9efd279) alone and was never tried.
