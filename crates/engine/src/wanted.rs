//! Sessions that agents begin (ADR 0039). An agent asks for an approval, here its names are looked up, and then it starts: at once
//! for a control room or after an "Always" of the person, and else after their click. The same for the tasks that a session
//! suggests (ADR 0042).

use crate::agents::{Agents, Folders, PAUSE, wait};
use crate::app::{HERE, Reply, THIS_COMPUTER, folder, text};
use crate::error::Res;
use crate::graph::{self, Agent};
use crate::team::Others;
use crate::worktrees;
use agentmind::accounts::{Accounts, Login};
use agentmind::models::{Choice, Model};
use agentmind::modes::{self, offered, unchecked};
use agentmind::secrets::clean;
use agentmind::steps::transcript;
use agentmind::store::Store;
use agentmind::suggested::{How, Suggested, Told};
use agentmind_messaging::{self as messaging, Approval, Plan, RUNNING, Wanted, Wants};
use agentmind_sync::Answered;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

/// What the person chose last for a new task, as the window keeps it.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Last {
    computer: String,
    agent: String,
    folders: BTreeMap<String, (String, String)>,
    picked: BTreeMap<String, Picked>,
    modes: BTreeMap<String, String>,
    accounts: BTreeMap<String, String>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Picked {
    model: Option<Model>,
    effort: Option<String>,
}

/// All that a start needs. Cheap to copy, because each one runs on a thread of its own.
#[derive(Clone)]
pub(crate) struct Starts {
    pub folders: Folders,
    pub agents: Arc<Agents>,
    pub team: Arc<Others>,
}

/// Looks every few seconds for a session that an agent wants to begin.
pub(crate) fn look_for(starts: &Starts, woken: &Receiver<()>) -> Res<()> {
    let store = Store::open(&starts.folders.graph())?;
    messaging::starts_cut_off(&store)?;
    let mut seen = HashSet::new();
    loop {
        let all = messaging::approvals(&store)?;
        seen.retain(|id| all.iter().any(|approval| approval.id == *id));
        for approval in all {
            if approval.plan.is_some() || matches!(approval.what, Wants::Lead { .. }) || !seen.insert(approval.id) {
                continue;
            }
            // On a thread of its own, because an agent can take half a minute to start.
            let starts = starts.clone();
            std::thread::spawn(move || {
                if let Err(e) = starts.look(&approval) {
                    eprintln!("agentmind: a session that an agent wanted did not start: {e}");
                }
            });
        }
        if !wait(woken, PAUSE) {
            return Ok(());
        }
    }
}

/// An agent never hears an address, so it gets only the ids, and cannot find out one by asking for it.
fn named(all: &[Login], wanted: &str) -> Reply<Option<String>> {
    let id = |login: &Login| login.id.clone().unwrap_or("usual".into());
    let ids = all.iter().map(id).collect::<Vec<_>>().join(", ");
    if wanted.contains('@') {
        return Err(format!("Name the account, not its address, or one of these: {ids}. Nothing was started."));
    }
    let found: Vec<_> = all.iter().filter(|login| is(wanted, &[&login.who.name, &id(login)])).collect();
    match found[..] {
        [one] => Ok(one.id.clone()),
        [] => Err(format!("There is no such account. There is: {ids}. Nothing was started.")),
        _ => {
            let ids = found.into_iter().map(id).collect::<Vec<_>>().join(", ");
            Err(format!("Several accounts have that name. Name one of these: {ids}. Nothing was started."))
        }
    }
}

fn is(wanted: &str, names: &[&str]) -> bool {
    names.iter().any(|name| !name.is_empty() && name.eq_ignore_ascii_case(wanted.trim()))
}

impl Starts {
    fn store(&self) -> Reply<Store> {
        Store::open(&self.folders.graph()).map_err(text)
    }

    /// Looks at the approval that is new. Can take as long as a start.
    pub fn look(&self, approval: &Approval) -> Reply<()> {
        let Wants::Start(wanted) = &approval.what else { return Ok(()) };
        let store = self.store()?;
        let plan = match self.plan(&store, &approval.session, wanted) {
            Ok(plan) => plan,
            Err(why) => return messaging::answer_approval(&store, approval.id, &Err(why)).map_err(text),
        };
        if approval.known && self.needs_nobody(&store, &approval.session, &plan)? {
            return self.start(approval, &plan).map(drop);
        }
        messaging::plan_approval(&store, approval.id, &plan).map_err(text)
    }

