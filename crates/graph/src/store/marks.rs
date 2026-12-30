//! The name of a session, the project that it was moved to, and whether it is archived. They belong to the session, so
//! the device with it keeps them and every connected device shows them. Pins, unread and folding are of the person in
//! front, and stay in the window's file.

use super::Store;
use crate::models::is_id;
use crate::secrets::clean;
use rusqlite::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Another device never gets this row as it is.
pub const MARKS: &str = "marks";
/// In characters, as a title.
pub const LONGEST_NAME: usize = 120;
/// So many of one device are kept here.
const MOST: usize = 5000;

/// None takes it back: the agent's title, its own project, out of the archive.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Marked {
    Name(Option<String>),
    Project(Option<String>),
    /// In seconds since 1970. A session that did something after it is out again.
    Archived(Option<i64>),
}

impl Marked {
    pub fn is_like(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// The later change wins.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SessionMark {
    /// The agent's own id, as the device with the session has it.
    pub session: String,
    pub marked: Marked,
    /// When the person changed it, in milliseconds since 1970 by the clock where that was.
    pub at: i64,
}

impl SessionMark {
    /// Whether one from another device can be kept.
    pub fn is_sound(&self) -> bool {
        let fits = match &self.marked {
            Marked::Name(name) => name.as_ref().is_none_or(|name| name.chars().count() <= LONGEST_NAME),
            Marked::Project(project) => project.as_ref().is_none_or(|project| project.len() <= 1000),
            Marked::Archived(at) => at.is_none_or(|at| at >= 0),
        };
        fits && is_id(&self.session) && !self.session.starts_with('@') && self.at >= 0
    }

    pub fn tidy(mut self) -> Self {
        if let Marked::Name(Some(name)) | Marked::Project(Some(name)) = &mut self.marked {
            *name = clean(name).into_owned();
        }
        self
    }

    /// Into `all` unless what is there is as new. Says whether it was.
    pub fn put_in(self, all: &mut Vec<SessionMark>) -> bool {
        let old = all.iter().position(|one| one.session == self.session && one.marked.is_like(&self.marked));
        match old {
            Some(ix) if all[ix].at >= self.at => false,
            Some(ix) => {
                all[ix] = self;
                true
            }
            None => {
                all.push(self);
                true
            }
        }
    }
}

/// A change for a session of another device, shown here until that device shows it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct MarkThere {
    pub computer: String,
    pub mark: SessionMark,
    /// The number of that device's marks after it took this one.
    pub told: Option<i64>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Marks {
    /// Grows with each change of `here`, so that a device knows whether it has heard all.
    pub at: i64,
    pub here: Vec<SessionMark>,
    /// What the other devices said of theirs, by their ids.
    pub heard: BTreeMap<String, Vec<SessionMark>>,
    pub there: Vec<MarkThere>,
    /// What the window had kept before 0.9.0 was taken over.
    pub begun: bool,
}

impl Marks {
    /// What a device says of its sessions, as far as it can be kept.
    pub fn hear(&mut self, computer: &str, theirs: &[SessionMark]) -> bool {
        let theirs: Vec<SessionMark> =
            theirs.iter().filter(|one| one.is_sound()).take(MOST).map(|one| one.clone().tidy()).collect();
        let old = self.heard.insert(computer.into(), theirs);
        old.as_ref() != self.heard.get(computer)
    }

    /// By the ids of the graph here, with `session:`. `numbers` gives the number of each connected device.
    pub fn shown(&self, numbers: &BTreeMap<String, i64>) -> Vec<(String, &SessionMark)> {
        let id = |computer: Option<&str>, session: &str| match computer {
            None => Some(format!("session:{session}")),
            Some(computer) => numbers.get(computer).map(|n| format!("session:@{n}/{session}")),
        };
        let mut all: Vec<(String, &SessionMark)> = Vec::new();
        let heard =
            self.heard.iter().flat_map(|(computer, marks)| marks.iter().map(|one| (Some(computer.as_str()), one)));
        let there = self.there.iter().map(|one| (Some(one.computer.as_str()), &one.mark));
        for (computer, one) in self.here.iter().map(|one| (None, one)).chain(heard).chain(there) {
            let Some(id) = id(computer, &one.session) else { continue };
            all.retain(|(other, mark)| *other != id || !mark.marked.is_like(&one.marked));
            all.push((id, one));
        }
        all
    }
}

impl Store {
    pub fn marks(&self) -> Result<Marks> {
        Ok(self.meta(MARKS)?.and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default())
    }

    /// By the ids of the graph here, for those of the connected devices too.
    pub(super) fn marked(&self) -> Result<Vec<(String, Marked)>> {
        let numbers = self.computers()?.into_iter().map(|(n, (id, _))| (id, n)).collect();
        Ok(self.marks()?.shown(&numbers).into_iter().map(|(id, one)| (id, one.marked.clone())).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(session: &str, marked: Marked, at: i64) -> SessionMark {
        SessionMark { session: session.into(), marked, at }
    }

    #[test]
    fn the_later_change_wins_and_waits_here_until_there() {
        let mut here = vec![mark("a", Marked::Name(Some("Shop".into())), 5)];
        assert!(!mark("a", Marked::Name(Some("Older".into())), 4).put_in(&mut here));
        assert!(mark("a", Marked::Archived(Some(9)), 4).put_in(&mut here), "another of the three");
        assert!(mark("a", Marked::Name(None), 6).put_in(&mut here));
        assert_eq!(here[0].marked, Marked::Name(None));

        let mut marks = Marks { here, ..Marks::default() };
        assert!(
            marks.hear("cat", &[mark("b", Marked::Name(Some("Cart".into())), 1), mark("@2/b", Marked::Name(None), 1)])
        );
        assert!(!marks.hear("cat", &[mark("b", Marked::Name(Some("Cart".into())), 1)]), "the strange one was left out");
        let there =
            MarkThere { computer: "cat".into(), mark: mark("b", Marked::Name(Some("Basket".into())), 2), told: None };
        marks.there.push(there);
        let numbers = BTreeMap::from([("cat".to_string(), 3)]);
        let shown = marks.shown(&numbers);
        let name = shown.iter().find(|(id, one)| id == "session:@3/b" && matches!(one.marked, Marked::Name(_)));
        assert_eq!(name.unwrap().1.marked, Marked::Name(Some("Basket".into())), "shown before that device has it");
        assert!(
            marks.shown(&BTreeMap::new()).iter().all(|(id, _)| id == "session:a"),
            "a removed device shows nothing"
        );
    }
}
