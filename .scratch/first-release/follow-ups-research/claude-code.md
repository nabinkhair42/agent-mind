# Claude Code: follow-ups that feel smooth

Checked 25 December 2026. Marks: **[T]** tried, **[D]** documented, **[S]** read in the published types, **[G]** guess.
Tried means: Claude Code 2.1.352 on macOS, made-up HOME, empty `CLAUDE_CONFIG_DIR`, stand-in model. The trials t1 to t10 were small scripts that are not kept here. The real VS Code extension (2.1.358), the desktop app, Windows and Linux were not run. "Editor-style" means `claude -p --input-format stream-json`, the documented interface that Agent SDK apps use.
Docs are under `https://code.claude.com/docs/en/`. Types: https://github.com/anthropics/claude-code/blob/main/mods/types/claude-code.d.ts

## 1. Continue a finished session (issue 37)

**It works, without the mod and without touching settings.** Run this in the session's own folder:

    claude --resume <full session id> --bg --permission-mode <last mode> --plugin-dir <copy of our mod> -- "<words>"

- Same session id, same transcript, same model (tried with a model that is not the default) [T t4, t6]. In place since 2.1.257; before that it always made a copy [D agent-view.md, version history].
- The words count as the person's own: the row has `promptSource: "typed"`, `origin.kind: "human"` [T t6]. The command returned in 0.1 s when the background service ran, and the session waited at a permission question 1.2 s after the start [T t4].
- **Why not `claude -p --resume`:** it starts in the mode of a new `-p` run, and nobody can answer a permission question there, so the call is denied [D sessions.md, hooks.md PermissionRequest].

**Is it really closed?** Three checks, all needed:
1. `claude agents --json` lists every session with a running process, also an editor-style one [D, T t7]. A session killed with SIGKILL was gone from the list at once [T t5].
2. Claude Code checks again itself. If the session is open, it never writes to it: it starts a **copy** with another id, sends the words to the copy, prints `note: ... started a copy as <id>`, and exits 0 [T t4, t7]. So compare the printed short id with the first 8 characters of ours. If it differs, run `claude stop <copy>` and say so.
3. Look for the words in the transcript. Exit code 0 proves nothing: an unknown id also printed "backgrounded", and of two starts at the same moment both reported success but only one message arrived [T t5]. Start one at a time per session.
- Not covered: a `~/.claude` shared by several machines or containers can miss a running session [D agent-view.md]. The desktop app was not tried.

**Rights. This one is a trap.**
- First resume without a flag: the mode came back for Manual, Accept edits, Plan, Auto and Don't ask. Bypass came back as Auto, the default for new sessions there [T t5].
- After `claude stop` and a second resume without a flag, Manual **and** Accept edits ran in **Auto** [T t4, t5]. That is more than the person gave.
- An editor-style session in Manual got the reminder for Auto mode when it was resumed without a flag [T t7].
- With `--permission-mode` on the **first** resume, the mode is saved with the session and survived stop and resume (`woke session ... with its saved options`) [T t6].
- When the session already has a row in `claude agents --json --all`, pass **no** flags: flags make a copy [T t5].
- The last mode is `permissionMode` on the newest `user` row of the transcript [T]. Never pass `bypassPermissions`; use `default` then.
- Open risk: a background session that somebody else resumed without a flag can still wake up in the default mode. We cannot correct that without making a copy.

**Folder:** it must be the session's own, and trusted. From an untrusted folder it exits 1 with `Workspace not trusted. Run claude in <folder> once and accept the trust prompt` [T t5].

**A permission question** shows as `status: waiting`, `waitingFor: permission prompt` in `claude agents --json`, and waits. `claude attach <first 8 characters>` opens the full window with the question; answering there let it go on [T t4]. AgentMind can also answer it itself, see section 4.

**Opening it afterwards**
- Terminal: `claude attach <short id>`, or `claude --resume <id>`, which attaches while it runs. Everything was there [T t4]. An idle one is stopped after about an hour and stays on disk [D].
- VS Code: `vscode://anthropic.claude-code/open?session=<id>`, only in the window that has the folder open [D vs-code-settings.md]. Desktop: `claude --desktop --resume <id>`, needs a Claude subscription and refuses one that still runs in the background, so `claude stop <id>` first [D desktop.md]. Neither was tried.

**The next follow-up to it:** the mod came along through `--plugin-dir` and is loaded again after a stop [T t6]. Without the mod, `claude --resume <id> "<words>"` in a real terminal passes the words on, also while it works [T t6], but refuses without a terminal [T t4]. That would need a pseudo-terminal in AgentMind, so the mod is simpler.

