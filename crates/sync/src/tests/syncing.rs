//! Computers of a team bring their graphs together, and rest when there is nothing new.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn two_computers_join_and_sync_both_ways() {
    let net = Net::new();
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    write(&a, "one", 3).await;
    write(&b, "two", 4).await;
    assert_eq!(b.join(&invite(&a)).await.unwrap(), "ana");
    eventually("both graphs to match", async || messages(&a, "two").await == 4 && messages(&b, "one").await == 3).await;
    eventually("names", async || owners(&a, "two").await == ["ben"] && owners(&b, "one").await == ["ana"]).await;
    let peers = a.peers().await.unwrap();
    assert!(peers.len() == 1 && peers[0].name == "ben" && !peers[0].synced_at.is_empty(), "{peers:?}");

    let sources = a.db(|s| Ok(s.conn.query_row("SELECT count(*) FROM source", [], |r| r.get::<_, i64>(0))?)).await;
    assert_eq!(sources.unwrap(), 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(net.dir("ana").join("machine.key")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_connection_resumes_after_a_restart() {
    let net = Net::new();
    let ((a, ra), b) = (net.start("ana").await, net.open("ben", ()).await);
    write(&a, "big", 5000).await;
    b.join(&invite(&a)).await.unwrap();
    let id = a.id();

    // Read one batch by hand, then hang up in the middle.
    let (conn, _) = b.connect(&id, SYNC).await.unwrap();
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &hello(&[], &[])).await.unwrap();
    assert_eq!(receive::<String>(&mut rx, MAX_SHORT, MESSAGE_WAIT).await.unwrap(), "ana");
    let (rows, cursor, left): (_, i64, u32) = receive(&mut rx, MAX_BATCH, MESSAGE_WAIT).await.unwrap();
    assert!(left > 0, "the graph must not arrive in one batch");
    let (batch, from) = (Batch { rows, cursor, more: true }, id.clone());
    b.db(move |s| Ok(s.apply(&from, &batch).map_err(|e| e.to_string())?)).await.unwrap();
    conn.close(VarInt::from_u32(0), b"");
    let got = messages(&b, "big").await;
    assert!(got > 0 && got < 5000, "{got}");
    assert_eq!(b.peers().await.unwrap()[0].synced_at, "");
    stop(a, ra).await;
    let offline = b.sync_with(&id).await.unwrap_err().to_string();
    assert!(offline.contains("ana is offline"), "{offline}");

    let (a, _ra) = net.start("ana").await;
    assert_eq!(a.id(), id, "the key survives a restart");
    let from = id.clone();
    assert_eq!(b.db(move |s| Ok(s.cursor(&from)?)).await.unwrap(), cursor);
    b.sync_with(&id).await.unwrap();
    assert_eq!(messages(&b, "big").await, 5000);
}

/// Long enough for a sync or a question that brings about the next one, and too short for the sync on the timer.
#[tokio::test(flavor = "multi_thread")]
async fn a_team_without_news_does_not_sync() {
    let teams = several(&Net::without_servers(), 5).await;
    for other in &teams[1..] {
        other.join(&invite(&teams[0])).await.unwrap();
    }
    all_have_all(&teams).await;
    let mut synced_again = 0;
    // Once can still be the end of the joining, or a connection that a busy computer lost.
    for _ in 0..3 {
        sleep(Duration::from_secs(2)).await;
        let before = synced(&teams).await;
        sleep(Duration::from_secs(11)).await;
        let after = synced(&teams).await;
        synced_again =
            before.iter().flatten().zip(after.iter().flatten()).filter(|(before, after)| before != after).count();
        if synced_again == 0 {
            return;
        }
    }
    panic!("{synced_again} of 20 synced again without news");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_that_slept_syncs_only_what_is_new() {
    let teams = three_that_know_all().await;
    // Nobody is told of these, as when they were written just before the sleep. One is on each side.
    write(&teams[0], "here", 2).await;
    write(&teams[1], "there", 2).await;
    let begun = Instant::now();
    teams[0].woke_up();
    eventually("what is new on both sides", async || {
        messages(&teams[1], "here").await == 2 && messages(&teams[0], "there").await == 2
    })
    .await;
    assert!(begun.elapsed() < LIVE / 5, "{:?}", begun.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_graph_that_was_not_cleaned_is_not_shared() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let b = net.open("ben", ()).await;
    write(&a, "one", 3).await;
    set_rules(&a, 0).await;
    b.join(&invite(&a)).await.unwrap();
    assert!(b.sync_with(&a.id()).await.is_err());
    assert!(b.live(&a.id()).await.unwrap_err().to_string().contains("still cleaning its history"));
    a.db(|s| Ok(s.conn.execute_batch("DROP TABLE meta")?)).await.unwrap();
    assert!(b.sync_with(&a.id()).await.is_err());
    assert_eq!(messages(&b, "one").await, 0);
    set_rules(&a, agentmind::secrets::RULES).await;
    b.sync_with(&a.id()).await.unwrap();
    assert_eq!(messages(&b, "one").await, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_copy_cannot_use_the_same_key() {
    let net = Net::new();
    let _a = net.open("ana", ()).await;
    let error = machine_key(&net.dir("ana").join("machine.key")).unwrap_err().to_string();
    assert!(error.contains("already running"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_open_without_a_team_and_problems_do_not_end_it() {
    let net = Net::new();
    let key = net.dir("ana").join("machine.key");
    let a = net.quiet("ana", ());
    let running = tokio::spawn(a.clone().run());
    sleep(Duration::from_millis(200)).await;
    assert!(a.net.lock().await.is_none() && !key.exists());

    std::fs::write(&key, "short").unwrap();
    assert!(a.endpoint().await.unwrap_err().to_string().contains("damaged"));
    std::fs::remove_file(&key).unwrap();
    a.endpoint().await.unwrap();
    let id = a.id();
    let b = net.open("ben", ()).await;
    b.join(&invite(&a)).await.unwrap();
    stop(a, running).await;

    let a = net.quiet("ana", ());
    let running = tokio::spawn(a.clone().run());
    eventually("a device with a team to go online", async || a.net.lock().await.is_some()).await;
    assert_eq!(a.id(), id);
    a.close().await;
    timeout(Duration::from_secs(5), running).await.unwrap().unwrap();
    assert!(a.live(&b.id()).await.unwrap_err().to_string().contains("was stopped"));
}
