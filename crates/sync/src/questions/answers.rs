use super::{
    Ask, Changed, Fate, Handler, Live, MAX_ABOUT, MAX_ANSWER, MAX_ASK, MAX_PICTURE, MAX_REQUESTS, NOT_ACCEPTED, News,
    Next, PACE, check, clean, gate, shorten,
};
use crate::contact::{receive, send};
use crate::exchange::last_change;
use crate::{MESSAGE_WAIT, REFUSED, Res, Team};
use agentmind::live::{Answer, Now};
use agentmind::store::{Store, held};
use agentmind::team::{Peer, Shared};
use agentmind_changes::Scope;
use iroh::endpoint::{Connection, SendStream};
use serde_json::Value;
use std::sync::Mutex;
use tokio::time::sleep;

impl Team {
    pub(crate) async fn reply(&self, conn: &Connection, peer: Peer) -> Res<()> {
        let mut listed = None;
        while let Ok((mut tx, mut rx)) = conn.accept_bi().await {
            // Another process can remove a computer too, and its name can be another one than when it called.
            let Some(peer) = self.peer(&peer.id).await? else {
                conn.close(REFUSED, b"");
                break;
            };
            let ask: Ask = receive(&mut rx, MAX_ASK, MESSAGE_WAIT).await?;
            let id = peer.id.clone();
            let shared = self.db(move |s| Ok(s.shared_with(&id))).await.unwrap_or_else(|_| Shared::nothing());
            let answer = match self.gate(&ask, (&peer, &shared)).await {
                Err(e) => Err(e),
                Ok(()) if let Ask::Follow { id } = ask => return self.tell_pictures(conn, &mut tx, id).await,
                Ok(()) if let Ask::Shell(wanted) = ask => {
                    return self.serve_shell(conn, (&mut tx, &mut rx), peer, wanted).await;
                }
                Ok(()) if let Ask::Give { file } = ask => {
                    self.take_file(conn, (&mut tx, &mut rx), file, peer).await?;
                    continue;
                }
                Ok(()) if let Ask::Pictures { message } = ask => {
                    self.show(&mut tx, move |handler| handler.pictures(&message), &peer).await?;
                    continue;
                }
                Ok(()) if let Ask::StepPictures { id, step } = ask => {
                    self.show(&mut tx, move |handler| handler.step_pictures(&id, &step), &peer).await?;
                    continue;
                }
                Ok(()) if let Ask::OpenFile { session, path, known } = ask => {
                    self.show_file(&mut tx, (session, path), known, peer).await?;
                    continue;
                }
                Ok(())
                    if matches!(
                        ask,
                        Ask::FollowUp { .. } | Ask::NewTask { .. } | Ask::GoOn { .. } | Ask::Begin { .. }
                    ) =>
                {
                    self.carry_out(ask, peer).await?.map(Value::from)
                }
                Ok(()) => {
                    let (handler, store) = (self.handler.clone(), self.store.clone());
                    let mut last = listed.take();
                    let looked_up = tokio::task::spawn_blocking(move || {
                        (look_up(&*handler, &store, (&peer, &shared), ask, &mut last), last)
                    })
                    .await;
                    let (answer, last) = looked_up
                        .unwrap_or_else(|_| (Err("there was an unexpected problem in AgentMind there".into()), None));
                    listed = last;
                    answer
                }
            };
            send(&mut tx, &clean(&answer)?).await?;
        }
        Ok(())
    }

    /// Before anything here is looked at. See `gate.rs`.
    async fn gate(&self, ask: &Ask, (peer, shared): (&Peer, &Shared)) -> Result<(), String> {
        check(ask).map_err(|e| e.to_string())?;
        let Some(projects) = shared.projects().cloned() else { return Ok(()) };
        let (handler, store, named, device) =
            (self.handler.clone(), self.store.clone(), gate::named(ask), peer.id.clone());
        let passed = tokio::task::spawn_blocking(move || gate::pass(&store, &*handler, (&device, &projects), &named));
        passed.await.unwrap_or_else(|_| Err(gate::NOT_HERE.into()))
    }

