# Security

AgentMind reads the transcripts of your coding agents, sends messages to them, and connects computers. So a hole in it can matter.

**Report a problem in private:** on GitHub, open the tab Security of this repository and choose "Report a vulnerability". Please open no public issue for it, and send no transcript, key or invite. Say what somebody could do, and how to see it with made-up data.

Only the newest version gets fixes. This is a small project, so nobody can promise an answer within a day.

## What counts

- Somebody outside of the team reads or sends something, or gets into a team without an invite or a code.
- Somebody whose computer was removed or disconnected still gets in, or a file outside of the folder of a session opens on another computer.
- Text in a transcript, a repository or a web page makes AgentMind itself run something.
- An update is installed that our key did not sign.
- A password, a login or a whole file reaches the graph, a log, a report or another computer although it should not.

## What we know already

- **Everyone in a team can do everything on its computers**, as if they sat there: run agents, open a terminal, answer for you, delete sessions. There are no roles. Connect only with people whom you would let do that ([why](docs/adr/0045-one-kind-of-connected-device.md)).
- The secret filter finds the usual shapes of keys and passwords, not every secret.
- Whoever can run programs as you on your computer can read AgentMind's data too.
- The packages have no certificate from Apple or Microsoft.
