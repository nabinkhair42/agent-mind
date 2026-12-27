#!/bin/bash
# A made-up team of separate computers: each one is a container with its own network address and the real `agentmind`.
# Nothing here reaches the internet, and nothing outside the containers and volumes named agentmind-many-* is touched.
#
#   build.sh                 once, and after every change
#   run.sh <case> [team]     one case, about a minute; the team has 5 computers unless you say 2 or 10
#
#   one-by-one       each computer joins with an invite from the one before
#   at-once          several computers join at the same moment, with invites from different members
#   relay            two networks with no way between them but a relay
#   offline          a computer is closed while the others work, and works while they are away
#   restarted        all are closed at the same moment and opened again
#   moved            a computer gets a new address while it runs, then while it is closed
#   two-moved        two computers get new addresses while they are closed, and the others stay
#   all-moved        all get new addresses while they are closed
#   cut              the network goes away in the middle of a first sync
#   killed           a computer is killed in the middle of a first sync, and in the middle of writing
#   clock            one clock is an hour ahead and one an hour behind; one is set back after an invite was made
#   asleep [team] [minutes]   a computer is paused, 1 minute unless you say 20
#   messages [team] [count]   follow-ups from every computer to every other at once
#   away [team] [count]       follow-ups for a computer that is closed, while the senders are closed and killed too
#   lost-answer [team] [count]   the network goes away after a follow-up arrived and before the sender hears of it
#   rough 10 [count]          a team in two networks, with some killed and some cut off at the same moment
#   remove-offline, remove-syncing, remove-sending
#   nearby           two computers find each other and connect without an invite, in networks and with firewalls of many kinds
#   mac              this computer joins the team too (macOS only)
#   clean            removes what a case left behind; `clean all` also the image and the build
#
# The computers run the engine of `agentmind run` in a small test program (computer.rs), with a relay and an address server of
# our own in place of iroh's public ones. REAL=1 runs the real `agentmind` instead. It cannot be pointed at other servers, so it
# has none: like a team on one network without internet. SERVERS=relay or SERVERS=none leaves out what is not named.
# WARM=10 waits 10 seconds between the start of the programs and the first invite, where all join at the same moment.
# LOSS=20 DELAY=300 before any case loses 20 percent of all packets and delays each by 300 ms.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
case=${1:-help} team=${2:-5} p=agentmind-many
program=computer servers=${SERVERS:-relay addresses}
[ -z "${REAL:-}" ] || { program=agentmind; servers=none; }
rows=${ROWS:-60} limit=${LIMIT:-60}
failed=0

c() { local n=$1; shift; docker exec "$p-c$n" "$@"; }
eye() { docker exec "$p-eye" computer "$@"; }
now() { docker exec "$p-eye" date +%s.%N; }
say() { printf '%6.1f s  %s\n' "$(($(date +%s) - begun))" "$*"; }
names() { local n; for n in "$@"; do case $n in "~"*) printf "~c%s " "${n#"~"}" ;; *) printf "c%s " "$n" ;; esac; done; }

clean() {
    local all; all=$(docker ps -aq --filter "name=^$p-(c[0-9]+|eye|relay)$"); [ -z "$all" ] || docker rm -f $all >/dev/null
    docker volume rm "$p-data" >/dev/null 2>&1
    docker network rm "$p-a" "$p-b" "$p-m" >/dev/null 2>&1
    [ "${1:-}" != all ] || { docker rmi "$p" >/dev/null; docker volume rm "$p-target" "$p-cargo" >/dev/null; }
    return 0
}