    /// The names of the approval become ids, and what it leaves out is what the person chose last. The error is a sentence for
    /// the agent, and then the person is not asked.
    fn plan(&self, store: &Store, session: &str, wanted: &Wanted) -> Reply<Plan> {
        let last = std::fs::read(self.folders.data.join("new-task.json")).unwrap_or_default();
        let last: Last = serde_json::from_slice(&last).unwrap_or_default();
        let near = self.team.near();
        let there = match wanted.device.as_deref() {
            Some(name) if is(name, &["here", THIS_COMPUTER, &store.my_name().map_err(text)?.unwrap_or_default()]) => {
                None
            }
            Some(name) => {
                let near = near.iter().find(|near| is(name, &[&near.peer.name, &near.peer.id]));
                Some(near.ok_or("That is none of the connected devices. Nothing was started.")?)
            }
            // A project of this device is not on another one.
            None if wanted.folder.is_some() || wanted.project.is_some() || wanted.worktree.is_some() => None,
            None => near.iter().find(|near| near.link.online() && near.peer.id == last.computer),
        };
        if let Some(near) = there {
            if !near.link.online() {
                return Err(format!("{} is offline. Nothing was started.", near.peer.name));
            }
            if wanted.worktree.is_some() {
                return Err("A worktree is only possible on this device. Nothing was started.".into());
            }
        }

        let agent = match wanted.provider.as_deref() {
            Some(name) => {
                Agent::ALL.into_iter().find(|agent| is(name, &[agent.name(), agent.title()])).ok_or_else(|| {
                    let all: Vec<_> = Agent::ALL.iter().map(|agent| agent.name()).collect();
                    format!("There is no such provider. AgentMind knows: {}. Nothing was started.", all.join(", "))
                })?
            }
            None => Agent::named(&last.agent).unwrap_or(Agent::Claude),
        };
        if agent == Agent::Cline {
            return Err("AgentMind cannot start a task with Cline. Nothing was started.".into());
        }
        let account = match (there, &wanted.account) {
            (None, _) => self.account(agent, wanted, &last)?,
            (Some(_), None) => None,
            (Some(near), Some(name)) => {
                let all = near.live.accounts.iter().find(|(of, _)| of == agent.name());
                named(all.map(|(_, logins)| &**logins).unwrap_or_default(), name)?
            }
        };
        let (project, folder) = match there {
            Some(near) => {
                let key = last.folders.get(&near.peer.id);
                let mut all = near.live.projects.iter().zip(&near.live.folders);
                let found = match (&wanted.folder, &wanted.project) {
                    (Some(folder), _) => all.find(|(_, path)| path == &folder),
                    (_, Some(project)) => all.find(|(name, _)| of_project(name, project)),
                    _ => all.find(|(_, path)| key.is_some_and(|(_, last)| last == *path)),
                };
                let found = found.map(|(project, path)| (project.clone(), path.clone()));
                found.ok_or(
                    "No agent has worked in that folder on that device. Name another project. Nothing was started.",
                )?
            }
            None => folder_here(store, session, wanted, &last)?,
        };

        let mut picked = last.picked.get(agent.name()).cloned().unwrap_or_default();
        if wanted.provider.is_some() && wanted.model.is_none() && last.agent != agent.name() {
            picked.effort = picked.effort.filter(|_| picked.model.is_some());
        }
        let (model, model_name) = match wanted.model.as_deref() {
            Some(model) => self.model(agent, account.as_deref(), there.is_some(), model),
            None => picked.model.map_or((None, String::new()), |model| (Some(model.id), model.name)),
        };
        let effort = wanted.effort.clone().or(picked.effort.filter(|_| wanted.model.is_none()));
        let last_mode = last.modes.get(agent.name()).filter(|mode| !unchecked(mode)).cloned();
        let named = |wanted: &String| {
            let all = offered(agent);
            let mode = all.iter().find(|mode| is(wanted, &[&mode.id, &mode.name])).map(|mode| mode.id.clone());
            mode.unwrap_or_else(|| wanted.trim().into())
        };
        let choice = Choice { model, effort, mode: wanted.mode.as_ref().map(named).or(last_mode) };
        if agent != Agent::OpenCode {
            modes::check(agent, choice.mode.as_deref()).map_err(|_| {
                let all: Vec<_> = offered(agent).into_iter().map(|mode| mode.name).collect();
                format!("There is no such mode. {} has: {}. Nothing was started.", agent.title(), all.join(", "))
            })?;
        }
        choice.check()?;
        let mode = choice
            .mode
            .as_deref()
            .map_or(String::new(), |id| modes::known(agent, id).map_or(id.into(), |mode| mode.name));
        Ok(Plan {
            task: clean(&wanted.task),
            agent: agent.name().into(),
            account,
            computer: there.map_or(String::new(), |near| near.peer.id.clone()),
            device: there.map_or(THIS_COMPUTER.into(), |near| near.peer.name.clone()),
            folder,
            project,
            worktree: wanted.worktree.clone(),
            choice,
            mode,
            model: model_name,
        })
    }