    /// A removal closes the connection.
    async fn tell_pictures(&self, conn: &Connection, tx: &mut SendStream, id: String) -> Res<()> {
        let handler = self.handler.clone();
        let mut news = match tokio::task::spawn_blocking(move || handler.follow(&id)).await? {
            Ok(news) => news,
            Err(why) => return send(tx, &clean(&Err::<Next, _>(why))?).await,
        };
        let mut told: Vec<Now> = Vec::new();
        loop {
            tokio::select! {
                changed = news.changed() => if changed.is_err() { return Ok(()) },
                _ = conn.closed() => return Ok(()),
            }
            let mut live = news.borrow_and_update().clone();
            let same = told.iter().zip(&live.steps).take_while(|(before, now)| before == now).count();
            told = live.steps.clone();
            live.steps.drain(..same);
            let next = tokio::task::spawn_blocking(move || {
                let next = clean(&Ok::<Next, String>((same, live.clone()))).map_err(|e| e.to_string())?;
                if next.to_string().len() <= MAX_PICTURE / 2 {
                    return Ok(next);
                }
                live.steps.iter_mut().for_each(|now| now.step.more.clear());
                clean(&Ok::<Next, String>((same, live))).map_err(|e| e.to_string())
            });
            send(tx, &next.await??).await?;
            sleep(PACE).await;
        }
    }

    /// The request is written down before the handler runs, so a crash can lose it but never repeat it.
    pub(crate) async fn carry_out(&self, ask: Ask, peer: Peer) -> Res<Result<String, String>> {
        let (Ask::FollowUp { request, .. }
        | Ask::NewTask { request, .. }
        | Ask::GoOn { request, .. }
        | Ask::Begin { request, .. }) = &ask
        else {
            return Err("not a message".into());
        };
        let (id, request) = (peer.id.clone(), request.clone());
        let kind = (id.clone(), !matches!(ask, Ask::FollowUp { .. }));
        let lock = held(&self.requests).entry(kind).or_default().clone();
        let _one_at_a_time = lock.lock().await;
        let (i, r) = (id.clone(), request.clone());
        let earlier = self.db(move |s| {
            s.cursor(&i)?; // Fails if the computer was removed while this waited.
            let earlier = s.begin_request(&i, &r)?;
            if earlier.is_none() && s.requests(&i)? > MAX_REQUESTS {
                s.end_request(&i, &r, None)?;
                return Ok(Err("it has received too many requests from this computer this week".to_string()));
            }
            Ok(Ok(earlier))
        });
        let earlier = match earlier.await? {
            Ok(earlier) => earlier,
            Err(e) => return Ok(Err(e)),
        };
        match earlier {
            Some(reply) if reply.is_empty() => {
                return Ok(Err(
                    "this was received earlier but may not have finished. Check there before sending it again".into(),
                ));
            }
            Some(reply) => return Ok(Ok(reply)),
            None => {}
        }
        let handler = self.handler.clone();
        let done = tokio::task::spawn_blocking(move || match &ask {
            Ask::NewTask { agent, account, folder, text, choice, .. } => {
                let live = handler.live();
                if !starts(&live, agent) {
                    return Err("that agent is not available there".to_string());
                }
                if !live.folders.contains(folder) {
                    return Err("that project folder is not available there".to_string());
                }
                handler.new_task((agent, account.as_deref()), folder, text, choice, &peer)
            }
            Ask::GoOn { session, agent, account, text, choice, .. } => {
                handler.go_on(session, (agent, account.as_deref()), text, choice, &peer)
            }
            Ask::Begin { session, text, how, .. } => handler.begin(session, text, how, &peer),
            Ask::FollowUp { session, text, choice, .. } => handler.follow_up(session, text, choice, &peer),
            _ => Err(NOT_ACCEPTED.into()),
        })
        .await?;
        let reply = done.clone().ok();
        self.db(move |s| Ok(s.end_request(&id, &request, reply.as_deref())?)).await?;
        Ok(done)
    }
}

/// Whether an agent can be asked for here: one with sessions, or one that can start and has none yet.
fn starts(live: &Live, agent: &String) -> bool {
    live.agents.contains(agent) || live.starts.contains(agent)
}

struct Listed {
    session: String,
    scope: Scope,
    changed: Changed,
}