# computer <number> <network> [sessions] [messages]: a new computer with made-up sessions, and nothing running yet.
computer() {
    local n=$1 net=$2 h=/team/c$1
    docker run -d --name "$p-c$n" --hostname "c$n" --network "$p-$net" --cap-add NET_ADMIN --memory 400m -v "$p-data:/team" \
        -e HOME="$h" -e AGENTMIND_HOME="$h/data" -e CLAUDE_CONFIG_DIR="$h/claude" -e CODEX_HOME="$h/codex" -e SHELL=/bin/sh \
        -e RELAY="$RELAY" -e ADDRESSES="$ADDRESSES" $([ "$net" != m ] || echo "--dns 127.0.0.1") "$p" sh -c "computer seed $n ${3:-3} ${4:-$rows} && exec computer agents $n" >/dev/null || exit 1
    c "$n" sh -c "until [ -e $h/data/claude/$(printf '%08d' "$n")-0000-4000-8000-000000000000.alive ]; do sleep .05; done"
    [ -z "${LOSS:-}${DELAY:-}" ] || c "$n" tc qdisc add dev eth0 root netem delay "${DELAY:-0}ms" loss "${LOSS:-0}%"
}
computers() { local n; for n in $(seq "$1" "$2"); do computer "$n" "$3" & done; wait; }

# start <number> <order...>: runs the program. Its output goes to files. A computer with a file `clock` gets its time from there.
start() {
    local n=$1; shift
    docker exec -d "$p-c$n" sh -c '[ ! -e "$HOME/clock" ] || export LD_PRELOAD=$(echo /usr/lib/*/faketime/libfaketime.so.1) \
        FAKETIME_TIMESTAMP_FILE="$HOME/clock" FAKETIME_NO_CACHE=1 DONT_FAKE_MONOTONIC=1
        exec "$@" >"$HOME/out" 2>>"$HOME/log"' - "$program" "$@"
}
gone='while pgrep -x agentmind >/dev/null || pgrep -f "^computer run" >/dev/null; do sleep .05; done'
stop() { c "$1" sh -c "pkill -INT -x agentmind; ! pgrep -f '^computer run' >/dev/null || computer ask stop >/dev/null 2>&1; $gone"; }
kill_hard() { c "$1" sh -c 'pkill -KILL -x agentmind; pkill -KILL -f "^computer run"; '"$gone"; }

# up <number>: the test program runs there and takes orders.
up() {
    c "$1" pgrep -f '^computer run' >/dev/null || start "$1" run
    c "$1" timeout 30 sh -c 'until computer ask links >/dev/null 2>&1; do sleep .05; done' || echo "c$1 does not start" >&2
}
# invite <number>: prints a new invite. The real program has to start anew for each one.
invite() {
    if [ $program = computer ]; then up "$1"; c "$1" computer ask invite; return; fi
    stop "$1"; start "$1" invite
    c "$1" timeout 30 sh -c 'until grep -q "^agentmind-" "$HOME/out"; do sleep .05; done; cat "$HOME/out"' || echo "c$1 made no invite" >&2
}
# join <number> <invite>: returns once it is in the team, or says why not.
join() {
    if [ $program = computer ]; then up "$1"; local said; said=$(c "$1" computer ask join "$2" 2>/dev/null) || { echo "c$1 did not join: $said"; return 1; }; return 0; fi
    stop "$1"; c "$1" sh -c ': >"$HOME/log"'
    start "$1" join "$2"
    c "$1" timeout 40 sh -c 'until grep -q "joined the team" "$HOME/log"; do pgrep -x agentmind >/dev/null || { sleep .2; grep -q "joined the team" "$HOME/log" && break; tail -1 "$HOME/log"; exit 1; }; sleep .05; done' \
        || { echo "c$1 did not join"; return 1; }
}
# The number of computers doubles each time, all at the same moment.
gather() {
    local have=$1 want=$2 i
    while [ "$have" -lt "$want" ]; do
        local new=$((have * 2 < want ? have : want - have))
        say "$new join at the same moment, with invites from $new members"
        # In a shell of its own: here `wait` would also wait for the program that keeps running on this Mac.
        (for i in $(seq 1 "$new"); do (at=$(invite "$i"); join $((have + i)) "$at") & done; wait)
        have=$((have + new))
    done
}
# step <what> <seconds> <numbers...>: how long until these are in step, counted from `since`.
step() {
    local what=$1 most=$2 said; shift 2
    if said=$(eye compare "$since" "$most" $(names "$@") 2>&1); then say "ok     $what: $said"; else say "FAULT  $what: $said"; failed=1; fi
}
all() { seq 1 "$team"; }
but() { seq 1 "$team" | grep -vx "$1"; }
more() { local n; for n in "$@"; do eye more "$n" 5; done; }
links() { c "$1" computer ask links; }