    fn account(&self, agent: Agent, wanted: &Wanted, last: &Last) -> Reply<Option<String>> {
        let mut all = Accounts::read(&self.folders.data).logins(agent);
        all.retain(|login| login.id.is_none() || !login.empty);
        match wanted.account.as_deref() {
            Some(name) => named(&all, name),
            None => {
                let id = last.accounts.get(agent.name()).cloned();
                Ok(id.filter(|id| all.iter().any(|login| login.id.as_ref() == Some(id))))
            }
        }
    }

    /// By its id or its name. One that is not in the list goes as it is, and the provider says whether it has it.
    fn model(&self, agent: Agent, account: Option<&str>, away: bool, wanted: &str) -> (Option<String>, String) {
        let homes = self.folders.homes();
        let account = messaging::accounts::chosen(&self.folders.data, agent, account).ok().flatten();
        let all = if away { None } else { messaging::task_models(&homes, agent, account.as_ref()).ok() };
        let found = all.into_iter().flatten().find(|model| is(wanted, &[&model.id, &model.name]));
        found.map_or((Some(wanted.trim().into()), wanted.trim().into()), |model| (Some(model.id), model.name))
    }

    /// A control room in its projects, in every mode that it may turn on, and a session for which the person said "Always",
    /// but never without checks. Where no agent worked before the person is always asked.
    fn needs_nobody(&self, store: &Store, session: &str, plan: &Plan) -> Reply<bool> {
        let free = plan.choice.mode.as_deref().is_some_and(unchecked);
        // Two folders without a repository can have one name, and only the id tells them apart.
        let project = if plan.computer.is_empty() {
            store.project_in(&plan.folder).map_err(text)?
        } else {
            Some(format!("project:{}", plan.project))
        };
        let Some(project) = project else { return Ok(false) };
        let own = store.own_leads().map_err(text)?.into_iter().find(|lead| lead.session == session);
        let leads = own.is_some_and(|lead| {
            let fits = lead.project.as_ref().is_none_or(|id| *id == project);
            fits && (!free || lead.frees)
        });
        Ok(leads || !free && messaging::always(store).map_err(text)?.contains(session))
    }

    /// What the person clicked for an approval of this device. A start can take half a minute.
    pub fn answer(&self, approval: &Approval, said: Answered) -> Reply<()> {
        let store = self.store()?;
        let allow = || {
            let open = self.agents.keeper.open(&format!("session:{}", approval.session));
            let since = open.and_then(|open| open.started_at);
            messaging::allow(&self.folders.data, &approval.session, &approval.program, since).map_err(text)
        };
        let answer = match (&approval.what, &approval.plan) {
            _ if said == Answered::No => Err(NOT_NOW.into()),
            (Wants::Lead { .. }, _) => allow().map(|()| String::new()),
            (Wants::Start(_), None) => return Ok(()),
            (Wants::Start(_), Some(plan)) => {
                if said == Answered::Always {
                    messaging::set_always(&store, &approval.session, true).map_err(text)?;
                    // It counts for this program until that ends, when AgentMind does not run it.
                    if !approval.known {
                        allow()?;
                    }
                }
                return self.allow(approval, plan);
            }
        };
        messaging::answer_approval(&store, approval.id, &answer).map_err(text)
    }

    /// After the yes of the person, which counts once: they can say it in the dialog and in the conversation.
    fn allow(&self, approval: &Approval, plan: &Plan) -> Reply<()> {
        let (store, id) = (self.store()?, messaging::approval_id(approval.id));
        if !messaging::click(&store, &approval.session, &id, Some(approval)).map_err(text)? {
            return Ok(());
        }
        match self.start(approval, plan) {
            Ok(node) => messaging::click_began(&store, &id, &node).map_err(text),
            Err(why) => messaging::click_failed(&store, &id, &why).map_err(text).and(Err(why)),
        }
    }

