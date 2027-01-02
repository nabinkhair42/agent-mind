//! These words follow GLOSSARY.md.

mod events;
mod queue;
mod steps;
mod time;
mod usage;

pub use events::{about_event, title_of};
pub use queue::{
    AddOn, Notice, READS_IT, Step, about_blocked, at_work, away, before_next, blocked, brief, cannot_start,
    close_there, elsewhere, fixed, goes_at_once, goes_there, held, joins_now, lacks, may, mode_holds, model_holds,
    notice, plainly, refusal, sending, signed_out, starts_with, stays_in, still, stop_there, trust_there, trusting,
    waits, waits_on_work, wants,
};
pub use steps::{Many, bare, doing, looked, said, step};
pub use time::{ago, clock, ended, lasts, local, moment, thinking, time, time_short, took, worked};
pub use usage::{as_of, left, left_in, money, money_short, no_tokens, nothing_left, span, told, until, used};

use crate::app::{
    Login, Mode, OUT, Part, Plan, Tokens, Who, Whose, Window, always_checks, hide, is_less, no_answer, shown_path,
    unsure,
};
use crate::board::Column;
use crate::graph::{Agent, Commit, Paused, Session, State, SubAgent, SubAgentState};
use crate::receiver::Receiver;
use crate::worktrees::Left;

/// The line below the sidebar while the first import fills it. The engine counts files, and a sub-agent has one too.
pub fn importing((done, all): (usize, usize)) -> String {
    format!("Importing your sessions: {done} of {all} files")
}

/// One line for all sessions whose folder is gone that went to the archive in one step.
pub fn gone_put_away(count: usize) -> String {
    match count {
        1 => "1 session whose folder is gone is in the archive now".into(),
        _ => format!("{count} sessions whose folder is gone are in the archive now"),
    }
}

/// None when nobody told this computer which agent it was.
pub fn agent(agent: Option<Agent>) -> Option<&'static str> {
    agent.map(Agent::title)
}

pub fn speaker(agent: Option<Agent>) -> &'static str {
    agent.map_or("Agent", crate::app::speaker)
}

pub const UNSAID: &str = "Does not say who is signed in";

/// Below an agent in a menu, where a longer line is cut off: whose login the next message uses.
pub fn whose(login: &Login) -> String {
    match login.whose {
        Whose::NotAsked | Whose::Said => login.full(),
        Whose::Nobody if login.who == Who::default() => format!("{OUT}, see Settings"),
        Whose::Nobody => format!("{OUT} · {}", login.full()),
        Whose::Unsaid => UNSAID.into(),
    }
}

/// An agent with its account, when it has several: "Claude Code · Ana Lee (ana@shop.test)".
pub fn with_account(name: &str, account: Option<&Login>) -> String {
    account.map_or(name.into(), |account| format!("{name} · {}", account.full()))
}

pub fn go_on_as(login: &Login) -> String {
    format!("Continue with {}", login.name)
}

/// Beside an account without credit, which can still be chosen.
pub fn full_until(until: &str) -> String {
    format!("Full until {}", clock(until, ""))
}

/// When another account can go on with a session that is out of credit, if that is sooner. `full` is as in `Other`.
pub fn free_sooner(session: &Session, other: &Login, full: &str, today: &str) -> Option<String> {
    let Some(Paused::Credit { until }) = &session.paused else { return None };
    let sooner = until.as_deref().is_none_or(|until| full < until);
    sooner.then(|| format!("{} has credit again at {}", other.name, clock(full, today)))
}

/// What the person has to know before another account goes on with a session.
/// `whole` is as `App::goes_whole` says.
pub fn other_account(name: &str, whole: bool) -> String {
    let how = if whole {
        format!("{name} gets the whole conversation")
    } else {
        format!("{name} gets a summary of this conversation and its last messages in a new session")
    };
    format!("{how}, and its organization may be able to read it.")
}

/// Behind `other_account`, when `App::moving` says so.
pub fn no_instructions(agent: Agent) -> String {
    format!("Your personal instructions from ~/.{} do not go along.", agent.name())
}

pub const IN_VSCODE: &str = "VS Code keeps a login of its own.";

