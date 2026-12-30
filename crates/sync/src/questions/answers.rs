use super::{
    Ask, Changed, Fate, Handler, Live, MAX_ABOUT, MAX_ANSWER, MAX_ASK, MAX_PICTURE, MAX_REQUESTS, NOT_ACCEPTED, News,
    Next, PACE, check, clean, shorten,
};
use crate::contact::{receive, send};
use crate::exchange::last_change;
use crate::{MESSAGE_WAIT, REFUSED, Res, Team};
use agentmind::live::{Answer, Now};
use agentmind::store::{Store, held};
use agentmind::team::Peer;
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
            let answer = match check(&ask) {
                Err(e) => Err(e.to_string()),
                Ok(()) if let Ask::Follow { id } = ask => return self.tell_pictures(conn, &mut tx, &peer, id).await,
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
                Ok(()) if matches!(ask, Ask::FollowUp { .. } | Ask::NewTask { .. } | Ask::GoOn { .. }) => {
                    self.carry_out(ask, peer).await?.map(Value::from)
                }
                Ok(()) => {
                    let (handler, store) = (self.handler.clone(), self.store.clone());
                    let mut last = listed.take();
                    let looked_up =
                        tokio::task::spawn_blocking(move || (look_up(&*handler, &store, &peer, ask, &mut last), last))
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

    /// A removal closes the connection.
    async fn tell_pictures(&self, conn: &Connection, tx: &mut SendStream, peer: &Peer, id: String) -> Res<()> {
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
            let (handler, peer) = (self.handler.clone(), peer.clone());
            let next = tokio::task::spawn_blocking(move || {
                // A teammate sees the question, and only the person of this computer answers it.
                if let Some(permission) = live.permission.as_mut().filter(|_| !handler.trusts(&peer)) {
                    permission.close();
                }
                if let Some(blocked) = live.blocked.as_mut().filter(|_| !handler.trusts(&peer)) {
                    blocked.open = false;
                }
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
        let (Ask::FollowUp { request, .. } | Ask::NewTask { request, .. } | Ask::GoOn { request, .. }) = &ask else {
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
            Ask::NewTask { agent, folder, text, choice, .. } => {
                let live = handler.live();
                if !starts(&live, agent, handler.trusts(&peer)) || !live.folders.contains(folder) {
                    return Err("that agent or project folder is not available there".to_string());
                }
                handler.new_task(agent, folder, text, choice, &peer)
            }
            Ask::GoOn { .. } if !handler.trusts(&peer) => Err(NOT_ACCEPTED.into()),
            Ask::GoOn { session, agent, text, choice, .. } => handler.go_on(session, agent, text, choice, &peer),
            Ask::FollowUp { session, text, choice, .. } => handler.follow_up(session, text, choice, &peer),
            _ => Err(NOT_ACCEPTED.into()),
        })
        .await?;
        let reply = done.clone().ok();
        self.db(move |s| Ok(s.end_request(&id, &request, reply.as_deref())?)).await?;
        Ok(done)
    }
}

/// Whether an agent can be asked for here: one with sessions, and for the person's own device also one that has none yet.
fn starts(live: &Live, agent: &String, trusted: bool) -> bool {
    live.agents.contains(agent) || trusted && live.starts.contains(agent)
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
    peer: &Peer,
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
            let live = handler.live();
            let mine = handler.trusts(peer);
            let refuses = if mine { Vec::new() } else { live.refuses };
            let limits = if mine { live.limits } else { Vec::new() };
            let mut sessions = live.sessions;
            if !mine {
                for session in &mut sessions {
                    session.helpers.clear();
                    (session.ours, session.moves, session.joins) = (false, false, false);
                }
            }
            let news: News = (
                Live {
                    lists_and_moves: true,
                    tells_steps: true,
                    tells_context: true,
                    lists_ignored: mine,
                    answers: true,
                    answers_files: true,
                    replies: true,
                    hands_over: true,
                    compares: true,
                    shows: Some(mine),
                    sessions,
                    refuses,
                    limits,
                    modes: mine && live.modes,
                    choices: live.choices.filter(|_| mine),
                    coming: live.coming.filter(|_| mine),
                    system: Some(if mine { std::env::consts::OS.into() } else { String::new() }),
                    leads: live.leads.filter(|_| mine),
                    suggests: mine && live.suggests,
                    wish_lists: live.wish_lists.filter(|_| mine),
                    joined: Some(joined),
                    ..live
                },
                last.map_err(|e| e.to_string())?,
                fates,
            );
            serde_json::to_value(news)
        }
        Ask::Models { agent } if !starts(&handler.live(), &agent, handler.trusts(peer)) => {
            return Err("that agent is not available there".into());
        }
        Ask::Models { agent } => serde_json::to_value(handler.models(&agent)?),
        Ask::SessionModels { session } => serde_json::to_value(handler.session_models(&session)?),
        Ask::SessionModes { .. } | Ask::TaskModes { .. } if !handler.trusts(peer) => return Err(NOT_ACCEPTED.into()),
        Ask::SessionModes { session } => serde_json::to_value(handler.session_modes(&session)?),
        Ask::TaskModes { agent } if !starts(&handler.live(), &agent, true) => {
            return Err("that agent is not available there".into());
        }
        Ask::TaskModes { agent } => serde_json::to_value(handler.task_modes(&agent)?),
        Ask::Choose { .. } | Ask::Wish { .. } if !handler.trusts(peer) => return Err(NOT_ACCEPTED.into()),
        Ask::Wish { wish } => serde_json::to_value(handler.wish(&wish, peer)?),
        Ask::Choose { session, pick, on, ago } => serde_json::to_value(handler.choose(&session, pick, on, ago, peer)?),
        Ask::Lead { .. } | Ask::Suggestions { .. } | Ask::Suggested { .. } if !handler.trusts(peer) => {
            return Err(NOT_ACCEPTED.into());
        }
        Ask::Suggestions { session, open } => serde_json::to_value(handler.suggestions(&session, &open)?),
        Ask::Suggested { session, id, start } => serde_json::to_value(handler.suggested(&session, &id, start)?),
        Ask::Lead { session, by, act } => serde_json::to_value(handler.lead(&session, &by, &act, peer)?),
        Ask::Stop { session, turn } => serde_json::to_value(handler.stop(&session, &turn)?),
        Ask::Permit { .. } | Ask::Answer { .. } | Ask::Come { .. } | Ask::LetGo { .. } if !handler.trusts(peer) => {
            return Err(NOT_ACCEPTED.into());
        }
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
        Ask::SessionFiles { session } => serde_json::to_value(handler.session_files(&session, peer)?),
        Ask::FindFile { session, from, path } => serde_json::to_value(handler.find_file(&session, &from, &path, peer)?),
        Ask::Now { .. } if !handler.trusts(peer) => return Err(NOT_ACCEPTED.into()),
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
        Ask::Background { .. } | Ask::EndBackground { .. } | Ask::Branches { .. } | Ask::Ignored { .. }
            if !handler.trusts(peer) =>
        {
            return Err(NOT_ACCEPTED.into());
        }
        Ask::Ignored { session, open } => serde_json::to_value(handler.ignored(&session, &open)?),
        Ask::Background { session, open } => serde_json::to_value(handler.background(&session, &open)?),
        Ask::EndBackground { session, task } => serde_json::to_value(handler.end_background(&session, &task)?),
        Ask::Branches { session } => serde_json::to_value(handler.branches(&session)?),
        Ask::Around { session } => serde_json::to_value(handler.around(&session)?),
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
