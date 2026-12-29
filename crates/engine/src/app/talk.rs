use super::work::shown_path;
use super::{App, Reply, Steps, text};
use crate::agents::bare;
use crate::graph::{self, Own, Page, Place, Question};
use crate::wanted::Starts;
use agentmind::live::MOST_STEPS;
use agentmind::pictures::Picture;
use agentmind::store::{Exchange, Party, Store, held};
use agentmind::team::{from_computer, signed, writer};
use agentmind::usage::{self, Breakdown};
use agentmind::{attached, pictures, steps};
use agentmind_messaging::{self as messaging, Approval, Wants};
use agentmind_sync::{self as sync, Near};
use std::sync::{Arc, Mutex};

/// One exchange with all that its page shows.
#[derive(Clone, PartialEq, Debug)]
pub struct Talk {
    pub one: Exchange,
    /// When each message was written and then when the work was over, in local time as `2026-01-31 14:05`.
    pub times: Vec<String>,
    /// The local date.
    pub today: String,
    /// The other device, when its AgentMind is too old for its session to reply.
    pub older: Option<String>,
}

/// The click of the person for an approval that an agent wants.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Answered {
    No,
    Yes,
    /// Also what this session wants to start from now on, but never without checks.
    Always,
}

impl App {
    pub fn messages(&self, session: &str, place: Place) -> Reply<Page> {
        let mut page = graph::messages(&self.graph()?.store().conn, session, place).map_err(text)?;
        self.add_work(&mut page);
        Ok(page)
    }

    fn add_work(&self, page: &mut Page) {
        let known = held(&self.work);
        for message in &mut page.messages {
            let Some((work, _)) = known.get(&message.key).filter(|(work, _)| work.message == message.at) else {
                continue;
            };
            message.worked |= work.worked;
            let thought =
                |(title, ms, text): &(String, _, _)| graph::Thought { title: title.clone(), ms: *ms, text: *text };
            message.thought = work.thought.as_ref().map(thought);
            message.ended = work.ended.then(|| graph::Ended { at: message.at.clone(), seconds: work.seconds });
        }
    }

    /// Reads a long transcript for seconds, so the conversation stands there first.
    // shortcut: a message that was only a picture shows when the session is opened again, add rows to the page if that is
    // missed.
    fn old_work(&self, session: &str, page: &Page) -> Reply<Option<Page>> {
        let Some(first) = page.messages.first() else { return Ok(None) };
        if !note_old_work(&self.graph()?.main, session).map_err(text)? {
            return Ok(None);
        }
        let read = |place| graph::messages(&self.graph()?.store().conn, session, place).map_err(text);
        let mut now = read(Place::From(first.key))?;
        // Around a message there are more than one reading brings.
        while let Some(last) = now.messages.last().filter(|_| now.newer && now.messages.len() < page.messages.len()) {
            let next = read(Place::After(last.key))?;
            if next.messages.is_empty() {
                break;
            }
            now.newer = next.newer;
            now.messages.extend(next.messages);
        }
        self.add_work(&mut now);
        Ok(Some(now))
    }

    /// The same page with which messages have steps to open. Only the computer of a teammate knows that of its
    /// sessions. It is asked about each message once, and about the last one again when its turn is over. None when
    /// there is nothing to add.
    pub fn late_work(&self, session: &str, mut page: Page) -> Reply<Option<Page>> {
        let origin = self.graph()?.store().origin(session).map_err(text)?;
        let Some((computer, there)) = origin else { return self.old_work(session, &page) };
        let near = self.team.one(&computer).filter(|near| near.link.online() && no_steps(near).is_none());
        let Some(near) = near else {
            return Ok(None);
        };
        let lead = crate::live::lead(&there);
        let busy = near
            .live
            .sessions
            .iter()
            .any(|open| lead.strip_prefix("session:") == Some(&open.session) && open.busy == Some(true));
        let last = page.messages.last().filter(|_| !page.newer).map(|message| message.key);
        let whole = |key: i64| Some(key) != last || !busy;
        let mut asked = false;
        for part in page.messages.chunks(graph::PAGE) {
            let new = |message: &&graph::Message| {
                let known = held(&self.work);
                known
                    .get(&message.key)
                    .is_none_or(|(work, all)| work.message != message.at || !all && whole(message.key))
            };
            let part: Vec<_> = part.iter().skip_while(|message| !new(message)).collect();
            if part.is_empty() {
                continue;
            }
            let ids: Vec<String> = {
                let store = self.graph()?.store();
                let id = |key: &i64| {
                    graph::node_id(&store.conn, *key)
                        .and_then(|id| store.origin(&id))
                        .map(|origin| origin.unwrap_or_default().1)
                };
                part.iter().map(|message| id(&message.key)).collect::<Result<_, _>>().map_err(text)?
            };
            let mut found = self.team.ask(&computer, async |team| team.work(&computer, &there, &ids[0]).await)?;
            asked = true;
            let mut known = held(&self.work);
            if known.len() > MOST_WORK {
                known.clear();
            }
            for (graph::Message { key, at, .. }, id) in part.into_iter().zip(&ids) {
                let work = found.iter_mut().find(|work| work.message == *id).map(std::mem::take).unwrap_or_default();
                known.insert(*key, (sync::Work { message: at.clone(), ..their_work(work) }, whole(*key)));
            }
        }
        self.add_work(&mut page);
        Ok(asked.then_some(page))
    }

