//! A stranger or a bad member can do no harm.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn silent_strangers_do_not_keep_a_teammate_out() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let (b, eve) = (net.open("ben", ()).await, net.open("eve", ()).await);
    b.join(&invite(&a)).await.unwrap(); // From here on, ana listens to whoever wants to join.
    let _open = invite(&a);
    let mut silent = JoinSet::new();
    for _ in 0..40 {
        let (eve, to) = (eve.bound(), addr(&a));
        silent.spawn(async move {
            loop {
                if let Ok(conn) = eve.connect(to.clone(), JOIN).await {
                    conn.closed().await;
                }
                sleep(Duration::from_millis(20)).await;
            }
        });
    }
    sleep(Duration::from_secs(2)).await;
    for _ in 0..10 {
        let begun = Instant::now();
        b.live(&a.id()).await.unwrap();
        assert!(begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed()); // On a very busy computer too.
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_cannot_touch_what_others_wrote() {
    let net = Net::new();
    let (ana_app, eve_app) = (App::default(), App::default());
    let (a, b, e) =
        (net.open("ana", ana_app.clone()).await, net.open("ben", ()).await, net.open("eve", eve_app.clone()).await);
    for team in [&a, &b, &e] {
        tokio::spawn((*team).clone().run());
    }
    write(&a, "one", 3).await;
    e.join(&invite(&a)).await.unwrap();
    eventually("eve to have it", async || messages(&e, "one").await == 3).await;
    // Eve claims ana's session at ben, who has not met ana, and rewrites and deletes every copy she has.
    write(&e, "one", 1).await;
    sql(
        &e,
        "UPDATE node SET body = 'FORGED', label = 'FORGED';
         DELETE FROM edge WHERE src GLOB 'message:@*';
         DELETE FROM node WHERE kind = 'project';"
            .into(),
    )
    .await;
    b.join(&invite(&e)).await.unwrap();
    eventually("ben to have both", async || messages(&b, "one").await == 4 && owners(&b, "one").await.len() == 2).await;
    e.sync_with(&a.id()).await.unwrap();

    let mine = all(&a, "SELECT body FROM node WHERE id GLOB 'message:one:*' OR id = 'session:one'".into()).await;
    assert!(mine.len() == 4 && !mine.iter().any(|body| body.contains("FORGED")), "{mine:?}");
    assert_eq!(all(&a, "SELECT label FROM node WHERE kind = 'project'".into()).await, ["host/shop"]);
    let anas = async |team: &Team| {
        let id = a.id();
        let find = "SELECT n.id FROM node n JOIN computer c ON n.id = 'session:@' || c.n || '/one' WHERE c.id = ";
        all(team, format!("{find}'{id}'")).await.remove(0)
    };
    let session = anas(&b).await;
    let (computer, name, there) = b.db(move |s| Ok(s.owner(&session)?.unwrap())).await.unwrap();
    assert_eq!((computer.clone(), name.as_str()), (a.id(), "ana"));
    assert_eq!(b.follow_up(&computer, "r", &there, "private plan", &Choice::default()).await, Delivery::Done);
    assert_eq!(*ana_app.0.lock().unwrap(), ["ben to one: private plan"]);
    assert!(eve_app.0.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_cannot_fill_the_memory() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let eve = net.open("eve", ()).await;
    let conn = eve.bound().connect(addr(&a), JOIN).await.unwrap();
    assert!(timeout(Duration::from_secs(2), conn.closed()).await.is_ok(), "without an open invite nobody can join");

    let _open = invite(&a);
    let conn = eve.bound().connect(addr(&a), JOIN).await.unwrap();
    let (mut tx, _rx) = conn.open_bi().await.unwrap();
    let flood = async {
        tx.write_all(&4000u32.to_be_bytes()).await.unwrap();
        // It reads 4 kB at most, and then the rest only fills the window.
        tx.write_all(&vec![7; 10_000_000]).await
    };
    let (one, two, uni) = tokio::join!(
        timeout(Duration::from_secs(1), flood),
        timeout(Duration::from_secs(1), conn.open_bi()),
        timeout(Duration::from_secs(1), conn.open_uni())
    );
    assert!(!matches!(one, Ok(Ok(_))) && !matches!(two, Ok(Ok(_))) && !matches!(uni, Ok(Ok(_))));
    assert!(conn.stats().udp_tx.bytes < 500_000, "{}", conn.stats().udp_tx.bytes);

    let mut held = Vec::new();
    for _ in 0..MAX_STRANGERS + 10 {
        if let Ok(conn) = eve.bound().connect(addr(&a), JOIN).await {
            held.push(conn);
        }
    }
    sleep(Duration::from_millis(300)).await;
    let open = held.iter().filter(|conn| conn.close_reason().is_none()).count();
    assert!(open <= MAX_STRANGERS, "{open}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_cannot_fill_the_disk() {
    let net = Net::new();
    let (a, e) = (net.open("ana", ()).await, net.open("eve", ()).await);
    a.add_peer(e.id(), "eve".into(), addr(&e)).await.unwrap();
    sql(&a, "UPDATE computer SET held = (4 << 30) - 20000000".into()).await;
    let server = e.clone();
    tokio::spawn(async move {
        let conn = server.bound().accept().await.unwrap().await.unwrap();
        let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
        let _: Hello = receive(&mut rx, MAX_HELLO, MESSAGE_WAIT).await.unwrap();
        send(&mut tx, &"eve").await.unwrap();
        for i in 0u64.. {
            let row = |j| {
                (
                    format!("message:{i}.{j}"),
                    Some(["user".into(), format!("{i}{j} ").repeat(3000), "2026-01-01".into()]),
                    vec![],
                )
            };
            let rows: Vec<Row> = (0..100).map(row).collect();
            if send(&mut tx, &(rows, 1i64, 9)).await.is_err() {
                return;
            }
        }
    });
    let error = timeout(Duration::from_secs(180), a.sync_with(&e.id())).await.unwrap().unwrap_err().to_string();
    assert!(error.contains("4 GB"), "{error}");
    let rows: i64 = a.db(|s| Ok(s.conn.query_row("SELECT count(*) FROM node", [], |r| r.get(0))?)).await.unwrap();
    assert!((100..5000).contains(&rows), "{rows}");
}

struct Slow(Arc<AtomicUsize>, Arc<AtomicUsize>);

impl Handler for Slow {
    fn changed_files(&self, _: &str, scope: &Scope) -> Result<Changed, String> {
        let now = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        self.1.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_secs(2));
        self.0.fetch_sub(1, Ordering::SeqCst);
        Ok(Changed { folder: PathBuf::new(), scope: scope.clone(), files: vec![] })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_cannot_keep_a_computer_busy() {
    let net = Net::new();
    let most = Arc::new(AtomicUsize::new(0));
    let a = net.open("ana", Slow(Arc::default(), most.clone())).await;
    tokio::spawn(a.clone().run());
    let e = net.open("eve", ()).await;
    e.join(&invite(&a)).await.unwrap();
    let id = a.id();
    // Straight to the network, because eve's own copy would also stop at the limit.
    for _ in 0..700 {
        let (endpoint, to) = (e.bound(), addr(&a));
        tokio::spawn(async move {
            let conn = endpoint.connect(to, ASK).await?;
            let (mut tx, mut rx) = conn.open_bi().await?;
            send(&mut tx, &Ask::ChangedFiles { session: "s".into(), scope: Scope::Uncommitted }).await?;
            receive::<Value>(&mut rx, MAX_ANSWER, MESSAGE_WAIT).await
        });
    }
    // Beside the other tests on a slow computer, the flood takes a while to reach ana. Measure once it has.
    timeout(Duration::from_secs(30), async {
        while most.load(Ordering::SeqCst) == 0 {
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    let mut worst = Duration::ZERO;
    for _ in 0..20 {
        let began = Instant::now();
        a.peers().await.unwrap();
        worst = worst.max(began.elapsed());
        sleep(Duration::from_millis(100)).await;
    }
    println!("questions at the same moment: {}, slowest look at the database: {worst:?}", most.load(Ordering::SeqCst));
    assert!((1..=MAX_OPEN).contains(&most.load(Ordering::SeqCst)) && worst < Duration::from_secs(1), "{worst:?}");

    sql(
        &a,
        format!(
            "WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < {MAX_REQUESTS})
        INSERT INTO request(peer, id) SELECT '{}', i FROM c",
            e.id()
        ),
    )
    .await;
    let peer = a.peer(&e.id()).await.unwrap().unwrap();
    let ask =
        Ask::FollowUp { request: "new".into(), session: "s".into(), text: "hi".into(), choice: Choice::default() };
    assert!(a.carry_out(ask, peer).await.unwrap().unwrap_err().contains("too many requests"));
    assert!(e.id() != id);
}

#[test]
fn a_private_key_does_not_leave_through_a_heading() {
    let shown = |heading: &str, text: &str| {
        let line = Line { kind: LineKind::Added, old: None, new: Some(1), text: text.into() };
        let hunk = Hunk { heading: heading.into(), lines: vec![line] };
        shorten(Diff { hunks: vec![hunk], cut: false }).hunks[0].heading.clone()
    };
    assert_eq!(shown("@@ -4,2 +4,3 @@ MADEUPkeyLINE0123", "after the key"), "@@ -4,2 +4,3 @@");
    assert_eq!(shown("@@ -4,2 +4,3 @@ MADE UP", "-----END PRIVATE KEY-----"), "@@ -4,2 +4,3 @@");
    assert_eq!(shown("@@ -4,2 +4,3 @@ impl Cart", "text"), "@@ -4,2 +4,3 @@ impl Cart");
    let mode = Hunk { heading: "The file can now be run.".into(), lines: vec![] };
    assert_eq!(shorten(Diff { hunks: vec![mode], cut: false }).hunks.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_messages_do_no_harm() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    write(&a, "one", 2).await;
    let e = net.open("eve", ()).await;
    e.join(&invite(&a)).await.unwrap();
    let _open = invite(&a);
    let deep = format!("{}{}", "[".repeat(2000), "]".repeat(2000));
    let minus = r#"{"cursor":-9223372036854775808,"name":"\u0000","members":["","x"],"removed":["../x"]}"#;
    let hash = r#"{"Diff":{"session":"","scope":{"Commit":"--no"},"path":""}}"#;
    for alpn in [JOIN, SYNC, ASK] {
        for body in ["", "null", "[]", &deep, "1e999", r#""\ud800""#, minus, hash, r#"["",""]"#] {
            for len in [body.len() as u32, u32::MAX] {
                let conn = e.bound().connect(addr(&a), alpn).await.unwrap();
                if let Ok((mut tx, mut rx)) = conn.open_bi().await {
                    let _ = tx.write_all(&len.to_be_bytes()).await;
                    let _ = tx.write_all(body.as_bytes()).await;
                    let _ = tx.finish();
                    let _ = timeout(Duration::from_millis(50), rx.read_to_end(1 << 20)).await;
                }
                conn.close(VarInt::from_u32(0), b"");
            }
        }
    }
    e.live(&a.id()).await.unwrap();
    assert_eq!((a.peers().await.unwrap().len(), messages(&a, "one").await), (1, 2));
}
