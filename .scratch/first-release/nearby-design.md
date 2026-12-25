# Connecting computers that are near each other

Research and design, 24 December 2026. The code was read at commit 7d085ee, and the parts about joining and removing again at 66d7e89. What is built, and how it differs from this design, stands in [issue 30](issues/30-connect-nearby.md). Since 25 December 2026 finding uses two ways at once and most texts are shorter: [ADR 0004](../../docs/adr/0004-direct-team-sync.md#computers-on-the-same-network) and `crates/desktop/src/settings.rs` have what is true now.

How sure each statement is:

- **Proved**: I ran it in a small trial on one Mac, with made-up names. The trial is not kept.
- **Source**: the linked page or source code says it.
- **Assumed**: my judgement, not tested.

The text is written for the answers I recommend to the two [decisions for the owner](#decisions-for-the-owner). The alternatives stand there.

> **Changed on 25 December 2026:** nobody compares digits any more. After Connect, the other computer shows a code, and the person types it on the first one. The owner found Compare and "They match" confusing. [ADR 0004](../../docs/adr/0004-direct-team-sync.md) has the reasons and the protocol. What this design says about finding, names and the invite still holds. No longer true: that a guess and the size of the team need a click on the computer that is called.

## Recommendation

Build it, close to what was proposed. Two people press "Look for computers" in Settings and see each other's computer by name. One presses Connect, the other Compare. Both compare six digits and press "They match" on both computers. The existing invite then travels by itself over that checked connection, and the existing `join` runs. The text to copy disappears for computers in the same room.

What differs from the first proposal:

1. **Both computers confirm, not one.** Each "They match" protects only the computer on which it is pressed.
2. **A computer is visible for ten minutes after a click**, not whenever the page is open. The page says before the click which name others will see.
3. **A throwaway identity does the finding.** Strangers never see the permanent key of a computer, and the team's own connection is not involved.
4. **A call from outside changes only a row in the list.** The comparison starts after a person pressed Compare. Otherwise a stranger could guess without end, or switch the feature off.
5. **The comparing screen shows no name.** A name comes from the other side, and could carry the digits that the person expects.
6. **The person is told what will be shared before they confirm.**
7. **Two different teams cannot be united in the first version**, neither here nor with an invite. This protects against an accident, not against somebody who changed their AgentMind.

Computers far apart keep the invite text. It also helps whenever finding fails, and finding will fail on some networks.

## The screens

It all happens in the card "Connect a computer". Without a team the card is always on the page. With a team it opens with the button "Connect a computer", as today. "Ana's MacBook" and "Ben's PC" are examples. Ana presses Connect.

### 1. Before looking

> **Computers on this network**
> Everyone on this network will see the name "Ana's MacBook" for ten minutes.
> [Look for computers]
>
> **Invite another computer** (as today)
> **Join with an invite** (as today)
>
> *Below the card, as today:* Computers in a team share all their sessions, directly and encrypted. What was shared cannot be taken back.

The name is shown exactly as others will see it, see "Names" under Safety. macOS and Windows may ask for permission after this click, so the question comes at a moment when it makes sense.

### 2. Looking

> **Computers on this network**
> Press "Look for computers" in Settings > Computers on the other computer too.
> ◌ Looking [Stop]

After 15 seconds without a result, the sentence changes to:

> No computer found yet. Both must be on the same network and look at the same time. Guest networks and VPNs often keep computers apart. An invite works there too.

One more sentence follows, only for the system this computer has:

| System | Sentence |
|---|---|
| macOS | Also check that AgentMind is on in System Settings > Privacy & Security > Local Network. |
| Windows | Also check that this network is set to Private, and that Windows Firewall allows AgentMind. |
| Linux | Also check that your firewall lets in UDP port 5353. |

The page cannot know which of these is the cause, so it must not claim one.

### 3. The list

> **Computers on this network**
> 💻 "Ben's PC" [Connect]

The rows stand in the order in which they were found. New ones come at the end, so nothing jumps under the pointer. A quiet note stands under the name if a computer in the team has the same one: "Your team already has a computer with this name." Two strangers with the same name are two rows. The digits tell them apart.

After Ana's click:

| Ana's MacBook | Ben's PC |
|---|---|
| "Ben's PC" · Press Compare on that computer. [Cancel] | "Ana's MacBook" · Wants to connect. [Compare] |

If Ana's computer was not in Ben's list, the call adds the row. More than 20 rows are not shown: "The list is full. If the computer is missing, use an invite."

### 4. Comparing

After Compare, this replaces the list on both screens. It shows **nothing that the other side wrote**: no name, and no other text.

> **Do both computers show the same number?**
> # 482 913
> *one sentence about what will be shared*
> [They match] [They don't match]

- "They match" can be pressed after two seconds, so that a double click on Compare does not confirm.
- Neither button has the focus, so Enter does not confirm.
- A screen reader reads the digits one by one.

The sentence about what will be shared:

| This computer | The other one | Sentence |
|---|---|---|
| No team | No team | Both computers will share all their sessions. |
| No team | Team of 4 | This computer joins a team of 4. All of them will see its sessions, and it will see theirs. |
| Team of 3 | No team | The other computer joins your team of 3. It will see all your team's sessions, and your team will see its sessions. |
| Team of 3 | Team of 4 | Both computers already have a team. If it is the same one, they find each other again. Two different teams cannot be connected. |

The first three end with "What was shared cannot be taken back."

Both facts behind these sentences, the size of the team and the number of removed computers, are read when the comparison starts, on both computers. Reading them at "Look for computers" would be too early: Ben can connect Cy first, and then Dan must read that Ben has a team of 2.

If the other one has a team and this computer ever removed a computer, a second sentence follows: "This computer removed 2 computers before. If they are in that team, they will be out of it." That can surprise: removals travel with every computer that joins, also with a single one, and always win (source: `take` and `learn` in `crates/sync/src/lib.rs`).

### 5. After "They match"

> Confirmed here. Now press "They match" on the other computer too. [Cancel]

When both have confirmed:

> Connecting. This can take up to a minute, and goes on if you leave this page.

Then, on both: "Connected." The computer appears in the team list with its name, as today. If other computers dropped out because of an earlier removal, the page names them: "Cy's laptop is out of the team, because another computer had removed it."

### 6. When it does not work

| What happened | Words |
|---|---|
| They don't match, on this computer | Nothing was shared from this computer. Somebody on this network may be posing as the other one. Press "They don't match" there too. **If "They match" was already pressed there, look at its team list now and remove the computer that was just added.** What that one already received cannot be taken back. |
| They don't match, on the other one | The other computer says that the numbers differ. *Then the same text from "Nothing was shared", with "here" and "there" as they fit* |
| It cannot be reached after Connect | The other computer does not answer. Its firewall may be in the way. Press Connect on that computer instead, or use an invite. |
| Too many wait there already | The other computer is busy. Try again in a moment, press Connect on that computer, or use an invite. |
| The other one cancelled or left | The other computer stopped. Nothing was shared. |
| Two minutes without an answer from a person | This took too long. Press Connect again. |
| Three comparisons did not end in a match | AgentMind stopped looking, because three comparisons failed. Somebody on this network may be disturbing. An invite is safer here. [Look for computers] |
| Ten minutes are over | AgentMind stopped looking. [Look for computers] |
| Different versions | the sentence `join` has today: update AgentMind on both computers |
| Two different teams, on Ana's side | Both computers already have a team, and two teams cannot be connected. *Then the way out, below* |
| Ben's computer once removed Ana's, and she still has others in her list | The other computer once removed this one, so this one needs a new key. To keep its present team, remove this computer on another one of that team, wait until every computer of that team has been online, join again with an invite from there, and then try this again. *Then the way out, below* |
| Already connected, on Ana's side | Both computers are already in one team. *Ben's side says "Connected."* |
| This computer cannot look | This computer cannot look for others. Use an invite. *and the reason* |
| The join failed, on Ana's side | The computers did not connect. *and the reason from* `join` |
| The join failed, on Ben's side | The other computer did not join. Its screen says why. |

"Press Connect on that computer instead" is real help. Many firewalls let a program call out but let nobody call in, so the other direction often works.

Ana's side shows reasons from `join`, but the person never saw an invite. So four sentences there say "The other computer" instead of "The computer that made this invite". The one about a removed computer ends: "Make the invite on this computer instead, or press Connect on the other one."

**The way out**, for the two rows that name it:

> To join the other team, first remove the computers in this list that are not in it. Compare with the team list on the other computer. If one is in both, turn it on, open AgentMind there and wait up to ten minutes. If it still shows as offline here, or no longer exists, remove it here too. At worst it then needs a new invite.

Waiting alone is not enough: an entry can be the old key of a computer that has a new one since, and then it stays offline for good. Ten minutes, because AgentMind asks a computer that it never met only that often (`SELDOM`). One that it has met shows up within seconds.

The ordinary "Join with an invite" shows the same two sentences and the same way out.

## How it works

### Finding

Each computer sends a small message to everyone on its own network: "I am here, my name is Ana's MacBook, call me at this address." The technique is mDNS, which printers use too. We use the crate `swarm-discovery` 0.6.6, on which the authors of iroh built theirs, `iroh-mdns-address-lookup`.

| Question | Answer | How sure |
|---|---|---|
| Is it in iroh 1.7.0? | No, a [separate crate](https://docs.iroh.computer/connecting/local-address-lookup). It accepts iroh 1.x and compiled with 1.7.0 | Proved |
| Licence | MIT or Apache-2.0. Below it: [swarm-discovery](https://crates.io/crates/swarm-discovery) 0.6.6 (Apache-2.0), acto, hickory-proto, critical-section (each MIT or Apache-2.0). These five are new for us, and `packaging/about.toml` accepts all their licences | Source |
| What does it send? | A question for the service about every 0.7 seconds, and answers with the key as the name of the entry, addresses, port, and a text field. In 8 seconds: 10 questions, 10 answers, 4,220 bytes. One answer had 381 bytes | Proved |
| Can our own data go in? | Yes, up to 245 bytes ([`UserData`](https://docs.rs/iroh/1.7.0/iroh/address_lookup/struct.UserData.html)). A name of 60 characters is at most 240, so it always fits | Proved |
| Can it be switched on and off while running? | Yes, if it is used on its own: build it, publish, and drop it to stop. Four rounds: found after 0.1 to 0.8 s, gone from the other list after 1.9 to 2.4 s, and no open port 5353 at the end | Proved |
| And as part of a running iroh endpoint? | It can be added, but iroh can only [remove all lookups at once](https://docs.rs/iroh/1.7.0/iroh/address_lookup/struct.AddressLookupServices.html), also those that a team needs. So we do not add it there | Source |
| Can one look without being seen? | No. With `advertise(false)` it still sent 10 questions with the service name in 8 seconds. **Looking is being seen** | Proved |
| Does it work beside the system's own mDNS? | On macOS yes: two separate programs found each other in 1.5 s | Proved |

Its limits:

- It sends only on the network that the system picks for such messages. With cable and Wi-Fi, or some VPNs, that can be the wrong one (source: the crate offers no choice of network).
- It says no goodbye. A row stays after the other person left: about 2 seconds with one or two computers (proved), and about one second for each entry with more, so 20 seconds with 20 (calculated from its source).
- It has no limit for what it keeps. A stranger with many made-up computers can fill memory: 500 of them already stay for almost nine minutes. So we count every name, also one that is no key. Above 500 we stop it, wait a second, start a new one, and say that the list is full.

**Alternatives**

| Option | Verdict |
|---|---|
| [`iroh-mdns-peer-lookup`](https://crates.io/crates/iroh-mdns-peer-lookup) 0.1.2, also named in iroh's documentation | No: its licence file says only "TBD" |
| [`mdns-sd`](https://github.com/keepsimple1/mdns-sd) 0.23.1, MIT or Apache-2.0, follows the standard more closely and says goodbye | The second choice, if the first fails on Windows or with several networks. It would replace one small function. It calls itself beta |
| Our own UDP messages | No: the same firewall questions, and more code to look after |

### The throwaway identity

After "Look for computers", AgentMind opens a second iroh endpoint. It has a fresh key that is never saved, no relay, no lookup server and no port mapping in the router. It understands one protocol, `agentmind/nearby/1`. It has the same transport limits as the team's endpoint, and its own limit of 8 unfinished connections. It closes when looking ends. What this gives:

- A stranger cannot recognize a computer again by its key, and learns no key that is used in a team.
- Strangers cannot use up the places that `MAX_STRANGERS` keeps for the team's connection.
- Nothing contacts a server on the internet until both people confirmed. A computer without a team keeps `Reach::Off` until then.
- The permanent key joins as it does today.

**One trap:** the address filter `possible` needs a list of relays, and `Team::relays()` opens the permanent endpoint to get it. Give `possible` an empty list here. A nearby computer needs no relay.

**What it does not promise:** the endpoint listens on a port of the computer, not only for this network. Behind a normal router nobody outside reaches it. A computer with a public address and no firewall can be called from the internet during these ten minutes, by somebody who finds the port. Such a call can only add a row "Wants to connect".

Proved: two such endpoints found each other, connected and computed the same digits. The first connection took 2.5 s, later ones about 0.01 s.

### The messages

Ana's computer calls Ben's. They use the existing `send` and `receive`, with the 4 KB limit `MAX_SHORT`, on one stream.

| Step | From | Message | Why |
|---|---|---|---|
| 1 | Ana | her name | It marks a row on Ben's screen, or adds one. **It never renames a row that is already there.** Then both wait for a person |
| | | **Ben's person presses Compare** | |
| 2 | Ben | **commitment**: a fingerprint of his random number | He can no longer change that number |
| 3 | Ana | her random number, 256 bits, and the size of her team | From here on, this counts as a comparison for her |
| 4 | Ben | his random number, and the size of his team | The same for him. Ana checks the number against step 2, and hangs up if it differs |
| | both | show six digits | made from both keys and both numbers |
| 5 | both | "confirmed", after the person pressed They match | |
| 6 | Ben | the text of an ordinary `Team::invite()` | only after both confirmed |
| 7 | Ana | runs the ordinary `Team::join()` | |

- **The commitment and both numbers are new for every connection.** Nothing is used twice.
- **The size of a team** is read when the comparison starts: by Ana just before step 3, by Ben just before step 4. Each also reads then how many computers it has removed. The size is this computer plus the others that count, so it leaves out the same computers as the rule on teams, see [Two different teams](#two-different-teams). A size over `MAX_COMPUTERS` (1,000) is refused, so it cannot carry six digits either. The size is only for the sentence on the screen. What decides is the check in `admit`.
- **Waiting for a person needs its own time limit.** `receive` gives up after 60 seconds (`MESSAGE_WAIT`), but a person gets 2 minutes. So Ana's wait for step 2 and both waits for step 5 use a limit `PERSON_WAIT` of 2 minutes: `receive` gets the time as a parameter, and today's callers pass `MESSAGE_WAIT`. The 2 minutes for step 5 begin when the digits appear.
- **When something ends, a number says why, never a text**: differs, cancelled, busy, too long, not joined. They are close codes, like `REFUSED` and `USED` today. Each computer has its own sentences for them.

```rust
/// Caller first, so that both sides get the same.
fn digits(caller: &EndpointId, called: &EndpointId, n1: &[u8; 32], n2: &[u8; 32]) -> String {
    let hash = Sha256::new().chain_update(b"agentmind/nearby/1 digits")
        .chain_update(caller).chain_update(called).chain_update(n1).chain_update(n2).finalize();
    format!("{:06}", u64::from_be_bytes(hash[..8].try_into().unwrap()) % 1_000_000)
}
```

All parts have a fixed length, so nothing can shift between them. The commitment is SHA-256 over another label, Ben's key, Ana's key and Ben's number. The crate `sha2` 0.11 is already in our lock file, because iroh needs it (proved).

If both press Connect on each other at the same moment, the call from the smaller key counts, the other is dropped, and Connect counts as Compare. This rule is only for two that called each other. A stranger cannot use it to push a call aside.

### The end belongs to the engine

- **Ben's screen speaks from what his own computer knows.** After sending the invite, it asks `Team::invited(invite)`. `Used` means that Ana's computer has joined. Only this, or `Member` below, shows "Connected". A late "differs" from the other side changes nothing then.
- **Ben waits 90 seconds.** `join` tries three times with up to 23 seconds each, and pauses in between, which makes 73.
- **However the attempt ends, Ben cancels the invite**, also after "already in one team", where `join` does not use it up. The answer of `cancel` is the last word: `Used` or `Member` shows "Connected", even if the other one joined at the last moment.
- **Once the invite was sent or received, closing the card stops nothing.** The engine finishes `join` on one side, and the waiting and cancelling on the other. Before that point, leaving the card cancels.
- **A computer of the same team does not use up an invite**, so `Used` never comes, for example when two that lost each other meet again. So there is a new answer, `Member`:
  - `admit` notes it in the invite only if the member's secret is the one of this invite. Today the path for known members does not look at the secret at all. A member with a wrong secret still gets in, as today, but nothing is noted.
  - `cancel` looks for `Used` and `Member` first and deletes afterwards, both under one lock. Today it deletes an unused invite first, and the note would be gone.
  - `invited` answers `Member` only while the invite is still valid. An invite that ran out, or that a removal ended, stays `Ended`, so the ordinary page cannot show a dead invite as open. There, `Member` means the same as `Waiting`, and after Cancel the same as `Ended`.
  - A member can bring a removal along, which ends the invite at once. Ben's side then reads `Ended`, cancels, and still learns `Member` from `cancel`.

### Two different teams

`join` unites teams today, without a word. The rule goes into the ordinary `join`, so it holds for both ways and stands in one place.

**Who counts.** One small function in `src/team.rs` counts the computers in the list. Both sides use it, and so does the team size on the comparing screen. Two kinds do not count:

- **Those that refused this computer** (`refused_by`, as today).
- **Those that this computer never met, and that answered "has not heard of this computer".** They count again as soon as the two meet. This needs a mark of its own, apart from `refused_by`, because the command line shows that one as "no longer knows this computer". It is set where that answer arrives, and cleared where `note_refusal` is cleared today.

The second kind is common: whoever teams up with a removed computer gets its old team on the list. Example: Bob and Ana are in Ben's team. Ben removes Ana. Amy joins Ana, and now lists Ben and Bob too, without having met them. Without this mark, Amy's team of 2 would be shown as a team of 4, and Bob would keep her out of Ben's team for ever.

A computer that was never met and has not answered yet does count. It may be a real teammate that is off.

**The computer that joins** puts a number into `Knock`:

- 0, if it has **met** the computer that invites (`synced_at` is not empty) **and was not refused by it**. Then both are in one team.
- Otherwise the count, without the computer that invites.

Being in the list alone is not enough, for two reasons. Ana's list still shows Ben after his team removed her. And Amy's list shows Ben, whom she never met. With a 0, either one would connect her present team with Ben's.

**The computer that invites** checks in `admit`, in this order, if it does not know the caller:

1. Is the secret one of its invites? If not: `REFUSED`, as today.
2. Is that invite still valid? If not: used, ran out or refused, as today.
3. Was this key removed? Then `REMOVED`, as today.
4. Is the number above 0, and is its own count above 0 too? Then the new code for two teams.
5. Only now is the invite marked as used.

The new code must not come before steps 1 and 2. Otherwise a stranger without an invite could find out that this computer has a team.

**When the answer is `REMOVED`**, Ana may hear of the removal for the first time. She has sent a 0, because she has met Ben and knew of no refusal. So before anything else `join` notes the refusal (`note_refusal`, if Ben is in her list) and counts again:

- **The count is 0:** she makes a new key and knocks again, as today. The number in this second knock is the new one.
- **The count is above 0:** `join` stops with the sentence from the table and **keeps the old key**. A new key can cost her the present team, because Amy knows only the old one.

**Today's `join` has this fault.** It makes the new key at the first `REMOVED`. Often Amy comes back by herself: Ana tells both sides about each other, and they connect if Amy already lists somebody of Ben's team. That is also how two teams are united today. Amy is lost in two cases:

- The second knock fails, after the key was changed.
- Nobody in the other team is on Amy's list. Example: Ana and Ben removed each other, Dan joined Ben later, and Dan invites Ana.

This is fixed together with this feature. If the feature moves behind the first release, the part in `join` and `admit` is built on its own.

With this rule, the two need not tell each other their permanent keys before the invite. The ordinary connection proves the key anyway, which is better than a message that names it. Two of one team are recognized if the computer that invites knows the other one, or if the one that joins has met it.

**What the rule is not.** It protects against accidents. A changed AgentMind can send 0 and gets in, as anybody with a valid invite does today. The digits and the invite are the protection against strangers.

**Honest cases that are refused, perhaps for a long time:**

| Case | What helps |
|---|---|
| Two of one team know each other only through a third computer, and that one is off | Turn it on. If it no longer exists, remove it on the computer that joins |
| A removed computer comes back, but an old teammate has been off since, so its refusal was not heard. The same if it comes back through a member that is not in its list | Turn the old teammate on |
| The list holds a computer that was never met and is off | Turn it on. Once it answers that it has not heard of this computer, it no longer counts |
| An entry is an old key. Example: Ana removed Amy and joined Ben with a new key while Amy was off. Amy's list keeps the old Ana, offline for good | Remove the entry. The new Ana is not affected |
| The computer in the entry is lost | Remove the entry |

[The way out](#6-when-it-does-not-work) covers all five. The worst that can happen: somebody removes a computer that is in the other team and could not be reached. Then it is out there too, and needs a new invite.

## Safety

### What the digits are for

iroh proves that the other end holds a certain key. It cannot say *whose* key that is. An attacker can copy the name "Ben's PC" and answer with its own key, or stand in the middle and speak to both. Comparing digits closes exactly this gap, and nothing else is missing.

**Why a commitment.** Without it, an attacker sees the other random number first and then tries its own numbers until the digits fit. In the trial this took 0.7 seconds on one processor core (proved). With the commitment, the attacker must fix its number before it knows the other one. So it has one guess in a million for each attempt.

- Bluetooth uses the same steps, and its specification gives an attacker in the middle a chance of 0.000001 each time: [numeric comparison, 7.2.1](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/Core-54/out/en/br-edr-controller/security-specification.html).
- ZRTP, for phone calls, says the commitment "constrains the attacker to only one guess": [RFC 6189, 4.4.1.1](https://www.rfc-editor.org/rfc/rfc6189.html#section-4.4.1.1).
- KDE Connect made its code from the keys alone. In 2025 that became [CVE-2025-32898](https://kde.org/info/security/advisory-20250418-3.txt): an attacker could search for a key that gives the same code.

### Who confirms where

**Both, each on their own computer.** An attacker in the middle has two separate conversations. If Ana looks carefully and refuses while Ben presses They match without looking, the attacker still gets into Ben's team. That is why a refusal says what to do on the other computer. In the same room, one person can do both.

**The weak point is a person who presses without looking.** Then a stranger gets the whole history. In a [study with 30 people](https://ora.ox.ac.uk/objects/uuid:ea14d34a-d232-4c8b-98ab-abbf0d7a5d36/files/m71c9fe88484cb13172cc0fad4f1a82d3) (table 4.2), nobody accepted wrong digits, but with codes of letters and digits the failures added up to 13.3%. So use digits only. The same study warns that comparing does not force anybody to look. Its table 4.4 also speaks against "choose the right number out of a few": 10% failed.

Typing the digits, as AirDrop, HomeKit and Magic Wormhole do, does force it. It needs one more cryptographic part, a password-authenticated key exchange, and more work from the person. I recommend comparing now.

### Names

An attacker can talk to Ana first, learn the digits on her screen, and then call Ben with the name "Ana's MacBook 482 913". Ben would see the right number in the wrong place. So:

- **The comparing screen shows no name.** This is the real protection.
- **Everywhere else on this card**, a name with four or more digits shows each as "#", so "Ana's MacBook 482 913" becomes "Ana's MacBook ### ###". Rust's `char::is_numeric` finds the digits of every script (proved for Arabic, Indian, wide, circled and mathematical ones). "Ana's MacBook Pro 16" stays. A default name of Windows such as "DESKTOP-4F7K21A" becomes "DESKTOP-#F#K##A", which is ugly but can still be recognized.
- The own name goes through the same step before it is announced and before it is shown, so the page tells the truth about what others see.
- Quotation marks are removed, because the page puts names in quotation marks. `clean_name` removes invisible and direction-changing characters and cuts at 60, as today. A tricky name went through the trial, so the crate does not clean it (proved).

Digits written as words get through. They cannot reach the comparing screen.

### What counts as an attempt

One guess has a chance of one in a million. What matters is who decides how many there are.

- If a stranger who hangs up early did not count, guessing would be free. At 0.01 s for each connection, ten minutes give 60,000 guesses, which is a chance of about 6%.
- If every call counted, a stranger could end the looking with three calls.

So **each guess needs a click of the person at this computer**, on Connect or Compare. As a second barrier, looking ends after three comparisons. A comparison counts from the moment this computer sent its random number, however it ends. Only one that both confirmed does not count, so that a person can connect four computers in a row.

### Attacks

| A stranger on the same network | What stops it |
|---|---|
| copies a name | the digits differ |
| calls with another name than the one in the list | the row keeps its first name |
| stands in the middle | the digits differ, except once in a million comparisons |
| guesses again and again | each guess needs a click here, and three end the looking |
| writes the digits into a name or a team size | no name on the comparing screen, digits hidden elsewhere, no team size over 1,000 |
| sends a false reason or a false "joined" | codes instead of texts, and "Connected" only from this computer's own state |
| fills the list | 20 rows. Above 500 entries the lookup starts again. The invite still works |
| calls again and again | 8 calls can wait, one for each key. Further ones hear "busy". A call changes only a row |
| announces the address of somebody else | an address is called only after a click, and passes the existing filter `possible` |
| sends large or broken messages | the 4 KB limit and the time limits. The connection ends |

A stranger can always prevent finding, for example by filling the list or the waiting calls. That costs time but gives away nothing, and the invite is still there.

### What a stranger can learn during the ten minutes

- AgentMind is used here, and somebody is connecting computers now.
- The name of the computer. On Windows and Linux our first name is "account on computer", so it contains the account name. The page shows it before the click.
- The addresses of the computer, perhaps including one from a VPN.
- How many computers the team has, or that there is none, but only after the person here pressed Connect or Compare for that stranger.

Not: names of teammates, projects, sessions, or the permanent key. The standard's [privacy study, RFC 8882](https://www.rfc-editor.org/rfc/rfc8882.html), names the same dangers: the name, the kind of service, and following a device. The throwaway key helps only against the last one.

### Limits

| Limit | Value |
|---|---|
| Visible | 10 minutes after the click, or until Stop or the card is gone. A comparison that has begun may finish |
| Rows | 20 |
| Entries in the lookup | 500, then it starts again |
| Waiting calls | 8, one for each key |
| Unfinished connections | 8 |
| Comparisons at a time | 1 |
| Comparisons without a match | 3, then Look for computers again |
| Messages that wait for no person: steps 1, 3 and 4 | 10 seconds, `HELLO_WAIT` |
| Waiting for a person: steps 2 and 5 | 2 minutes for Compare, 2 minutes for They match: `PERSON_WAIT`, because `receive` ends after 60 seconds |
| The invite, step 6 | 60 seconds, `MESSAGE_WAIT`: Ben's computer first opens its permanent connection |
| Waiting for the join, on the side that invites | 90 seconds |
| Invite inside | works once, 10 minutes, as today |

## Who joins which team

| Case | Result |
|---|---|
| Both alone | a new team of two |
| One in a team | the other joins that team |
| Both in one team, connected | nothing changes, and a sentence says so |
| Both in one team, but they lost each other | they find each other again |
| One was removed from the team before, and has no other team | it comes back as a new computer with a new key, as today |
| One was removed before, and has another team now | refused. It keeps its key and its present team |
| Each one removed the other, and neither has a team now | both come back with a new key |
| In different teams | refused, and nothing is shared |

It makes no difference who presses Connect, with one exception: if this computer once removed the other one, Connect must be pressed on the other one. `join` says so.

After joining, each side takes over the members **and the removals** of the other. So a computer that somebody removed stays out, even if it was a member until now. The comparing screen warns on the computer that brings removals along, and the page names those that dropped out.

The other side reports the size of its team, so the number can be wrong until the digits match. That is fine: whoever confirms has compared.

## What each system does

**macOS 15 and later** (source: [Apple TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy))

- macOS asks the person once, when an app first uses the local network. Sending anything there needs this permission, also the answer to a computer that calls. Without it, neither finding nor being called works.
- There is no general way to ask whether it was allowed. So the page can only give a hint.
- Programs started from Terminal or over SSH are allowed automatically, with everything they start. Their test says nothing about the packaged app.
- macOS recognizes the app by its signature and recommends one from Apple. Ours is still "ad hoc", so it may ask again after an update (assumed).
- `NSLocalNetworkUsageDescription` exists already. New text: "AgentMind finds and connects to the other computers of your team on this network."
- `NSBonjourServices` is for apps that use Apple's Bonjour functions. The crate sends the messages itself, so it should not be needed (assumed; check it once in the packaged app). The special multicast right is not needed on macOS.

**Windows** (source: [Windows Firewall rules](https://learn.microsoft.com/en-us/windows/security/operating-system-security/network-security/windows-firewall/rules))

- The firewall blocks incoming traffic that no rule allows, and asks the person the first time.
- If the person is not an administrator, it creates blocking rules, whatever they choose.
- Our installer runs without an administrator, so it cannot add a rule itself.
- A blocked computer sees nobody but is still seen, because it announces itself after its own question. A call to it gets no answer. Pressing Connect does not help there, but an invite can.
- LocalSend tells its users to set the network to ["private"](https://github.com/localsend/localsend#troubleshooting).
- Never tried on a real Windows computer. That is the first thing to test.

**Linux**

| Firewall | Finding | Being called |
|---|---|---|
| none | works | works |
| ufw, when switched on | allowed by its [standard rules](https://git.launchpad.net/ufw/tree/conf/before.rules) | blocked, so press Connect on this one |
| firewalld, zone "public" | [no mDNS](https://github.com/firewalld/firewalld/blob/main/config/zones/public.xml) | blocked |
| firewalld, zone "home" | [allowed](https://github.com/firewalld/firewalld/blob/main/config/zones/home.xml) | blocked |
| Fedora Workstation | works: [ports from 1025 up are open](https://fedoramagazine.org/control-the-firewall-at-the-command-line/) | works |

"Blocked" in the last column is assumed from how these firewalls treat ports they do not name. Avahi, the system's own mDNS on Linux, [shares port 5353](https://github.com/avahi/avahi/blob/master/avahi-core/socket.c) in its code, and so does our crate. Avahi's manual advises against two such programs at once, and its option `disallow-other-stacks=yes` would lock us out. Then the page says that this computer cannot look for others (assumed: the crate reports an error when it gets no port).

**Networks where it cannot work:** guest Wi-Fi that keeps devices apart, two separate networks such as office cable and office Wi-Fi, and VPNs that block the local network. LocalSend's [help table](https://github.com/localsend/localsend#troubleshooting) lists the same causes. Nothing can be detected there, so after 15 seconds the page explains and points to the invite.

## What others do

| Product | How it is found | What the person does | What makes it safe | When finding fails |
|---|---|---|---|---|
| [AirDrop](https://support.apple.com/guide/security/airdrop-security-sec2261183f4/web) | Bluetooth, then direct Wi-Fi | chooses a person. Strangers [type a code](https://support.apple.com/en-us/119857) since iOS 26.2 | Apple Account and contacts. "Everyone" ends after 10 minutes | no general fallback found |
| [LocalSend](https://github.com/localsend/protocol) | UDP to a group | accepts, optional PIN | encrypted, but names are not checked | tries every address, or the address is typed |
| [KDE Connect](https://github.com/KDE/kdeconnect-meta/blob/master/protocol.md) | UDP to all, and mDNS | requests, compares, accepts | keys are remembered. An 8-character code, with a time in it since the CVE above | not looked up |
| [Syncthing](https://docs.syncthing.net/specs/localdisco-v4.html) | UDP every 30 to 60 s | [adds the other's long ID on both](https://docs.syncthing.net/intro/getting-started.html) | the ID is a fingerprint of the key | the ID can be entered by hand |
| [Bluetooth](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/Core-54/out/en/br-edr-controller/security-specification.html) | radio | compares six digits on both | commitment, then random numbers | not applicable |
| [HomeKit](https://support.apple.com/guide/security/communication-security-sec3a881ccb1/web) | local network or Bluetooth | types eight digits from the device | password-authenticated key exchange | not looked up |
| [Matter](https://developers.home.google.com/matter/primer/commissioning) | Bluetooth, Wi-Fi or mDNS | scans or types a code | the same idea, and it undoes a half-finished setup | not looked up |
| [Universal Control](https://support.apple.com/en-us/102459) | nearby devices | nothing: same Apple Account | the account | not looked up |
| [Magic Wormhole](https://magic-wormhole.readthedocs.io/en/latest/welcome.html) | a public server | says and types a short code | password-authenticated key exchange, one guess in 65,536 | cannot work without the server |
| [Tailscale](https://tailscale.com/blog/how-tailscale-works) | its server hands out the keys | signs in; an admin [can approve](https://tailscale.com/docs/features/access-control/device-management/device-approval) | account and admin | relays |
| [Codex](https://learn.chatgpt.com/docs/remote-connections) | its own service, or hosts from the SSH settings | scans a QR code per device; same account | account and pairing, or SSH | SSH |
| [Claude Code Remote Control](https://code.claude.com/docs/en/remote-control) | its own service | opens a link or QR code; same account | account | it reconnects by itself |
| [Cursor My Machines](https://cursor.com/docs/cloud-agent/my-machines) | its own service; the machine calls out | starts a worker | account | not applicable |
| [VS Code Tunnels](https://code.visualstudio.com/docs/remote/tunnels) | its own service | signs in on both | same GitHub or Microsoft account, SSH inside | VS Code's SSH route |

**What we take from it**

- None of the four coding tools finds computers on the local network in the pages I read. They all have accounts and a server instead, which we do not want.
- Being visible for ten minutes is Apple's answer, and it fits.
- KDE Connect says to clean names and show them in quotation marks. We go further, because digits in a name are dangerous too.
- KDE Connect also had to fix an attack that [used up a computer from the local network](https://kde.org/info/security/advisory-20201002-1.txt). So limits belong in the first version.
- Every product with local finding needs a second way.

## Computers that are far apart

**The invite can become shorter, but that does not make it easier.** One like ours has about 440 characters (calculated from a made-up example). With only the key and a shorter secret it would have about 64, because iroh can look up the rest. Copying and pasting is the same work, and such an invite no longer works without internet. Leave it.

What iroh's [public lookup](https://docs.iroh.computer/concepts/address-lookup) gives and costs:

- A computer publishes its key and its relay. Everyone who knows the key can look them up.
- By default it does **not** publish the computer's own addresses (source: `PkarrPublisher` in iroh 1.7.0).
- The company behind iroh sees the address that asks, and its relays see [who connects to whom, when and how much](https://docs.iroh.computer/concepts/security-privacy), but not the content.
- We pay this price today already, as soon as a computer has a team or makes an invite.

| Idea | Verdict |
|---|---|
| A link that opens the app | Not now. It needs registration on three systems, many chat programs do not make such links clickable (assumed), and any website could offer one. It would need its own "Join this team?" screen |
| QR code | No. Computers rarely scan. It becomes useful with the phone app |
| **A code of about 16 characters that can be read aloud** | The best next step. Both sides make the same throwaway key from the code, find each other through iroh's lookup, and then use the messages of this design without comparing. It needs no server of ours. Not tried. The length matters, because a six-digit code could be guessed |

## Own computers over SSH

`ssh host agentmind join <invite>` is a good extra way for a computer without a screen, and it needs no comparing, because SSH already knows the host. It is not good enough for a button yet:

- `join` keeps running like the app and ends with the SSH connection. Afterwards `agentmind run` must be started there.
- It refuses to start while AgentMind already runs there.
- The invite is on the command line, so other users of that host can see it, and it may stay in the shell's history. `join` should read it from its input instead.

Verdict: describe it in the documentation, and make `join` read its input when somebody asks for this. Codex does more, because it [reads the SSH settings](https://learn.chatgpt.com/docs/remote-connections) and starts its program through SSH.

## What changes where

| File | Change |
|---|---|
| `crates/sync/Cargo.toml` | `swarm-discovery = "0.6.6"`, `sha2 = "0.11"` |
| `crates/sync/src/nearby.rs`, new | everything under "How it works": look, the list, connect, compare, answer, stop. It uses `send`, `receive`, `clean_name`, `possible`, `name`, `peers`, `invite`, `invited`, `join` and `cancel` |
| `crates/sync/src/lib.rs` | `mod nearby`; the transport limits as one function for both endpoints; the new code, and `agentmind/join/6` |
| `crates/sync/src/invites.rs` | the number in `Knock`, the order in `admit`; in `join`, note a refusal and count again before a new key; `Invited::Member`, also in `cancel`; the sentences of `join` |
| `crates/sync/src/contact.rs` | `keep_in_touch` sets the new mark, `follow` clears it; the time limit of `receive` as a parameter |
| `crates/sync/src/exchange.rs` | `learn` keeps the names of those that dropped out |
| `src/team.rs` | make `MAX_COMPUTERS` public; the mark for "never met, and has not heard of this computer"; the count of computers without the two kinds that do not count |
| `crates/engine/src/team.rs`, `app.rs` | pass it on: `look_nearby()` returns a handle with `now()`, `connect(id)`, `compare(id)` and `answer(yes)`. Dropping it stops looking. The last part of an attempt runs in the engine |
| `crates/desktop/src/settings.rs` | the sentences and the table of who joins whom, without window code |
| `crates/desktop/src/ui/settings/computers.rs` | the new first part of the card. It keeps the handle while looking, and reads it with the existing one-second tick. The two places that read `Invited` learn `Member` |
| `packaging/macos/Info.plist` | the new text |
| `packaging/THIRD-PARTY-LICENSES.html` | made again with `licenses.sh` |
| `docs/` and `GLOSSARY.md` | 0004: finding, the throwaway key, no uniting of teams and who counts, removals that come along. `architecture.md`: the network rule. `product.md`: the status |

The states: Off → Looking → Calling or Called → Comparing → Confirmed here → Connecting → Connected. Each can end in Failed with a sentence.

Use a service name of our own, `agentmind`. With the default name, the list would show every program that uses iroh this way. When the address of the computer changes, build the lookup again: that also joins the new network.

The network rule becomes: "Without a team nothing contacts a server. After Look for computers, a second endpoint is open for at most ten minutes."

## Tests

With made-up names, on this computer only, and without mDNS except in the last one.

**The digits**

1. Two computers compare, both confirm, and are in one team. Both show the same digits.
2. Somebody in the middle, with two connections of its own: the digits differ.
3. A number that does not fit the commitment ends the attempt before any digits are shown.
4. The digits for fixed keys and numbers never change, keep their leading zeros, and change when caller and called are swapped.
5. Digits of several scripts in a name are hidden, and quotation marks are gone. A team size over 1,000 ends the attempt. The state for the comparing screen contains no text from the other side.

**Attempts and limits**

6. Without Compare, no commitment leaves, however often somebody calls, and nothing is counted.
7. A caller hangs up after each step. It counts from the moment the own number was sent, and not before. After three, looking ends. A confirmed match does not count.
8. The ninth waiting call and a second call with the same key hear "busy". The 21st row is not listed. Above 500 entries the lookup starts again.
9. Both press Connect at once: one comparison, not two. A third caller cannot push the call aside.

**Joining**

10. Only one confirms: no invite leaves, and nobody joins. The same for either side.
11. A computer without a team has `Reach::Off` until both confirmed.
12. "Differs" sent after the join: the inviting side still says "Connected".
13. The card is closed during the join, on either side: both end up in the team, or the invite is cancelled.
14. A join that fails, and one that says "already in one team", leave no open invite.
15. Two different teams are refused, nearby and with an ordinary invite. The invite can still be used.
16. Bob and Ana are in Ben's team, Ben removes Ana, and Amy joins Ana. Amy now lists Ben and Bob without having met them.
    - Ana is refused with Ben's invite, **once when she already knows of the removal, and once when she does not**. Each time she keeps her key, she and Amy still sync, and Ben's team does not hear of Amy.
    - Once Ben and Bob have answered Amy, her team has the size 2, not 4. The command line does not say that they "no longer know" her. If Bob meets her after all, he counts again.
    - Amy is refused with Ben's invite while Ana is with her, although Ben is in her list. The same before Ben has answered her.
    - Ana leaves: she removes Amy and joins Ben. Then Amy can join Ben's team too, and Bob stays in it.
17. Ana without Amy comes back with a new key, also when she did not know of the removal.
18. Ben has no team when he starts looking. He connects Cy, then Dan. Dan reads "a team of 2", and Ben's screen says that Dan joins his team. A removal made while looking is also in the next sentence.
19. The order in `admit`, for a caller that says it has a team: a wrong secret gets `REFUSED`, a used and an old invite get their own codes, a removed key gets `REMOVED`, and only a valid invite gets the code for two teams. The invite is still unused after it.
20. `Member`: only with the secret of this invite; still there after `cancel`; not shown for an invite that ran out or that a removal ended.
21. A team of two that lost each other finds each other again, also when only one still knows the other.
22. One team out of two, in the way described in decision 2: everybody ends up in the team, and nobody who joined drops out. One computer of the old team was off while the others moved, and joins last: its list still holds their old keys.
23. A newcomer that once removed a member: that member is out, and is named.
24. The sentence for each case of who has a team.

**Waiting and names**

25. A person who answers after more than 60 seconds is still in time, and after 2 minutes is not. The test uses short limits in the same proportion.
26. A call with another name does not rename a row that is already in the list.

The existing test `many_join_at_once_through_different_members_without_servers` lets small teams grow together, which is refused now. It must let new computers join members of one team instead. `a_removal_reaches_a_computer_that_was_offline` lets one computer join through two members right after each other. The second one may not have heard of it yet, so the test must wait for that.

**Marked `ignore`**

27. A real lookup is found, dropped and gone. Build servers often lack such a network.

By hand before a release: the packaged Mac app with the permission allowed and refused, a real Windows computer as administrator and as normal user, Linux with ufw, and a guest network.

## Left out

- Uniting two teams, and a button to leave a team.
- Being visible all the time, or recognizing teammates on the network.
- Finding a computer that runs without a window (`agentmind run`). Nobody could compare digits there. Use an invite.
- Typing an address by hand. The invite does that job.
- Choosing the network, detecting the cause of a failure, and changing firewall settings.
- Typing digits instead of comparing them, the 16-character code, links and QR codes.

## Decisions for the owner

**1. When does a computer become visible?**

- **Recommended: after the button "Look for computers".** It costs one more click on each computer. In return nobody is visible by accident, the page says before the click which name others will see, and the permission question of macOS or Windows comes when it makes sense.
- Alternative: as soon as the card is shown. Without a team, opening Settings > Computers would then be enough to be seen by everybody on the network.

**2. May two existing teams become one?**

- **Recommended: not in the first version, and the ordinary invite refuses it too.** A rule for nearby computers alone protects nothing, because the invite text stands right below it. It cannot be undone: to separate the teams again, each computer must be removed, and a removal is permanent for its key.
- What the refusal in the ordinary `join` costs us: one number in `Knock`, one code, two sentences with a way out, two tests to change, and a new protocol number. Both computers then need the new version, which hurts nobody before the first release.
- What it costs people who do want one team: they move the smaller team, one computer after the other. It is easiest with all of them on.
  1. The first computer removes all others of its team, and joins the other team.
  2. Each next one removes only the computers of the old team that have not joined yet, and then joins. **It must never remove one that has already joined.** Removals travel along and always win, so that one would be out again.
  3. One that was off meanwhile still lists the others with their old keys. These entries stay offline and can be removed. The first computer kept its key, so it must be on, and must not be removed.

  Everyone except the first gets a new key, so some sessions appear twice. There is no button for leaving a team. This way comes from reading the code. Test 22 must prove it.
- What it costs people who are in one team already: sometimes they are refused until another computer is on, or until an old entry is removed. The cases stand under [Two different teams](#two-different-teams).
- Alternative: a warning only. It is weaker in the ordinary join, because only the computer that joins can show it. The other person made the invite earlier and is asked nothing.
- Alternative: allow it nearby. Then the comparing screen says on both sides: "Your team of 3 and the other team of 4 become one team. Everyone will see everything. A computer that one of the teams removed is then out of both. They can only be separated by removing computers one by one." The page names those that dropped out afterwards.

## What is not proved

- Anything on Windows or Linux, and the permission question in the packaged Mac app.
- Finding between two real computers. The trial used two endpoints and two programs on one Mac.
- Handing the invite over the checked connection. Both halves work on their own, but I did not join them.
- The rules for attempts, names, and teams. They come from reading the code and from a second reader, not from a trial. This includes the way to make one team out of two, and the new mark. That two teams are united today, and that Amy came back by herself, was seen in a run by the reviewer. The two cases in which she is lost come from reading.
- That finding starts by itself after the person allows it on the Mac. It should, because the question goes out again every 0.7 seconds.