/// Whose account a session has, or why nobody can say, and what else there is to know. `usual` is the login that its agent
/// has anyway. `several`: the agent has more of them. Both are of the device with the session.
pub fn account(session: &Session, usual: Option<&Login>, several: bool) -> (String, Option<String>) {
    if session.in_vscode {
        return (IN_VSCODE.into(), None);
    }
    let login = match &session.account {
        None if session.computer.is_some() && (several || usual.is_none()) => {
            return (format!("Account known only on {}", computer(session).unwrap_or_default()), None);
        }
        None if several => return ("Account removed from AgentMind".into(), None),
        own => own.as_ref().or(usual),
    };
    match login {
        Some(login) if login.whose == Whose::NotAsked => {
            let where_to = if session.computer.is_some() { " on that device" } else { "" };
            ("Account not looked up yet".into(), Some(format!("See Providers in Settings{where_to}.")))
        }
        login => (login.map_or(UNSAID.into(), whose), session.agent.and_then(one_account)),
    }
}

/// Why an agent has no second account here, and what works instead. `docs/providers/` has the source of each.
pub fn one_account(agent: Agent) -> Option<String> {
    let name = agent.title();
    Some(match agent {
        Agent::Claude | Agent::Codex | Agent::Copilot | Agent::Grok => return None,
        Agent::OpenCode => "One login of each service at a time. Switch it with /connect in OpenCode.".into(),
        Agent::Cursor | Agent::Antigravity | Agent::Kiro => {
            format!("{name} keeps one login for this device. Switch it in a terminal.")
        }
        Agent::Cline => "AgentMind only reads the sessions of Cline. Switch its account there.".into(),
    })
}

/// For the question before the mode is turned on.
pub fn without_checks(agent: Option<Agent>, here: bool) -> String {
    format!(
        "{} then changes files and runs commands on {} device without asking you. Nobody stops a mistake.",
        speaker(agent),
        if here { "this" } else { "that" }
    )
}

/// The last line of its modes, where it has none without checks. Else empty.
pub fn checks(agent: Option<Agent>) -> String {
    let who = agent.filter(|agent| always_checks(*agent));
    who.map_or(String::new(), |_| format!("{} has no mode without checks", speaker(agent)))
}

/// When `agent` gets a mode with fewer rights than `had`, because it has none like that.
pub fn fewer((from, had): (Option<Agent>, &Mode), agent: Agent, now: Option<&Mode>) -> Option<String> {
    if !is_less(from?, &had.id, agent, now.map(|mode| mode.id.as_str())) {
        return None;
    }
    let lacks = if had.is_unchecked() { "no mode without checks".into() } else { format!("no mode like {}", had.name) };
    let gets = now.map_or(String::new(), |now| format!(", so it gets {}", now.name));
    Some(format!("{} has {lacks}{gets}", speaker(Some(agent))))
}

pub fn effort(name: &str) -> String {
    let mut letters = name.chars();
    match name {
        "xhigh" => "Extra high".into(),
        _ => letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default(),
    }
}

/// The name of a model without its maker, which its agent stands for.
pub fn model(name: &str) -> &str {
    name.strip_prefix("Claude ").unwrap_or(name)
}

