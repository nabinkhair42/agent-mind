//! A computer gets into the team with an invite, and nobody without one.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn an_uninvited_computer_gets_nothing() {
    let net = Net::new();
    let app = App::default();
    let a = net.open("ana", app.clone()).await;
    tokio::spawn(a.clone().run());
    write(&a, "secret", 3).await;
    let stranger = net.open("eve", ()).await;
    write(&stranger, "planted", 3).await;
    // The stranger believes it joined; only the other side's list counts.
    stranger.add_peer(a.id(), "ana".into(), addr(&a)).await.unwrap();

    let error = stranger.sync_with(&a.id()).await.unwrap_err().to_string();
    assert!(error.contains("has not heard of this device yet"), "{error}");
    let sent = stranger.follow_up(&a.id(), "r1", "session:secret", "run this", &Choice::default()).await;
    assert!(
        matches!(&sent, Delivery::NotSent(Link::Stopped(why)) if why.contains("has not heard of this device yet")),
        "{sent:?}"
    );
    for error in [
        stranger.new_task(&a.id(), "r2", "claude", "/work/shop", "run this", &Choice::default()).await.unwrap_err(),
        stranger.live(&a.id()).await.unwrap_err(),
        stranger.changed_files(&a.id(), "s", Scope::Branch).await.unwrap_err(),
    ] {
        assert!(error.to_string().contains("has not heard of this device yet"), "{error}");
    }
    assert_eq!((messages(&stranger, "secret").await, messages(&a, "planted").await), (0, 0));
    assert!(app.0.lock().unwrap().is_empty() && a.peers().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invite_works_once_and_every_failure_says_what_to_do() {
    let net = Net::new();
    let (a, ra) = net.start("ana").await;
    let (b, c) = (net.open("ben", ()).await, net.open("cy", ()).await);
    let refused = async |team: &Team, invite: &str, why: &str| {
        let error = team.join(invite).await.unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
    };
    let used = invite(&a);
    assert_eq!(a.invited(&used).await.unwrap(), Invited::Waiting);
    b.join(&used).await.unwrap();
    assert_eq!(a.invited(&used).await.unwrap(), Invited::Used);
    refused(&c, &used, "already used").await;
    assert_eq!(a.cancel(&used).await.unwrap(), Invited::Used, "too late to cancel");

    let (cancelled, other) = (invite(&a), invite(&a));
    assert_eq!(a.cancel(&cancelled).await.unwrap(), Invited::Ended);
    refused(&c, &cancelled, "was cancelled, or").await;
    assert_eq!(b.join(&other).await.unwrap(), "ana", "both may have moved, so this brings them together again");
    b.touch(&a.id(), |t| t.link = Link::Online);
    refused(&b, &other, "ana is already in your team").await;
    assert_eq!(a.invited(&other).await.unwrap(), Invited::Member, "a member does not use it up");

    // The clock was set back an hour after this one was made.
    let ahead = invite(&a);
    held(&a.invites).values_mut().for_each(|made| made.at += Duration::from_secs(3600));
    assert_eq!(a.invited(&ahead).await.unwrap(), Invited::Waiting);
    held(&a.invites).values_mut().for_each(|made| made.at -= Duration::from_secs(3600));

    let old = invite(&a);
    held(&a.invites).values_mut().for_each(|made| made.at -= INVITE_LIFE);
    assert_eq!(a.invited(&old).await.unwrap(), Invited::Ended);
    refused(&c, &old, "ran out").await;
    refused(&a, &invite(&a), "made on this device").await;

    // The answer to a computer that joined was lost, so only ana knows of it.
    let lost = invite(&a);
    a.add_peer(c.id(), "cy".into(), addr(&c)).await.unwrap();
    held(&a.invites).values_mut().for_each(|made| made.used = true);
    assert_eq!(c.join(&lost).await.unwrap(), "ana");

    let d = net.open("dan", ()).await;
    let late = invite(&a);
    stop(a, ra).await;
    refused(&d, &late, "did not answer").await;
    let (_a, _ra) = net.start("ana").await;
    net.moved(&_a);
    refused(&d, &late, "AgentMind was closed there").await;
    assert!(d.peers().await.unwrap().is_empty());
}

#[test]
fn an_invite_is_found_in_what_a_person_pastes() {
    let addr = EndpointAddr::from_parts(
        SecretKey::generate().public(),
        [TransportAddr::Ip("192.0.2.1:7777".parse().unwrap())],
    );
    // Every length, because base64 ends differently for each.
    for extra in ["", "a", "ab"] {
        let secret = random_id() + extra;
        let invite = write_invite(&addr, &secret).unwrap();
        let (start, end) = invite.split_at(100);
        for text in [
            invite.clone(),
            format!("  {invite}\r\n"),
            format!("{start}\n{end}"),
            format!("> {start}\n> {end}\n>\n> See you"),
            format!("Here is it:{invite} Paste it soon."),
            format!("agentmind join \"{invite}\""),
            format!("The agentmind-invite is **{invite}**, best, Ana"),
        ] {
            assert_eq!(read_invite(&text).unwrap(), (addr.clone(), secret.clone()), "{text}");
        }
        for at in [0, 40, 150, invite.len() - 11] {
            let mut wrong = invite.clone();
            wrong.replace_range(10 + at..11 + at, if &invite[10 + at..11 + at] == "x" { "y" } else { "x" });
            assert!(
                read_invite(&wrong).unwrap_err().to_string().contains("not complete, or it comes from another version"),
                "{at}"
            );
        }
        assert!(read_invite(&invite[..invite.len() - 20]).unwrap_err().to_string().contains("not complete"));
    }
    for text in ["", "hello", "agentmind"] {
        assert!(read_invite(text).unwrap_err().to_string().contains("no invite in this text"));
    }
    assert!(read_invite(&INVITE_PREFIX.repeat(100_000)).is_err());
}

#[test]
fn a_name_can_be_seen() {
    for nothing in ["", " \t", "\u{200b}", "\u{202e}\u{feff}", "\u{200d}\u{200c} ", "\u{3164}"] {
        assert_eq!(clean_name(nothing), "Unnamed computer", "{nothing:?}");
        let store = Store::open(Path::new(":memory:")).unwrap();
        assert!(set_name(&store, nothing).is_err() && store.my_name().unwrap().is_none());
    }
    assert_eq!(clean_name(" An\u{200b}a's \u{202e}Mac\n"), "Ana's Mac");
    assert_eq!(clean_name("نامه\u{200c}ها"), "نامه\u{200c}ها");
}

/// Two computers that reach each other only through this: slow, and one packet in five is lost.
async fn slow_way(to: std::net::SocketAddr) -> std::net::SocketAddr {
    let front = Arc::new(tokio::net::UdpSocket::bind("[::1]:0").await.unwrap());
    let at = front.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut backs, mut count) = (HashMap::new(), 0u32);
        let mut lost = move || {
            count = count.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (count >> 16).is_multiple_of(5)
        };
        let mut packet = vec![0; 65536];
        loop {
            let Ok((size, from)) = front.recv_from(&mut packet).await else { continue };
            if let Entry::Vacant(place) = backs.entry(from) {
                let back = Arc::new(tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap());
                place.insert(back.clone());
                let (front, mut n) = (front.clone(), from.port() as u32);
                tokio::spawn(async move {
                    let mut packet = vec![0; 65536];
                    while let Ok((size, _)) = back.recv_from(&mut packet).await {
                        n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                        if !(n >> 16).is_multiple_of(5) {
                            let (front, packet) = (front.clone(), packet[..size].to_vec());
                            tokio::spawn(async move {
                                sleep(Duration::from_millis(150)).await;
                                front.send_to(&packet, from).await
                            });
                        }
                    }
                });
            }
            if !lost() {
                let (back, packet) = (backs[&from].clone(), packet[..size].to_vec());
                tokio::spawn(async move {
                    sleep(Duration::from_millis(150)).await;
                    back.send_to(&packet, to).await
                });
            }
        }
    });
    at
}