    fn tells_steps(&self, computer: &str) -> Reply<()> {
        self.team.one(computer).as_ref().and_then(no_steps).map_or(Ok(()), Err)
    }

    /// `step` is `Step::id`. Read from the agent's transcript now, on the computer where the agent ran, and nothing
    /// keeps it. None when it is no longer there.
    pub fn output(&self, owner: &str, step: &str) -> Reply<Option<steps::Output>> {
        self.or_before(owner, |owner| self.own_output(owner, step))
    }

    /// The step can stand above, in a session that this one goes on with.
    fn or_before<T>(&self, owner: &str, look: impl Fn(&str) -> Reply<Option<T>>) -> Reply<Option<T>> {
        let (mut found, mut owner) = (look(owner)?, owner.to_string());
        while found.is_none() {
            let Some(before) = graph::before(&self.graph()?.store().conn, &owner).map_err(text)? else { break };
            (found, owner) = (look(&before)?, before);
        }
        Ok(found)
    }

    pub fn step_pictures(&self, owner: &str, step: &str) -> Reply<Vec<Picture>> {
        let found = self.or_before(owner, |owner| {
            let (origin, record) = {
                let store = self.graph()?.store();
                (store.origin(owner).map_err(text)?, steps::record(&store.conn, owner).map_err(text)?)
            };
            let found = match origin {
                Some((computer, there)) => self.their_pictures(format!("{owner} {step}"), &computer, async |team| {
                    team.step_pictures(&computer, &there, step).await
                })?,
                None => record.map(|record| record.pictures(step)).transpose().map_err(text)?.unwrap_or_default(),
            };
            Ok(Some(found).filter(|found| !found.is_empty()))
        })?;
        Ok(found.unwrap_or_default())
    }

    fn own_output(&self, owner: &str, step: &str) -> Reply<Option<steps::Output>> {
        let (origin, record) = {
            let store = self.graph()?.store();
            (store.origin(owner).map_err(text)?, steps::record(&store.conn, owner).map_err(text)?)
        };
        if let Some((computer, there)) = origin {
            self.tells_steps(&computer)?;
            return self.team.ask(&computer, async |team| team.output(&computer, &there, step).await);
        }
        record.map_or(Ok(None), |record| record.output(step).map_err(text))
    }

    pub(super) fn steps_there(&self, computer: &str, message: &str) -> Reply<Option<Vec<graph::Step>>> {
        self.tells_steps(computer)?;
        let steps = self.team.ask(computer, async |team| team.steps(computer, message).await)?;
        Ok(steps.map(|steps| steps.into_iter().take(MOST_STEPS).map(steps::checked).collect()))
    }