/// "Opus 5.5 · High". Without a model it is the agent, whose sign stands before it.
pub fn doer(session: &Session) -> String {
    let model = session.model.as_deref().filter(|name| !name.is_empty()).map(model).or(agent(session.agent));
    let parts = [model.map(String::from), session.effort.as_deref().map(effort)];
    parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// The model of the next message by its name, and its effort. An agent that chooses its model itself does not say before
/// its first answer which one that is.
pub fn receiver(next: &Receiver) -> Option<(String, Option<String>)> {
    let name = next.model.as_deref().map(model).or(agent(next.agent))?;
    let usual = next.new && next.model.is_none();
    let more = next.effort.as_deref().map(effort).filter(|effort| !effort.is_empty());
    Some((name.into(), more.or(usual.then(|| "Default model".into()))))
}

pub fn starts_fresh(next: Option<Agent>) -> String {
    format!("{} starts fresh. Its context window is still empty.", speaker(next))
}

/// None for this computer, which needs no mention.
pub fn computer(session: &Session) -> Option<&str> {
    session.computer.as_deref()
}

pub fn worktree(session: &Session) -> Option<String> {
    Some(match &session.worktree.as_ref()?.branch {
        Some(branch) => format!("Worktree on {branch}"),
        None => "Worktree without a branch".into(),
    })
}

pub const LEADS: &str = "Make this the control room";
pub const LEADS_NO_MORE: &str = "Take back the control room";

/// The program of `title` is none that AgentMind runs, so it cannot show that a command comes from there.
pub fn wants_to_lead(title: &str, student: &str) -> String {
    format!(
        "“{title}” is your control room, and wants to lead “{student}”. It runs in a program that AgentMind did not start, \
so AgentMind cannot tell whether this comes from there. Your yes counts until that program ends, or for an hour when AgentMind cannot see that."
    )
}

/// What an agent wants to begin, each with its name. What the agent decides itself is said too.
/// `account` is as `App::account_of` says.
pub fn plan(plan: &Plan, account: Option<&Login>) -> Vec<(&'static str, String)> {
    let itself = |value: &str| if value.is_empty() { "The provider decides".to_string() } else { hide(value) };
    let provider = agent(Agent::named(&plan.agent)).unwrap_or("Unknown").to_string();
    let effort = plan.choice.effort.as_ref().map_or(String::new(), |effort| format!(" · {effort}"));
    let folder = format!("{} · {}", project(&plan.project), shown_path(&plan.folder));
    let mut all = vec![("Provider", provider)];
    all.extend(account.map(|login| ("Account", login.full())));
    all.push(("Model", itself(&plan.model) + &effort));
    all.push(("Mode", itself(&plan.mode)));
    all.push(("Folder", folder));
    all.extend(plan.worktree.as_ref().map(|name| ("Worktree", hide(name))));
    all.push(("Device", hide(&plan.device)));
    all
}

/// The same in one line, without what the person knows anyway.
pub fn plan_short(plan: &Plan, account: Option<&Login>) -> String {
    let provider = agent(Agent::named(&plan.agent)).unwrap_or("Unknown").to_string();
    let away = (!plan.computer.is_empty()).then(|| hide(&plan.device));
    let all = [Some(provider), account.map(|login| login.name.clone()), Some(hide(&plan.model))];
    let all = all.into_iter().chain([Some(hide(&plan.mode)), Some(project(&plan.project).into()), away]).flatten();
    all.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

pub fn started_by(session: &Session) -> Option<String> {
    session.started_by.as_ref().map(|by| format!("Started by {}", hide(&by.title)))
}

pub fn control_room(session: &Session) -> Option<&'static str> {
    Some(match session.lead.as_ref()?.project {
        Some(_) => "Control room of its project",
        None => "Control room of all projects",
    })
}

pub const ABOUT_LEADS: &str = "It can read, ask and stop your other sessions, give them work, and change their model and mode, on all \
the connected devices. What a session asks you, it still asks you. \
You can take this back at any time.";

pub fn branch(name: &str) -> String {
    let short = ["refs/heads/", "refs/remotes/"].iter().find_map(|kind| name.strip_prefix(kind));
    if name == "HEAD" { "This commit".into() } else { shown_path(short.unwrap_or(name)) }
}

pub fn removing(left: &Left) -> String {
    let files = (left.files > 0).then(|| {
        let (are, they) = if left.files == 1 { ("is", "it") } else { ("are", "they") };
        format!("{} in it {are} not committed, and {they} will be lost. ", count(left.files, "file"))
    });
    let commits = (left.commits > 0).then(|| {
        let (are, they) = if left.commits == 1 { ("is", "It") } else { ("are", "They") };
        match &left.branch {
            Some(branch) => {
                format!("{} {are} on no other branch. {they} will stay on {branch}. ", count(left.commits, "commit"))
            }
            None => format!("{} {are} on no branch, and will be lost. ", count(left.commits, "commit")),
        }
    });
    let kept = (files.is_none() && commits.is_none())
        .then(|| "All work in it is committed and on another branch. ".to_string());
    format!(
        "{}This deletes its folder, with the files that git ignores. The session stays.",
        [files, commits, kept].into_iter().flatten().collect::<String>()
    )
}

pub fn earlier(session: &Session) -> String {
    match session.queued {
        _ if session.failed.as_deref().is_some_and(no_answer) => "No answer".into(),
        _ if session.failed.is_some() => "Not delivered".into(),
        0 => state(session).into(),
        queued => format!("{} waiting", number(queued)),
    }
}

/// `team` says that others have it too.
fn with_wishes(wishes: usize) -> String {
    match wishes {
        0 => String::new(),
        1 => " 1 wish on its list is lost.".into(),
        n => format!(" {} wishes on its list are lost.", number(n)),
    }
}

pub fn deleting(session: &Session, team: bool, wishes: usize) -> String {
    let from = match computer(session) {
        Some(name) => format!("It is on {name}, and goes from AgentMind there and on all connected devices."),
        None if team => "It goes from AgentMind, here and on all connected devices.".into(),
        None => "It goes from AgentMind.".into(),
    };
    let kept = match agent(session.agent) {
        Some(name) if session.earlier.is_empty() => format!("{name} keeps its own copy."),
        _ => "The providers keep their own copies.".into(),
    };
    let tree = if session.worktree.as_ref().is_some_and(|tree| tree.ours) { " Its worktree stays." } else { "" };
    format!("{from} {kept}{tree}{}", with_wishes(wishes))
}

/// `left` of them stay. `moved` of them stand there because the person moved them there. `there` names the other devices that
/// have some of them.
pub fn deleting_all(name: &str, left: usize, moved: usize, there: &[&str], team: bool, wishes: usize) -> String {
    let from =
        if team { "They go from AgentMind, here and on all connected devices." } else { "They go from AgentMind." };
    let stay = match left {
        0 => String::new(),
        1 => " 1 stays, because it works.".into(),
        n => format!(" {n} stay, because they work."),
    };
    let there = if there.is_empty() { String::new() } else { format!(", also those on {}", there.join(", ")) };
    let moved = match moved {
        0 => String::new(),
        1 => " 1 of them was moved here from another project.".into(),
        n => format!(" {n} of them were moved here from other projects."),
    };
    format!(
        "Every session listed under {}{there}.{moved} {from} The providers keep their own copies.{stay}{}",
        project(name),
        with_wishes(wishes)
    )
}

/// Before AgentMind ends a program that still does something.
pub fn letting_go(session: &Session) -> String {
    let name = speaker(session.agent);
    format!(
        "{name} still works. Its turn ends, and so does all that it runs in the background. The session stays, and you can open it somewhere else. What waits here stays until you continue it."
    )
}

pub fn facts(session: &Session) -> String {
    [agent(session.agent), computer(session)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// Why a session has no terminal here. None when it has one, which can be on another device.
pub fn no_terminal(session: &Session) -> Option<&'static str> {
    if session.computer.is_some() {
        return session.system.is_none().then_some("Its device has an older AgentMind");
    }
    session.folder.is_none().then_some("Its folder is not known")
}

pub fn project(name: &str) -> &str {
    let name = name.strip_prefix("local/").unwrap_or(name);
    match name.split_once('/') {
        Some((host, rest)) if host.contains('.') && !rest.is_empty() => rest,
        _ => name,
    }
}

pub fn matches(query: &str) -> impl Fn(&Session) -> bool + use<> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
    move |s| {
        let text = format!("{} {}", s.title, s.project).to_lowercase();
        words.iter().all(|w| text.contains(w))
    }
}

fn program(session: &Session) -> &'static str {
    agent(session.agent).unwrap_or("its agent")
}