    /// Can take half a minute. What comes of it is the answer to the approval.
    fn start(&self, approval: &Approval, plan: &Plan) -> Reply<String> {
        let store = self.store()?;
        // Others can have begun since the approval.
        let room = messaging::room(&store, &approval.session).map_err(text);
        let done = room.and_then(|()| self.begin(&store, &approval.session, plan));
        let answer = done.as_ref().map(|(node, number)| {
            let place = if plan.computer.is_empty() { String::new() } else { format!(" on {}", plan.device) };
            let name = Agent::named(&plan.agent).map_or("The agent", Agent::title);
            let more = store.tell_begins(*number, &messaging::in_shell()).unwrap_or_default();
            format!("{name} began in {}{place}: {node}\n{more}", plan.project)
        });
        // Its command can have ended while the agent started.
        let waits = messaging::approvals(&store).map_err(text)?.iter().any(|now| now.id == approval.id && now.waits);
        messaging::answer_approval(&store, approval.id, &answer.map_err(Clone::clone)).map_err(text)?;
        if let (Ok((_, number)), false) = (&done, waits) {
            messaging::tell_begun(&store, *number, messaging::BEGUN).map_err(text)?;
        }
        self.agents.wake();
        done.map(|(node, _)| node)
    }

    /// `session` is the agent's own id of one of this device, and `open` has the ids of those whose plan is wanted: looking
    /// for that can take seconds.
    pub fn suggestions(&self, session: &str, open: &[String]) -> Reply<Told> {
        let store = self.store()?;
        let mut all = messaging::suggestions(&store, session).map_err(text)?;
        let known = if open.is_empty() { Vec::new() } else { suggested(&store, session)? };
        for one in all.iter_mut().filter(|one| one.stage.starts() && one.plan.is_none() && open.contains(&one.id)) {
            let known = known.iter().find(|known| known.id == one.id);
            // Without it the card says less, and a start says why.
            one.plan = known.and_then(|known| self.plan_as(&store, session, known).ok());
        }
        let links = store.app_sessions(&format!("session:{session}")).map_err(text)?;
        Ok(Told { tasks: all, links })
    }

    /// The click of the person, on this device or on another one. Can take half a minute. Nothing happens when it
    /// was started or put away before.
    pub fn start_suggestion(&self, session: &str, id: &str) -> Reply<()> {
        let store = self.store()?;
        if let Some(approval) = asked(&store, session, id)? {
            let plan = approval.plan.as_ref().ok_or("AgentMind still looks up how it would start. Try again.")?;
            return self.allow(&approval, plan);
        }
        let now = messaging::suggestions(&store, session).map_err(text)?;
        if !now.iter().any(|one| one.id == id && one.stage.starts()) {
            return Ok(());
        }
        let known = suggested(&store, session)?.into_iter().find(|one| one.id == id);
        let known = known.ok_or("That suggestion is gone.")?;
        if !messaging::click(&store, session, id, None).map_err(text)? {
            return Ok(());
        }
        self.agents.wake();
        let begun = self.plan_as(&store, session, &known).and_then(|plan| self.begin(&store, session, &plan));
        let done = match &begun {
            Ok((node, number)) => messaging::click_began(&store, id, node).and_then(|()| {
                let words = format!(
                    "Your person started your suggested task {id} (\"{}\") in AgentMind, as this session. Do not start it too. \
                     Take its card away with the tool dismiss_task.",
                    known.title.replace('"', "'")
                );
                messaging::tell_begun(&store, *number, &words)
            }),
            Err(why) => messaging::click_failed(&store, id, why),
        };
        self.agents.wake();
        done.map_err(text)?;
        begun.map(drop)
    }

    pub fn drop_suggestion(&self, session: &str, id: &str) -> Reply<()> {
        let store = self.store()?;
        match asked(&store, session, id)? {
            Some(approval) => messaging::answer_approval(&store, approval.id, &Err(NOT_NOW.into())),
            None => messaging::put_away(&store, session, id),
        }
        .map_err(text)?;
        self.agents.wake();
        Ok(())
    }