    /// In its order. Most of it is read from the agent's transcript now, on the computer where the agent ran, because
    /// the graph does not keep it.
    pub fn steps(&self, message: i64) -> Reply<Steps> {
        let (stretch, known, files, origin) = {
            let store = self.graph()?.store();
            let origin = graph::node_id(&store.conn, message)
                .ok()
                .map(|id| store.origin(&id))
                .transpose()
                .map_err(text)?
                .flatten();
            let files =
                graph::owner(&store.conn, message).and_then(|owner| graph::files(&store.conn, &owner)).map_err(text)?;
            (
                steps::stretch(&store.conn, message).map_err(text)?,
                graph::changed(&store.conn, message).map_err(text)?,
                files,
                origin,
            )
        };
        let theirs = origin.map(|(computer, there)| self.steps_there(&computer, &there));
        let (read, note) = match theirs
            .or(stretch.map(|stretch| stretch.steps().map_err(|e| format!("The rest could not be read: {e}"))))
        {
            Some(Ok(Some(steps))) if steps.is_empty() && known.is_empty() => {
                (steps, Some("The transcript says nothing more about this time.".into()))
            }
            Some(Ok(Some(steps))) => (steps, None),
            Some(Ok(None)) | None => (
                Vec::new(),
                Some("The rest can no longer be read, because the agent's transcript is gone or was rewritten.".into()),
            ),
            Some(Err(why)) => (Vec::new(), Some(why)),
        };
        Ok(Steps { steps: steps::merge(read, known, &files), note })
    }

    /// Read from the agent's transcript now, on the computer where the agent ran. None when that is gone or has no
    /// numbers.
    pub fn context(&self, session: &str) -> Reply<Option<Breakdown>> {
        // With the whole id, which an AgentMind up to 0.8.6 needs to find it.
        let origin = self.graph()?.store().origin(session).map_err(text)?;
        if let Some((computer, there)) = origin {
            return self.team.ask(&computer, async |team| team.context(&computer, &there).await);
        }
        let written = usage::written(&self.graph()?.store().conn, session).map_err(text)?;
        written.map_or(Ok(None), |written| written.read().map_err(text))
    }

    /// Those that a person sent. Read from the agent's transcript now, on the computer where the agent ran. None when
    /// that is gone.
    pub fn pictures(&self, message: i64) -> Reply<Option<Vec<Picture>>> {
        let (id, place, origin) = {
            let store = self.graph()?.store();
            let id = graph::node_id(&store.conn, message).map_err(text)?;
            let (place, origin) =
                (pictures::place(&store.conn, message).map_err(text)?, store.origin(&id).map_err(text)?);
            (id, place, origin)
        };
        let Some((computer, there)) = origin else { return place.map(|place| place.read()).transpose().map_err(text) };
        self.their_pictures(id, &computer, async |team| team.pictures(&computer, &there).await).map(Some)
    }

    /// The last ones stay in memory, by this `id`.
    fn their_pictures(
        &self,
        id: String,
        computer: &str,
        ask: impl AsyncFnOnce(&Arc<sync::Team>) -> sync::Res<Vec<Option<Vec<u8>>>>,
    ) -> Reply<Vec<Picture>> {
        if let Some((_, known)) = held(&self.shown).iter().find(|(known, _)| *known == id) {
            return Ok(known.clone());
        }
        self.takes_files(computer)?;
        let found = attached::received(self.team.ask(computer, ask)?);
        if found.iter().any(|one| matches!(one, Picture::Gone)) {
            // It may be there the next time.
            return Ok(found);
        }
        let mut shown = held(&self.shown);
        shown.push((id, found.clone()));
        let size = |shown: &[(String, Vec<Picture>)]| {
            shown
                .iter()
                .flat_map(|(_, all)| all)
                .map(|one| if let Picture::Bytes(bytes) = one { bytes.len() as u64 } else { 0 })
                .sum::<u64>()
        };
        while shown.len() > 1 && size(&shown) > attached::LARGEST_ALL {
            shown.remove(0);
        }
        Ok(found)
    }

    /// What agent sessions say to each other, the newest exchange first: those of one session, also of another device, as far
    /// as this device had a part in them. What waits is in the queue here, and what was read in the graph.
    pub fn exchanges(&self, session: &str) -> Reply<Vec<Exchange>> {
        self.graph()?.store().exchanges(Some(bare(session))).map_err(text)
    }

    pub fn all_exchanges(&self) -> Reply<Vec<Exchange>> {
        self.graph()?.store().exchanges(None).map_err(text)
    }