Does not work when background sessions are switched off (`disableAgentView`) [D].

## 2. Open sessions: the mod is needed, but the installation can be one click

**Correction to docs/agents.md, issue 34 and the mod's README: no `/reload-plugins` is needed any more.** After `claude plugin install` from outside, sessions that were already open loaded the mod by themselves: an idle terminal and an editor-style one after 4.6 s, one that was working after 8.2 s, when its turn had ended. The terminal shows `Plugins: agentmind@agentmind installed and active.` [T t9, t10]. Terminal since 2.1.339, partly since 2.1.337 [D changelog.md]. Older sessions need `/reload-plugins`, typed by the person: it is refused when it arrives another way [D plugins/cli-reference.md].

- The install took 0.1 s and changed three keys in `~/.claude/settings.json`: `enabledPlugins`, `extraKnownMarketplaces`, `pluginConfigs`. Uninstall plus `marketplace remove` emptied them, and the mod stopped in open sessions within 24 s [T t9, t10].
- `claude plugin update` says "Restart to apply changes" [T t10]. So an open session may keep the old mod: keep the mod tiny and the decisions in Rust.
- Works in the terminal, the VS Code extension and the desktop app's Code tab; not in the desktop app's WSL sessions, nor SSH sessions for a mod only on this computer [D plugins/mods/overview.md]. A company can forbid it [D plugins/mods/admin.md].
- `~/.claude/skills/agentmind/` is listed as a plugin without an install [T t9], but still writes into the person's Claude folder, has no place for our program path, and new sessions only are documented. No gain over the install.
- Loading for one start without settings: `--plugin-dir`. The program path fits in `--settings '{"pluginConfigs":{"agentmind@inline":{"options":{"program":"..."}}}}'` [T t9].
- **Warning:** `--plugin-dir` makes Claude Code write `tsconfig.json` and `.claude-plugin/types/` into the mod's folder [T]. Give it a copy in AgentMind's data folder, never the one inside the signed app. An install did not do this [T t10].

**Speed.** The mod in our repository: 0.7 to 1.3 s from file to model [T t6]. A long-lived child (`$.process.spawn`) whose output the mod reads: **0.03 s**, no polling [T t8].

**Queue or steer.** `$.prompt.submit` waits for idle. With `wait: false` (2.1.333) it joined the running turn after the current tool step [T t8]. Until handed over, the message is in our own queue, so it can be changed, taken back and reordered.

**Whose words.** With `asUser: true` Claude reads the bare text, but the row says `origin: {kind: "plugin", name, asUser: true}` and `promptSource: "system"` [T t8]. The open window shows it live.

**Proof.** `submit` resolves when the turn starts; `turn.start` carries the text [T t8]. There is no message id to repeat safely, so after a lost answer look in the transcript before trying again. Our rule "never send again" stays right.

## 3. The inbox socket: keep the rejection, for a better reason

- Decision 0003 says the format is undocumented. Half true today: the docs invite scripts to post and give the auth line, but **not the message line** [D cross-session-messaging.md]. Seen on the wire: `{"type":"user","message":{"role":"user","content":"..."}}` is enough [T t2, t3].
- Finding it: documented only for the session's own hooks (`CLAUDE_CODE_MESSAGING_SOCKET`) and `/status`. `~/.claude/sessions/<pid>.json` has `messagingSocketPath`, undocumented [T t1]. From 2.1.224, Windows 2.1.234, where a token line is required [D].
- **The real reason:** Claude is told "This came from another Claude session, not typed by your user" and must never take it as approval [T t3]. A person's own follow-up would be obeyed less. No documented field changes that, and we should not pretend to be the person.

| Receiving session | What happened to a post [T t3] |
|---|---|
| idle | starts a turn at once |
| busy | read inside the running turn |
| waiting for permission or an answer | does not answer it |
| after Esc | accepted; the mod's prompt is refused there |
| bypass permissions | held: a dialog asks the person |

Manual, Accept edits, Auto and Don't ask deliver; Bypass holds [D]. No reply line came back [T]. Only possible use: a clearly named "send as a note from AgentMind".

Other routes: **Remote Control** is for claude.ai and the Claude apps, needs a subscription, runs over Anthropic's servers; I found no interface for other programs [D remote-control.md]. **Channels** are still a research preview with a start-up flag [D channels.md]. **Links** (`claude-cli://`, `vscode://`) only pre-fill the box, the person presses Enter [D].

## 4. Questions, approvals, stop