    /// With the provider, the account, the model and the mode of the session that suggests it, unless it names a model.
    fn plan_as(&self, store: &Store, session: &str, known: &Suggested) -> Reply<Plan> {
        let How { worktree, model, effort, .. } = &known.how;
        let node = format!("session:{session}");
        let path = transcript(&store.conn, &node).map_err(text)?.0.ok_or("That session is not on this device.")?;
        let agent = Agent::of_source(&path);
        let account = messaging::accounts::of(&self.folders.data, Path::new(&path)).map_err(text)?;
        let id = account.map(|account| account.id);
        let used: String =
            store.conn.query_row("SELECT body FROM node WHERE id = ?1", [&node], |r| r.get(0)).map_err(text)?;
        let used = Choice::from_body(&used);
        let (model, model_name) = match model {
            Some(model) => self.model(agent, id.as_deref(), false, model),
            None => (used.model.clone(), used.model.as_deref().map_or(String::new(), agentmind::models::name)),
        };
        let effort = effort.clone().or(used.effort.filter(|_| known.how.model.is_none()));
        let now = messaging::session_modes(store, &self.folders.homes(), session).map_err(text)?.now;
        let mode = as_high(agent, now.map(|mode| mode.id));
        let choice = Choice { model, effort, mode: mode.as_ref().map(|mode| mode.id.clone()) };
        choice.check()?;
        let folder = folder(&Mutex::new(self.store()?), &node)?.to_string_lossy().into_owned();
        let project = graph::folders(&store.conn).map_err(text)?.into_iter().find(|known| known.path == folder);
        let project = match project {
            Some(project) => project.project,
            None => store.about(&node).map_err(text)?.map_or(folder.clone(), |(_, _, project)| project),
        };
        Ok(Plan {
            // Its first line becomes the title of the session.
            task: format!("{}\n\n{}", known.title, known.brief),
            agent: agent.name().into(),
            account: id,
            computer: String::new(),
            device: THIS_COMPUTER.into(),
            folder,
            project,
            worktree: worktree.then(|| known.title.clone()),
            choice,
            mode: mode.map_or(String::new(), |mode| mode.name),
            model: model_name,
        })
    }

    fn begin(&self, store: &Store, session: &str, plan: &Plan) -> Reply<(String, i64)> {
        let agent = Agent::named(&plan.agent).ok_or("That provider is not known here.")?;
        let away = !plan.computer.is_empty();
        let (number, task) = messaging::begins(store, session, &plan.task, away).map_err(text)?;
        let started = if away {
            let to = [&*plan.computer, &plan.folder, &task];
            let new = self.team.send(to, async |team, id| {
                let with = (agent.name(), plan.account.as_deref());
                team.new_task(&plan.computer, id, with, &plan.folder, &task, &plan.choice).await
            });
            new.and_then(|id| store.theirs(&plan.computer, &id).map_err(text))
        } else {
            self.begin_here(agent, plan, &task)
        };
        let started = started.map_err(|why| clean(&why));
        messaging::began(store, number, started.as_deref().ok()).map_err(text)?;
        let why = |why: String| if why.contains(RUNNING) { why } else { format!("Nothing was started. {why}") };
        started.map(|node| (node, number)).map_err(why)
    }

    fn begin_here(&self, agent: Agent, plan: &Plan, task: &str) -> Reply<String> {
        let account = messaging::accounts::chosen(&self.folders.data, agent, plan.account.as_deref()).map_err(text)?;
        let folder = Path::new(&plan.folder);
        if let Some(name) = &plan.worktree {
            let start = agentmind_changes::worktrees::starts(folder).map_err(text)?;
            let start = start.first().ok_or("This project has no branch to begin from.")?;
            let named = worktrees::New { project: folder, start, name };
            return worktrees::start(&self.folders, &self.agents, agent, account.as_ref(), &named, task, &plan.choice);
        }
        if !folder.is_dir() {
            return Err(crate::app::GONE.into());
        }
        self.agents.start_in(&self.folders, agent, account.as_ref(), folder, task, &plan.choice).map_err(text)
    }
}

const NOT_NOW: &str = "Your person said not now, so nothing was done. Do not ask again without a new reason.";

/// The mode of the session that suggests a task, which is never a yes to one without checks. When that is not known, or works
/// without them, the first one of the provider, in which it asks before it changes anything.
fn as_high(agent: Agent, now: Option<String>) -> Option<modes::Mode> {
    let mut all = offered(agent);
    all.retain(|mode| !mode.is_unchecked());
    let same = all.iter().position(|mode| Some(&mode.id) == now.as_ref()).unwrap_or_default();
    (same < all.len()).then(|| all.remove(same))
}

fn suggested(store: &Store, session: &str) -> Reply<Vec<Suggested>> {
    store.suggested(&format!("session:{session}")).map_err(text)
}

