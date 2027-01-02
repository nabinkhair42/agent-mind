# Settings

[The rules](../design.md) hold here too. Eight pages in three groups: General, Keyboard shortcuts and Usage; Devices and Providers; Import, Archived sessions and Diagnostics. The sidebar changes to their list, and Escape goes back.

A page is one calm column of panels. A row says what it is, its state, and has one control. A line below the name stands only where a person would do something wrong without it, such as what costs credit. **Nothing in Settings deletes data, except Remove under Import, which asks first. Show only what AgentMind really knows, and no page for something that does not work yet.**

**A line of text stands only where a person would do something wrong without it**: something is sent, costs credit, gives somebody access or cannot be taken back. It stands where that happens, mostly in the question that asks. What works says nothing, and a fault says what is wrong and what to do. What is needed seldom is behind "..." or in a tooltip.

## Devices

The most important page: people connect, name and remove their computers here.

- One blue button connects another device. It first offers to look on this network, and below that the invite. The name that others will see stands there before the click. **Beside the code and beside the invite one line says what connecting means:** the person chooses what it gets once it is connected, and in that it can do everything ([decision 0045](../adr/0045-one-kind-of-connected-device.md), [decision 0055](../adr/0055-share-only-chosen-projects.md)).
- **A found device has its name in quotes, because nothing has proved it.** After Connect the other one shows six digits, and they are typed here. Nothing that the other side wrote stands beside the code ([decision 0004](../adr/0004-direct-team-sync.md)).
- Remove asks first. Disconnect does not, because Reconnect undoes it.
- **Each row says what that device gets of this one:** "Gets everything", "Gets 2 projects" or "Gets nothing yet", and while it gets nothing a grey "Choose" stands beside its state. Its menu has "Shared projects", which opens the question below with the present choice. A device that gets nothing yet of the other computer says "Shares nothing with you yet" there, and only then: the other side never learns that a list exists while something is on it. An older AgentMind does not say it, and then nothing stands there.

### What do you share with Ben's PC?

- **It comes by itself once for each new device**, however it connected: six digits, an invite, or let in by another device of the team. Also over other pages, but never over another dialog and not before the question about the import. Two new devices come one after the other. Each computer asks its own person. Devices that were connected before 0.9.2 get everything and are not asked.
- "It is connected. It sees nothing until you choose." Then "Only these projects", with the projects of this computer's sessions below it, nothing checked, the newest used first and quietly how many sessions each has, as far as the window has read them. From 10 projects on a field searches them. Below that "Everything on this Mac" (PC, device), "For your own second computer".
- One line below: share with people you trust, because agents that they run here can read this whole computer, and what was sent stays there.
- **The blue button says what it does**, "Share 2 projects", "Share everything", and is dimmed while nothing is chosen. Nothing is shared before it. "Share nothing" and Escape close it, and the device gets nothing and is not asked again. It comes by itself, so the keyboard stays where it was: Tab goes to the choices, space checks one, and Enter presses the button that has the keyboard.
- **From the menu** it opens with the present choice, and Cancel and Escape change nothing. While the device gets something, a red "Share nothing" takes it all away. When the new choice takes projects away, a line says that what the device got of them stays there.
- A project that is new on this computer is private for a device with a list, and nothing asks about it.
- A device with an older AgentMind says so in its row. When nothing is found, the note names what is known to be in the way.

## Providers and accounts

