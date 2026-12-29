//! What the person wrote before, for Up in the box.

use super::Drafts;
use crate::graph::{Own, is_ours};
use crate::mention;
use crate::pictures::{hides, noted, split};

/// So many texts that were never sent are kept for each box.
const MOST: usize = 20;

/// To know a message again: how many pictures it has, and its words without what stands below them.
fn same(own: &Own) -> (usize, String) {
    let text = noted(&own.text);
    let (count, words) = split(&text);
    let words = mention::sentence(words).split_whitespace().collect::<Vec<_>>().join(" ");
    (count + own.pictures.map_or(0, |(_, count)| count), words)
}

/// The latest first, behind the `draft` that stands in the box. `known` are from the record and the queue, `sent` left this
/// window and may not be there yet, and `aside` were never sent. Slow, because of the filter.
pub fn before(draft: String, known: Vec<Own>, sent: Vec<(i64, String)>, aside: Vec<(i64, String)>) -> Vec<Own> {
    let own = |(at, text)| Own { at, text, pictures: None };
    let known: Vec<_> = known.into_iter().map(|own| (same(&own), own)).collect();
    let sent = sent.into_iter().map(own).filter(|own| !hides(&own.text) && !is_ours(&own.text));
    let sent = sent.map(|own| (same(&own), own));
    let sent = sent.filter(|(words, own)| !known.iter().any(|(other, known)| other == words && known.at >= own.at));
    let mut all: Vec<_> = sent.collect();
    all.extend(known);
    // Last, because the message that took the place of a draft can have left in the same second.
    all.extend(aside.into_iter().map(own).map(|own| (same(&own), own)));
    all.sort_by_key(|(_, own)| std::cmp::Reverse(own.at));
    let draft = own((0, draft));
    all.insert(0, (same(&draft), draft));
    // Of two pictures without words nobody knows here whether they are the same.
    all.dedup_by(|(now, _), (later, _)| now == later && !(now.0 > 0 && now.1.is_empty()));
    all.into_iter().map(|(_, own)| own).collect()
}

impl Drafts {
    /// Those that this window sent and the record may not have yet, and those that were never sent. The latest first.
    pub fn written(&self, key: &str) -> [Vec<(i64, String)>; 2] {
        let sent = self.sent.get(key).into_iter().flatten().filter(|sent| sent.here);
        let aside = self.aside.get(key).into_iter().flatten();
        [sent.map(|sent| (sent.at, sent.text.clone())).rev().collect(), aside.cloned().rev().collect()]
    }

    /// An earlier message takes the place of the draft, which is not lost.
    pub fn set_aside(&mut self, key: &str, text: String, now: i64) {
        let draft = self.text(key).to_string();
        self.write(key, text);
        if !draft.trim().is_empty() {
            self.sent_again(key, &draft);
            let aside = self.aside.entry(key.into()).or_default();
            aside.push((now, draft));
            aside.drain(..aside.len().saturating_sub(MOST));
        }
    }

    pub(super) fn sent_again(&mut self, key: &str, text: &str) {
        if let Some(aside) = self.aside.get_mut(key) {
            aside.retain(|(_, one)| one != text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Choice, QUOTED};

    fn own(at: i64, text: &str) -> Own {
        Own { at, text: text.into(), pictures: None }
    }

    #[test]
    fn the_latest_comes_first_and_the_same_words_in_a_row_once() {
        let texts = |all: Vec<Own>| all.into_iter().map(|own| own.text).collect::<Vec<_>>();
        let known = vec![own(40, "Now the docs"), own(30, "Why?"), own(20, "Why?"), own(10, "Add coupons")];
        let sent = [(50, "Then this"), (39, "Now  the docs"), (38, "password=zebrafish1"), (37, "Continue")];
        let sent = sent.map(|(at, text)| (at, text.to_string())).to_vec();
        let all = before("Half".into(), known.clone(), sent, vec![(35, "Never sent".into())]);
        assert_eq!(texts(all), ["Half", "Then this", "Now the docs", "Never sent", "Why?", "Add coupons"]);
        assert_eq!(texts(before("Now the docs".into(), known, vec![], vec![]))[1], "Why?");

        let again = before(String::new(), vec![own(5, "Why?")], vec![(5, "Why?".into())], vec![(5, "Half".into())]);
        assert_eq!(texts(again), ["", "Why?", "Half"], "all in one second");

        // The record says only that there was a picture, and the queue has the quotes of the sessions.
        let copy = [format!("/none/pictures/agentmind-{}.png", "0".repeat(32))];
        let known = Own { pictures: Some((7, 1)), ..own(20, &format!("See @Cart\n\n@Cart\n{QUOTED}\n> session: b")) };
        let sent = vec![(19, crate::pictures::with("See @Cart", &copy))];
        assert_eq!(before(String::new(), vec![known], sent, vec![]).len(), 2);
        let bare = |key| Own { pictures: Some((key, 1)), ..own(key, "") };
        assert_eq!(before(String::new(), vec![bare(2), bare(1)], vec![], vec![]).len(), 3, "two pictures");
    }

    #[test]
    fn a_draft_that_an_earlier_message_replaced_is_kept_until_it_is_sent() {
        let mut drafts = Drafts::default();
        drafts.write("a", "Half password=zebrafish1".into());
        drafts.set_aside("a", "Why not?".into(), 5);
        assert_eq!(drafts.text("a"), "Why not?");
        let kept = drafts.kept();
        assert_eq!(kept.written("a")[1], [(5, "Half password=[secret removed: password]".into())], "over a restart");
        drafts.leave("a", "Why not?".into(), Vec::new(), false, Choice::default(), 6);
        let [sent, aside] = drafts.written("a");
        assert_eq!((sent, aside.len()), (vec![(6, "Why not?".into())], 1));
        drafts.leave("a", "Half password=zebrafish1".into(), Vec::new(), false, Choice::default(), 7);
        assert!(drafts.written("a")[1].is_empty());
        for n in 0..30 {
            drafts.write("a", format!("Draft {n}"));
            drafts.set_aside("a", String::new(), n);
        }
        drafts.move_to("a", "b");
        assert_eq!((drafts.written("a")[1].len(), drafts.written("b")[1].len()), (0, MOST));
        drafts.drop_all(&["b".into()]);
        assert!(drafts.written("b")[1].is_empty());
    }
}