/// Where one finds an open session of it.
fn place(session: &Session) -> &'static str {
    if session.in_vscode { "VS Code" } else { program(session) }
}

/// Where a question that AgentMind cannot answer is answered.
pub fn answer_there(session: &Session) -> String {
    format!("Answer it in {}{}.", place(session), there(session))
}

/// " on Ben's Mac". Empty for this computer.
fn there(session: &Session) -> String {
    computer(session).map_or(String::new(), |name| format!(" on {name}"))
}

/// Nobody knows the agent of some sessions of a teammate.
fn who(session: &Session) -> &'static str {
    session.agent.map_or("the agent", |agent| speaker(Some(agent)))
}

fn folder(session: &Session) -> Option<String> {
    session.folder.as_ref()?.file_name().map(|name| shown_path(&name.to_string_lossy()))
}

pub fn needs(session: &Session) -> Option<&str> {
    match &session.needs_you {
        Some(what) if !what.trim().is_empty() => Some(what),
        Some(_) => Some("It needs you before it can continue."),
        None => session.failed.as_deref().map(|why| {
            if no_answer(why) {
                "The last message got no answer."
            } else if unsure(why) {
                "Your last follow-up may not have arrived."
            } else {
                "Your last follow-up was not delivered."
            }
        }),
    }
}

/// Agents report one of a few sentences. One that nobody expected is shown as it is.
pub fn asks(session: &Session) -> Option<&str> {
    let Some(what) = &session.needs_you else {
        return session.failed.as_deref().map(|why| match why {
            _ if no_answer(why) => "Took a message and never answered",
            _ if unsure(why) => "Follow-up may not have arrived",
            _ => "Follow-up not delivered",
        });
    };
    Some(expected(what).unwrap_or(what))
}

