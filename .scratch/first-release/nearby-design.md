# Connecting computers that are near each other

Research and design, 24 December 2026. The code was read at commit 7d085ee. Nothing is built yet: see [issue 30](issues/30-connect-nearby.md).

How sure each statement is:

- **Proved**: I ran it in a small trial on one Mac, with made-up names. The trial is not kept.
- **Source**: the linked page or source code says it.
- **Assumed**: my judgement, not tested.

## Recommendation

Build it, almost as proposed. Two people open the same card in Settings, see each other's computer by name, press Connect, compare six digits, and press "They match" on both computers. The existing invite then travels by itself over that checked connection, and the existing join runs. So `invite` and `join` stay as they are, and the text to copy disappears for computers in the same room.

I changed four things in the proposal:

1. **Both computers confirm, not one.** Each "They match" protects only the computer on which it is pressed.
2. **A computer is visible for ten minutes, while the "Connect a computer" card is shown.** Someone in a team who only opens the page to rename a computer is not visible.
3. **A throwaway identity does the finding.** Strangers never see the permanent key of a computer, and the team's own connection is not involved.
4. **The person is told what will be shared before they confirm**, in one sentence that differs with who has a team.

Computers far apart keep the invite text. It also helps whenever finding fails, and finding will fail on some networks.

## The screens

It all happens in the card "Connect a computer". Without a team the card is always on the page. With a team it opens with the button "Connect a computer", as today. "Ana's MacBook" and "Ben's PC" are examples. Ana presses Connect.

### 1. Looking

> **Computers on this network**
> On the other computer, open Settings > Computers. If it is in a team, choose "Connect a computer" there.
> ◌ Looking
>
> **Invite another computer** (as today)
> **Join with an invite** (as today)
>
> *Below the card:* Until you leave this page, everyone on this network can see the name "Ana's MacBook". Computers in a team share all their sessions, directly and encrypted. What was shared cannot be taken back.

After 15 seconds without a result, the line under the title changes to:

> No computer found yet. Both must be on the same network and show this card. Guest networks and VPNs often keep computers apart. An invite works there too.

One more sentence follows, only for the system this computer has:

| System | Sentence |
|---|---|
| macOS | Also check that AgentMind is on in System Settings > Privacy & Security > Local Network. |
| Windows | Also check that this network is set to Private, and that Windows Firewall allows AgentMind. |
| Linux | Also check that your firewall lets in UDP port 5353. |

The page cannot know which of these is the cause, so it must not claim one.

### 2. Found

> **Computers on this network**
> 💻 Ben's PC [Connect]

A quiet note stands under the name if a computer in the team has the same one: "Your team already has a computer with this name." Two strangers with the same name are two rows. The digits tell them apart.

### 3. Comparing, on both screens

After Ana's click her row says "Calling Ben's PC" with Cancel. Then this replaces the list on both screens:

| | Ana's MacBook, where Connect was pressed | Ben's PC |
|---|---|---|
| Title | Connect to "Ben's PC"? | "Ana's MacBook" wants to connect |
| Digits, large | **482 913** | **482 913** |
| Text | Look at the other computer. Does it show the same number? | the same |
| What happens | one sentence, see the next table | one sentence, from this side |
| Buttons | They match · They don't match | the same |

Neither button has the focus, so Enter does not confirm. The digits stand in two groups of three. A screen reader hears them one by one.

The sentence about what happens:

| This computer | The other one | Sentence |
|---|---|---|
| No team | No team | Both computers will share all their sessions. |
| No team | Team of 4 | This computer joins a team of 4. All of them will see its sessions, and it will see theirs. |
| Team of 3 | No team | "Ben's PC" joins your team of 3. It will see all your team's sessions, and your team will see its sessions. |
| Team of 3 | Team of 4 | Your team of 3 and the other team of 4 become one team. Everyone will see everything. They can only be separated by removing computers one by one. |

Each one ends with "What was shared cannot be taken back."

### 4. After "They match"

> Confirmed here. Now press "They match" on "Ben's PC" too. [Cancel]

When both have confirmed: "Connecting". Then, on both: "Connected to Ben's PC." The computer appears in the team list, as it does today.

### 5. When it does not work

