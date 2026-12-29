//! Sessions that agents begin (ADR 0039). An agent asks for an approval, here its names are looked up, and then it starts: at once
//! for a control room or after an "Always" of the person, and else after their click.

use crate::agents::{Agents, Folders, PAUSE, wait};
use crate::app::{HERE, Reply, THIS_COMPUTER, text};
use crate::error::Res;
use crate::graph::{self, Agent};
use crate::team::Others;
use crate::worktrees;
use agentmind::accounts::Accounts;
use agentmind::models::{Choice, Model};
use agentmind::modes::{self, offered, unchecked};
use agentmind::secrets::clean;
use agentmind::store::Store;
use agentmind_messaging::{self as messaging, Approval, Plan, RUNNING, Wanted, Wants};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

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
            return self.start(approval, &plan);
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
                Some(
                    near.filter(|near| near.mine)
                        .ok_or("That is none of your person's own devices. Nothing was started.")?,
                )
            }
            // A project of this device is not on another one.
            None if wanted.folder.is_some() || wanted.project.is_some() || wanted.worktree.is_some() => None,
            None => near.iter().find(|near| near.mine && near.link.online() && near.peer.id == last.computer),
        };
        if let Some(near) = there {
            if !near.link.online() {
                return Err(format!("{} is offline. Nothing was started.", near.peer.name));
            }
            if wanted.account.is_some() || wanted.worktree.is_some() {
                return Err(
                    "Another account and a worktree are only possible on this device. Nothing was started.".into()
                );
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
        let (account, account_name) = if there.is_some() { (None, None) } else { self.account(agent, wanted, &last)? };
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
            account_name,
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

    fn account(&self, agent: Agent, wanted: &Wanted, last: &Last) -> Reply<(Option<String>, Option<String>)> {
        let all = Accounts::read(&self.folders.data).logins(agent);
        let one = match wanted.account.as_deref() {
            Some(name) => all
                .iter()
                .find(|login| is(name, &[&login.name, login.id.as_deref().unwrap_or("usual"), &login.who.email]))
                .ok_or("There is no such account. Nothing was started.")?,
            None => {
                let id = last.accounts.get(agent.name());
                let found = all.iter().find(|login| login.id.as_ref() == id && !login.empty);
                found.or(all.first()).ok_or("There is no account for that provider. Nothing was started.")?
            }
        };
        Ok((one.id.clone(), (all.len() > 1).then(|| one.name.clone())))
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

    /// Can take half a minute. What comes of it is the answer to the approval.
    pub fn start(&self, approval: &Approval, plan: &Plan) -> Reply<()> {
        let store = self.store()?;
        let done = self.begin(&store, &approval.session, plan);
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
            messaging::tell_begun(&store, *number).map_err(text)?;
        }
        self.agents.wake();
        done.map(drop)
    }

    fn begin(&self, store: &Store, session: &str, plan: &Plan) -> Reply<(String, i64)> {
        // Others can have begun since the approval.
        messaging::room(store, session).map_err(text)?;
        let agent = Agent::named(&plan.agent).ok_or("That provider is not known here.")?;
        let away = !plan.computer.is_empty();
        let (number, task) = messaging::begins(store, session, &plan.task, away).map_err(text)?;
        let started = if away {
            let to = [&*plan.computer, &plan.folder, &task];
            let new = self.team.send(to, async |team, id| {
                team.new_task(&plan.computer, id, agent.name(), &plan.folder, &task, &plan.choice).await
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