/// The approval that stands in the conversation of this session under this id.
fn asked(store: &Store, session: &str, id: &str) -> Reply<Option<Approval>> {
    let all = messaging::approvals(store).map_err(text)?;
    Ok(all.into_iter().find(|one| one.session == session && messaging::approval_id(one.id) == id))
}

fn of_project(name: &str, wanted: &str) -> bool {
    is(wanted, &[name, name.rsplit('/').next().unwrap_or(name)])
}

fn folder_here(store: &Store, session: &str, wanted: &Wanted, last: &Last) -> Reply<(String, String)> {
    let known = graph::folders(&store.conn).map_err(text)?;
    let project = |path: &str| known.iter().find(|folder| folder.path == path).map(|folder| folder.project.clone());
    if let Some(folder) = &wanted.folder {
        let path = Path::new(folder).canonicalize().ok().filter(|path| path.is_dir());
        let path = path.ok_or("That folder is not there. Nothing was started.")?.to_string_lossy().into_owned();
        // With the whole path when no agent has worked there: then no control room of one project may start in it alone.
        let name = project(folder).or_else(|| project(&path)).unwrap_or_else(|| path.clone());
        return Ok((name, path));
    }
    if let Some(name) = &wanted.project {
        let mut found = known.iter().filter(|folder| of_project(&folder.project, name));
        return match (found.next(), found.next()) {
            (Some(one), None) => Ok((one.project.clone(), one.path.clone())),
            (None, _) => Err("No agent has worked in a project with that name here. Nothing was started.".into()),
            _ => Err("Several projects have that name. Use its whole name, or the folder. Nothing was started.".into()),
        };
    }
    let chosen = last.folders.get(HERE).or(last.folders.get("")).filter(|(_, path)| Path::new(path).is_dir()).cloned();
    // A task without a project has no folder yet, so the one of the session that asks is the nearest.
    let own = || {
        let sql = "SELECT cwd FROM source WHERE session = ?1 AND cwd <> '' LIMIT 1";
        let path: Result<String, _> = store.conn.query_row(sql, [session], |r| r.get(0));
        let path = path.map_err(|_| "Name a folder or a project. Nothing was started.")?;
        Ok((project(&path).unwrap_or_else(|| path.clone()), path))
    };
    chosen.map_or_else(own, Ok)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind::accounts::Who;

    #[test]
    fn an_agent_names_an_account_and_never_hears_an_address() {
        let login = |id: Option<&str>, name: &str, email: &str| Login {
            id: id.map(Into::into),
            name: email.into(),
            who: Who { name: name.into(), email: email.into(), ..Who::default() },
            ..Login::default()
        };
        let all = [
            login(None, "Ana Lee", "ana@home.test"),
            login(Some("claude-2"), "Ana Lee", "ana@shop.test"),
            login(Some("claude-3"), "Shop", "all@shop.test"),
            login(Some("claude-4"), "", "ben@shop.test"),
        ];
        let named = |wanted: &str| named(&all, wanted);
        assert_eq!(named("shop"), Ok(Some("claude-3".into())));
        assert_eq!([named("usual"), named("claude-4")], [Ok(None), Ok(Some("claude-4".into()))]);
        let refused = ["Ana Lee", "Work", "ana@shop.test", "nobody@shop.test"].map(|wanted| named(wanted).unwrap_err());
        assert!(refused[0].contains("Several") && refused[0].contains("these: usual, claude-2. "), "{refused:?}");
        assert_eq!(refused[2], refused[3], "it does not say whether there is one with that address");
        assert!(refused.iter().all(|why| !why.contains('@') && !why.contains("Lee")), "{refused:?}");
    }

    #[test]
    fn a_suggested_task_never_gets_a_higher_mode() {
        let mode = |agent, now: &str| as_high(agent, Some(now.to_string())).map(|mode| mode.id);
        assert_eq!(mode(Agent::Claude, "auto").as_deref(), Some("auto"));
        assert_eq!(mode(Agent::Claude, "plan").as_deref(), Some("plan"));
        for not_taken_over in ["bypassPermissions", "dontAsk", ""] {
            assert_eq!(mode(Agent::Claude, not_taken_over).as_deref(), Some("default"));
        }
        assert_eq!(mode(Agent::Codex, "full-access").as_deref(), Some("read-only"));
        assert_eq!(as_high(Agent::Claude, None).unwrap().id, "default");
    }
}