- One panel for each agent that is installed or was used here: its version, its logins, and only when something is wrong what it needs with the next step. It opens with what was known the last time and asks again behind it.
- **Beside the version stands the newest one, when it is newer:** "0.146.1, 0.180.0 is there". Else only the version. [Where it comes from](../providers/README.md#updates).
- **"Update" stands beside it where AgentMind knows the command** ([which](../providers/README.md#updates)), and "Check for update" where nothing says the newest version; that one ends with "Up to date" or "Updated to …". A click runs it in the background, one at a time, and the row says "Updating", "Updated to 0.180.0", quietly "It ran, and 2.1.300 is what it gives this device." when npm names a later one that this way of installing does not give yet (then the same update is not offered again until npm names a later one), or in red and one sentence why not; each with "Show what it said". That line goes when the version changed, when npm names a later one, or when the page opens anew; a failure stays until the next click or until the version changed. While sessions of the agent work, the button is dimmed and the row says "After 2 sessions are done", and the window for updates follows the sessions. Where each version has a folder of its own (Claude Code, Codex's standalone installer, Cursor) nothing waits on a Mac or Linux: the running program stays as it is, and new sessions get the new version. Where only a terminal can do it, the command stands there to copy; where AgentMind does not know how, there is no button and the tooltip of the version says why. The window for updates lists the same providers with the same state and click, those whose click does something or that are on their way, and its button in the sidebar stands for them too: AgentMind asks for them in the background once the question about the import was answered, then every six hours.
- The plus in the header of a panel is "Add account" ([decision 0029](../adr/0029-several-accounts.md)), for Claude Code, Codex, Copilot and Grok Build. It asks for nothing and opens the provider's own sign-in in a small terminal. For the others it is dimmed, and its tooltip says why there is one account and what works instead.
- "Remove the add-on" is behind "..." in the header of Claude Code. "Add it" stands on the panel while it is missing.
- **An account is called what its login is called**, and nobody can rename it. Where there is room stand the name and the address, and in one line the name, or the address when two accounts have one name. While nobody has answered it says "Looking", then "Not signed in" or that the provider does not say who. [What each provider says](../providers/README.md#whose-login-it-is).
- With one account only its card, New task and the menu of the prompt box say whose it is. With two or more, the name stands on cards, titles and Usage.
- OpenCode has a line for each service that it is signed in to, because they all work at the same time.
- **"Continue with Ana Lee" asks first**, because it sends "Continue" at once. The question also says when personal instructions do not go along. The tray offers the account with the most left, and never one that has nothing. When all are used up, it says which has credit again sooner.

## Usage

- First what is left of each subscription: blue, amber from 75 %, red from 90 %. Numbers older than 15 minutes say so. A window that ended says "Began anew, not known yet", because nobody knows what was used since.
- Under "All devices" the cards of every device, each with its account and, with more than one device, its device. One login on two devices is one card with both names. Every agent that can start a task on a device has a card, and one that tells no limits says "Does not say what is left".
- Then the tokens by time, type, agent and model, or what they would cost at API prices. With the costs one line says that these are API prices, and another how many tokens have no known price.
- "Past 24h" begins exactly 24 hours ago, so its first bar is only part of an hour. Another device tells its sums by the hour, so its edge is rougher.
- The totals are the sum of the types beside them, in the same words as "By type": Input, Cache read, Cache write, Output, and "Not split" for costs that an agent wrote as one sum.
- Choosing an agent chooses all of its accounts. Tokens of another device that named no account, from before 0.9.0, say "account not known".
- A session counts once in the total, also when it went on with another account.
- The numbers of a device that is offline say how old they are: "Mac: as of 3 h ago".
- Agents that write down no tokens are named at the end when the person has sessions of them, and never shown as zero.

## The other pages

- **General:** looks, accent, the [status bar](sidebar.md#status-bar), notifications, "Number on the app icon", whether the agent hears what Run printed, what Enter does while the agent works, what goes on by itself, how many sessions that one session started may work at once: 4 at first, up to 12, and "Put finished and gone sessions away", on at first, which puts finished tasks and sessions whose folder is gone into the archive ([how](../between-sessions.md#a-finished-task-goes-away-by-itself)). Both are kept in the graph too, because the engine reads them without a window. "Number on the app icon", on at first, puts the number of sessions that need the person and of finished ones that they have not looked at (the unread marks of the sidebar) on the icon, each session once, as the sidebar counts them: the archive and a device that is away count for nothing. It is gone at 0 and "99+" over 99. On a Mac it is the Dock's badge, on Windows a red dot on the taskbar button, "9+" over 9 because more cannot be read at 16 pixels, and nothing while the window is only in the tray. On Linux only docks that take Unity's launcher entries show it, such as those of Ubuntu and KDE, and the switch says so. It goes when AgentMind ends, and the next start takes away one that a crash left. The row AgentMind says the state of the updates, and its buttons open [the window for updates](#the-window-for-updates). AgentMind looks by itself every hour and there is no switch for that.
- **Keyboard shortcuts:** a click on the keys records new ones, and Backspace leaves none. Keys that another feature has, that a text box needs or that belong to the system are refused. Send now has three usual keys and shows the first. Once the person chose one, or none, the others stop too. Where Enter sends into the running turn, its row is called "Put into the queue".
- **Import:** what came from each agent, which files could not be read and why, and where the data is. Each agent has a switch: on reads it at once, as "Import again" does; off reads nothing new of it, keeps what was imported, and the row says so. It asks nothing, because nothing is lost ([decision 0049](../adr/0049-ask-before-the-import.md)).
  - **A quiet red Remove** stands in the row of each agent that has imported sessions, also with its switch on. It asks "Remove the sessions of Claude Code from AgentMind?", says that they go here and from connected devices, that the agent keeps its files and that switching it on imports them again, and counts what stays because it was begun in AgentMind or works now. The button: "Remove 87 sessions". When nothing can go, a plain line says why instead. It switches the agent off and takes what Delete takes, but the reader may bring them back once it is on. The dialog waits with the ring in its button.
- **Archived sessions:** the latest first, with Unarchive. A quiet toast opens it when sessions whose folder is gone went there by themselves.
- **Diagnostics:** what AgentMind did for each session, the problems first. It holds no words of a conversation, a command or a file. "Copy report" leaves out titles, folders and names.

## The question before the import

- **Before anything is read,** one question over the board: "Import your sessions?", one line on what happens, and a row for each agent that is found here, with its mark, its name, quietly how many sessions from which folder, and a switch, all on. The button says what it does, "Import from 2 agents", and is dimmed with all off. "Not now" and Escape read none. Until the answer the board says "Nothing imported yet".
- **Who had a graph before** gets it once as "Keep importing your sessions?" with "Keep", and a quiet line that what was imported can be taken out under Settings > Import. Until then everything is read as before, and Escape answers nothing.
- Until the first answer the window starts no program of an agent, neither to look for it nor for its models, unless the person opens New task. "What is new" waits for the question and comes right after it, never over a waiting question of an agent.
- An agent that appears later is off, with a toast once: "Cursor is new on this computer", and "Import".

## The window for updates

- One window, from the button at the bottom of the sidebar, from "Check for updates" in both menus, and from General. It has the version that is out, the one that runs, the size, what is new, and one button for the next step: Update, the percent, Restart to update, or Try again. A new version is installed only at a restart that the person chooses. A toast says once that it is ready, and leads here.
- **Below it, "Providers"** lists each provider that has a newer version: its mark and name, "0.146.1, 0.180.0 is there", and Update at the right. Without a new AgentMind the window has only that list, under the title "Updates". Issue 144 fills the list; until then it is empty. The status bar's "Restart to update" is for AgentMind only.
- **It opens by itself once after an update**, with what came in the version that runs now. At the start also over the page that came back, while no field has words in it; later only over the board while no field has the keyboard. Never over a waiting question of an agent. Until then it waits. Never on a first installation: that is when there was no graph before the start.
- The words of the version that runs are in the program, and those of a newer one come with the signed list. Both are from `packaging/notes.md`. Links go only to `https`, and no picture is fetched.
- Without words it leads to the page of that version. On Linux it says how the package is updated.
