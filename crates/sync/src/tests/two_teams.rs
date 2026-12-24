//! Who may join whom: one team never becomes part of another one.

use super::*;
use crate::invites::Knock;

const TWO: &str = "Both computers already have a team, and two teams cannot be connected. To join the other team, first remove";
const ONCE: &str = "The computer that made this invite once removed this one. It can come back only without its present team. To join";

async fn refused(team: &Team, invite: &str, why: &str) {
    let error = team.join(invite).await.unwrap_err().to_string();
    assert!(error.starts_with(why), "{error}");
}

/// The size of its team, with itself.
async fn size(team: &Team) -> usize {
    team.db(|s| Ok(s.teammates("")? + 1)).await.unwrap()
}

/// Both have everything of the other one.
async fn met(a: &Team, b: &Team) {
    let has = async |team: &Team, id: String| team.peer(&id).await.unwrap().is_some_and(|peer| !peer.synced_at.is_empty());
    eventually("two computers to meet", async || has(a, b.id()).await && has(b, a.id()).await).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_teams_do_not_become_one() {
    let net = Net::new();
    let ((a, _), (b, _), (c, _), (d, _)) = (net.start("ana").await, net.start("ben").await, net.start("cy").await, net.start("dan").await);
    b.join(&invite(&a)).await.unwrap();
    d.join(&invite(&c)).await.unwrap();
    let open = invite(&a);
    refused(&d, &open, TWO).await;
    assert_eq!(a.invited(&open).await.unwrap(), Invited::Waiting, "it can still be used");
    assert!(!knows(&d, &a.id()).await && !knows(&a, &d.id()).await);
    net.start("eve").await.0.join(&open).await.unwrap();
    assert_eq!(size(&a).await, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_computer_keeps_the_team_that_it_has_now() {
    let net = Net::new();
    let ((ben, _), (bob, _), (ana, _), (amy, _)) = (net.start("ben").await, net.start("bob").await, net.start("ana").await, net.start("amy").await);
    bob.join(&invite(&ben)).await.unwrap();
    ana.join(&invite(&ben)).await.unwrap();
    met(&ana, &ben).await;
    met(&ana, &bob).await;
    ben.remove(&ana.id()).await.unwrap();
    amy.join(&invite(&ana)).await.unwrap();
    met(&amy, &ana).await;
    eventually("amy to list computers that she never met", async || knows(&amy, &ben.id()).await && knows(&amy, &bob.id()).await).await;
    eventually("both to tell her that they do not know her", async || size(&amy).await == 2).await;
    assert!(!held(&amy.store).refused_by(&ben.id()).unwrap(), "she was never removed there");

    let key = ana.id();
    // First as if she had not heard of it, then with what the first answer taught her.
    ana.db({ let ben = ben.id(); move |s| Ok(s.note_refusal(&ben, false)?) }).await.unwrap();
    for _ in 0..2 {
        refused(&ana, &invite(&ben), ONCE).await;
        assert!(held(&ana.store).refused_by(&ben.id()).unwrap() && ana.id() == key);
    }
    amy.sync_with(&key).await.unwrap();
    assert!(!knows(&ben, &amy.id()).await && !knows(&bob, &amy.id()).await);

    refused(&amy, &invite(&ben), TWO).await;
    // The same before ben answered her. He would answer again only minutes later, so that is put back.
    amy.db({ let ben = ben.id(); move |s| Ok(s.note_refusal(&ben, false)?) }).await.unwrap();
    refused(&amy, &invite(&ben), TWO).await;
    amy.db({ let ben = ben.id(); move |s| Ok(s.note_unheard(&ben)?) }).await.unwrap();

    // The way out: ana leaves alone, and amy follows.
    ana.remove(&amy.id()).await.unwrap();
    eventually("both to be without a team", async || size(&ana).await == 1 && size(&amy).await == 1).await;
    ana.join(&invite(&ben)).await.unwrap();
    net.moved(&ana);
    assert_ne!(ana.id(), key, "it comes back as a new computer");
    met(&ana, &ben).await;
    amy.join(&invite(&ben)).await.unwrap();
    net.moved(&amy);
    met(&amy, &ben).await;
    eventually("all four to be one team", async || size(&ben).await == 4 && size(&bob).await == 4).await;
    assert!(knows(&ben, &bob.id()).await && knows(&amy, &ana.id()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_computer_without_a_team_comes_back_although_it_had_not_heard() {
    let net = Net::new();
    let (ben, _) = net.start("ben").await;
    let ana = net.open("ana", ()).await;
    ana.join(&invite(&ben)).await.unwrap();
    ana.sync_with(&ben.id()).await.unwrap();
    let old = ana.id();
    ben.remove(&old).await.unwrap();
    assert!(!held(&ana.store).refused_by(&ben.id()).unwrap());
    ana.join(&invite(&ben)).await.unwrap();
    assert!(ana.id() != old && knows(&ben, &ana.id()).await);
}

/// The code that a computer is turned away with, or None when it is let in.
async fn knock(from: &Team, to: &Team, invite: &str, team: usize) -> Option<VarInt> {
    let (_, secret) = read_invite(invite).unwrap();
    let conn = from.endpoint().await.unwrap().connect(addr(to), JOIN).await.unwrap();
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &Knock { secret, name: "x".into(), addr: addr(from), team }).await.unwrap();
    let answer = receive::<(String, bool)>(&mut rx, MAX_SHORT, MESSAGE_WAIT).await;
    let code = [REFUSED, REMOVED, USED, RAN_OUT, TWO_TEAMS].into_iter().find(|code| crate::contact::closed_with(&conn, *code));
    assert!(answer.is_ok() != code.is_some());
    code
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_valid_invite_tells_that_there_is_a_team() {
    let net = Net::new();
    let (ana, _) = net.start("ana").await;
    let gone = net.open("gone", ()).await;
    gone.join(&invite(&ana)).await.unwrap();
    ana.remove(&gone.id()).await.unwrap();
    let ben = net.open("ben", ()).await;
    let used = invite(&ana);
    ben.join(&used).await.unwrap();
    let old = invite(&ana);
    held(&ana.invites).get_mut(&read_invite(&old).unwrap().1).unwrap().at -= INVITE_LIFE;
    let (open, wrong) = (invite(&ana), write_invite(&addr(&ana), "wrong").unwrap());

    let eve = net.open("eve", ()).await;
    for (invite, code) in [(&wrong, REFUSED), (&used, USED), (&old, RAN_OUT), (&open, TWO_TEAMS)] {
        assert_eq!(knock(&eve, &ana, invite, 1).await, Some(code));
    }
    assert_eq!(knock(&gone, &ana, &open, 1).await, Some(REMOVED));
    assert_eq!(ana.invited(&open).await.unwrap(), Invited::Waiting);

    // A member gets in with any secret, but only its own invite says so.
    assert_eq!(knock(&ben, &ana, &wrong, 0).await, None);
    assert_eq!(ana.invited(&open).await.unwrap(), Invited::Waiting);
    assert_eq!(knock(&ben, &ana, &open, 0).await, None);
    assert_eq!(ana.invited(&open).await.unwrap(), Invited::Member);
    assert_eq!(ana.cancel(&open).await.unwrap(), Invited::Member);
    assert_eq!(ana.cancel(&open).await.unwrap(), Invited::Ended);
    let ended = invite(&ana);
    assert_eq!(knock(&ben, &ana, &ended, 0).await, None);
    held(&ana.invites).get_mut(&read_invite(&ended).unwrap().1).unwrap().at -= INVITE_LIFE;
    assert_eq!(ana.invited(&ended).await.unwrap(), Invited::Ended);
    assert_eq!(ana.cancel(&ended).await.unwrap(), Invited::Member);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_of_one_team_find_each_other_although_only_one_still_knows_the_other() {
    let net = Net::new();
    let ((ana, _), (cy, _), (ben, _)) = (net.start("ana").await, net.start("cy").await, net.start("ben").await);
    cy.join(&invite(&ana)).await.unwrap();
    ben.join(&invite(&ana)).await.unwrap();
    met(&ben, &ana).await;
    // As if ana's graph came from an old backup, in which there is only cy.
    let old = ben.id();
    ana.db(move |s| Ok(s.conn.execute("DELETE FROM computer WHERE id = ?1", [old])?)).await.unwrap();
    assert!(!knows(&ana, &ben.id()).await);
    ben.join(&invite(&ana)).await.unwrap();
    assert!(knows(&ana, &ben.id()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_team_moves_into_another_one_computer_after_the_other() {
    let net = Net::new();
    let ((ben, _), (bob, _)) = (net.start("ben").await, net.start("bob").await);
    bob.join(&invite(&ben)).await.unwrap();
    let ((ana, _), (amy, _), (cy, running)) = (net.start("ana").await, net.start("amy").await, net.start("cy").await);
    for new in [&amy, &cy] {
        new.join(&invite(&ana)).await.unwrap();
        met(new, &ana).await;
    }
    met(&amy, &cy).await;
    let cy_id = cy.id();
    stop(cy, running).await;

    // The first one removes all others.
    ana.remove(&amy.id()).await.unwrap();
    ana.remove(&cy_id).await.unwrap();
    ana.join(&invite(&ben)).await.unwrap();
    met(&ana, &ben).await;
    // The next one removes only who has not joined yet.
    amy.remove(&cy_id).await.unwrap();
    eventually("amy to hear that ana left", async || size(&amy).await == 1).await;
    amy.join(&invite(&ben)).await.unwrap();
    net.moved(&amy);
    met(&amy, &ben).await;
    // This one was off, and still lists ana, who kept her key, and the old amy.
    let (cy, _) = net.start("cy").await;
    net.moved(&cy);
    eventually_in(30, "ana to tell cy that it is out", async || held(&cy.store).refused_by(&ana.id()).unwrap()).await;
    let old: Vec<String> = cy.peers().await.unwrap().into_iter().map(|peer| peer.id).filter(|id| *id != ana.id()).collect();
    assert_eq!(old.len(), 1);
    cy.remove(&old[0]).await.unwrap();
    cy.join(&invite(&ben)).await.unwrap();
    net.moved(&cy);
    met(&cy, &ben).await;
    let everybody = [&ben, &bob, &ana, &amy, &cy];
    for one in everybody {
        eventually_in(30, "everybody to know everybody", async || {
            for other in everybody.iter().filter(|other| other.id() != one.id()) {
                if !knows(one, &other.id()).await {
                    return false;
                }
            }
            size(one).await == 5
        })
        .await;
    }
}