    /// Only after a click of the person, for a session of this device (ADR 0038). `all`: not only in its project. `frees`: it
    /// may turn on modes without checks.
    pub fn make_lead(&self, session: &str, all: bool, frees: bool) -> Reply<()> {
        if from_computer(session).is_some() {
            return Err("This can only be done on the device with the session.".into());
        }
        let store = self.graph()?.store();
        if !messaging::says_who(&store, bare(session)).map_err(text)? {
            return Err("Its agent does not say which session gives an order, so this one cannot lead. A Copilot session can when it runs in a terminal or in AgentMind.".into());
        }
        if !store.make_lead(bare(session), all, frees).map_err(text)? {
            return Err("This session has no project, so it can only lead in all projects.".into());
        }
        drop(store);
        self.team.tell();
        Ok(())
    }

    /// Counts at once here, and on another device of the person as soon as that is online.
    pub fn end_lead(&self, session: &str) -> Reply<()> {
        self.graph()?.store().end_lead(bare(session)).map_err(text)?;
        self.team.tell();
        Ok(())
    }

    /// By `Exchange::key`. None for one that is gone.
    pub fn talk(&self, key: &str) -> Reply<Option<Talk>> {
        let (one, times, today, computers) = {
            let store = self.graph()?.store();
            let Some(one) = store.exchange(key).map_err(text)? else { return Ok(None) };
            let sql = "SELECT strftime('%Y-%m-%d %H:%M', ?1, 'unixepoch', 'localtime')";
            let local = |at: i64| store.conn.query_row(sql, [at], |r| r.get::<_, String>(0)).map_err(text);
            let all = one.said.iter().map(|said| said.at).chain(one.done.as_ref().map(|done| done.at));
            let times = all.map(local).collect::<Reply<Vec<_>>>()?;
            let owner = |party: &Party| store.owner(&party.session).map_err(text);
            let computers = [owner(&one.began)?, owner(&one.other)?];
            let today = graph::today(&store.conn).map_err(text)?;
            (one, times, today, computers)
        };
        let old = |id: &str| self.team.one(id).filter(|near| near.link.online() && !near.live.replies);
        let older = computers.into_iter().flatten().find_map(|(id, ..)| old(&id)).map(|near| near.peer.name);
        Ok(Some(Talk { one, times, today, older }))
    }

    /// What still waits in it goes too. Work that runs goes on.
    pub fn end_exchange(&self, key: &str) -> Reply<()> {
        let store = self.graph()?.store();
        let Some(one) = store.exchange(key).map_err(text)? else { return Ok(()) };
        store.end_exchange(key).map_err(text)?;
        for said in one.said.iter().filter(|said| said.queued) {
            // One that left a moment ago is only read there.
            let _ = messaging::remove(&store, bare(&one.to(said).session), said.id);
        }
        drop(store);
        self.agents.wake();
        Ok(())
    }