begin() {
    clean
    docker network create --internal "$p-a" >/dev/null || exit 1
    RELAY='' ADDRESSES=''
    case $servers in *relay*) RELAY=http://servers:3340 ;; esac
    case $servers in *addresses*) ADDRESSES=http://servers:8080/pkarr ;; esac
    if [ "$servers" != none ]; then
        docker run -d --name "$p-relay" --network "$p-a" --network-alias servers "$p" sh -c 'computer addresses & exec iroh-relay --dev' >/dev/null || exit 1
    fi
    docker volume create "$p-data" >/dev/null
    docker run -d --name "$p-eye" --network none -v "$p-data:/team" "$p" >/dev/null || exit 1
}
together() { begin; computers 1 "$team" a; since=$(now); gather 1 "$team"; since=$(now); step "the team of $team is together" "$limit" $(all); }


# names_relay <invite>: whether it works beyond the network of the computer that made it.
names_relay() { case $(printf %s "${1#agentmind-}" | tr -- '-_' '+/' | base64 -d 2>/dev/null) in *'"Relay"'*) echo "names the relay" ;; *) echo "names NO relay" ;; esac; }
# A tree of invites: c1 invites c2 and c3, c2 invites c4 and c5, and so on. Those of one row join at the same moment. Each row waits
# for the one before: a computer that invites somebody before it joins itself has a team of its own, and two teams never become one.
# One running engine can make many invites, which the real program cannot.
gather_at_once() {
    local n first=2 last
    for n in $(all); do up "$n" & done; wait
    say "$((team - 1)) join through a tree of invites, a row at a time"
    sleep "${WARM:-0}"
    while [ "$first" -le "$team" ]; do
        last=$((first * 2 - 1 < team ? first * 2 - 1 : team))
        for n in $(seq "$first" "$last"); do (
            asked=$(now); at=$(invite $((n / 2))); took=$(echo "$(now) - $asked" | bc)
            by="with an invite of c$((n / 2)) that $(names_relay "$at") and took $(printf %.1f "$took") s"
            if join "$n" "$at"; then say "c$n joined $by"; else say "c$n did NOT join $by"; fi
        ) & done; wait
        first=$((last + 1))
    done
    since=$(now)
}
# move <number>: gives it another address in the same network.
move() {
    c "$1" sh -c 'old=$(ip -4 -o addr show eth0 | awk "{print \$4}"); host=${old%/*}; last=${host##*.}
        ip addr del "$old" dev eth0 && ip addr add "${host%.*}.$((last + 60))/${old#*/}" dev eth0'
}
# first_sync: the last computer joins while c1 has much history and a slow line, and has a third of it when this returns.
first_sync() {
    begin
    computer 1 a 3 8000 & local n; for n in $(seq 2 "$team"); do computer "$n" a & done; wait
    since=$(now); gather 1 $((team - 1))
    [ "$team" -gt 2 ] || start 1 run
    eye until-held c1 c1 24000 60 >/dev/null
    since=$(now); [ "$team" -le 2 ] || step "all but c$team are together" "$limit" $(but "$team")
    c 1 tc qdisc replace dev eth0 root netem rate 8mbit
    at=$(invite 1); join "$team" "$at"
    say "$(eye until-held "c$team" c1 8000 60)"
}
sound() { local n; for n in "$@"; do eye check "c$n" || { say "FAULT  the graph of c$n is damaged"; failed=1; }; done; }