- **Approve or refuse: yes.** A `PermissionRequest` command hook inside our plugin got the tool and its input while the dialog was open. Its answer closed the dialog and the tool ran. When the person was faster, theirs counted [T t8].
- **Answer a question: yes.** The same hook, answering `allow` with `updatedInput.answers`; Claude read the chosen answer [T t8].
- Not covered: network requests of the sandbox [D hooks.md]. Use the command hook, not a mod's `classic.*` hook, which is not run on Team and Enterprise logins [D mods/admin.md].
- **Stop: yes.** `$.turn.abort` stopped the turn, and the next prompt was accepted [T t8]. After the person's own Esc, prompts are refused until they write: `the session was stopped and nobody has sent input since` [T t8].

## 5. Live stream (question 8)

- **Any session with the mod: yes, piece by piece, thinking too.** The event `turn.step` streams; made-up example: `{kind:"thinking",index:0,text:"Made up "}`, then `{kind:"text",index:1,text:"First "}`, `{kind:"tool",name:"Bash"}`. Around it: `turn.start`, `tool.call`, `turn.complete` with `reason` and `durationMs` [T t8].
- Starting mid-turn: nothing is replayed. The mod's child process must keep the pieces of the current answer and give them to AgentMind when it connects [G]. After a lost connection the transcript is the truth.
- **A session without the mod: no stream found.** The transcript held nothing of an unfinished answer: thinking and text rows appeared together when the whole answer was done, 6 s later [T t8]. In a turn with tools that is after each model answer.
- `claude -p --output-format stream-json --include-partial-messages` streams too [T t7], but only to the program that started it.
- The settings hook `MessageDisplay` gives finished lines, no thinking [D hooks.md].

## 6. What the transcript keeps (question 9)

- Thinking: row `assistant`, `message.content[].type == "thinking"`, fields `thinking` and `signature`; time in **`thinkingDurationMs`** on the row [T t7, t8].
- **The text may be empty in real life.** Unless `showThinkingSummaries` is on, the API redacts thinking in interactive sessions and the window shows a stub [D settings-reference.md]. My stand-in model always sent text. So show "Thought for 3 s" when there is no text [G].
- Turn: row `system`, `subtype: "turn_duration"`, **`durationMs`** [T t8]. The editor-style turns had none [T t7]: count from the `user` row to the last `assistant` row there. All of this is internal and can change [D sessions.md].

**Secrets.** A piece can end anywhere, also inside a key. Do not filter pieces alone: collect the text per answer and `index`, run the filter over everything so far, show only up to the last finished line. A key over several lines needs the whole block held back until its end line.

## 7. Best route per kind of session

| Session | Route |
|---|---|
| closed | section 1 |
| open: terminal, VS Code, desktop | the mod, after one click; loads by itself in about 5 s |
| busy | our queue; "send now" as `wait: false` |
| waiting | answer through the hook; hold follow-ups |
| stopped by the person | hold until they write there |
| out of credit | hold as in the credit research; not tried |

**What still cannot work, and the sentence**
- Mod missing: "AgentMind adds a small plugin to Claude Code so that you can write here." [Add it]
- Open session older than 2.1.339 after the click: "Type /reload-plugins in this session once, or restart it."
- After Esc: "You stopped this session. Write there once, then your message goes in."
- Folder not trusted: "Open Claude Code in this folder once and trust it."
- It was open after all: "This session is open somewhere else, so your message was not sent to it." [Open in]
- WSL or SSH in the desktop app: "Claude Code does not allow plugins here. Continue in Claude."

## 8. Smallest changes, in order of value

1. **Finished sessions.** Beside `start_claude` in `crates/messaging/src/agents.rs`, a `continue_claude`: list, folder, mode from the last `user` row, the command above, compare ids, confirm in the transcript, one at a time. Then lift the refusal in `crates/desktop/src/words.rs:60` (and `crates/engine/src/app.rs:209` for teammates).
2. **One button instead of the sentence** (`Blocked::InstallPlugin`, `lib.rs:89`): run the install we already document, wait for `.alive`, about 10 s. The same in Settings to remove it.
3. **Read what is there already:** `thinking`, `thinkingDurationMs`, `turn_duration`.
4. **Push instead of polling:** one child `agentmind claude-follow <id>` read with `$.process.spawn`. It also carries the live stream back.
5. **Answer approvals and questions** with the `PermissionRequest` hook. Only after a click of the person at this computer.
6. Correct `docs/agents.md`, the mod's README, issue 34 and the reason in decision 0003.

**Not checked:** the real VS Code extension and desktop app, Windows and Linux, real thinking text, a used-up limit, a session whose folder is gone, which version of the mod runs after an update.
