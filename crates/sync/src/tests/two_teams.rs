use super::*;
use crate::invites::Knock;
use iroh::endpoint::Connection;

const TWO: &str =
    "Both devices already have a team, and two teams cannot be connected. To join the other team, first remove";
const ONCE: &str = "The device that made this invite once removed this one, so this one needs a new key. To keep";

async fn refused(team: &Team, invite: &str, why: &str) {
    let error = team.join(invite).await.unwrap_err().to_string();
    assert!(error.starts_with(why), "{error}");
}

pub(super) async fn size(team: &Team) -> usize {
    team.db(|s| Ok(s.teammates("")? + 1)).await.unwrap()
}

pub(super) async fn met(a: &Team, b: &Team) {
    let has =
        async |team: &Team, id: String| team.peer(&id).await.unwrap().is_some_and(|peer| !peer.synced_at.is_empty());
    eventually("two devices to meet", async || has(a, b.id()).await && has(b, a.id()).await).await;
}

pub(super) async fn hears_of_it(gone: &Team, from: &[&Team]) {
    eventually("a removed device to hear of it", async || {
        from.iter().all(|one| held(&gone.store).refused_by(&one.id()).unwrap())
    })
    .await;
}

/// Two of one team find each other. A teammate of both can name them to each other first, and that is as good.
async fn finds(team: &Team, lost: &Team) {
    if let Err(e) = team.join(&invite(lost)).await {
        assert!(e.to_string().contains("is already in your team"), "{e}");
    }
    assert!(knows(lost, &team.id()).await);
}

