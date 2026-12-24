# First test: a Mac and a Windows PC in one team

About 10 minutes. It uses made-up sessions in a folder of its own, so your real sessions stay out of it.

**Before you start**, make a folder `team-test` in your user folder on both computers. Copy `agentmind.exe` into it on the PC (`C:\Users\<you>\team-test`), and `agentmind` on the Mac (`~/team-test`). Both files must come from the same build. The PC needs nothing else.

## 1. In every window you open

On the PC, open **Command Prompt** (not PowerShell) and paste:

```bat
cd /d "%USERPROFILE%\team-test"
set "AGENTMIND_HOME=%CD%\data"
set "CLAUDE_CONFIG_DIR=%CD%\claude"
set "CODEX_HOME=%CD%\codex"
```

On the Mac, open **Terminal** and paste:

```bash
cd ~/team-test
export AGENTMIND_HOME="$PWD/data" CLAUDE_CONFIG_DIR="$PWD/claude" CODEX_HOME="$PWD/codex"
```

## 2. Make one session on each computer

PC:

```bat
mkdir claude\projects\test
echo {"type":"user","timestamp":"2026-12-01T12:00:00Z","cwd":"C:\\test","message":{"content":"zitrone from the PC"}}> claude\projects\test\22222222-1111-1111-1111-111111111111.jsonl
```

Mac:

```bash
mkdir -p claude/projects/test
echo '{"type":"user","timestamp":"2026-12-01T12:00:00Z","cwd":"/test","message":{"content":"apfel from the Mac"}}' > claude/projects/test/11111111-1111-1111-1111-111111111111.jsonl
```

## 3. Join, and look

| | Where | Do this | You should see |
|---|---|---|---|
| 1 | Mac | `./agentmind invite` | one long word that starts with `agentmind-`, then `running` |
| 2 | PC | send yourself the long word, then `agentmind join <the long word>` within 10 minutes | `joined the team of` and the Mac's name, then `running` |
| 3 | Mac, second window | `./agentmind search zitrone` | the session from the PC |
| 4 | PC, second window | `agentmind search apfel` | the session from the Mac |
| 5 | both, second window | `agentmind team` (Mac: `./agentmind team`) | the other computer, with a time after `last synced` |
| 6 | PC | let it sleep for 2 minutes, wake it, wait 1 minute, then do row 5 again | a newer time on both |
| 7 | PC, first window | press Ctrl+C | `stopping`, and the window takes commands again |

If Windows asks about its firewall, choose **Allow** for private networks. If it says it protected your PC, choose **More info**, then **Run anyway**. Write down which of the two you saw.

## When something is different

Stop there and send back the number of the row, everything both first windows show except the long word, and whether both computers use the same Wi-Fi.

**Afterwards**, press Ctrl+C on the Mac and delete both `team-test` folders. Only the firewall answer stays on the PC.
