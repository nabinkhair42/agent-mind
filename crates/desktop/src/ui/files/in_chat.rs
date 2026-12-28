//! All pictures of a conversation in its order, also of what the page has not loaded.

use super::in_text::in_words;
use super::{Whose, label, named_shot, shot};
use crate::ui::picture::Shot;
use agentmind_desktop::app::{App as Backend, Pictured};
use agentmind_desktop::files::Root;
use std::sync::Arc;

/// A message in a conversation. What the agent did before it has its key too.
#[derive(Clone)]
pub struct Spot {
    pub backend: Arc<Backend>,
    /// Where the files of the session are, when that is known.
    pub(super) at: Option<Root>,
    pub session: String,
    pub message: i64,
}

/// Which picture of a conversation it is.
#[derive(Clone, PartialEq, Debug)]
pub enum Which {
    Of(Whose, usize),
    /// The text of this message names this address.
    Named(i64, String),
}

impl Which {
    /// The page gives each step the session that is open, also one of an earlier session, so the agent's id decides.
    pub fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Of(Whose::Step(a), n), Self::Of(Whose::Step(b), m)) => (&a.1, n) == (&b.1, m),
            _ => self == other,
        }
    }
}

/// One place in the order of a conversation.
pub enum Place {
    Shot(Which, Shot),
    /// Only the other device knows what came back before this message, see `Spot::ask`.
    Ask(i64),
}

impl Spot {
    /// Reads the graph and the transcripts here, but no picture.
    pub fn all(&self) -> Result<Vec<Place>, String> {
        Ok(self.places(self.backend.pictured(&self.session)?))
    }

    /// Asks the other device.
    pub fn ask(&self, message: i64) -> Result<Vec<Place>, String> {
        Ok(self.places(self.backend.pictured_before(message)?))
    }

    pub(super) fn places(&self, found: Vec<Pictured>) -> Vec<Place> {
        let these = |whose: Whose, count: usize| {
            let one =
                |ix| Place::Shot(Which::Of(whose.clone(), ix), shot(&self.backend, (&whose, ix), label(ix, count)));
            (0..count).map(one).collect::<Vec<_>>()
        };
        let places = found.into_iter().map(|found| match found {
            Pictured::Step { owner, step, count } => these(Whose::Step(Arc::new((owner, step))), count),
            Pictured::Sent { message, count } => these(Whose::Message(message), count),
            Pictured::Words { message, words } => {
                let named = in_words(&words).into_iter().filter_map(|picture| {
                    let shot = named_shot(self.at.as_ref()?, "", &picture.url, picture.name().into())?;
                    Some(Place::Shot(Which::Named(message, picture.url), shot))
                });
                named.collect()
            }
            Pictured::Ask(message) => vec![Place::Ask(message)],
        });
        places.flatten().collect()
    }
}
