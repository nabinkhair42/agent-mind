use super::*;
use agentmind::live::Answer;

fn waits(team: &Team, id: &str) -> Option<usize> {
    let conn = held(&team.kept).get(id).map(|(conn, _)| conn.clone())?;
    conn.close_reason().is_none().then(|| conn.stable_id())
}

#[derive(Clone, Default)]
struct Slow(Arc<AtomicBool>);

impl Handler for Slow {
    fn trusts(&self, _: &Peer) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    fn live(&self) -> Live {
        Live { folders: vec!["/slow".into(), "/quick".into()], modes: true, ..Live::default() }
    }
    fn files(&self, folder: &str) -> Result<Vec<String>, String> {
        std::thread::sleep(Duration::from_millis(if folder == "/slow" { 1500 } else { 0 }));
        Ok(vec![folder.into()])
    }
    fn permit(&self, _: &str, _: &str, _: &Answer) -> Result<(), String> {
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_question_takes_the_same_connection_and_is_checked_anew() {
    let net = Net::new();
    let app = Slow::default();
    let ana = net.open("ana", app.clone()).await;
    tokio::spawn(ana.clone().run());
    let (ben, _) = net.start("ben").await;
    ben.join(&invite(&ana)).await.unwrap();
    let (a, b) = (ana.id(), ben.id());
    app.0.store(true, Ordering::SeqCst);
    ben.permit(&a, "s", "p", &Answer::Allow).await.unwrap();
    let first = waits(&ben, &a).unwrap();
    app.0.store(false, Ordering::SeqCst);
    assert!(ben.permit(&a, "s", "p", &Answer::Allow).await.is_err(), "trust is not remembered");
    assert_eq!(waits(&ben, &a), Some(first), "and a refusal closes nothing");

    let (slow, quick) = tokio::join!(ben.files(&a, "/slow"), async {
        sleep(Duration::from_millis(200)).await;
        let begun = Instant::now();
        ben.files(&a, "/quick").await.unwrap();
        begun.elapsed()
    });
    assert!(slow.is_ok() && quick < Duration::from_secs(1), "{quick:?}");
    assert!(waits(&ben, &a).is_some_and(|now| now != first), "one of the two is left");

    let gone = async || waits(&ben, &a).is_none();
    ben.disconnect(&a).await.unwrap();
    assert!(gone().await && ben.files(&a, "/quick").await.unwrap_err().to_string().contains("is not connected"));
    ben.reconnect(&a).await.unwrap();
    ben.files(&a, "/quick").await.unwrap();
    ana.disconnect(&b).await.unwrap();
    eventually_in(1, "ana's disconnect to close it", gone).await;
    assert!(ben.files(&a, "/quick").await.unwrap_err().to_string().contains("Press Reconnect there"));
    ana.reconnect(&b).await.unwrap();
    ben.files(&a, "/quick").await.unwrap();
    ana.remove(&b).await.unwrap();
    eventually_in(1, "the removal to close it", gone).await;
    assert!(ben.files(&a, "/quick").await.unwrap_err().to_string().contains("no longer knows this device"));
}

#[tokio::test(flavor = "multi_thread")]
async fn each_look_at_changes_finds_out_anew_what_to_compare() {
    let net = Net::new();
    let app = App::default();
    let ana = net.open("ana", app.clone()).await;
    tokio::spawn(ana.clone().run());
    let (ben, _) = net.start("ben").await;
    ben.join(&invite(&ana)).await.unwrap();
    ben.files(&ana.id(), "/work/shop").await.unwrap();
    for _ in 0..2 {
        ben.diffs(&ana.id(), "s", &Scope::Uncommitted, &["small.rs"]).await.unwrap();
    }
    assert_eq!(app.0.lock().unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_hears_at_once_that_it_was_called_its_persons_own() {
    let net = Net::new();
    let app = Slow::default();
    let ana = net.open("ana", app.clone()).await;
    tokio::spawn(ana.clone().run());
    let (ben, _) = net.start("ben").await;
    ben.join(&invite(&ana)).await.unwrap();
    let modes = async || ben.computers().await.unwrap()[0].live.modes;
    eventually("both to be online", async || {
        link(&ben, &ana.id()).await == Some(Link::Online) && link(&ana, &ben.id()).await == Some(Link::Online)
    })
    .await;
    sleep(Duration::from_secs(1)).await; // What the first contact started is over.
    for mine in [true, false] {
        app.0.store(mine, Ordering::SeqCst);
        ana.set_mine(&ben.id(), mine).await.unwrap();
        eventually_in(LIVE.as_secs() / 5, "ben to hear of it", async || modes().await == mine).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_read_before_a_person_disconnected_is_not_called_unsent() {
    let net = Net::new();
    let app = App::default();
    let ana = net.open("ana", app.clone()).await;
    tokio::spawn(ana.clone().run());
    let ben = net.open("ben", ()).await;
    ben.join(&invite(&ana)).await.unwrap();
    let (a, b, none) = (ana.id(), ben.id(), Choice::default());
    ben.files(&a, "/work/shop").await.unwrap();
    let (sent, ()) = tokio::join!(ben.follow_up(&a, "r1", "s", "slow", &none), async {
        eventually("the follow-up to arrive", async || app.0.lock().unwrap().len() == 1).await;
        ana.disconnect(&b).await.unwrap();
    });
    assert_eq!(sent, Delivery::Unsure);
    ana.reconnect(&b).await.unwrap();
    assert_eq!(ben.follow_up(&a, "r1", "s", "slow", &none).await, Delivery::Done);
    assert_eq!(app.0.lock().unwrap().len(), 1);
}

/// Like a computer that was asleep: the connection from before is gone there, and nothing said so.
#[test]
fn a_dead_connection_is_noticed_and_the_question_arrives_once() {
    let net = Net::without_servers();
    let app = App::default();
    let [here, before, after] = [(); 3].map(|()| tokio::runtime::Runtime::new().unwrap());
    let ana = before.block_on(net.open("ana", app.clone()));
    before.spawn(ana.clone().run());
    let ben = here.block_on(async {
        let ben = net.open("ben", ()).await;
        ben.join(&invite(&ana)).await.unwrap();
        ben.files(&ana.id(), "/work/shop").await.unwrap();
        ben
    });
    let id = ana.id();
    let dead = waits(&ben, &id).unwrap();
    before.shutdown_timeout(Duration::from_secs(5));
    drop(ana);
    let ana = after.block_on(net.open("ana", app.clone()));
    after.spawn(ana.clone().run());

    assert_eq!(waits(&ben, &id), Some(dead), "nobody knows yet");
    let begun = Instant::now();
    let sent = here.block_on(ben.follow_up(&id, "r1", "s", "hi", &Choice::default()));
    assert_eq!(sent, Delivery::Done);
    assert!(begun.elapsed() < Duration::from_secs(3), "{:?}", begun.elapsed());
    assert_eq!(*app.0.lock().unwrap(), ["ben to s: hi"]);
    assert_ne!(waits(&ben, &id), Some(dead));
}
