use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_travels_at_once_although_there_is_no_other_news() {
    let teams = three_that_know_all().await;
    let lost = teams[2].id();
    let begun = Instant::now();
    teams[0].remove(&lost).await.unwrap();
    eventually("the other one to drop it", async || !knows(&teams[1], &lost).await).await;
    assert!(begun.elapsed() < Duration::from_secs(3), "{:?}", begun.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_computer_is_cut_off_at_once_and_needs_a_new_invite() {
    let net = Net::new();
    let app = App::default();
    let a = net.open("ana", app.clone()).await;
    tokio::spawn(a.clone().run());
    let x = net.open("lost", ()).await;
    x.join(&invite(&a)).await.unwrap();
    x.sync_with(&a.id()).await.unwrap();
    let (open, _) = x.connect(&a.id(), ASK).await.unwrap();
    let (mut tx, mut rx) = open.open_bi().await.unwrap();
    send(&mut tx, &Ask::Live { about: vec![] }).await.unwrap();
    receive::<Result<News, String>>(&mut rx, MAX_ANSWER, MESSAGE_WAIT).await.unwrap().unwrap();

    let unused = invite(&a);
    a.remove(&x.id()).await.unwrap();
    timeout(Duration::from_secs(2), open.closed()).await.expect("the open connection must close at once");
    write(&a, "later", 3).await;
    write(&x, "planted", 3).await;
    assert!(x.sync_with(&a.id()).await.unwrap_err().to_string().contains("no longer knows this device"));
    assert!(x.follow_up(&a.id(), "r1", "s", "hi", &Choice::default()).await != Delivery::Done);
    assert!(x.new_task(&a.id(), "r2", ("claude", None), "/work/shop", "hi", &Choice::default()).await.is_err());
    assert_eq!((messages(&x, "later").await, messages(&a, "planted").await), (0, 0));
    assert!(app.0.lock().unwrap().is_empty());
    assert!(x.join(&unused).await.is_err(), "an invite from before the removal must not work");
    assert!(a.join(&invite(&x)).await.unwrap_err().to_string().contains("was removed from the team"));

    let old = x.id();
    x.join(&invite(&a)).await.unwrap();
    assert!(x.id() != old && knows(&a, &x.id()).await && !knows(&a, &old).await, "it is a new device now");
    x.sync_with(&a.id()).await.unwrap();
    assert_eq!((messages(&x, "later").await, messages(&a, "planted").await), (3, 3));
    assert_eq!(x.follow_up(&a.id(), "r3", "s", "hi", &Choice::default()).await, Delivery::Done);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_reaches_a_computer_that_was_offline() {
    let net = Net::new();
    let ((a, _ra), (b, rb)) = (net.start("ana").await, net.start("ben").await);
    let x = net.open("lost", ()).await;
    b.join(&invite(&a)).await.unwrap();
    x.join(&invite(&a)).await.unwrap();
    x.sync_with(&a.id()).await.unwrap();
    // Until then they would look like two teams.
    eventually("b to hear of the other one", async || knows(&b, &x.id()).await).await;
    x.join(&invite(&b)).await.unwrap();
    eventually("b to be in sync", async || !b.peers().await.unwrap()[0].synced_at.is_empty()).await;
    let (id, b_id) = (x.id(), b.id());
    x.sync_with(&b_id).await.unwrap();
    stop(b, rb).await;
    a.remove(&id).await.unwrap();

    // B is back and has not heard of it. The removed computer reaches B first.
    let app = App::default();
    let b = net.open("ben", app.clone()).await;
    assert!(knows(&b, &id).await);
    let running = tokio::spawn(b.clone().run());
    eventually("b to drop the removed device", async || !knows(&b, &id).await).await;
    assert!(x.sync_with(&b_id).await.unwrap_err().to_string().contains("no longer knows this device"));
    assert!(x.follow_up(&b_id, "r1", "s", "hi", &Choice::default()).await != Delivery::Done);
    assert!(x.new_task(&a.id(), "r2", ("claude", None), "/work/shop", "hi", &Choice::default()).await.is_err());
    assert!(app.0.lock().unwrap().is_empty());
    assert!(a.remove(&a.id()).await.is_err() && a.remove("nobody").await.is_err());
    assert!(!knows(&a, &id).await && knows(&a, &b_id).await);
    stop(b, running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_without_a_name_can_be_removed() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let x = net.open("lost", ()).await;
    x.join(&invite(&a)).await.unwrap();
    sql(&x, "DELETE FROM node; DELETE FROM meta WHERE key = 'name'".into()).await;
    x.sync_with(&a.id()).await.unwrap();
    sql(&a, "DELETE FROM node WHERE kind = 'teammate'".into()).await;
    a.remove(&x.id()).await.unwrap();
    assert!(
        !knows(&a, &x.id()).await
            && x.follow_up(&a.id(), "r", "s", "do this", &Choice::default()).await != Delivery::Done
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_computer_that_struck_first_is_out_once_its_victim_is_back() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let (b, _rb) = net.start("ben").await;
    let x = net.open("lost", ()).await;
    b.join(&invite(&a)).await.unwrap();
    x.join(&invite(&a)).await.unwrap();
    x.sync_with(&a.id()).await.unwrap();
    eventually("ben to know the third device", async || knows(&b, &x.id()).await).await;
    // It removes ana at ben, in the way any member can, before ana's own removal gets there.
    x.sync_with(&b.id()).await.unwrap();
    let (conn, _) = x.connect(&b.id(), SYNC).await.unwrap();
    let (mut tx, _rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &hello(&[], &[a.id()])).await.unwrap();
    eventually("ben to drop ana", async || !knows(&b, &a.id()).await).await;
    a.remove(&x.id()).await.unwrap();
    eventually("ana to be told what to do", async || link(&a, &b.id()).await == Some(Link::Removed)).await;

    a.join(&invite(&b)).await.unwrap();
    net.moved(&a);
    a.wake.send_replace(());
    eventually("ben to drop the stolen device", async || !knows(&b, &x.id()).await).await;
    assert!(knows(&b, &a.id()).await && knows(&a, &b.id()).await);
    let gone = x.id();
    b.learn(&a.id(), hello(std::slice::from_ref(&gone), &[])).await.unwrap();
    assert!(!knows(&b, &gone).await && x.sync_with(&b.id()).await.is_err());
}

/// Holds up whoever calls, between the call and its first question.
#[derive(Clone, Default)]
struct Waits(Arc<tokio::sync::Mutex<()>>);

impl Handler for Waits {
    fn unanswered(&self, _: &str) -> Vec<String> {
        drop(self.0.blocking_lock());
        Vec::new()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_from_before_a_new_invite_does_not_count_after_it() {
    let net = Net::new();
    let waits = Waits::default();
    let ((ana, _ra), ben) = (net.start("ana").await, net.open("ben", waits.clone()).await);
    ben.join(&invite(&ana)).await.unwrap();
    ben.sync_with(&ana.id()).await.unwrap();
    ana.remove(&ben.id()).await.unwrap();

    // Its loop calls with the new key as soon as there is one, which can be before the invite arrives.
    ben.renew_key().await.unwrap();
    ben.endpoint().await.unwrap();
    net.moved(&ben);
    held(&ben.open).clear();
    let hold = waits.0.lock().await;
    let (team, id) = (ben.clone(), ana.id());
    let late = tokio::spawn(async move { team.follow(&id, &tokio::sync::Notify::new()).await });
    eventually("ana to refuse ben", async || {
        held(&ben.open).iter().any(|(_, conn)| conn.upgrade().is_some_and(|conn| conn.close_reason().is_some()))
    })
    .await;
    ben.join(&invite(&ana)).await.unwrap();
    drop(hold);
    let late = late.await.unwrap().map_err(drop);
    assert!(!held(&ben.store).refused_by(&ana.id()).unwrap());
    assert_eq!(late, Err(()), "it asks again instead");
    ben.sync_with(&ana.id()).await.unwrap();

    ana.remove(&ben.id()).await.unwrap();
    assert!(matches!(ben.follow(&ana.id(), &tokio::sync::Notify::new()).await, Ok(Link::Removed)), "a new one counts");
}
