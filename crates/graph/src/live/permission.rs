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
    /// What can be answered in words from here, one after the other. Empty where that is only possible in the agent.
    #[serde(default)]
    pub asks: Vec<AskedQuestion>,
    /// The same questions where they can only be read here.
    #[serde(default)]
    pub reads: Vec<AskedQuestion>,
}

/// One question of an agent. A plan is one too: its choices are the ways to go on with it, and own words say what to change.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct AskedQuestion {
    /// The agent's name for it. It stays in the process that answers.
    #[serde(skip)]
    pub key: String,
    /// Empty for a plan, which is the text of the `Permission`.
    pub text: String,
    pub choices: Vec<Choice>,
    /// More than one choice can be taken.
    pub many: bool,
    /// It takes own words, in place of a choice or beside several.
    pub own: bool,
    /// It can be left out.
    pub optional: bool,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Choice {
    /// What the agent gets when it is taken. It stays in the process that answers, because the filter can change the name.
    #[serde(skip)]
    pub value: String,
    pub name: String,
    pub about: String,
}

/// What the person says to one [`AskedQuestion`]: the places of the choices, and own words.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Said {
    pub picks: Vec<usize>,
    pub words: String,
}

/// An answer as the agent gets it, see `Permission::told`.
pub struct Told<'a> {
    pub question: &'a AskedQuestion,
    /// The values of the choices.
    pub picked: Vec<&'a str>,
    pub words: &'a str,
}

impl AskedQuestion {
    /// Whether this answers it.
    pub fn takes(&self, said: &Said) -> bool {
        let Said { picks, words } = said;
        let known = picks.iter().enumerate().all(|(n, ix)| *ix < self.choices.len() && !picks[..n].contains(ix));
        let given = picks.len() + usize::from(!words.trim().is_empty());
        known
            && (self.own || words.trim().is_empty())
            && (given == 1 || given == 0 && self.optional || self.many && given > 0)
    }
}

/// What the person says to a [`Permission`].
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Answer {
    /// Yes, this once.
    Allow,
    /// Yes, and also to all that `Permission::lasting` says, for as long as the session lasts.
    AllowSession,
    Deny,
    /// One for each of `Permission::asks`.
    Says(Vec<Said>),
}

/// The longest rule that is offered. Nobody reads more before they allow it.
const RULE: usize = 300;
/// More than any agent asks at once.
const QUESTIONS: usize = 20;
const CHOICES: usize = 50;

impl Permission {
    /// For somebody who sees it and may not answer.
    pub fn close(&mut self) {
        (self.open, self.lasting) = (false, None);
        // A plan has only its text to read.
        self.reads.extend(self.asks.drain(..).filter(|one| !one.text.is_empty()));
    }

    /// Whether this answer was offered.
    pub fn takes(&self, answer: &Answer) -> bool {
        match answer {
            Answer::Allow | Answer::Deny => self.open,
            Answer::AllowSession => self.open && self.lasting.is_some(),
            Answer::Says(all) => self.told(all).is_some(),
        }
    }

    /// Whether it can be answered from here at all.
    pub fn answerable(&self) -> bool {
        self.open || !self.asks.is_empty()
    }

    /// Whether the person looks at a plan.
    pub fn plan(&self) -> bool {
        self.asks.first().is_some_and(|one| one.text.is_empty())
    }

    /// The answers in the agent's own terms. None when they do not fit the questions.
    pub fn told<'a>(&'a self, all: &'a [Said]) -> Option<Vec<Told<'a>>> {
        if all.is_empty()
            || all.len() != self.asks.len()
            || !self.asks.iter().zip(all).all(|(one, said)| one.takes(said))
        {
            return None;
        }
        let told = |(question, said): (&'a AskedQuestion, &'a Said)| Told {
            question,
            picked: said.picks.iter().map(|ix| question.choices[*ix].value.as_str()).collect(),
            words: said.words.trim(),
        };
        Some(self.asks.iter().zip(all).map(told).collect())
    }

    /// Without secrets. Nobody can allow from here what does not fit, because they would not see all of it.
    pub(super) fn checked(self) -> Self {
        let open = self.open && is_id(&self.id) && self.text.chars().count() <= BODY;
        let rule = |rule: &String| open && !rule.trim().is_empty() && rule.chars().count() <= RULE;
        let lasting = self.lasting.filter(rule).map(|rule| clean_body(&rule));
        let whole = |text: &str| text.chars().count() <= BODY;
        let known = is_id(&self.id) && whole(&self.text);
        let fits = |all: &[AskedQuestion]| {
            let fits = |one: &AskedQuestion| {
                whole(&one.text)
                    && one.choices.len() <= CHOICES
                    && one.choices.iter().all(|choice| whole(&choice.name) && whole(&choice.about))
            };
            known && all.len() <= QUESTIONS && all.iter().all(fits)
        };
        let choice = |one: Choice| Choice { name: clean_body(&one.name), about: clean_body(&one.about), ..one };
        let ask = |one: AskedQuestion| AskedQuestion {
            text: clean_body(&one.text),
            choices: one.choices.into_iter().map(choice).collect(),
            ..one
        };
        let checked =
            |all: Vec<AskedQuestion>| if fits(&all) { all.into_iter().map(ask).collect() } else { Vec::new() };
        let (asks, reads) = (checked(self.asks), checked(self.reads));
        Self { open, lasting, asks, reads, about: line(&self.about), text: clean_body(&self.text), ..self }
    }
}
