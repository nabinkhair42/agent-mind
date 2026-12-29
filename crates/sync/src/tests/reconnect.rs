use super::two_teams::{hears_of_it, knock, met, size};
use super::*;
use crate::invites::Knock;

const REMOVED_HERE: &str =
    "The device that made this invite was removed from the team. Make the invite on this device instead.";

/// A real invite, which can come with a new key.
async fn new_invite(net: &Net, team: &Team) -> String {
    let invite = team.invite().await.unwrap();
    net.moved(team);
    invite
}

async fn removed(team: &Team) -> Vec<String> {
    team.db(|s| Ok(s.removed()?)).await.unwrap()
}

async fn is_told(team: &Team, invite: &str, why: &str) {
    let error = team.join(invite).await.unwrap_err().to_string();
    assert!(error.starts_with(why), "{error}");
}

/// Two that were one team until each removed the other, while they could not hear of it.
async fn apart(net: &Net) -> [Arc<Team>; 2] {
    let (ana, ben) = (net.open("ana", ()).await, net.open("ben", ()).await);
    let running = tokio::spawn(ben.clone().run());
    ana.join(&invite(&ben)).await.unwrap();
    ana.sync_with(&ben.id()).await.unwrap();
    running.abort();
    ana.remove(&ben.id()).await.unwrap();
    ben.remove(&ana.id()).await.unwrap();
    for team in [&ana, &ben] {
        tokio::spawn(team.clone().run());
    }
    [ana, ben]
}