/// For a place that others can see, such as a locked screen: never words that nobody expected, or what it wants to do.
pub fn asks_openly(what: &str) -> &'static str {
    match expected(what) {
        Some(words) if !words.starts_with(WANTS) => words,
        None if !what.starts_with(WANTS) => "Waits for you",
        _ => "Needs your permission",
    }
}

const WANTS: &str = "Wants to ";

fn expected(what: &str) -> Option<&'static str> {
    Some(match what {
        "It needs your permission to continue." => "Needs your permission",
        "It asked you a question." => "Asks a question",
        "It asks which account it goes on with." => "Asks about your account",
        "It needs your permission to leave the sandbox." => "Wants to leave the sandbox",
        "One of its helper agents needs your answer." => "A helper agent asks you",
        "It proposed a goal for you to approve." => "Proposes a goal",
        "A dialog is open and waits for your answer." => "Waits for your answer",
        "" | "It needs you before it can continue." => "Waits for you",
        _ => return None,
    })
}

pub const BROKE: &str = "Stopped with an error";

pub fn broke(session: &Session) -> bool {
    session.state == State::Failed && session.failed.is_none()
}

pub fn out_of_credit(session: &Session, today: &str) -> Option<String> {
    match session.paused.as_ref()? {
        Paused::Credit { until: Some(at) } if session.resumes => Some(format!("Continues at {}", clock(at, today))),
        Paused::Credit { until: Some(at) } => Some(format!("Out of credit until {}", clock(at, today))),
        Paused::Credit { until: None } => Some("Out of credit".into()),
        _ => None,
    }
}

/// Whether it asks something is the second part. None when there is nothing to say, so that the card has no empty line.
pub fn gist(session: &Session) -> Option<(&str, bool)> {
    let line = session.latest.line.trim();
    asks(session).map(|asks| (asks, true)).or((!line.is_empty()).then_some((line, false)))
}

pub fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    parts[parts.len().saturating_sub(2)..].join("/")
}

/// "1,204".
pub fn number(n: usize) -> String {
    let digits = n.to_string();
    digits
        .char_indices()
        .flat_map(|(ix, c)| [(ix > 0 && (digits.len() - ix).is_multiple_of(3)).then_some(','), Some(c)])
        .flatten()
        .collect()
}

/// At most five characters: "950", "1.23k", "84.2k", "1.64B".
pub fn tokens(n: i64) -> String {
    let (n, mut unit) = (n.max(0) as f64, 0);
    if n < 1000. {
        return n.to_string();
    }
    // Three digits, so 999,999 is one million and not 1000k.
    let mut part = n;
    while part >= 999.5 && unit < 3 {
        (part, unit) = (part / 1e3, unit + 1);
    }
    let places = if part < 9.995 { 2 } else { usize::from(part < 99.95) };
    let text = format!("{part:.places$}");
    let text = if places > 0 { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    format!("{text}{}", ["", "k", "M", "B"][unit])
}

pub fn all_tokens(n: i64) -> String {
    count(n.max(0) as usize, "token")
}

/// "55.6%", and "<0.1%" for what would round to nothing.
pub fn share(part: i64, all: i64) -> String {
    let share = part as f64 * 100. / all.max(1) as f64;
    if part > 0 && share < 0.05 { "<0.1%".into() } else { format!("{share:.1}%") }
}

pub fn token_kinds(tokens: &Tokens) -> Vec<(&'static str, i64)> {
    let kinds = [
        ("New input", tokens.fresh),
        ("Input read from the cache", tokens.cached),
        ("Input written to the cache", tokens.written),
        ("Output", tokens.output),
        ("Thinking, part of the output", tokens.reasoning),
    ];
    kinds.into_iter().filter(|(_, n)| *n > 0).collect()
}

pub fn part(part: Part) -> &'static str {
    match part {
        Part::Files => "Files",
        Part::Rules => "Rules",
        Part::Tools => "Other tools",
        Part::Thinking => "Thinking",
        Part::Skills => "Skills",
        Part::Shell => "Shell",
        Part::Messages => "Messages",
        Part::Notices => "Notices",
        Part::System => "System and tools",
    }
}

/// How full a context window is, in percent. None when its size is not known.
pub fn full(window: &Window) -> Option<i64> {
    window.size.filter(|size| *size > 0).map(|size| (window.used * 100 / size).min(100))
}