/// As a changed AgentMind could do it: it forgets that it removed somebody.
async fn takes_back_alone(team: &Team) {
    sql(team, "UPDATE computer SET removed = 0".into()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_former_team_gets_nothing_from_the_new_one() {
    let net = Net::new();
    let ((ben, _), (ana, _), (eve, _)) = (net.start("ben").await, net.start("ana").await, net.start("eve").await);
    ana.join(&invite(&ben)).await.unwrap();
    met(&ana, &ben).await;
    let key = ana.id();
    ben.remove(&key).await.unwrap();
    hears_of_it(&ana, &[&ben]).await;
    eve.join(&invite(&ana)).await.unwrap();
    met(&eve, &ana).await;
    takes_back_alone(&ben).await;
    write(&ana, "new", 1).await;
    ana.tell();
    eventually("eve to have it", async || messages(&eve, "new").await == 1).await;
    // Ana would try ben again within ten seconds.
    for _ in 0..12 {
        assert!(ben.sync_with(&key).await.is_err() && ana.sync_with(&ben.id()).await.is_err());
        sleep(Duration::from_secs(1)).await;
    }
    assert_eq!((messages(&ben, "new").await, link(&ana, &ben.id()).await), (0, Some(Link::Removed)));
    assert!(!knows(&eve, &ben.id()).await && !knows(&ben, &eve.id()).await);
    assert!(
        held(&ana.store).removed().unwrap().is_empty() && held(&eve.store).removed().unwrap().is_empty(),
        "nobody was removed for that"
    );

    // Nor does it get back in by itself while ana has an open invite.
    let (_open, wrong) = (invite(&ana), write_invite(&addr(&ana), "wrong").unwrap());
    assert_eq!(knock(&ben, &ana, &wrong, 0).await, Some(REFUSED));

    // An invite of ben is a decision of two people, and works with the same key.
    ana.remove(&eve.id()).await.unwrap();
    ana.join(&invite(&ben)).await.unwrap();
    eventually("ben to have it", async || messages(&ben, "new").await == 1).await;
    assert_eq!(ana.id(), key);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_former_team_is_cut_off_also_on_an_open_line_and_when_its_refusal_comes_late() {
    let net = Net::new();
    let ((ben, running), ana, eve) = (net.start("ben").await, net.open("ana", ()).await, net.open("eve", ()).await);
    ana.join(&invite(&ben)).await.unwrap();
    ana.sync_with(&ben.id()).await.unwrap();
    running.abort();
    tokio::spawn(ana.clone().run());
    let (line, _) = ben.connect(&ana.id(), ASK).await.unwrap();
    // Ben refuses ana, and keeps this line.
    ana.db({
        let ben = ben.id();
        move |s| Ok(s.note_refusal(&ben, true)?)
    })
    .await
    .unwrap();
    eve.join(&invite(&ana)).await.unwrap();
    timeout(Duration::from_secs(5), line.closed()).await.expect("the line is closed");

    // Dan joins cy before cy heard that fay removed it.
    let ((fay, _), cy, dan) = (net.start("fay").await, net.open("cy", ()).await, net.open("dan", ()).await);
    cy.join(&invite(&fay)).await.unwrap();
    cy.sync_with(&fay.id()).await.unwrap();
    fay.remove(&cy.id()).await.unwrap();
    cy.add_peer(dan.id(), "dan".into(), addr(&dan)).await.unwrap();
    assert!(!held(&cy.store).refused_by(&fay.id()).unwrap());
    tokio::spawn(cy.clone().run());
    hears_of_it(&cy, &[&fay]).await;
    takes_back_alone(&fay).await;
    assert!(fay.sync_with(&cy.id()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn two_that_change_places_do_not_unite_their_teams() {
    let net = Net::new();
    let ((ben, _), (bob, _), (ana, _)) = (net.start("ben").await, net.start("bob").await, net.start("ana").await);
    let ((cy, _), (dan, _), (zed, _)) = (net.start("cy").await, net.start("dan").await, net.start("zed").await);
    for (first, others) in [(&ben, [&bob, &ana]), (&cy, [&dan, &zed])] {
        for other in others {
            other.join(&invite(first)).await.unwrap();
            met(other, first).await;
        }
        met(others[0], others[1]).await;
    }
    ben.remove(&ana.id()).await.unwrap();
    cy.remove(&zed.id()).await.unwrap();
    hears_of_it(&ana, &[&ben, &bob]).await;
    hears_of_it(&zed, &[&cy, &dan]).await;
    ana.join(&invite(&cy)).await.unwrap();
    zed.join(&invite(&ben)).await.unwrap();
    met(&ana, &dan).await;
    met(&zed, &bob).await;
    sleep(Duration::from_secs(3)).await;
    for (one, other) in [(&ben, &cy), (&ben, &dan), (&bob, &cy), (&bob, &dan)] {
        assert!(!knows(one, &other.id()).await && !knows(other, &one.id()).await);
    }
    for one in [&ben, &bob, &zed, &cy, &dan, &ana] {
        assert_eq!(size(one).await, 3);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_heard_of_the_old_team_before_the_refusal_does_not_count_it() {
    let net = Net::new();
    let (ben, ana, amy) = (net.open("ben", ()).await, net.open("ana", ()).await, net.open("amy", ()).await);
    let tasks = [&ben, &ana].map(|team| tokio::spawn(team.clone().run()));
    let bob = SecretKey::generate().public().to_string();
    ben.db(move |s| Ok(s.update_team(&[bob], &[])?)).await.unwrap();
    ana.join(&invite(&ben)).await.unwrap();
    met(&ana, &ben).await;
    // Before amy comes, or ana could still name her to ben as one of his team.
    ben.remove(&ana.id()).await.unwrap();
    hears_of_it(&ana, &[&ben]).await;
    // Amy is told about ben, as if ana had not heard anything.
    amy.join(&invite(&ana)).await.unwrap();
    amy.db({
        let ben = ben.id();
        move |s| Ok(s.update_team(&[ben], &[])?)
    })
    .await
    .unwrap();
    assert_eq!(size(&amy).await, 3);
    refused(&amy, &invite(&ben), TWO).await;
    assert!(matches!(amy.follow(&ben.id(), &tokio::sync::Notify::new()).await, Ok(Link::Stopped(_))));
    assert_eq!(
        (size(&amy).await, held(&amy.store).refused_by(&ben.id()).unwrap()),
        (2, false),
        "she was never removed there"
    );
    refused(&amy, &invite(&ben), TWO).await;
    tasks.iter().for_each(|task| task.abort());
}

#[tokio::test(flavor = "multi_thread")]
async fn two_teams_do_not_become_one() {
    let net = Net::new();
    let ((a, _), (b, _), (c, _), (d, _)) =
        (net.start("ana").await, net.start("ben").await, net.start("cy").await, net.start("dan").await);
    b.join(&invite(&a)).await.unwrap();
    d.join(&invite(&c)).await.unwrap();
    let open = invite(&a);
    refused(&d, &open, TWO).await;
    assert_eq!(a.invited(&open).await.unwrap(), Invited::Waiting, "it can still be used");
    assert!(!knows(&d, &a.id()).await && !knows(&a, &d.id()).await);
    let (eve, _) = net.start("eve").await;
    eve.join(&open).await.unwrap();
    met(&eve, &a).await;
    assert_eq!(size(&a).await, 3);
}

/// The inviter calls the new one at once, perhaps before that one has read that it was let in.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_that_is_joining_does_not_refuse_its_new_team() {
    let net = Net::new();
    let ((ana, _), (ben, _)) = (net.start("ana").await, net.start("ben").await);
    let joining = ben.admitting.lock().await;
    ana.add_peer(ben.id(), "ben".into(), addr(&ben)).await.unwrap();
    sleep(Duration::from_millis(500)).await;
    assert_eq!(size(&ana).await, 2, "she has a team, so nobody of another one gets in");
    ben.add_peer(ana.id(), "ana".into(), addr(&ana)).await.unwrap();
    drop(joining);
    met(&ana, &ben).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_computer_keeps_the_team_that_it_has_now() {
    let net = Net::new();
    let ((ben, _), (bob, _), (ana, _), (amy, _)) =
        (net.start("ben").await, net.start("bob").await, net.start("ana").await, net.start("amy").await);
    bob.join(&invite(&ben)).await.unwrap();
    ana.join(&invite(&ben)).await.unwrap();
    met(&ana, &ben).await;
    met(&ana, &bob).await;
    ben.remove(&ana.id()).await.unwrap();
    hears_of_it(&ana, &[&ben, &bob]).await;
    amy.join(&invite(&ana)).await.unwrap();
    met(&amy, &ana).await;
    assert!(!knows(&amy, &ben.id()).await && !knows(&amy, &bob.id()).await, "her old team is not passed on");

    let key = ana.id();
    // First as if she had not heard of it, then with what the first answer taught her.
    ana.db({
        let ben = ben.id();
        move |s| Ok(s.note_refusal(&ben, false)?)
    })
    .await
    .unwrap();
    for _ in 0..2 {
        refused(&ana, &invite(&ben), ONCE).await;
        assert!(held(&ana.store).refused_by(&ben.id()).unwrap() && ana.id() == key);
    }
    amy.sync_with(&key).await.unwrap();
    assert!(!knows(&ben, &amy.id()).await && !knows(&bob, &amy.id()).await);

    refused(&amy, &invite(&ben), TWO).await;

    // The way out: ana leaves alone, and amy follows.
    ana.remove(&amy.id()).await.unwrap();
    eventually("both to be without a team", async || size(&ana).await == 1 && size(&amy).await == 1).await;
    ana.join(&invite(&ben)).await.unwrap();
    net.moved(&ana);
    assert_ne!(ana.id(), key, "it comes back as a new device");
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
    assert!(!held(&ana.store).refused_by(&ben.id()).unwrap() && size(&ana).await == 2, "ben counts at once");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_computer_comes_back_also_when_its_first_two_tries_are_lost() {
    let net = Net::new();
    let (ben, _) = net.start("ben").await;
    let ana = net.open("ana", ()).await;
    ana.join(&invite(&ben)).await.unwrap();
    let old = ana.id();
    ben.remove(&old).await.unwrap();
    let open = invite(&ben);
    // Ben gives up on each try after `KNOCK_WAIT`, and ana has a third one. Each try holds a place at ben's door until then.
    let busy = ben.admitting.lock().await;
    let joins = tokio::spawn({
        let ana = ana.clone();
        async move { ana.join(&open).await.map_err(|e| e.to_string()) }
    });
    let places = ben.joining.available_permits();
    for _ in 0..2 {
        for at_the_door in [true, false] {
            while (ben.joining.available_permits() < places) != at_the_door {
                assert!(!joins.is_finished(), "it has tries left");
                sleep(Duration::from_millis(20)).await;
            }
        }
    }
    assert!(ana.id() == old, "nobody has told it yet that it needs a new key");
    drop(busy);
    assert_eq!(joins.await.unwrap().as_deref(), Ok("ben"));
    assert!(ana.id() != old && knows(&ben, &ana.id()).await);
}

async fn at_the_door(from: &Team, to: &Team) -> Connection {
    from.endpoint().await.unwrap().connect(addr(to), JOIN).await.unwrap()
}

pub(super) async fn knock(from: &Team, to: &Team, invite: &str, team: usize) -> Option<VarInt> {
    knocks(at_the_door(from, to).await, from, invite, team).await
}

async fn knocks(conn: Connection, from: &Team, invite: &str, team: usize) -> Option<VarInt> {
    let (_, secret) = read_invite(invite).unwrap();
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &Knock { secret, name: "x".into(), addr: addr(from), team }).await.unwrap();
    let answer = receive::<(String, bool)>(&mut rx, MAX_SHORT, MESSAGE_WAIT).await;
    if answer.is_err() {
        conn.closed().await; // The reason can come a moment later.
    }
    let code =
        [REFUSED, REMOVED, USED, RAN_OUT, TWO_TEAMS].into_iter().find(|code| crate::contact::closed_with(&conn, *code));
    assert!(answer.is_ok() != code.is_some());
    code
}

#[tokio::test(flavor = "multi_thread")]
async fn who_may_join_is_decided_after_the_knock_and_for_one_at_a_time() {
    let net = Net::new();
    let (ana, _) = net.start("ana").await;
    let (ben, eve) = (net.open("ben", ()).await, net.open("eve", ()).await);
    // Eve waits at the door while ana gets a team, and then says that she has one too.
    let (open, door) = (invite(&ana), at_the_door(&eve, &ana).await);
    sleep(Duration::from_millis(300)).await;
    let begun = Instant::now();
    ben.join(&invite(&ana)).await.unwrap();
    assert!(begun.elapsed() < Duration::from_secs(2), "a silent one holds up nobody");
    assert_eq!(knocks(door, &eve, &open, 1).await, Some(TWO_TEAMS));
    let door = at_the_door(&eve, &ana).await;
    sleep(Duration::from_millis(300)).await;
    ana.remove(&ben.id()).await.unwrap();
    assert_eq!(knocks(door, &eve, &open, 0).await, Some(REFUSED));

    for round in 0..5 {
        let (host, _) = net.start(&format!("host{round}")).await;
        let mut doors = Vec::new();
        for i in 0..4 {
            let guest = net.open(&format!("guest{round}-{i}"), ()).await;
            let open = invite(&host);
            doors.push((at_the_door(&guest, &host).await, guest, open));
        }
        let mut all = JoinSet::new();
        for (door, guest, open) in doors {
            all.spawn(async move { knocks(door, &guest, &open, 1).await });
        }
        let codes = all.join_all().await;
        assert_eq!(codes.iter().filter(|code| code.is_none()).count(), 1, "round {round}: {codes:?}");
    }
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
    finds(&ben, &ana).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_of_one_team_find_each_other_also_after_one_heard_that_the_other_does_not_know_it() {
    let net = Net::new();
    let ((ana, _), (cy, _), (ben, _)) = (net.start("ana").await, net.start("cy").await, net.start("ben").await);
    cy.join(&invite(&ana)).await.unwrap();
    ben.join(&invite(&ana)).await.unwrap();
    met(&ben, &ana).await;
    met(&ben, &cy).await;
    // The same as above, and her refusal arrives before he joins her again.
    let old = ben.id();
    ana.db({
        let old = old.clone();
        move |s| Ok(s.conn.execute("DELETE FROM computer WHERE id = ?1", [old])?)
    })
    .await
    .unwrap();
    ana.hang_up(&[old], REFUSED);
    eventually("ben to hear of it, or cy to name him to ana again", async || {
        held(&ben.store).refused_by(&ana.id()).unwrap() || knows(&ana, &ben.id()).await
    })
    .await;
    finds(&ben, &ana).await;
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

    ana.remove(&amy.id()).await.unwrap();
    ana.remove(&cy_id).await.unwrap();
    ana.join(&invite(&ben)).await.unwrap();
    met(&ana, &ben).await;
    amy.remove(&cy_id).await.unwrap();
    eventually("amy to hear that ana left", async || size(&amy).await == 1).await;
    amy.join(&invite(&ben)).await.unwrap();
    net.moved(&amy);
    met(&amy, &ben).await;
    // This one was off, and still lists ana, who kept her key, and the old amy.
    let (cy, _) = net.start("cy").await;
    net.moved(&cy);
    eventually_in(30, "ana to tell cy that it is out", async || held(&cy.store).refused_by(&ana.id()).unwrap()).await;
    let old: Vec<String> =
        cy.peers().await.unwrap().into_iter().map(|peer| peer.id).filter(|id| *id != ana.id()).collect();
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

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_that_was_removed_during_its_first_sync_leaves_that_team_behind() {
    let net = Net::new();
    let ((ben, _), (ana, _), (eve, _)) = (net.start("ben").await, net.start("ana").await, net.start("eve").await);
    ana.join(&invite(&ben)).await.unwrap();
    eventually("online", async || link(&ana, &ben.id()).await.is_some_and(|link| link.online())).await;
    met(&ana, &ben).await;
    // As in the middle of a long first sync: they talk, and not everything has arrived.
    sql(&ana, "UPDATE computer SET synced_at = ''".into()).await;
    ben.remove(&ana.id()).await.unwrap();
    eventually("ana to hear of it", async || link(&ana, &ben.id()).await == Some(Link::Removed)).await;
    assert_eq!(size(&ana).await, 1);
    eve.join(&invite(&ana)).await.unwrap();
    met(&eve, &ana).await;
    takes_back_alone(&ben).await;
    write(&ana, "new", 1).await;
    ana.tell();
    sleep(Duration::from_secs(12)).await; // Ana would try ben again within ten seconds.
    assert_eq!((messages(&ben, "new").await, knows(&eve, &ben.id()).await), (0, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_before_the_other_one_stored_the_answer_shuts_nobody_out() {
    let net = Net::new();
    let ((ben, _), (ana, running)) = (net.start("ben").await, net.start("ana").await);
    ana.join(&invite(&ben)).await.unwrap();
    met(&ana, &ben).await;
    // Ana's graph is lost, and ben hears that she does not know him.
    stop(ana, running).await;
    let ana = net.open("ana", ()).await;
    sql(&ana, "DELETE FROM computer".into()).await;
    tokio::spawn(ana.clone().run());
    net.moved(&ana);
    eventually_in(30, "ben to hear of it", async || held(&ben.store).refused_by(&ana.id()).unwrap()).await;
    // She joins with ben's invite, and he calls her a moment before his answer is stored.
    ben.add_peer(ana.id(), "ana".into(), addr(&ana)).await.unwrap();
    sleep(Duration::from_millis(500)).await;
    ana.add_peer(ben.id(), "ben".into(), addr(&ben)).await.unwrap();
    let online = async |one: &Team, other: String| link(one, &other).await == Some(Link::Online);
    eventually_in(30, "both to be online", async || online(&ana, ben.id()).await && online(&ben, ana.id()).await).await;
}