#[tokio::test(flavor = "multi_thread")]
async fn two_that_removed_each_other_connect_again_when_both_want_it() {
    let net = Net::new();
    let [ana, ben] = apart(&net).await;
    let old = [ana.id(), ben.id()];
    write(&ana, "before", 1).await;
    is_told(&ana, &new_invite(&net, &ben).await, REMOVED_HERE).await;
    assert_eq!([ana.id(), ben.id()], old, "nothing has a new key for that");
    let open = new_invite(&net, &ana).await;
    let key = ana.id();
    assert_ne!(key, old[0]);
    new_invite(&net, &ana).await;
    assert_eq!((ana.id(), ana.invited(&open).await.unwrap()), (key, Invited::Waiting));
    ben.join(&open).await.unwrap();
    net.moved(&ben);
    met(&ana, &ben).await;
    eventually("ben to have what ana wrote", async || messages(&ben, "before").await == 1).await;

    // Both old keys stay out, also when somebody names them.
    let named = hello(&old, &[]);
    ana.learn(&ben.id(), named).await.unwrap();
    for team in [&ana, &ben] {
        assert_eq!((size(team).await, removed(team).await.len()), (2, 2));
        assert!(!knows(team, &old[0]).await && !knows(team, &old[1]).await);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_was_refused_and_then_removed_the_other_needs_no_second_try() {
    let net = Net::new();
    let ((ana, _), (ben, _)) = (net.start("ana").await, net.start("ben").await);
    ana.join(&invite(&ben)).await.unwrap();
    met(&ana, &ben).await;
    ben.remove(&ana.id()).await.unwrap();
    hears_of_it(&ana, &[&ben]).await;
    ana.remove(&ben.id()).await.unwrap();
    let key = ana.id();
    let open = new_invite(&net, &ana).await;
    assert_ne!(ana.id(), key);
    ben.join(&open).await.unwrap();
    net.moved(&ben);
    met(&ana, &ben).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_came_back_and_is_removed_before_the_two_talked_hears_of_it() {
    let net = Net::new();
    let ((ben, _), ana) = (net.start("ben").await, net.open("ana", ()).await);
    ana.join(&invite(&ben)).await.unwrap();
    ana.sync_with(&ben.id()).await.unwrap();
    let old = ana.id();
    for _ in 0..2 {
        ben.remove(&ana.id()).await.unwrap();
        assert!(matches!(ana.follow(&ben.id(), &tokio::sync::Notify::new()).await, Ok(Link::Removed)));
        assert!(held(&ana.store).refused_by(&ben.id()).unwrap());
        assert_eq!(size(&ana).await, 1);
        if ana.id() == old {
            ana.join(&invite(&ben)).await.unwrap();
            net.moved(&ana);
            assert!(ana.id() != old && size(&ana).await == 2);
        }
    }
    let eve = net.open("eve", ()).await;
    tokio::spawn(ana.clone().run());
    eve.join(&invite(&ana)).await.unwrap();
    assert_eq!(held(&ana.store).former().unwrap(), [ben.id()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_new_key_is_made_when_only_one_removed_the_other() {
    let net = Net::new();
    let ((ana, _), (ben, _)) = (net.start("ana").await, net.start("ben").await);
    ben.join(&invite(&ana)).await.unwrap();
    met(&ana, &ben).await;
    ana.remove(&ben.id()).await.unwrap();
    let keys = (ana.id(), ben.id());
    is_told(&ana, &new_invite(&net, &ben).await, REMOVED_HERE).await;
    let open = new_invite(&net, &ana).await;
    assert_eq!((ana.id(), ben.id()), keys);
    ben.join(&open).await.unwrap();
    assert_ne!(ben.id(), keys.1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_with_a_team_keeps_its_key_and_is_told_how_to_get_a_new_one() {
    let net = Net::new();
    let [ana, ben] = apart(&net).await;
    let (cy, _) = net.start("cy").await;
    cy.join(&invite(&ana)).await.unwrap();
    met(&ana, &cy).await;
    let key = ana.id();
    is_told(&ana, &new_invite(&net, &ben).await, REMOVED_HERE).await;
    let from_ana = new_invite(&net, &ana).await;
    assert_eq!(ana.id(), key, "cy knows no other key");
    is_told(&ben, &from_ana, REMOVED_HERE).await;
    let from_ben = new_invite(&net, &ben).await;
    is_told(&ana, &from_ben, "The device that made this invite once removed this one, so this one needs a new key.")
        .await;
    assert!(ana.id() == key && size(&ana).await == 2);

    // What the sentence says: another one of the team removes it and takes it in again.
    cy.remove(&key).await.unwrap();
    hears_of_it(&ana, &[&cy]).await;
    ana.join(&invite(&cy)).await.unwrap();
    net.moved(&ana);
    assert_ne!(ana.id(), key);
    met(&ana, &cy).await;
    ana.join(&from_ben).await.unwrap();
    met(&ana, &ben).await;
    met(&cy, &ben).await;
    for team in [&ana, &ben, &cy] {
        assert_eq!(size(team).await, 3);
        assert!(!knows(team, &key).await);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stolen_key_that_was_removed_stays_out() {
    let net = Net::new();
    let ((ana, _), (cy, _)) = (net.start("ana").await, net.start("cy").await);
    let (eve, _) = net.start("eve").await;
    eve.join(&invite(&ana)).await.unwrap();
    cy.join(&invite(&ana)).await.unwrap();
    for one in [&eve, &cy] {
        met(one, &ana).await;
    }
    met(&eve, &cy).await;
    let (stolen, seen) = (eve.id(), invite(&ana));
    ana.remove(&stolen).await.unwrap();
    eventually("cy to hear of it", async || removed(&cy).await.contains(&stolen)).await;
    for one in [&ana, &cy] {
        eve.remove(&one.id()).await.unwrap();
    }
    for one in [&ana, &cy] {
        // An invite with the stolen key under a name that everybody knows, an invite from before, and none.
        is_told(one, &invite(&eve), REMOVED_HERE).await;
        assert!(!knows(one, &stolen).await);
        let _open = invite(one);
        for secret in [seen.clone(), write_invite(&addr(one), "wrong").unwrap()] {
            assert_eq!(knock(&eve, one, &secret, 0).await, Some(REFUSED));
        }
    }
    // It names itself and is named by a member, before and after the news of its removal.
    for (added, gone) in
        [(vec![stolen.clone()], vec![]), (vec![stolen.clone()], vec![stolen.clone()]), (vec![stolen.clone()], vec![])]
    {
        ana.learn(&cy.id(), hello(&added, &gone)).await.unwrap();
        assert!(!knows(&ana, &stolen).await);
    }
    assert!(removed(&ana).await.contains(&stolen) && removed(&cy).await.contains(&stolen));
    // Using its invite changed nothing for ana's team, and did not even contact it.
    assert!(!held(&ana.store).refused_by(&stolen).unwrap());
    let key = ana.id();
    new_invite(&net, &ana).await;
    assert_eq!((ana.id(), size(&ana).await), (key, 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_former_team_does_not_come_along_when_two_connect_again() {
    let net = Net::new();
    let ((ana, _), (ben, _), (cy, _)) = (net.start("ana").await, net.start("ben").await, net.start("cy").await);
    for one in [&ana, &ben] {
        one.join(&invite(&cy)).await.unwrap();
        met(one, &cy).await;
    }
    met(&ana, &ben).await;
    let old = ana.id();
    cy.remove(&old).await.unwrap();
    hears_of_it(&ana, &[&cy, &ben]).await;
    ana.remove(&ben.id()).await.unwrap();
    cy.remove(&ben.id()).await.unwrap();
    hears_of_it(&ben, &[&cy]).await;
    assert!(!knows(&ben, &old).await);
    assert_eq!((size(&ana).await, size(&ben).await), (1, 1));

    let open = new_invite(&net, &ana).await;
    ben.join(&open).await.unwrap();
    net.moved(&ben);
    met(&ana, &ben).await;
    // Cy forgets both removals, as a changed AgentMind could.
    sql(&cy, "UPDATE computer SET removed = 0".into()).await;
    write(&ana, "new", 1).await;
    ana.tell();
    eventually("ben to have it", async || messages(&ben, "new").await == 1).await;
    sleep(Duration::from_secs(12)).await; // Each one would try cy again within ten seconds.
    assert_eq!((messages(&cy, "new").await, size(&ana).await, size(&ben).await), (0, 2, 2));
    assert!(!knows(&cy, &ana.id()).await && !knows(&cy, &ben.id()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_that_is_joining_lets_nobody_else_in() {
    let net = Net::new();
    let ((ana, _), cy) = (net.start("ana").await, net.open("cy", ()).await);
    // Someone with a team who answers slowly.
    let slow = net.open("slow", ()).await;
    let answering = slow.bound();
    tokio::spawn(async move {
        let conn = answering.accept().await.unwrap().await.unwrap();
        let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
        let knock: Knock = receive(&mut rx, MAX_SHORT, MESSAGE_WAIT).await.unwrap();
        assert_eq!(knock.team, 0);
        sleep(Duration::from_secs(1)).await;
        send(&mut tx, &("slow", false)).await.unwrap();
        conn.closed().await;
    });
    let (open, to_slow) = (invite(&ana), write_invite(&addr(&slow), "any").unwrap());
    let (joined, let_in) = tokio::join!(ana.join(&to_slow), async {
        sleep(Duration::from_millis(400)).await;
        knock(&cy, &ana, &open, 1).await
    });
    joined.unwrap();
    assert_eq!(let_in, Some(TWO_TEAMS));
    assert!(knows(&ana, &slow.id()).await && !knows(&ana, &cy.id()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_that_join_each_other_at_the_same_moment_become_one_team() {
    let net = Net::new();
    let ((ana, _), (ben, _)) = (net.start("ana").await, net.start("ben").await);
    let (from_ana, from_ben) = (invite(&ana), invite(&ben));
    let (a, b) = tokio::join!(ana.join(&from_ben), ben.join(&from_ana));
    assert!(a.is_ok() && b.is_ok(), "{a:?} {b:?}");
    met(&ana, &ben).await;
}

/// Ben has a team, and lets in ana, who does not hear of it.
async fn unanswered(net: &Net) -> ([Arc<Team>; 3], String) {
    let ((ana, _), (ben, _), (bob, _)) = (net.start("ana").await, net.start("ben").await, net.start("bob").await);
    bob.join(&invite(&ben)).await.unwrap();
    met(&bob, &ben).await;
    let open = invite(&ben);
    assert_eq!(knock(&ana, &ben, &open, 0).await, None);
    assert!(knows(&ben, &ana.id()).await && !knows(&ana, &ben.id()).await);
    // He calls her, and she does not know him.
    eventually("ben not to count ana", async || size(&ben).await == 2).await;
    ([ana, ben, bob], open)
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_missed_the_answer_gets_in_with_the_same_invite() {
    let net = Net::new();
    let ([ana, ben, bob], open) = unanswered(&net).await;
    ana.join(&open).await.unwrap();
    met(&ana, &ben).await;
    met(&ana, &bob).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_missed_the_answer_does_not_bring_the_team_that_it_found_meanwhile() {
    let net = Net::new();
    let ([ana, ben, bob], _) = unanswered(&net).await;
    let (cy, _) = net.start("cy").await;
    ana.join(&invite(&cy)).await.unwrap();
    met(&ana, &cy).await;
    is_told(&ana, &invite(&ben), "Both devices already have a team").await;
    assert!(!knows(&ana, &ben.id()).await && !knows(&cy, &ben.id()).await && !knows(&bob, &cy.id()).await);
    assert_eq!((size(&ana).await, size(&ben).await), (2, 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_gets_a_team_between_two_tries_does_not_bring_it() {
    let net = Net::new();
    let ((ana, _), (cy, _), (bob, _)) = (net.start("ana").await, net.start("cy").await, net.start("bob").await);
    let ben = net.open("ben", ()).await;
    ben.join(&invite(&bob)).await.unwrap();
    let (from_ana, from_ben) = (invite(&ana), invite(&ben));
    let (joined, _) = tokio::join!(ana.join(&from_ben), async {
        // Ben stores her, and his answer is lost.
        let conn = loop {
            let conn = ben.bound().accept().await.unwrap().await.unwrap();
            if conn.alpn() == JOIN {
                break conn; // The others are bob, who calls.
            }
        };
        let (_tx, mut rx) = conn.accept_bi().await.unwrap();
        let first: Knock = receive(&mut rx, MAX_SHORT, MESSAGE_WAIT).await.unwrap();
        assert_eq!(first.team, 0);
        ben.add_peer(ana.id(), first.name, first.addr).await.unwrap();
        conn.close(VarInt::from_u32(0), b"");
        tokio::spawn(ben.clone().run());
        cy.join(&from_ana).await.unwrap();
    });
    let error = joined.unwrap_err().to_string();
    assert!(error.starts_with("Both devices already have a team"), "{error}");
    assert!(!knows(&ana, &ben.id()).await && !knows(&cy, &ben.id()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_from_there_while_the_network_opens_here_holds_up_nothing() {
    let net = Net::new();
    let ((ana, _), ben) = (net.start("ana").await, net.open("ben", ()).await);
    ben.join(&invite(&ana)).await.unwrap();
    ben.sync_with(&ana.id()).await.unwrap();
    let id = ana.id();
    let opening = ben.net.lock().await;
    let called = Arc::new(tokio::sync::Notify::new());
    let (team, there, calls) = (ben.clone(), id.clone(), called.clone());
    tokio::spawn(async move { drop(team.follow(&there, &calls).await) });
    // The first try waits for the network by then, and after that the second one too.
    sleep(Duration::from_millis(300)).await;
    called.notify_one();
    sleep(Duration::from_millis(300)).await;
    drop(opening);
    eventually("ben to be online", async || link(&ben, &id).await == Some(Link::Online)).await;
}