| What happened | Words |
|---|---|
| They don't match, on this computer | Nothing was shared from this computer. Press "They don't match" on the other computer too. Someone on this network may be posing as it. |
| They don't match, on the other one | "Ben's PC" says that the numbers differ. Nothing was shared from this computer. |
| No answer after Connect | "Ben's PC" does not answer. Its firewall may be in the way. Press Connect on that computer instead, or use an invite. |
| It compares with somebody else | "Ben's PC" is connecting to another computer. Try again in a moment. |
| The other one cancelled or left | "Ben's PC" stopped connecting. Nothing was shared. |
| Two minutes without both answers | This took too long. Press Connect again. |
| Three attempts ended without a match | AgentMind stopped looking, because three attempts failed. [Look again] |
| Ten minutes are over | AgentMind stopped looking. [Look again] |
| Different versions | the sentence `join` has today: update AgentMind on both computers |
| Already in one team | the sentence `join` has today: Ben's PC is already in your team |
| The port or the network cannot be used | This computer cannot look for others. Use an invite. *and the reason* |
| The join itself fails | The computers did not connect. *and the reason from* `join` |

"Press Connect on that computer instead" is real help. Many firewalls let a program call out but let nobody call in, so the other direction often works.

One existing error of `join` must fit both ways: "Make the invite on this computer instead" becomes "Make the invite on this computer instead, or press Connect on the other one."

## How it works

### Finding

Each computer sends a small message to everyone on its own network: "I am here, my name is Ana's MacBook, call me at this address." The technique is mDNS, which printers use too. We use the crate `iroh-mdns-address-lookup` 0.6.1, made by the authors of iroh.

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
- It says no goodbye, so a row stays for two to three seconds after the other person left (proved).
- It keeps what it hears without a limit of its own. We show 20 rows at most, and it all goes away with the page (source).

**Alternatives**

