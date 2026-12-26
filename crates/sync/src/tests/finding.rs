//! The computers of a team find each other, also after they moved, and without servers.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_member_introduces_a_new_computer_to_the_others() {
    let net = Net::new();
    let ((a, ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    write(&a, "one", 3).await;
    a.join(&invite(&b)).await.unwrap();
    eventually("b to have a's session", async || messages(&b, "one").await == 3).await;
    stop(a, ra).await;

    let (c, _rc) = net.start("cy").await;
    c.join(&invite(&b)).await.unwrap();
    eventually("c to know a", async || c.peers().await.unwrap().len() == 2).await;
    c.sync_with(&b.id()).await.unwrap();
    assert_eq!(messages(&c, "one").await, 0, "only its own device sends a session");
    let (_a, _ra) = net.start("ana").await;
    while messages(&c, "one").await == 0 {
        sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(owners(&c, "one").await, ["ana"], "the name is there before the first row");
    eventually("c to have a's session", async || messages(&c, "one").await == 3).await;
}

/// Stands for another program at the port of a computer that was just closed.
async fn take_port(addr: &EndpointAddr) -> std::net::UdpSocket {
    let Some(TransportAddr::Ip(at)) = addr.addrs.first() else { panic!("{addr:?}") };
    loop {
        match std::net::UdpSocket::bind(at) {
            Ok(socket) => return socket,
            Err(_) => sleep(Duration::from_millis(10)).await,
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chain_finds_each_other_without_servers() {
    let teams = several(&Net::without_servers(), 5).await;
    for pair in teams.windows(2) {
        pair[1].join(&invite(&pair[0])).await.unwrap();
    }
    all_have_all(&teams).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn many_join_at_once_through_different_members_without_servers() {
    let teams = several(&Net::without_servers(), 9).await;
    // Each one is new, and joins somebody who is in the team already.
    for new in [1..3, 3..7, 7..9] {
        let mut joining = JoinSet::new();
        for n in new {
            let (team, invite) = (teams[n].clone(), invite(&teams[(n - 1) / 2]));
            joining.spawn(async move { team.join(&invite).await.unwrap() });
        }
        joining.join_all().await;
    }
    all_have_all(&teams).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn both_find_each_other_after_both_were_closed_without_servers() {
    let net = Net::without_servers();
    let ((a, ra), (b, rb)) = (net.start("ana").await, net.start("ben").await);
    b.join(&invite(&a)).await.unwrap();
    let (at, to, ports) = (a.id(), b.id(), [&a, &b].map(|team| addr(team)));
    let online =
        async |a: &Team, b: &Team| link(a, &to).await == Some(Link::Online) && link(b, &at).await == Some(Link::Online);
    eventually("both to be online", async || online(&a, &b).await).await;
    stop(a, ra).await;
    stop(b, rb).await;
    let ((a, ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    assert_eq!([&a, &b].map(|team| addr(team)), ports, "each one keeps its port");
    eventually("both to be online again", async || online(&a, &b).await).await;

    // Another program takes the port while ana is closed. Ana calls ben from another one.
    stop(a, ra).await;
    let _other = take_port(&ports[0]).await;
    let (a, _ra) = net.start("ana").await;
    assert_ne!(addr(&a), ports[0]);
    eventually("both to be online at a new port", async || online(&a, &b).await).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_cannot_choose_whom_others_call_nor_cut_them_off() {
    let net = Net::without_servers();
    let ((a, ra), b) = (net.start("ana").await, net.open("ben", ()).await);
    b.join(&invite(&a)).await.unwrap();
    ra.abort();
    let id = b.id();
    let says = |addrs: &[&str]| {
        let addr = |text: &&str| {
            text.parse().map(TransportAddr::Ip).unwrap_or_else(|_| TransportAddr::Relay(text.parse().unwrap()))
        };
        Hello { addr: EndpointAddr::from_parts(id.parse().unwrap(), addrs.iter().map(addr)), ..hello(&[], &[]) }
    };
    let relay = iroh::defaults::prod::default_relay_map().urls::<Vec<_>>().remove(0).to_string();
    let long = format!("http://127.0.0.1:9/{}", "x".repeat(900_000));
    let all = [
        "127.0.0.1:53",
        "192.168.1.1:80",
        "224.0.0.1:5353",
        "192.168.1.9:7777",
        "203.0.113.9:7777",
        "http://127.0.0.1:8080/any/path",
        &long,
        &relay,
    ];
    a.learn(&id, says(&all)).await.unwrap();
    let kept = a.address_of(&id).await.unwrap();
    let want = EndpointAddr::from_parts(
        kept.id,
        [
            TransportAddr::Relay(relay.parse().unwrap()),
            TransportAddr::Ip("192.168.1.9:7777".parse().unwrap()),
            TransportAddr::Ip("203.0.113.9:7777".parse().unwrap()),
        ],
    );
    assert_eq!(kept, want);
    // The same from a row that an older AgentMind kept.
    keep_address(&held(&a.store), &id, &says(&all).addr);
    assert_eq!(a.address_of(&id).await.unwrap(), want);

    // With few places, the relay and the address that the internet sees come first.
    let many: Vec<String> = (1..9).map(|n| format!("10.0.0.{n}:7777")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).chain(["203.0.113.9:7777", &relay]).collect();
    let few = possible(says(&many).addr, &a.relays().await.unwrap(), MAX_HINTS);
    assert!(
        few.addrs.len() == MAX_HINTS
            && few.relay_urls().count() == 1
            && few.ip_addrs().any(|at| at.to_string() == "203.0.113.9:7777"),
        "{few:?}"
    );

    // The largest team there can be, with the longest names, still fits. Whatever is larger loses its hints.
    let member = |name: String| {
        let id = SecretKey::generate().public();
        Member { id: id.to_string(), name: Some(name), addr: Some(EndpointAddr::from_parts(id, few.addrs.clone())) }
    };
    let team = |name: &str| Hello { members: (0..1000).map(|_| member(name.into())).collect(), ..hello(&[], &[]) };
    let hinted =
        |hello: Hello| fitting(hello).unwrap().members.iter().filter(|m| m.name.is_some() || m.addr.is_some()).count();
    assert_eq!(hinted(team(&"\u{1f5a5}".repeat(MAX_NAME))), 1000);
    assert_eq!(hinted(team(&"x".repeat(2000))), 0);
}

/// Many that cannot be reached, for example because a member made them up.
#[tokio::test(flavor = "multi_thread")]
async fn a_newcomer_is_seen_at_once_beside_many_that_cannot_be_reached() {
    let net = Net::without_servers();
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    let silent = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let addrs = [TransportAddr::Ip(silent.local_addr().unwrap())];
    let made_up: Vec<Member> = (0..60)
        .map(|_| SecretKey::generate().public())
        .map(|id| Member { id: id.to_string(), name: None, addr: Some(EndpointAddr::from_parts(id, addrs.clone())) })
        .collect();
    let hinter = SecretKey::generate().public();
    a.add_peer(hinter.to_string(), "eve".into(), hinter.into()).await.unwrap();
    a.learn(&hinter.to_string(), Hello { members: made_up, ..hello(&[], &[]) }).await.unwrap();
    sleep(Duration::from_secs(2)).await; // All places to meet somebody are taken.
    b.join(&invite(&a)).await.unwrap();
    let begun = Instant::now();
    let id = b.id();
    eventually("ana to see ben", async || link(&a, &id).await.is_some_and(|link| link.online())).await;
    assert!(begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_third_member_helps_two_that_both_moved_without_servers() {
    let net = Net::without_servers();
    let ((a, ra), (b, rb), (c, _rc)) = (net.start("ana").await, net.start("ben").await, net.start("cy").await);
    b.join(&invite(&a)).await.unwrap();
    c.join(&invite(&a)).await.unwrap();
    let (at, to) = (a.id(), b.id());
    let online =
        async |a: &Team, b: &Team| link(a, &to).await == Some(Link::Online) && link(b, &at).await == Some(Link::Online);
    eventually("ana and ben to be online", async || online(&a, &b).await).await;
    eventually("cy and ben to be online", async || link(&c, &to).await == Some(Link::Online)).await;
    let old = [&a, &b].map(|team| addr(team));
    stop(a, ra).await;
    stop(b, rb).await;
    // Neither can have its port again, so neither is where the other one knows it.
    let _taken = [take_port(&old[0]).await, take_port(&old[1]).await];
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    assert!(addr(&a) != old[0] && addr(&b) != old[1]);
    eventually("ana and ben to be online again", async || online(&a, &b).await).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_member_says_about_others_is_only_a_hint() {
    let net = Net::without_servers();
    let ((a, ra), b) = (net.start("ana").await, net.open("ben", ()).await);
    b.join(&invite(&a)).await.unwrap();
    ra.abort(); // Nobody is called from here on.
    let (made_up, victim) = (SecretKey::generate().public(), "192.0.2.7");
    let says = |id: &str, name: &str, ports: std::ops::Range<u16>| {
        let addrs = ports.map(|port| TransportAddr::Ip(format!("{victim}:{port}").parse().unwrap()));
        let members = vec![Member {
            id: id.into(),
            name: Some(name.into()),
            addr: Some(EndpointAddr::from_parts(id.parse().unwrap(), addrs)),
        }];
        Hello { members, ..hello(&[], &[]) }
    };
    let shown = async |team: &Team, id: &str| team.peer(id).await.unwrap().unwrap().name;
    // Of a computer that nobody met, a name without what cannot be seen, and a few addresses at most.
    let id = made_up.to_string();
    a.learn(&b.id(), says(&id, "Studio\u{202e} ghp_abcdefghijklmnopqrstuvwxyz", 40..60)).await.unwrap();
    assert!(shown(&a, &id).await.starts_with("Studio [secret removed: GitHub token]"));
    assert!(a.address_of(&id).await.unwrap().is_empty(), "ports of well-known services are not called");
    a.learn(&b.id(), says(&id, "Ben", 5000..6000)).await.unwrap();
    assert_eq!(a.address_of(&id).await.unwrap().addrs.len(), MAX_HINTS);
    assert!(
        shown(&a, &id).await.starts_with("Ben (") && shown(&a, &b.id()).await.starts_with("ben ("),
        "a taken name shows whose it is"
    );
    // Ben gave his own name and address.
    let mine = a.address_of(&b.id()).await.unwrap();
    a.learn(&b.id(), says(&b.id(), "Eve", 7000..7001)).await.unwrap();
    assert!(shown(&a, &b.id()).await.starts_with("ben ("));
    assert!(mine.addrs.is_subset(&a.address_of(&b.id()).await.unwrap().addrs));
    // And what was only heard is not passed on.
    let heard = a.db(move |s| Ok((s.given_name(&id)?, address_at(s, ADDRESS, &id, &HashSet::new())))).await.unwrap();
    assert_eq!(heard, (None, None));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_comes_back_at_another_address_by_itself() {
    let net = Net::new();
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    b.join(&invite(&a)).await.unwrap();
    let (at, to) = (a.id(), b.id());
    let online = async || link(&a, &to).await == Some(Link::Online) && link(&b, &at).await == Some(Link::Online);
    eventually("both to be online", online).await;

    // Everything ben had open is gone, and the lookup still has the old address.
    let old = addr(&b);
    let (endpoint, _file) = b.net.lock().await.take().unwrap();
    endpoint.close().await;
    drop(_file);
    eventually("ana to notice", async || link(&a, &to).await == Some(Link::Offline)).await;
    write(&a, "meanwhile", 2).await;
    b.tell();
    let begun = Instant::now();
    eventually("both to be online again", online).await;
    println!("back after {:?}", begun.elapsed());
    assert_ne!(addr(&b), old);
    eventually("ben to have what it missed", async || messages(&b, "meanwhile").await == 2).await;

    set_name(&held(&b.store), "Studio Mac").unwrap();
    b.tell();
    eventually("the new name", async || a.peers().await.unwrap()[0].name == "Studio Mac").await;
    // Before the removal, because ben hears of it at once.
    assert!(!held(&b.store).refused_by(&at).unwrap());
    a.remove(&to).await.unwrap();
    eventually("ben to see that it was removed", async || link(&b, &at).await == Some(Link::Removed)).await;
    assert!(held(&b.store).refused_by(&at).unwrap(), "the command line can say it too");
    b.join(&invite(&a)).await.unwrap();
    eventually("ben to be back", async || link(&b, &at).await == Some(Link::Online)).await;
    assert!(!held(&b.store).refused_by(&at).unwrap());
    assert_eq!(link(&a, &to).await, None);
}