    /// What the person clicked for one of `Overview::approvals`. A start can take half a minute.
    pub fn answer_approval(&self, approval: &Approval, said: Answered) -> Reply<()> {
        let store = Store::open(&self.folders.graph()).map_err(text)?;
        let allow = || {
            let open = self.agents.keeper.open(&format!("session:{}", approval.session));
            let since = open.and_then(|open| open.started_at);
            messaging::allow(&self.folders.data, &approval.session, &approval.program, since).map_err(text)
        };
        let answer = match (&approval.what, &approval.plan) {
            _ if said == Answered::No => {
                Err("Your person said not now, so nothing was done. Do not ask again without a new reason.".into())
            }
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
                return self.starter().start(approval, plan);
            }
        };
        messaging::answer_approval(&store, approval.id, &answer).map_err(text)
    }

    fn starter(&self) -> Starts {
        Starts { folders: self.folders.clone(), agents: self.agents.clone(), team: self.team.clone() }
    }

    /// Takes back an `Answered::Always`.
    pub fn ask_before_starts(&self, session: &str) -> Reply<()> {
        messaging::set_always(&self.graph()?.store(), bare(session), false).map_err(text)
    }

    /// What the person wrote in a session and in those before it, also what waits or failed. Without what holds a hidden
    /// secret, and without what is too long for the graph.
    pub fn own_messages(&self, session: &str) -> Reply<Vec<Own>> {
        let store = self.graph()?.store();
        let mut all = Vec::new();
        for id in graph::chain(&store.conn, session).map_err(text)? {
            let ran = messaging::ran_wishes(&store, bare(&id)).map_err(text)?;
            let queue = self.agents.queue(&store, &id).map_err(text)?;
            let waits = queue.into_iter().rev().filter(|one| {
                let ours = graph::is_ours(&one.text) || ran.iter().any(|(id, _)| *id == one.id);
                one.from.is_none() && !one.hidden && !ours
            });
            all.extend(waits.map(|one| Own { at: one.at.unwrap_or(0), text: one.text, pictures: None }));
            let read = graph::own(&store.conn, &id, own_names(&store, &id)?.as_deref(), false).map_err(text)?;
            let by_itself = |time: &String| ran.iter().any(|(_, at)| at.as_ref() == Some(time));
            all.extend(read.into_iter().filter(|(time, _)| !by_itself(time)).map(|(_, own)| own));
        }
        Ok(all)
    }

    /// With what the person began each of these sessions. Nothing of one that somebody else began.
    pub fn own_tasks(&self, sessions: &[String]) -> Reply<Vec<Own>> {
        let store = self.graph()?.store();
        let mut all = Vec::new();
        for session in sessions {
            let Some(first) = graph::chain(&store.conn, session).map_err(text)?.pop() else { continue };
            let read = graph::own(&store.conn, &first, own_names(&store, &first)?.as_deref(), true).map_err(text)?;
            all.extend(read.into_iter().map(|(_, own)| own));
        }
        Ok(all)
    }

    /// The pictures of a message as copies that a new text can name. Without those that are gone.
    pub fn pictures_again(&self, message: i64) -> Reply<Vec<String>> {
        let copy = |one| match one {
            Picture::Bytes(bytes) => self.keep_picture(&bytes[..]).ok()?,
            Picture::File(path) => match pictures::copy(&self.folders.data, path.to_str()?) {
                Some(copy) => copy.to_str().map(String::from),
                None => self.keep_picture(std::fs::File::open(path).ok()?).ok()?,
            },
            Picture::Gone => None,
        };
        Ok(self.pictures(message)?.unwrap_or_default().into_iter().take(pictures::MOST).filter_map(copy).collect())
    }

    pub fn questions(&self, session: &str, from: Option<i64>) -> Reply<Vec<Question>> {
        graph::questions(&self.graph()?.store().conn, session, from).map_err(text)
    }
}

/// For `graph::own`. An agent on the same device has another name.
fn own_names(store: &Store, session: &str) -> Reply<Option<Vec<String>>> {
    if from_computer(session).is_none() {
        return Ok(None);
    }
    if let Some((computer, ..)) = store.owner(session).map_err(text)?
        && store.is_mine(&computer).map_err(text)?
    {
        return Ok(None);
    }
    let mut names: Vec<String> = store.my_name().map_err(text)?.into_iter().collect();
    for (id, name) in store.computers().map_err(text)?.into_values() {
        if store.is_mine(&id).map_err(text)? {
            names.push(name);
        }
    }
    // As that device wrote them.
    let there = |name: String| writer(&signed("Task", &name, "")?).0.map(String::from);
    Ok(Some(names.into_iter().filter_map(there).collect()))
}

pub(crate) fn no_steps(near: &Near) -> Option<String> {
    let old = near.link.online() && !near.live.tells_steps;
    old.then(|| format!("{} has an older AgentMind that cannot show the steps here. Update it there.", near.peer.name))
}

/// Only once for a session from before the graph noted thoughts, steps and turns. Says whether it was one. The graph is
/// free for others while its transcript is read.
pub(crate) fn note_old_work(store: &Mutex<Store>, session: &str) -> crate::error::Res<bool> {
    let Some(old) = steps::unnoted(&held(store).conn, session)? else { return Ok(false) };
    if let Some(notes) = old.read()? {
        notes.save(&mut held(store))?;
    }
    Ok(true)
}

/// What is told of messages comes from the other computer, so it is short and believable.
fn their_work(mut work: sync::Work) -> sync::Work {
    let believed = |time: &i64, unit: i64| (0..=7 * 86_400 * unit).contains(time);
    work.seconds = work.seconds.filter(|seconds| believed(seconds, 1));
    work.thought = work.thought.map(|(title, ms, text)| {
        (shown_path(&title).chars().take(80).collect(), ms.filter(|ms| believed(ms, 1000)), text)
    });
    work
}

const MOST_WORK: usize = 20_000;