one-by-one() {
    begin; computers 1 "$team" a
    local n at
    for n in $(seq 2 "$team"); do at=$(invite $((n - 1))); join "$n" "$at"; done
    since=$(now); step "one by one, after the last joined" "$limit" $(all)
}
at-once() {
    together
    since=$(now); more $(all); step "everyone has new messages" "$limit" $(all)
}
relay() {
    begin; docker network create --internal "$p-b" >/dev/null
    docker network connect --alias servers "$p-b" "$p-relay"; local n
    for n in $(all); do computer "$n" "$([ $((n % 2)) = 1 ] && echo a || echo b)" & done; wait
    c 1 ping -c1 -W1 "$(c 2 hostname -i)" >/dev/null 2>&1 && say "FAULT  the two networks can reach each other, so this proves nothing"
    gather_at_once; step "joined through a relay" "$limit" $(all)
    since=$(now); more $(all); step "everyone has new messages" "$limit" $(all)
    docker stop -t 0 "$p-relay" >/dev/null; more $(all); sleep 20; say "the relay was gone for 20 s; c1 says: $(links 1)"
    docker start "$p-relay" >/dev/null; since=$(now); step "the relay is back" "$limit" $(all)
}
offline() {
    together
    stop 2; since=$(now); more $(but 2); [ "$team" = 2 ] || step "c2 is closed, the others go on" "$limit" $(but 2) "~2"
    more 2; sleep 15; start 2 run; since=$(now); step "c2 is open again" "$limit" $(all)
}
restarted() {
    together; local n
    for n in $(all); do stop "$n" & done; wait
    for n in $(all); do start "$n" run; done; more $(all)
    since=$(now); step "all were closed and opened again" "$limit" $(all)
}
moved() {
    together
    move 2; since=$(now); more $(all); step "c2 got a new address while it runs" "$limit" $(all)
    stop 2; move 2; more $(all); start 2 run; since=$(now); step "c2 got a new address while it was closed" "$limit" $(all)
}
two-moved() {
    [ "$team" -gt 2 ] || { echo "this takes 3 computers"; exit 1; }
    together
    stop 2 & stop 3 & wait; move 2; move 3; start 2 run; start 3 run; more $(all)
    since=$(now); step "c2 and c3 got new addresses while closed, c1 stayed" "$limit" $(all)
}
all-moved() {
    together; local n at
    for n in $(all); do stop "$n" & done; wait
    for n in $(all); do move "$n"; start "$n" run; done; more $(all)
    since=$(now); step "all got new addresses while closed" "$limit" $(all)
    at=$(invite 1); join 2 "$at" || start 2 run # The real program ends when it hears that the two know each other.
    since=$(now); step "all, after c2 used a new invite of c1" "$limit" $(all)
}
cut() {
    first_sync
    c "$team" ip link set eth0 down; say "the network of c$team is cut"; sleep 20
    say "before it is back, it has $(eye held "c$team" c1) rows of c1"
    c "$team" ip link set eth0 up; since=$(now); step "the network is back" "$limit" $(all)
}
killed() {
    first_sync
    kill_hard "$team"; say "c$team is killed with $(eye held "c$team" c1) rows of c1"; start "$team" run
    say "$(eye until-held "c$team" c1 14000 60)"; kill_hard 1; say "c1 is killed"; start 1 run
    say "$(eye until-held "c$team" c1 $(($(eye held "c$team" c1) + 1)) 60), so it goes on"
    since=$(now); step "both run again" "$limit" $(all)
    local i; for i in 1 2 3; do
        eye more "$team" 6000; eye until-held "c$team" "c$team" $((i * 6000 - 4500)) 30 >/dev/null; kill_hard "$team"; start "$team" run
    done
    since=$(now); step "c$team was killed three times while it wrote" "$limit" $(all); sound $(all)
}
clock() {
    begin; computers 1 "$team" a; local n
    for n in $(all); do c "$n" sh -c 'echo +0 >"$HOME/clock"'; done
    c 2 sh -c 'echo +1h >"$HOME/clock"'; c "$team" sh -c 'echo -1h >"$HOME/clock"'
    [ "$team" != 2 ] || c 1 sh -c 'echo +1h >"$HOME/clock"'
    say "clocks: $(for n in $(all); do c "$n" sh -c 'cat "$HOME/clock"'; done | tr '\n' ' ')"
    since=$(now); gather 1 "$team"; since=$(now); step "together with wrong clocks" "$limit" $(all)
    since=$(now); more $(all); step "everyone has new messages" "$limit" $(all)
    for n in $(all); do c "$n" sh -c 'echo +0 >"$HOME/clock"'; done
    since=$(now); more $(all); step "all clocks were set right while running" "$limit" $(all)
    computer 90 a; at=$(invite 1); c 1 sh -c 'echo -1h >"$HOME/clock"'
    if said=$(join 90 "$at"); then say "ok     an invite still works after the clock was set back an hour"
    else say "FAULT  an invite just made, after the clock was set back an hour: $said"; failed=1; fi
}
asleep() {
    together; local minutes=${1:-1}
    docker pause "$p-c2" >/dev/null; more $(but 2); say "c2 sleeps for $minutes min"
    since=$(now); [ "$team" = 2 ] || step "the others go on" "$limit" $(but 2) "~2"
    sleep $((minutes * 60)); more $(all); docker unpause "$p-c2" >/dev/null
    since=$(now); step "c2 is awake" "$limit" $(all)
}
# write <first> <last> <numbers...>: each writes follow-ups with these numbers to both sessions of every other computer.
write() { local first=$1 last=$2 n; shift 2; for n in "$@"; do c "$n" computer ask flood "c$n" "$first" "$last" 60 >/dev/null || { say "FAULT  c$n wrote nothing"; failed=1; } & done; wait; }
# got <count> <numbers...>: these have follow-ups 1 to count from each other, once and in order.
got() {
    local count=$1 said; shift
    if said=$(eye received "$count" "$limit" $(names "$@") 2>&1); then say "ok     $said"; else say "FAULT  $said"; failed=1; fi
}
# settled <number>: it hears that all its follow-ups reached their agents.
settled() {
    local end=$(($(date +%s) + limit)) said
    until said=$(eye queued "c$1"); [[ $said == "sent "* && $said != *,* ]]; do [ "$(date +%s)" -lt $end ] || { say "FAULT  follow-ups of c$1 have no end: $said"; failed=1; return; }; done
    say "ok     c$1 knows the end of all: $said"
}
away() {
    local count=${1:-20} n
    begin; computers 1 "$team" a; gather_at_once; step "the team of $team is together" "$limit" $(all)
    stop 2; say "c2 is closed, and each other computer writes $count follow-ups to both sessions of every other one"
    write 1 "$count" $(but 2); got "$count" $(but 2); say "follow-ups of c1: $(eye queued c1)"
    stop 1; start 1 run; up 1; [ "$team" = 2 ] || { kill_hard 3; start 3 run; up 3; }
    say "c1 was closed and opened, c3 was killed and opened; $count more each"
    write $((count + 1)) $((2 * count)) $(but 2); got $((2 * count)) $(but 2); say "follow-ups of c1: $(eye queued c1)"
    [ "$(eye arrived c1 c2)" = 0 ] || { say "FAULT  c2 is closed but got some"; failed=1; }
    since=$(now); start 2 run; until [ "$(eye arrived c1 c2)" -gt 0 ]; do [ "$(($(date +%s) - begun))" -lt 900 ] || break; done
    kill_hard 1; say "c2 is open, and c1 was killed while it hands over: $(eye queued c1)"; start 1 run
    up 2; write 1 $((2 * count)) 2; got $((2 * count)) $(all)
    settled 1
    step "and all in step, since c2 is open" "$limit" $(all)
}
# lose_answer: cuts off c2 at a moment when it has answered a follow-up of c1 and c1 does not know that.
# What c2 sends takes 300 ms, and all that is still on its way is lost with the network.
lose_answer() {
    local try
    c 2 tc qdisc replace dev eth0 root netem delay 300ms
    for try in $(seq 60); do
        c 2 ip link set eth0 down; sleep .2
        ! eye answer-lost c1 c2 2>/dev/null || { say "try $try: c2 took a follow-up and its answer is lost: $(eye queued c1)"; return; }
        c 2 ip link set eth0 up; sleep "1.$((RANDOM % 10))"
    done
    say "FAULT  no answer was lost, so this proves nothing"; failed=1
}
lost-answer() {
    local count=${1:-40} writing
    begin; computers 1 "$team" a; gather_at_once; step "the team of $team is together" "$limit" $(all)
    c 2 tc qdisc replace dev eth0 root netem delay 300ms
    write 1 "$count" 1 & writing=$!; sleep 1
    lose_answer; kill_hard 1; start 1 run; c 2 ip link set eth0 up; up 1; say "c1 was killed and opened, and the network is back"; sleep 3
    lose_answer; sleep 25; c 2 ip link set eth0 up; say "the network is back after 25 s, and c1 went on running"; sleep 3
    lose_answer; kill_hard 1; sleep 25; start 1 run; up 1; c 2 ip link set eth0 up; say "c1 was killed, and both are back after 25 s"
    wait $writing; c 2 tc qdisc del dev eth0 root
    write 1 "$count" $(but 1); got "$count" $(all); settled 1
}
# Odd and even numbers are in two networks with only a relay between them. c3 and c4 are killed, c5 and c6 are cut off.
rough() {
    [ "$team" -gt 6 ] || { echo "this takes 7 computers"; exit 1; }
    local count=${1:-5} n; local rest="1 2 $(seq -s ' ' 7 "$team")"
    begin; docker network create --internal "$p-b" >/dev/null; docker network connect --alias servers "$p-b" "$p-relay"
    for n in $(all); do computer "$n" "$([ $((n % 2)) = 1 ] && echo a || echo b)" & done; wait
    c 1 ping -c1 -W1 "$(c 2 hostname -i)" >/dev/null 2>&1 && { say "FAULT  the two networks can reach each other, so this proves nothing"; failed=1; }
    gather_at_once; step "the team of $team is together, half of it through a relay" "$limit" $(all)
    kill_hard 3 & kill_hard 4 & c 5 ip link set eth0 down & c 6 ip link set eth0 down & wait
    say "c3 and c4 are killed, c5 and c6 are cut off; all others and the cut off ones write"
    since=$(now); more $(all); write 1 "$count" $rest 5 6
    step "the others go on" "$limit" $rest "~3" "~4" "~5" "~6"; got "$count" $rest; sleep 20
    c 5 ip link set eth0 up; c 6 ip link set eth0 up; start 3 run; start 4 run; since=$(now); say "c3 to c6 are back"
    up 3; up 4; write 1 "$count" 3 4
    step "all are back" "$limit" $(all); got "$count" $(all); sound 3 4
}
messages() {
    local count=${1:-5} n said
    begin; computers 1 "$team" a; gather_at_once; step "the team of $team is together" "$limit" $(all)
    say "each sends $count follow-ups to both sessions of every other computer"
    since=$(now); for n in $(all); do (said=$(c "$n" computer ask flood "c$n" 1 "$count" 60); say "c$n: $said") & done; wait
    got "$count" $(all)
    c 1 computer ask send "$(printf '%08d' 2)-0000-4000-9000-000000000000" "please refuse this" >/dev/null; sleep 5
    say "a follow-up that c2's agent refused. c2 shows: $(c 2 computer ask queue 00000002-0000-4000-9000-000000000000)"
    local end=$(($(date +%s) + limit))
    until said=$(c 1 computer ask queue 00000002-0000-4000-9000-000000000000); [[ $said == *refused:* ]]; do
        [ "$(date +%s)" -lt $end ] || { say "FAULT  c1, who sent it, does not hear why: $said"; failed=1; return; }
    done
    say "ok     c1, who sent it, shows: $said"
}
# The last computer is removed by c1: in the program that runs, as the app does it, or with REAL=1 by the command beside it.
put_out() { if [ $program = computer ]; then c 1 computer ask remove "c$team" >/dev/null; else c 1 agentmind remove "c$team"; fi; }
shut_out() {
    local had; had=$(eye held "c$team" c1); more 1; sleep 12
    if [ "$had" = "$(eye held "c$team" c1)" ]; then say "ok     c$team gets nothing new"; else say "FAULT  c$team still gets new rows of c1"; failed=1; fi
}
remove-offline() {
    together
    stop "$team"; put_out; since=$(now); step "c$team was removed while closed, the others" "$limit" $(but "$team")
    start "$team" run; sleep 5; shut_out
    [ $program = agentmind ] || say "c$team shows: $(links "$team")"
    say "agentmind team on c$team says: $(c "$team" agentmind team | tr '\n' ';')"
}
remove-syncing() {
    first_sync
    put_out; since=$(now); step "c$team was removed while it syncs, the others" "$limit" $(but "$team")
    say "c$team has $(eye held "c$team" c1) rows of c1"; shut_out
}
remove-sending() {
    local n
    begin; computers 1 "$team" a; gather_at_once; step "the team of $team is together" "$limit" $(all)
    (say "c$team was told: $(c "$team" computer ask flood "c$team" 1 450 12)") & local sending=$!
    sleep 2; since=$(now); put_out; step "c$team was removed while it sends, the others" "$limit" $(but "$team")
    local then; then=$(eye arrived "c$team" $(names $(but "$team"))); wait $sending
    sleep 3; say "follow-ups of c$team that arrived: $then when all knew, $(eye arrived "c$team" $(names $(but "$team"))) at the end"
    for n in $(but "$team"); do say "c$n: $(c "$n" sh -c 'grep -c . "$HOME/received"') received; its queue: $(eye queued "c$n")"; done; shut_out
}
# closed <number>: a firewall that lets in only answers to what this computer sent, as Windows Firewall for a new program.
closed() { c "$1" sh -c 'iptables -A INPUT -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT; iptables -A INPUT -i lo -j ACCEPT; iptables -A INPUT -p udp -j DROP'; }
# silent <kinds> <numbers...>: messages to many computers at once get lost, as in some Wi-Fi networks.
silent() { local kinds=$1 n; shift; for n in "$@"; do c "$n" iptables -A OUTPUT -m addrtype --dst-type "$kinds" -j DROP; done; }
# astray: c2 is also in a network of a virtual machine, and its system sends messages to many computers there.
astray() { docker network create --internal "$p-b" >/dev/null; docker network connect "$p-b" "$p-c2"; c 2 ip route add 224.0.0.0/4 dev eth1; }
# meet <what> <command...>: c1 and c2 are new, with nothing that helps them from outside. After the command, c1 calls c2.
meet() {
    local what=$1 said there other; shift
    team=2 servers=none; begin; computers 1 2 a; up 1; up 2; "$@"
    c 2 computer ask find c1 wait "$limit" >"/tmp/$p-found" 2>&1 & other=$!
    said=$(c 1 computer ask find c2 call "$limit" 2>&1); wait $other; there=$(cat "/tmp/$p-found")
    if [ "${said%% *}" = "${there%% *}" ] && [[ $said == *connected* ]]; then say "ok     $what: ${said#* }"
    else say "FAULT  $what: c1 $said; c2 $there"; failed=1; fi
    since=$(now); step "$what, then sync" "$limit" 1 2
}
nearby() {
    meet "an open network" true
    meet "multicast is blocked" silent MULTICAST 1 2
    meet "multicast and broadcast are blocked" silent MULTICAST,BROADCAST 1 2
    meet "c1, which calls, is closed" closed 1
    meet "c2, which is called, is closed" closed 2
    meet "c2 is closed, multicast and broadcast are blocked" eval 'closed 2; silent MULTICAST,BROADCAST 1 2'
    meet "c1 is closed, multicast and broadcast are blocked" eval 'closed 1; silent MULTICAST,BROADCAST 1 2'
    meet "both are closed" eval "closed 1; closed 2"
    meet "c2 sends to many in another network" astray
}
# This computer is c99. All run the real program. Its folders are temporary, its agents are stand-ins, and a sandbox keeps the
# program from looking up names, from everything but UDP, and from asking the router to open a port, so that it cannot reach the
# public servers. Its graph is copied for the comparison. Build it first: cargo build --release -p agentmind-cli
mac() {
    program=agentmind servers=none
    local mac n at; mac=$(mktemp -d); mkdir -p "$mac/bin"
    begin; docker network create "$p-m" >/dev/null
    for n in $(all); do computer "$n" m & done
    docker run --rm --name "$p-c98" -v "$mac:/team" "$p" computer seed 99 3 "$rows"; wait
    printf '#!/bin/sh\necho "[]"\n' >"$mac/bin/claude"; cp "$mac/bin/claude" "$mac/bin/codex"; chmod 755 "$mac/bin/"*
    on_mac() {
        env -i HOME="$mac/c99" USER= AGENTMIND_HOME="$mac/c99/data" CLAUDE_CONFIG_DIR="$mac/c99/claude" CODEX_HOME="$mac/c99/codex" \
            COPILOT_HOME="$mac/c99/copilot" KIRO_HOME="$mac/c99/kiro" GROK_HOME="$mac/c99/grok" CLINE_SESSION_DATA_DIR="$mac/c99/cline" XDG_DATA_HOME="$mac/c99/share" XDG_STATE_HOME="$mac/c99/state" XDG_CONFIG_HOME="$mac/c99/config" \
            SHELL=/bin/sh PATH="$mac/bin:/usr/bin:/bin" sandbox-exec -p '(version 1)(allow default)(deny network-outbound (remote tcp "*:*"))
            (deny network-outbound (remote udp "*:53") (remote udp "*:1900") (remote udp "*:5351"))(deny network-outbound (literal "/private/var/run/mDNSResponder"))' \
            "$here/../../../../target/release/agentmind" "$@" >"$mac/out" 2>>"$mac/log" &
        on_this=$!
    }
    copies() {
        while [ -d "$mac/c99" ]; do
            rm -f "$mac/copy.db"; sqlite3 "$mac/c99/data/graph.db" ".timeout 5000" ".backup '$mac/copy.db'" 2>/dev/null && sqlite3 "$mac/copy.db" 'PRAGMA journal_mode = DELETE' >/dev/null &&
                docker cp -q "$mac/copy.db" "$p-eye:/team/c99/data/new.db" && docker cp -q "$mac/c99/data/machine.key" "$p-eye:/team/c99/data/machine.key" &&
                docker exec "$p-eye" sh -c 'cd /team/c99/data && rm -f graph.db-wal graph.db-shm && mv new.db graph.db'
            sleep 1
        done
    }
    docker exec "$p-eye" mkdir -p /team/c99/data
    on_mac invite; until grep -q '^agentmind-' "$mac/out"; do sleep .1; kill -0 $on_this || { cat "$mac/log"; return; }; done
    copies 2>/dev/null & local copying=$!
    join 1 "$(cat "$mac/out")"; since=$(now); step "a container joined this Mac" "$limit" 1 99
    gather 1 "$team"; since=$(now); step "the others joined that container" "$limit" $(all) 99
    since=$(now); more $(all); step "everyone has new messages" "$limit" $(all) 99
    kill -INT $on_this; wait $on_this; say "the program on this Mac stopped with $?"; more $(all); sleep 5
    on_mac run; since=$(now); step "this Mac is back" "$limit" $(all) 99
    kill -INT $on_this; wait $on_this; say "this Mac says: $(sort "$mac/log" | uniq -c | tr '\n' ';')"
    rm -rf "$mac"; wait $copying
}

begun=$(date +%s)
case $case in
    clean) clean "${2:-}"; exit ;;
    one-by-one | at-once | relay | offline | restarted | moved | two-moved | all-moved | cut | killed | clock | asleep | messages | away | lost-answer | rough | remove-offline | remove-syncing | remove-sending | nearby | mac) "$case" "${3:-}" ;;
    *) sed -n '2,/^set /p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 1 ;;
esac
say "what the programs said:"
eye logs $(names $(all)) | sed 's/^/          /'
[ -n "${KEEP:-}" ] || clean
exit $failed