| Option | Verdict |
|---|---|
| [`iroh-mdns-peer-lookup`](https://crates.io/crates/iroh-mdns-peer-lookup) 0.1.2, also named in iroh's documentation | No: its licence file says only "TBD" |
| [`mdns-sd`](https://github.com/keepsimple1/mdns-sd) 0.23.1, MIT or Apache-2.0, follows the standard more closely and says goodbye | The second choice, if the first fails on Windows or with several networks. It would replace one small function. It calls itself beta |
| Our own UDP messages | No: the same firewall questions, and more code to look after |

### The throwaway identity

While the card is shown, AgentMind opens a second iroh endpoint. It has a fresh key that is never saved, no relay, no lookup server and no port mapping in the router. It understands one protocol, `agentmind/nearby/1`. It closes with the card. What this gives:

- A stranger cannot recognize a computer again by its key, and learns no key that is used in a team.
- Strangers cannot use up the places that `MAX_STRANGERS` keeps for the team's connection.
- Until both people confirm, nothing is sent to the internet. The rule "without a team there is no network" becomes "without a team nothing is open, except to this network while the card is shown".
- `invite` and `join` run unchanged on the permanent key.

Proved: two such endpoints found each other, connected and computed the same digits. The first connection took 2.5 s, later ones about 0.01 s.

### The messages

Ana's computer calls Ben's. They use the existing `send` and `receive`, with the 4 KB limit `MAX_SHORT`.

| Step | From | Message | Why |
|---|---|---|---|
| 1 | Ana | name, number of computers in her team | for Ben's screen |
| 2 | Ben | name, number of computers, **commitment**: a fingerprint of Ben's random number | Ben can no longer change his number |
| 3 | Ana | her random number, 256 bits | |
| 4 | Ben | his random number | Ana checks it against step 2, and hangs up if it differs |
| | both | show six digits | made from both keys and both numbers |
| 5 | both | "confirmed", when the person pressed They match | |
| 6 | Ben | the text of an ordinary `Team::invite()` | only after both confirmed |
| 7 | Ana | runs the ordinary `Team::join()`, then sends the result | Ben's screen can say it too |

If step 7 fails or never comes, Ben's computer calls `Team::cancel(invite)`.

```rust
/// Caller first, so that both sides get the same.
fn digits(caller: &EndpointId, called: &EndpointId, n1: &[u8; 32], n2: &[u8; 32]) -> String {
    let hash = Sha256::new().chain_update(b"agentmind/nearby/1 digits")
        .chain_update(caller).chain_update(called).chain_update(n1).chain_update(n2).finalize();
    format!("{:06}", u64::from_be_bytes(hash[..8].try_into().unwrap()) % 1_000_000)
}
```

All parts have a fixed length, so nothing can shift between them. The commitment is SHA-256 over another label, Ben's key, Ana's key and Ben's number. The crate `sha2` 0.11 is already in our lock file, because iroh needs it (proved).

If both press Connect at the same moment, the call from the smaller key counts and the other is dropped.

## Safety

### What the digits are for

iroh proves that the other end holds a certain key. It cannot say *whose* key that is. An attacker can copy the name "Ben's PC" and answer with its own key, or stand in the middle and speak to both. Comparing digits closes exactly this gap, and nothing else is missing.

**Why a commitment.** Without it, an attacker sees the other random number first and then tries its own numbers until the digits fit. In the trial this took 0.7 seconds on one processor core (proved). With the commitment, the attacker must fix its number before it knows the other one. So it has one guess in a million for each attempt.

- Bluetooth uses the same steps, and its specification gives an attacker in the middle a chance of 0.000001 each time: [numeric comparison, 7.2.1](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/Core-54/out/en/br-edr-controller/security-specification.html).
- ZRTP, for phone calls, says the commitment "constrains the attacker to only one guess": [RFC 6189, 4.4.1.1](https://www.rfc-editor.org/rfc/rfc6189.html#section-4.4.1.1).
- KDE Connect made its code from the keys alone. In 2025 that became [CVE-2025-32898](https://kde.org/info/security/advisory-20250418-3.txt): an attacker could search for a key that gives the same code.

### Who confirms where

**Both, each on their own computer.** An attacker in the middle has two separate conversations. If Ana looks carefully and refuses while Ben presses They match without looking, the attacker still gets into Ben's team. So a refusal says to refuse on the other computer too. In the same room, one person can do both.

**The weak point is a person who presses without looking.** Then a stranger gets the whole history. In a [study with 30 people](https://ora.ox.ac.uk/objects/uuid:ea14d34a-d232-4c8b-98ab-abbf0d7a5d36/files/m71c9fe88484cb13172cc0fad4f1a82d3) (table 4.2), nobody accepted wrong digits, but with codes of letters and digits the failures added up to 13.3%. So use digits only. The same study warns that comparing does not force anybody to look. Its table 4.4 also speaks against "choose the right number out of a few": 10% failed.

Typing the digits, as AirDrop, HomeKit and Magic Wormhole do, does force it. It needs one more cryptographic part, a password-authenticated key exchange, and more work from the person. I recommend comparing now.

### Attacks

| A stranger on the same network | What stops it |
|---|---|
| copies a name | the digits differ |
| stands in the middle | the digits differ, except once in a million attempts |
| tries again and again | one comparison at a time. After three without a match, AgentMind stops until a person presses Look again |
| fills the list | 20 rows at most, and the invite still works |
| keeps calling, to annoy or to hold the place | the same stop after three. 10 seconds for the messages, two minutes for the people |
| puts tricks into a name | `clean_name` removes invisible and direction-changing characters and cuts at 60. The name is always plain text in quotation marks. A tricky name went through the trial, so the crate does not clean it (proved) |
| announces the address of somebody else | an address is called only after a click, and passes the existing filter `possible` |
| sends large or broken messages | the 4 KB limit and the time limits. The connection ends |

A stranger can always prevent finding. That costs time but gives away nothing, and the invite is still there.

### What a stranger can learn while the card is shown

- AgentMind is used here, and somebody is on this card now.
- The name of the computer. On Windows and Linux our first name is "account on computer", so it contains the account name.
- The addresses of the computer, perhaps including one from a VPN.
- Only by calling, which shows on the screen: how many computers the team has.

Not: names of teammates, projects, sessions, or the permanent key. The standard's [privacy study, RFC 8882](https://www.rfc-editor.org/rfc/rfc8882.html), names the same dangers: the name, the kind of service, and following a device. The throwaway key helps only against the last one.

### Limits

| Limit | Value |
|---|---|
| Visible | 10 minutes, or until the card is gone. The same as `INVITE_LIFE` |
| Rows | 20 |
| Comparisons at a time | 1 |
| Attempts without a match | 3, then Look again |
| First messages | 10 seconds, `HELLO_WAIT` |
| Both people's answers | 2 minutes |
| Invite inside | works once, 10 minutes, as today |

## Who joins which team

Joining always unites. After the first contact each side takes over the members **and the removals** of the other (source: `learn` in `crates/sync/src/lib.rs` and `update_team` in `src/team.rs`). So it makes no difference who presses Connect.

| Case | Result |
|---|---|
| Both alone | a new team of two |
| One in a team | the other joins that team |
| Both in one team already | nothing changes, and a sentence says so |
| In different teams | **one team, for good.** To separate them, each computer must be removed, and a removal is permanent for its key |

One surprise with two teams: if one of them once removed a computer that is still in the other, that computer is out everywhere. `join` does all this today too, but without a word. The sentence on the comparing screen says it before the click.

The other side reports the size of its team before the check, so the number can be wrong until the digits match. That is fine: whoever confirms has compared.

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

"Blocked" in the last column is assumed from how these firewalls treat ports they do not name. Avahi, the system's own mDNS on Linux, [shares port 5353](https://github.com/avahi/avahi/blob/master/avahi-core/socket.c) in its code, and so does our crate. Avahi's manual advises against two such programs at once, and its option `disallow-other-stacks=yes` would lock us out. Then the page says that this computer cannot look for others.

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
- KDE Connect says to clean names and show them in quotation marks.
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
| `crates/sync/Cargo.toml` | `iroh-mdns-address-lookup = "0.6.1"`, `sha2 = "0.11"` |
| `crates/sync/src/nearby.rs`, new | everything under "How it works": open, the list, connect, answer, stop. Dropping it stops it. It uses `send`, `receive`, `clean_name`, `possible`, `name`, `peers`, `invite`, `join` and `cancel` |
| `crates/sync/src/lib.rs` | `mod nearby`, and the one sentence in `join` |
| `crates/engine/src/team.rs`, `app.rs` | pass it on: `look_nearby()` returns a handle with `now()`, `connect(id)` and `answer(yes)` |
| `crates/desktop/src/settings.rs` | the sentences and the table of who joins whom, without window code |
| `crates/desktop/src/ui/settings/computers.rs` | the new first part of the card. It keeps the handle while the card is shown, and reads it with the existing one-second tick |
| `packaging/macos/Info.plist` | the new text |
| `packaging/THIRD-PARTY-LICENSES.html` | made again with `licenses.sh` |
| `docs/` and `GLOSSARY.md` | 0004: finding, the throwaway key, two teams. `architecture.md`: the network rule. `product.md`: the status |

The states: Looking → Calling → Comparing → Confirmed here → Connecting → Connected. Each can end in Failed with a sentence, or in Stopped with Look again.

Use a service name of our own, `agentmind`. With the default name, the list would show every program that uses iroh this way. When the address of the computer changes, build the lookup again: that also joins the new network.

## Tests

With made-up names, on this computer only, and without mDNS except in the last one:

1. Two computers compare, both confirm, and are in one team. Both show the same digits.
2. Only one confirms: no invite leaves, and nobody joins. The same for either side.
3. Somebody in the middle, with two connections of its own: the digits differ.
4. A number that does not fit the commitment ends the attempt before any digits are shown.
5. The digits for fixed keys and numbers never change, keep their leading zeros, and change when caller and called are swapped.
6. A second caller hears "busy". After three failures nobody can call.
7. Both press Connect at once: one comparison, not two.
8. A tricky name is cleaned, and the 21st computer is not listed.
9. A join that fails afterwards ends the invite.
10. The sentence for each of the four cases of who has a team.
11. By hand or marked `ignore`: a real lookup is found, dropped and gone. Build servers often lack such a network.

By hand before a release: the packaged Mac app with the permission allowed and refused, a real Windows computer as administrator and as normal user, Linux with ufw, and a guest network.

## Left out

- Being visible all the time, or recognizing teammates on the network.
- Finding a computer that runs without a window (`agentmind run`). Nobody could compare digits there. Use an invite.
- Typing an address by hand. The invite does that job.
- Choosing the network, detecting the cause of a failure, and changing firewall settings.
- Typing digits instead of comparing them, the 16-character code, links and QR codes.

## Decisions for the owner

1. **When does a computer become visible?** Recommended: as soon as the card is shown, for ten minutes. Without a team, opening Settings > Computers is then enough, and macOS or Windows may ask for permission at that moment. The alternative is a button "Look for computers" on both sides: one more click, but nobody is visible by accident.
2. **May two existing teams become one this way?** Recommended: yes, with the clear sentence, because an invite does it today too. The alternative is to refuse when both have a team.

## What is not proved

- Anything on Windows or Linux, and the permission question in the packaged Mac app.
- Finding between two real computers. The trial used two endpoints and two programs on one Mac.
- Handing the invite over the checked connection. Both halves work on their own, but I did not join them.
- That finding starts by itself after the person allows it on the Mac. It should, because the question goes out again every 0.7 seconds.
