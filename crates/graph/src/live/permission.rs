//! What an agent asks the person before it goes on, and what they can answer.

use super::line;
use crate::models::is_id;
use crate::steps::Kind;
use crate::store::{BODY, clean_body};
use serde::{Deserialize, Serialize};

/// A question of an agent that waits for the person: whether it may use a tool, or one that needs words.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Permission {
    pub id: String,
    /// It can be allowed or denied from here.
    pub open: bool,
    /// What a yes for the rest of the session allows, in the words of the agent, because it can be more than this one time.
    /// None where a yes counts only once, or would outlive the session.
    #[serde(default)]
    pub lasting: Option<String>,
    /// It needs an answer in words, or a look at a plan.
    pub question: bool,
    pub kind: Kind,
    /// The file or the name of the tool, on one line.
    pub about: String,
    /// All that would happen: the command, or everything that the tool gets.
    pub text: String,
}

/// What the person says to a [`Permission`].
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Answer {
    /// Yes, this once.
    Allow,
    /// Yes, and also to all that `Permission::lasting` says, for as long as the session lasts.
    AllowSession,
    Deny,
}

/// The longest rule that is offered. Nobody reads more before they allow it.
const RULE: usize = 300;

impl Permission {
    /// For somebody who sees it and may not answer.
    pub fn close(&mut self) {
        (self.open, self.lasting) = (false, None);
    }

    /// Whether this answer was offered.
    pub fn takes(&self, answer: &Answer) -> bool {
        self.open && (*answer != Answer::AllowSession || self.lasting.is_some())
    }

    /// Without secrets. Nobody can allow from here what does not fit, because they would not see all of it.
    pub(super) fn checked(self) -> Self {
        let open = self.open && is_id(&self.id) && self.text.chars().count() <= BODY;
        let rule = |rule: &String| open && !rule.trim().is_empty() && rule.chars().count() <= RULE;
        let lasting = self.lasting.filter(rule).map(|rule| clean_body(&rule));
        Self { open, lasting, about: line(&self.about), text: clean_body(&self.text), ..self }
    }
}