/// Only reads, so nothing needs to be remembered for a retry. `listed` lives as long as the connection.
fn look_up(
    handler: &dyn Handler,
    store: &Mutex<Store>,
    (peer, shared): (&Peer, &Shared),
    ask: Ask,
    listed: &mut Option<Listed>,
) -> Result<Value, String> {
    let answer = match ask {
        Ask::Live { about } => {
            let last = last_change(&held(store));
            let mut joined = Vec::new();
            let fates = about.into_iter().take(MAX_ABOUT).map(|request| {
                let queued = held(store).reply(&peer.id, &request);
                let mut fate = match queued {
                    Ok(Some(queued)) => handler.fate(&queued, peer),
                    Ok(None) => Fate::Gone,
                    // It could not be read now. The teammate asks again.
                    Err(_) => Fate::Waits,
                };
                if fate == Fate::Joined {
                    joined.push(request.clone());
                    fate = Fate::Waits;
                }
                (request, fate)
            });
            let fates: Vec<_> = fates.collect();
            let mut live = handler.live();
            if let Some(projects) = shared.projects() {
                live = gate::limit(&held(store), projects, &peer.id, live);
            }
            let news: News = (
                Live {
                    lists_and_moves: true,
                    tells_steps: true,
                    tells_context: true,
                    lists_ignored: true,
                    answers: true,
                    answers_files: true,
                    replies: true,
                    hands_over: true,
                    compares: true,
                    shows: Some(true),
                    system: Some(std::env::consts::OS.into()),
                    does_all: true,
                    joined: Some(joined),
                    handed: handler.handed(&peer.id),
                    ..live
                },
                last.map_err(|e| e.to_string())?,
                fates,
            );
            serde_json::to_value(news)
        }
        Ask::Models { agent, .. } | Ask::TaskModes { agent } if !starts(&handler.live(), &agent) => {
            return Err("that agent is not available there".into());
        }
        Ask::Models { agent, account } => serde_json::to_value(handler.models(&agent, account.as_deref())?),
        Ask::SessionModels { session } => serde_json::to_value(handler.session_models(&session)?),
        Ask::SessionModes { session } => serde_json::to_value(handler.session_modes(&session)?),
        Ask::TaskModes { agent } => serde_json::to_value(handler.task_modes(&agent)?),
        Ask::Wish { wish } => serde_json::to_value(handler.wish(&wish, peer)?),
        Ask::Mark { mark } => serde_json::to_value(handler.mark(mark.tidy(), peer)?),
        Ask::Choose { session, pick, on, ago } => serde_json::to_value(handler.choose(&session, pick, on, ago, peer)?),
        Ask::Suggestions { session, open } => {
            let told = handler.suggestions(&session, &open)?;
            let told = match shared.projects() {
                Some(projects) => gate::limit_links(&held(store), projects, told),
                None => told,
            };
            serde_json::to_value(told)
        }
        Ask::Suggested { session, id, start } => serde_json::to_value(handler.suggested(&session, &id, start)?),
        Ask::Lead { session, by, act } => serde_json::to_value(handler.lead(&session, &by, &act, peer)?),
        Ask::Stop { session, turn } => serde_json::to_value(handler.stop(&session, &turn)?),
        Ask::Come { session, on } => serde_json::to_value(handler.come(&session, on)?),
        Ask::LetGo { session, sure } => serde_json::to_value(handler.let_go(&session, sure)?),
        Ask::Permit { session, id, yes } => {
            let answer = if yes { Answer::Allow } else { Answer::Deny };
            serde_json::to_value(handler.permit(&session, &id, &answer)?)
        }
        Ask::Answer { session, id, answer } => serde_json::to_value(handler.permit(&session, &id, &answer)?),
        Ask::ChangedFiles { session, scope } => serde_json::to_value(handler.changed_files(&session, &scope)?.files),
        Ask::Diff { session, scope, path } => {
            let changed = match listed.take() {
                Some(last) if last.session == session && last.scope == scope => last.changed,
                _ => handler.changed_files(&session, &scope)?,
            };
            let Listed { changed, .. } = listed.insert(Listed { session, scope, changed });
            let file =
                changed.files.iter().find(|f| f.path == path).ok_or("that file has no changes in this session")?;
            serde_json::to_value(shorten(handler.diff(changed, file)?))
        }
        Ask::Files { folder } => {
            if !handler.live().folders.contains(&folder) {
                return Err("that project folder is not available there".into());
            }
            serde_json::to_value(handler.files(&folder)?)
        }
        Ask::SessionFiles { session } => serde_json::to_value(handler.session_files(&session)?),
        Ask::FindFile { session, from, path } => serde_json::to_value(handler.find_file(&session, &from, &path)?),
        Ask::MakeFile { session, path, folder } => serde_json::to_value(handler.make_file(&session, &path, folder)?),
        Ask::MoveFile { session, from, to } => serde_json::to_value(handler.move_file(&session, &from, &to)?),
        Ask::CopyFile { session, from, into } => serde_json::to_value(handler.copy_file(&session, &from, &into)?),
        Ask::TrashFile { session, path } => serde_json::to_value(handler.trash_file(&session, &path)?),
        Ask::CountFiles { session, path } => serde_json::to_value(handler.count_files(&session, &path)?),
        Ask::EditFile { session, path } => serde_json::to_value(handler.edit_file(&session, &path)?),
        Ask::SaveFile { session, path, text, stamp } => {
            serde_json::to_value(handler.save_file(&session, &path, &text, stamp)?)
        }
        Ask::Now { request } => {
            let queued = held(store).reply(&peer.id, &request).ok().flatten().filter(|queued| !queued.is_empty());
            serde_json::to_value(handler.send_now(&queued.ok_or("it does not know this follow-up")?, peer)?)
        }
        Ask::Move { request, before } => {
            let queued =
                |request: &str| held(store).reply(&peer.id, request).ok().flatten().filter(|queued| !queued.is_empty());
            let moved = queued(&request).ok_or("it does not know this follow-up")?;
            let before = before.map(|before| queued(&before).ok_or("it does not know this follow-up")).transpose()?;
            serde_json::to_value(handler.move_follow_up(&moved, before.as_deref(), peer)?)
        }
        Ask::Steps { message } => serde_json::to_value(handler.steps(&message)?),
        Ask::Work { id, from } => serde_json::to_value(handler.work(&id, &from)?),
        Ask::Output { id, step } => serde_json::to_value(handler.output(&id, &step)?),
        Ask::Context { session } => serde_json::to_value(handler.context(&session)?),
        Ask::Ignored { session, open } => serde_json::to_value(handler.ignored(&session, &open)?),
        Ask::Background { session, open } => serde_json::to_value(handler.background(&session, &open)?),
        Ask::EndBackground { session, task } => serde_json::to_value(handler.end_background(&session, &task)?),
        Ask::Branches { session } => serde_json::to_value(handler.branches(&session)?),
        Ask::Around { session } => serde_json::to_value(handler.around(&session)?),
        Ask::Do { deed } => serde_json::to_value(handler.act(&deed, peer)?),
        Ask::Moving { session, agent, account } => {
            serde_json::to_value(handler.moving(&session, &agent, account.as_deref())?)
        }
        Ask::Commands { agent: Some(_), at } if !handler.live().folders.contains(&at) => {
            return Err("that project folder is not available there".into());
        }
        Ask::Commands { agent, at } => serde_json::to_value(handler.commands(agent.as_deref(), &at)?),
        Ask::SkillFiles { agent: Some(_), at } | Ask::Skill { agent: Some(_), at, .. }
            if !handler.live().folders.contains(&at) =>
        {
            return Err("that project folder is not available there".into());
        }
        Ask::SkillFiles { agent, at } => serde_json::to_value(handler.skill_files(agent.as_deref(), &at)?),
        Ask::Skill { agent, at, name } => serde_json::to_value(handler.skill(agent.as_deref(), &at, &name)?),
        Ask::Happened { session } => serde_json::to_value(handler.happened(&session)?),
        Ask::Question { session, text, aside } => serde_json::to_value(handler.answer(&session, &text, aside, peer)?),
        _ => return Err(NOT_ACCEPTED.into()),
    };
    let answer = answer.map_err(|e| e.to_string())?;
    // Half, because marking removed secrets can make the text longer.
    if answer.to_string().len() > MAX_ANSWER / 2 {
        return Err("there is too much to send".into());
    }
    Ok(answer)
}
