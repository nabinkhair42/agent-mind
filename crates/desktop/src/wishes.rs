//! What the window decides about the wish list.

use crate::graph::Session;
use crate::pictures::{noted, split};
use crate::task::NO_PROJECT;
use crate::words::{self, Notice};
use crate::{app::Wish, mention};
use std::collections::HashSet;
use std::sync::Arc;

/// More letters than a card has room for.
const SHOWN: usize = 400;

/// How many pictures go with it, and its words in one line, as its card shows them.
pub fn shown(text: &str) -> (usize, String) {
    let said = noted(mention::sentence(text));
    let (pictures, words) = split(&said);
    (pictures, words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(SHOWN).collect())
}

/// The words behind `/wish`, which can be none.
pub fn asked(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix("/wish")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

/// Every project that a wish can be for, the latest first.
pub fn projects(sessions: &[Arc<Session>], wishes: &[&Wish]) -> Vec<String> {
    let names = sessions.iter().map(|s| &s.project).chain(wishes.iter().map(|wish| &wish.project));
    let mut seen = HashSet::from([NO_PROJECT]);
    let mut all: Vec<String> = names.filter(|name| seen.insert(name)).cloned().collect();
    all.push(NO_PROJECT.into());
    all
}

/// Who works in this project now, for a person who is about to start one more there.
pub fn working(project: &str, sessions: &[Arc<Session>]) -> Option<Notice> {
    let works = |s: &&Arc<Session>| project != NO_PROJECT && s.project == project && s.works();
    let name = |s: &Arc<Session>| match words::computer(s) {
        Some(on) => format!("{} on {on}", s.title),
        None => s.title.clone(),
    };
    let names: Vec<_> = sessions.iter().filter(works).map(name).collect();
    let short = match names.len() {
        0 => return None,
        1 => "1 session works in this project now".into(),
        n => format!("{n} sessions work in this project now"),
    };
    Some(Notice { short, whole: names.join("\n"), step: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::State;

    #[test]
    fn only_the_command_itself_is_a_wish() {
        assert_eq!(asked(" /wish Dark icons\nfor all "), Some("Dark icons\nfor all"));
        assert_eq!([asked("/wish"), asked("/wish  ")], [Some(""); 2]);
        assert_eq!([asked("/wishes"), asked("/wishlist a"), asked("a /wish b"), asked("wish b")], [None; 4]);
    }

    #[test]
    fn a_card_shows_the_words_in_one_line_and_not_all_of_a_long_text() {
        assert_eq!(shown("Dark\n\n icons"), (0, "Dark icons".into()));
        assert_eq!(shown(&"é".repeat(9000)).1.chars().count(), SHOWN);
    }

    #[test]
    fn the_line_names_who_works_in_the_same_project_now() {
        let one = |title: &str, project: &str, state| {
            Arc::new(Session { title: title.into(), project: project.into(), state, ..Session::default() })
        };
        let all = [
            one("Cart", "shop", State::Working),
            one("Coupon", "shop", State::Working),
            one("Rest", "shop", State::Ready),
            one("Post", "blog", State::Working),
        ];
        let said = working("shop", &all).unwrap();
        assert_eq!((said.short.as_str(), said.whole.as_str()), ("2 sessions work in this project now", "Cart\nCoupon"));
        assert_eq!(working("blog", &all).unwrap().short, "1 session works in this project now");
        assert!(working("none", &all).is_none());
        assert_eq!(projects(&all, &[]), ["shop", "blog", NO_PROJECT]);
    }
}