pub fn window(window: &Window) -> String {
    let used = tokens(window.used);
    match (full(window), window.size) {
        (Some(full), Some(size)) => format!("Context window: {full}% · {used} of {}", tokens(size)),
        _ => format!("Context window: {used} tokens"),
    }
}

/// When the transcript cannot say how the context divides up.
pub fn context_summary(usage: &crate::app::Usage) -> Option<String> {
    let total = usage.total.total();
    let sum = (total > 0).then(|| format!("This session: {}", all_tokens(total)));
    let lines = usage.window.as_ref().map(window).into_iter().chain(sum).collect::<Vec<_>>();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// "1 file", "1,204 files".
pub fn count(n: usize, thing: &str) -> String {
    format!("{} {thing}{}", number(n), if n == 1 { "" } else { "s" })
}

/// "2 agents working".
pub fn agents_working(session: &Session) -> Option<String> {
    (session.agents_working > 0).then(|| format!("{} working", count(session.agents_working, "agent")))
}

pub fn meanwhile(session: &Session) -> Option<String> {
    let agents = agents_working(session).filter(|_| !session.works());
    let all: Vec<_> = agents.into_iter().chain(behind(session)).collect();
    (!all.is_empty()).then(|| all.join(" · "))
}

pub fn behind(session: &Session) -> Option<String> {
    match &*session.behind {
        _ if session.works() || session.is_closed() => None,
        [] => None,
        [one] => Some(format!("In the background: {one}")),
        all => Some(format!("{} in the background", count(all.len(), "command"))),
    }
}

pub fn agent_state(state: SubAgentState) -> &'static str {
    match state {
        SubAgentState::Working => "Working",
        SubAgentState::Finished => "Finished",
        SubAgentState::Unknown => "Unfinished",
    }
}

/// "Explore · 3 files · 1 commit". `short` leaves out all but the files.
pub fn agent_facts(agent: &SubAgent, short: bool) -> String {
    let some = |n: usize, thing| (n > 0).then(|| count(n, thing));
    let role = Some(agent.role.clone()).filter(|role| !role.is_empty() && !short);
    [role, some(agent.files, "file"), some(agent.commits, "commit").filter(|_| !short)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// For how long it has worked or did, or else when it was last heard.
pub fn agent_time(agent: &SubAgent, today: &str, now: i64) -> String {
    match agent.state {
        SubAgentState::Working => ago(agent.started, now),
        SubAgentState::Finished if agent.started > 0 && agent.at >= agent.started => lasts(agent.at - agent.started),
        _ => clock(&agent.last_on, today),
    }
}

/// The name is as a search has it: "1a2b3c4 Add the coupon".
pub fn commit_of(commits: &[Commit], name: &str) -> Option<usize> {
    let id = name.split(' ').next().filter(|id| !id.is_empty())?;
    commits.iter().position(|commit| commit.hash.starts_with(id))
}

pub fn state(session: &Session) -> &str {
    match Column::of(session) {
        // What it wants to do can be long, and has its place on the card and above the prompt box.
        Column::NeedsYou => asks(session).map_or(Column::NeedsYou.name(), |asks| {
            if asks.starts_with(WANTS) { "Needs your permission" } else { asks }
        }),
        Column::Working if session.state == State::Starting => "Starting",
        Column::Working if session.state == State::Stopping => "Stopping",
        _ if broke(session) => BROKE,
        // Nobody knows whether it is still open there.
        Column::Finished if session.state == State::Elsewhere && session.blocked.is_none() => "Offline",
        Column::Finished if session.state == State::Looking => "Looking for it",
        Column::Ready | Column::Finished if session.state == State::Unknown => match session.agent {
            Some(Agent::Claude) => "Claude does not answer",
            Some(Agent::Codex) => "Codex does not answer",
            Some(Agent::OpenCode) => "OpenCode does not answer",
            Some(Agent::Copilot) => "Copilot does not answer",
            Some(Agent::Antigravity) => "Antigravity does not answer",
            Some(Agent::Kiro) => "Kiro does not answer",
            Some(Agent::Cursor) => "Cursor does not answer",
            Some(Agent::Grok) => "Grok Build does not answer",
            Some(Agent::Cline) => "Cline does not answer",
            None => "Its agent does not answer",
        },
        column => column.name(),
    }
}

#[cfg(test)]
mod tests;