#[tokio::test(flavor = "multi_thread")]
async fn a_good_invite_works_on_a_bad_connection() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let way = slow_way(a.bound().bound_sockets()[0]).await;
    let mut joining = JoinSet::new();
    for n in 0..8 {
        let (addr, secret) = read_invite(&invite(&a)).unwrap();
        let invite = write_invite(&EndpointAddr::from_parts(addr.id, [TransportAddr::Ip(way)]), &secret).unwrap();
        let team = net.quiet_at("::1", &format!("far {n}"), ());
        joining.spawn(async move {
            let begun = Instant::now();
            (team.join(&invite).await.map_err(|e| e.to_string()), begun.elapsed())
        });
    }
    let done = joining.join_all().await;
    println!("{done:?}");
    // About one in 400 does not even get through the first handshake in time. The person tries that one again.
    let joined = done.iter().filter(|(name, _)| name.as_deref() == Ok("ana")).count();
    assert!(joined >= 7 && a.peers().await.unwrap().len() >= joined, "{done:?}");
    let blames = |(name, _): &(Result<String, String>, _)| name.as_ref().is_err_and(|e| !e.contains("did not answer"));
    assert!(!done.iter().any(blames), "the invite is good: {done:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invite_works_when_the_computer_that_made_it_can_answer_only_through_the_relay() {
    let (map, relay, _server) = iroh::test_utils::run_relay_server().await.unwrap();
    let net = Net::new();
    let [ana, ben] = ["ana", "ben"].map(|name| {
        let (dir, map) = (net.dir(name), map.clone());
        let network = move |port| {
            let builder = Endpoint::builder(presets::Minimal).portmapper_config(PortmapperConfig::Disabled);
            let builder = builder
                .clear_ip_transports()
                .bind_addr(("127.0.0.1".parse::<std::net::IpAddr>().unwrap(), port))
                .unwrap();
            (builder.ca_tls_config(CaTlsConfig::insecure_skip_verify()), RelayMode::Custom(map.clone()))
        };
        let store = Store::open(&dir.join("graph.db")).unwrap();
        Team::open(&dir, Arc::new(Mutex::new(store)), (), Arc::new(network))
    });
    let invite = ana.invite().await.unwrap();
    tokio::spawn(ana.clone().run());
    // What comes here goes on to ana. What she sends back is lost.
    let (way, to) = (tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap(), ana.bound().bound_sockets()[0]);
    let at = way.local_addr().unwrap();
    tokio::spawn(async move {
        let mut packet = vec![0; 65536];
        while let Ok((size, from)) = way.recv_from(&mut packet).await {
            if from != to {
                let _ = way.send_to(&packet[..size], to).await;
            }
        }
    });
    let (addr, secret) = read_invite(&invite).unwrap();
    let both = EndpointAddr::from_parts(addr.id, [TransportAddr::Ip(at), TransportAddr::Relay(relay)]);
    ben.join(&write_invite(&both, &secret).unwrap()).await.unwrap();
    assert!(knows(&ana, &ben.id()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_and_a_newer_version_both_say_to_update() {
    let net = Net::new();
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    b.join(&invite(&a)).await.unwrap();
    eventually("both to be online", async || {
        link(&a, &b.id()).await == Some(Link::Online) && link(&b, &a.id()).await == Some(Link::Online)
    })
    .await;
    let another = || ["join", "sync", "ask"].map(|part| format!("agentmind/{part}/99").into_bytes()).to_vec();
    a.bound().set_alpns(another());
    b.bound().set_alpns(another());
    for team in [&a, &b] {
        held(&team.open).drain(..).for_each(|(_, conn)| conn.upgrade().unwrap().close(VarInt::from_u32(0), b""));
    }
    for (team, other, name) in [(&a, b.id(), "ben"), (&b, a.id(), "ana")] {
        let update = Some(Link::Stopped(format!("{name} {OTHER_VERSION}")));
        eventually("the state to say so", async || link(team, &other).await == update).await;
    }
    let error = b.live(&a.id()).await.unwrap_err();
    assert_eq!(error.to_string(), format!("ana {OTHER_VERSION}"));
    assert!(matches!(error, Error::Cut { link: Link::Stopped(_), .. }));
    assert!(b.join(&invite(&a)).await.unwrap_err().to_string().contains("another version"));
}

/// The command line can do this beside a running engine.
#[tokio::test(flavor = "multi_thread")]
async fn a_removal_by_another_process_ends_open_invites() {
    let net = Net::new();
    let ((a, _ra), (b, _rb), (c, _rc)) = (net.start("ana").await, net.start("ben").await, net.start("cat").await);
    b.join(&invite(&a)).await.unwrap();
    let (at, to) = (a.id(), b.id());
    eventually("ben to be online", async || link(&b, &at).await == Some(Link::Online)).await;
    let open = invite(&a);
    let mut beside = Store::open(&net.dir("ana").join("graph.db")).unwrap();
    beside.update_team(&[], &[b.id()]).unwrap();
    let begun = Instant::now();
    eventually("ben to be shut out", async || link(&b, &at).await == Some(Link::Removed)).await;
    assert!(begun.elapsed() < Duration::from_secs(3) && link(&a, &to).await.is_none(), "{:?}", begun.elapsed());
    assert_eq!(a.invited(&open).await.unwrap(), Invited::Ended);
    assert!(b.live(&a.id()).await.is_err());
    assert!(b.join(&open).await.is_err() && c.join(&open).await.is_err());
    // One made after the removal goes on, also when this program notices only now that somebody was removed.
    let (after, x) = (invite(&a), SecretKey::generate().public().to_string());
    beside.update_team(std::slice::from_ref(&x), &[]).unwrap();
    a.remove(&x).await.unwrap();
    assert_eq!(a.invited(&after).await.unwrap(), Invited::Ended);
    let after = invite(&a);
    beside.set_meta("made up", "x").unwrap();
    sleep(Duration::from_millis(2500)).await;
    assert_eq!(a.invited(&after).await.unwrap(), Invited::Waiting);
    c.join(&invite(&a)).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invite_works_when_all_places_are_full() {
    let net = Net::new();
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    for team in [&a, &b] {
        let full = "WITH n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000) INSERT INTO computer(id, removed) SELECT 'made up ' || i, 1 FROM n";
        sql(team, full.into()).await;
    }
    b.join(&invite(&a)).await.unwrap();
    let (at, to) = (a.id(), b.id());
    eventually("both to be online", async || {
        link(&b, &at).await == Some(Link::Online) && link(&a, &to).await == Some(Link::Online)
    })
    .await;
}
