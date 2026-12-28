//! Where the pictures of a whole conversation are, so that somebody can go through all of them. No picture is read for it.

use super::{App, Reply, text};
use crate::graph::{self, Place};
use agentmind::pictures;
use agentmind::steps;
use agentmind::store::held;
use agentmind::team::writer;

/// A place in a conversation that has pictures.
#[derive(Clone, PartialEq, Debug)]
pub enum Pictured {
    /// So many came back from this step of this session, see `App::step_pictures`.
    Step { owner: String, step: String, count: usize },
    /// A person sent so many with this message, see `App::pictures`.
    Sent { message: i64, count: usize },
    /// The words of this message may name some in their Markdown.
    Words { message: i64, words: String },
    /// Only the computer where the agent ran knows what came back before this message, see `App::pictured_before`.
    Ask(i64),
}

impl App {
    /// All of them in the order of the conversation, with the sessions that it began in. It reads the transcripts here once.
    // shortcut: what came back there after the last message is not known, ask for the live part when that is missed.
    pub fn pictured(&self, session: &str) -> Reply<Vec<Pictured>> {
        let mut all = Vec::new();
        let chain = graph::chain(&self.graph()?.store().conn, session).map_err(text)?;
        for owner in chain.into_iter().rev() {
            let (messages, shots, there) = {
                let store = self.graph()?.store();
                let there = store.origin(&owner).map_err(text)?.is_some();
                (
                    graph::with_pictures(&store.conn, &owner).map_err(text)?,
                    steps::shots(&store.conn, &owner).map_err(text)?,
                    there,
                )
            };
            let ids: Vec<&str> = messages.iter().map(|(_, id, ..)| id.as_str()).collect();
            // A transcript that is gone shows no steps either.
            let mut steps = shots.and_then(|shots| shots.read(&ids).ok()).unwrap_or_default().into_iter();
            let mut came_back = |all: &mut Vec<Pictured>| {
                all.extend(steps.next().into_iter().flatten().map(|(step, count)| Pictured::Step {
                    owner: owner.clone(),
                    step,
                    count,
                }))
            };
            for (message, _, you, body) in &messages {
                let message = *message;
                if there {
                    all.push(Pictured::Ask(message));
                }
                came_back(&mut all);
                let (count, words) = if *you { pictures::split(writer(body).1) } else { (0, body.as_str()) };
                if count > 0 {
                    all.push(Pictured::Sent { message, count });
                }
                if ["![", "<img"].iter().any(|sign| words.contains(sign)) {
                    all.push(Pictured::Words { message, words: words.into() });
                }
            }
            came_back(&mut all);
        }
        Ok(all)
    }

    /// What came back from steps before a message on another computer.
    pub fn pictured_before(&self, message: i64) -> Reply<Vec<Pictured>> {
        let (owner, page) = {
            let store = self.graph()?.store();
            let owner = graph::owner(&store.conn, message).map_err(text)?;
            let page = graph::messages(&store.conn, &owner, Place::From(message)).map_err(text)?;
            (owner, page)
        };
        // Which messages have steps is asked for many at once.
        let worked = || held(&self.work).get(&message).map(|(work, _)| work.worked);
        if worked().is_none() {
            self.late_work(&owner, page)?;
        }
        if worked() == Some(false) {
            return Ok(Vec::new());
        }
        let origin = {
            let store = self.graph()?.store();
            let id = graph::node_id(&store.conn, message).map_err(text)?;
            store.origin(&id).map_err(text)?
        };
        let Some((computer, there)) = origin else { return Ok(Vec::new()) };
        let steps = self.steps_there(&computer, &there)?.unwrap_or_default();
        let shown = steps.into_iter().filter(|step| step.pictures > 0 && step.opens());
        Ok(shown.map(|step| Pictured::Step { owner: owner.clone(), step: step.id, count: step.pictures }).collect())
    }
}
