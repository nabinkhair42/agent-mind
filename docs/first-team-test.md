# First test: a Mac and a Windows PC in one team

About 20 minutes, 10 of them for the firewall. It uses made-up sessions in a folder of its own. In these windows AgentMind finds neither your real sessions nor your agents.

**Before you start**, delete the `team-test` folders of an earlier try. Then make a folder `team-test` in your user folder on both computers. Copy the `agentmind` command of the app into it: on the PC `agentmind.exe` from the unpacked folder `AgentMind` (to `C:\Users\<you>\team-test`), on the Mac with `cp /Applications/AgentMind.app/Contents/MacOS/agentmind ~/team-test/`. Both apps must come from the same build. The PC needs nothing else.

## 1. In every window you open

On the PC, open **Command Prompt** (not PowerShell) and paste:

```bat
cd /d "%USERPROFILE%\team-test"
for %V in (USERPROFILE APPDATA AGENTMIND_HOME CLAUDE_CONFIG_DIR CODEX_HOME COPILOT_HOME KIRO_HOME GROK_HOME CLINE_SESSION_DATA_DIR XDG_DATA_HOME XDG_STATE_HOME) do @set "%V=%CD%\data"
set "PATH=%SystemRoot%\System32"
```

On the Mac, open **Terminal** and paste:

```bash
cd ~/team-test
for v in HOME AGENTMIND_HOME CLAUDE_CONFIG_DIR CODEX_HOME COPILOT_HOME KIRO_HOME GROK_HOME CLINE_SESSION_DATA_DIR XDG_DATA_HOME XDG_STATE_HOME; do export $v="$PWD/data"; done
export PATH=/usr/bin:/bin SHELL=/usr/bin/false
```

## 2. Make one session on each computer

PC:

```bat
mkdir data\projects\test
echo {"type":"user","timestamp":"2026-12-01T12:00:00Z","cwd":"C:\\test","message":{"content":"zitrone from the PC"}}> data\projects\test\22222222-1111-1111-1111-111111111111.jsonl
```

Mac:

```bash
mkdir -p data/projects/test
echo '{"type":"user","timestamp":"2026-12-01T12:00:00Z","cwd":"/test","message":{"content":"apfel from the Mac"}}' > data/projects/test/11111111-1111-1111-1111-111111111111.jsonl
```

## 3. Join, and look

First, on the PC: open Settings > Network & internet > the properties of your Wi-Fi or cable. Write down whether it says **Public** or **Private**, and choose **Private**.

| | Where | Do this | You should see |
|---|---|---|---|
| 1 | Mac | `./agentmind invite` | after a few seconds, 10 at most, one long word that starts with `agentmind-`, then `running`. If a line says that the internet could not be reached, the invite only works on the same network |
| 2 | PC | send yourself the long word, then `.\agentmind join <the long word>` within 10 minutes | `joined the team of` and the Mac's name, then `running` |
| 3 | Mac, second window | `./agentmind search zitrone` | the session from the PC |
| 4 | PC, second window | `.\agentmind search apfel` | the session from the Mac |
| 5 | both, second window | `.\agentmind team` (Mac: `./agentmind team`) | the other computer, with a time after `last synced` |
| 6 | PC | let it sleep for 2 minutes, wake it, wait 1 minute, then do row 5 again | a newer time on both |
| 7 | PC, first window | press Ctrl+C | `stopping`, and the window takes commands again |

If Windows asks about its firewall, choose **Allow** for private networks. If it says it protected your PC, choose **More info**, then **Run anyway**. If the Mac asks about devices on your local network, choose **Allow**. Write down which of the three you saw, and at which row.

## 4. The Windows firewall

The Mac keeps running in its first window. Both rows should work, because AgentMind can go through the internet when the firewall lets nothing in.

| | Where | Do this | You should see |
|---|---|---|---|
| 8 | PC | open Windows Security > Firewall & network protection > Allow an app through firewall > Change settings. Find the name that starts with `agentmind`, take away its tick on the left and both on the right, then OK. In the first window `.\agentmind run`, wait 1 minute, then row 5 | a newer time on both |
| 9 | PC | press Ctrl+C in the first window. Give the ticks back, and set the network to **Public** as at the start of step 3. Then `.\agentmind run`, wait 1 minute, then row 5 | a newer time on both |

If `agentmind` is not in the list of row 8, write that down and go on with row 9. If Windows asks about the firewall again in row 8, choose **Cancel** and write that down too. At the end, set the network back to what it was.

**Not in this test:** the button "Look for devices", which finds a computer on the same Wi-Fi without the long word. Only the app with a window has it, in Settings > Devices, not the command. The firewall matters most there.

## When something is different

Stop there and send back the number of the row, everything both first windows show except the long word, and whether both computers use the same Wi-Fi.

To start again from the beginning, press Ctrl+C in both first windows, delete the folder `data` in both `team-test` folders, and go to step 2.

**Afterwards**, press Ctrl+C in both first windows, close all these windows and delete both `team-test` folders. Only `agentmind` in the firewall's list stays on the PC; you can remove it there.
