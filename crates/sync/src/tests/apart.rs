//! A person breaks the connection to a computer of the team, and connects it again.

use super::*;

/// How `team` stands with `other`.
async fn stands(team: &Team, other: &str) -> Link {
    team.computers().await.unwrap().into_iter().find(|near| near.peer.id == other).unwrap().link
}

async fn both_online(ana: &Team, ben: &Team) {
    eventually("both to be online", async || {
        stands(ana, &ben.id()).await == Link::Online && stands(ben, &ana.id()).await == Link::Online
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disconnected_computer_gets_and_gives_nothing_until_the_person_connects_it_again() {
    let net = Net::new();
    let app = App::default();
    let ana = net.open("ana", app.clone()).await;
    let running = tokio::spawn(ana.clone().run());
    let (ben, _) = net.start("ben").await;
    ben.join(&invite(&ana)).await.unwrap();
    both_online(&ana, &ben).await;
    let [a, b] = [ana.id(), ben.id()];
    let (open, _) = ben.connect(&a, ASK).await.unwrap();
    let (own, _) = ana.connect(&b, ASK).await.unwrap();
    let news = ana.changes();

    ana.disconnect(&b).await.unwrap();
    assert!(news.has_changed().unwrap(), "the window hears of it");
    assert_eq!(stands(&ana, &b).await, Link::Disconnected, "at once");
    timeout(Duration::from_secs(2), open.closed()).await.expect("the open connection must close at once");
    eventually("ben to know who did it", async || stands(&ben, &a).await == Link::DisconnectedThere).await;
    let turned_away = ana.admitted(&own).await;
    assert!(
        matches!(turned_away, Err(Error::Cut { link: Link::Disconnected, .. })),
        "such a call is no problem to write down"
    );
    write(&ana, "of ana", 3).await;
    write(&ben, "of ben", 3).await;
    // Neither side gets through, whoever begins.
    for (team, other) in [(&ana, &b), (&ben, &a)] {
        assert!(team.sync_with(other).await.unwrap_err().to_string().contains("is not connected"));
        assert!(
            matches!(team.follow_up(other, "r1", "s", "hi", &Choice::default()).await, Delivery::NotSent(link) if link.apart())
        );
        assert!(team.new_task(other, "r2", "claude", "/work/shop", "hi", &Choice::default()).await.is_err());
        assert!(team.changed_files(other, "s", Scope::Session).await.is_err());
        assert!(team.reconnect("nobody").await.is_err());
    }
    // Knocking like a member that comes again does not help, nor does waking up.
    let secret = write_invite(&addr(&ana), "made up").unwrap();
    assert!(ben.join(&secret).await.unwrap_err().to_string().contains("Press Reconnect there"));
    ben.reconnect(&a).await.unwrap();
    ben.woke_up();
    sleep(Duration::from_secs(1)).await;
    assert_eq!((messages(&ana, "of ben").await, messages(&ben, "of ana").await), (0, 0));
    assert!(app.0.lock().unwrap().is_empty());
    assert_eq!((stands(&ana, &b).await, stands(&ben, &a).await), (Link::Disconnected, Link::DisconnectedThere));

    // It outlasts a restart.
    stop(ana, running).await;
    let ana = net.open("ana", app.clone()).await;
    tokio::spawn(ana.clone().run());
    ben.woke_up();
    sleep(Duration::from_secs(1)).await;
    assert_eq!((stands(&ana, &b).await, messages(&ana, "of ben").await), (Link::Disconnected, 0));

    ana.reconnect(&b).await.unwrap();
    both_online(&ana, &ben).await;
    eventually("both to have the news", async || {
        messages(&ana, "of ben").await == 3 && messages(&ben, "of ana").await == 3
    })
    .await;
    assert_eq!(
        (ana.id(), ben.id(), ana.peers().await.unwrap().len()),
        (a.clone(), b, 1),
        "no new key, and nobody is there twice"
    );
    assert_eq!(ben.follow_up(&a, "r3", "s", "hi", &Choice::default()).await, Delivery::Done);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_invite_and_a_removal_also_end_a_broken_connection() {
    let net = Net::new();
    let ((ana, _), (ben, _)) = (net.start("ana").await, net.start("ben").await);
    ben.join(&invite(&ana)).await.unwrap();
    both_online(&ana, &ben).await;
    ana.disconnect(&ben.id()).await.unwrap();
    ben.disconnect(&ana.id()).await.unwrap();
    // Both persons want it again.
    ben.join(&invite(&ana)).await.unwrap();
    both_online(&ana, &ben).await;

    ana.disconnect(&ben.id()).await.unwrap();
    eventually("ben to know who did it", async || stands(&ben, &ana.id()).await == Link::DisconnectedThere).await;
    ana.remove(&ben.id()).await.unwrap();
    ben.woke_up();
    eventually("ben to know that he was removed", async || stands(&ben, &ana.id()).await == Link::Removed).await;
}
