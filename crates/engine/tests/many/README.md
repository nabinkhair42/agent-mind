# Tests with many computers

`run.sh` starts a made-up team of 2 to 10 computers. Each one is a container with its own network address, made-up sessions, stand-in agents and the engine of AgentMind. The script checks that they find each other, end up with the same graph, and get each follow-up once and in order. Nothing in it reaches the internet or your own agents.

## Run it

You need Docker, about 10 GB of free disk, and a Mac or Linux computer.

```
crates/engine/tests/many/build.sh              # once, and after every change to the code
crates/engine/tests/many/run.sh at-once 5      # one case with 5 computers
crates/engine/tests/many/run.sh                # lists all cases
crates/engine/tests/many/run.sh clean          # removes what an interrupted case left behind
```

Add a bad network in front of any case: `LOSS=20 DELAY=300 LIMIT=120 run.sh messages 5` loses 20 percent of all packets and delays each by 300 ms. `LIMIT` is how many seconds each step may take. For 200 follow-ups from each to each with this loss, use `LIMIT=900`.

## Read the result

Each step prints `ok` or `FAULT`, and the script ends with 1 after a fault. The left column is the time since the start of the case.

## Before you trust it

- Run one case at a time. The names of the containers are fixed.
- Do not edit `run.sh` or build while a case runs. Bash reads the script as it goes.
- Keep the Mac awake with `caffeinate -i`, and look for sleep with `pmset -g log | grep ' Sleep '`. A sleep in the middle makes the times wrong.
- Other builds on the same computer slow the cases down. Look at `uptime` before you believe a time or a fault.
- The cases use a relay and an address server of our own. `REAL=1` runs the real `agentmind`, which cannot use them, so it shows nothing about relays.
- All containers share one computer. That does not replace a try with two real computers, and `asleep` pauses a container, which is not the same as a laptop with a closed lid.

## Known fault

`SERVERS=relay run.sh relay 5`, with a relay but no address server, fails: some computers cannot join. The app stops waiting for the relay just before it is there, so the first invite of a computer often leaves it out. The case prints which invites name the relay. Issue 05 has the numbers.
