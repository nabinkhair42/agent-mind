//! Two people connect computers on one network. What finds them is played by the test, except in the last one.

use super::*;
use crate::nearby::*;
use tokio::sync::{mpsc, watch};

const TIMES: Times = Times { visible: Duration::from_secs(60), person: Duration::from_secs(20), join: Duration::from_secs(20) };

struct Pc {
    team: Arc<Team>,
    look: Looking,
    endpoint: Endpoint,
    seen: mpsc::Sender<Seen>,
}

async fn loopback() -> Endpoint {
    way().unwrap().clear_ip_transports().bind_addr("127.0.0.1:0").unwrap().bind().await.unwrap()
}

fn at(endpoint: &Endpoint) -> EndpointAddr {
    EndpointAddr::from_parts(endpoint.id(), endpoint.bound_sockets().into_iter().map(TransportAddr::Ip))
}

/// Looks, with the permanent endpoint still closed when the computer has no team.
async fn look_as(team: &Arc<Team>, times: Times) -> Pc {
    let endpoint = loopback().await;
    let (seen, found) = mpsc::channel(1000);
    let name = shown_name(&team.name().await.unwrap());
    let look = team.look(endpoint.clone(), name, Finder { seen: found, calling: watch::channel(None).0, log: Default::default(), _task: JoinSet::new() }, times);
    Pc { team: team.clone(), look, endpoint, seen }
}

async fn pc(net: &Net, name: &str) -> Pc {
    let team = net.quiet(name, ());
    set_name(&held(&team.store), name).unwrap();
    tokio::spawn(team.clone().run());
    look_as(&team, TIMES).await
}

impl Pc {
    fn id(&self) -> String {
        self.endpoint.id().to_string()
    }

    fn step(&self) -> Step {
        self.look.now().step
    }

    async fn sees(&self, other: &Endpoint, name: &str) {
        self.seen.send(Seen::There(at(other), name.into())).await.unwrap();
        eventually("a row", async || self.look.now().found.iter().any(|row| row.id == other.id().to_string())).await;
    }

    /// Until it is called by the computer with this id.
    async fn called_by(&self, id: &str) {
        eventually("a call", async || self.look.now().found.iter().any(|row| row.id == id && row.calls)).await;
    }

    async fn comparing(&self) -> (String, usize, usize, usize) {
        eventually("digits", async || matches!(self.step(), Step::Comparing { .. })).await;
        let Step::Comparing { digits, here, there, removed } = self.step() else { panic!("they are gone again") };
        (digits, here, there, removed)
    }

    async fn ends(&self) -> Step {
        eventually_in(25, "an end", async || matches!(self.step(), Step::Connected { .. } | Step::Failed(_))).await;
        self.step()
    }

    async fn is(&self, step: Step) {
        for _ in 0..200 {
            if self.step() == step {
                return;
            }
            sleep(Duration::from_millis(50)).await;
        }
        panic!("{:?} instead of {step:?}", self.step());
    }
}

/// Until both see the digits: `a` presses Connect, and `b` Compare.
async fn compare(a: &Pc, b: &Pc) {
    a.sees(&b.endpoint, "b").await;
    a.look.connect(&b.id());
    b.called_by(&a.id()).await;
    assert_eq!(a.step(), Step::Calling(b.id()));
    b.look.compare(&a.id());
    assert_eq!(a.comparing().await.0, b.comparing().await.0);
}

async fn both(a: &Pc, b: &Pc) -> (Step, Step) {
    compare(a, b).await;
    a.look.answer(true);
    a.is(Step::Confirmed).await;
    b.look.answer(true);
    (a.ends().await, b.ends().await)
}

fn connected(step: &Step) -> bool {
    matches!(step, Step::Connected { .. })
}

/// Somebody who does not use AgentMind. It speaks the messages itself.
struct Stranger {
    endpoint: Endpoint,
    conn: Connection,
    tx: SendStream,
    rx: RecvStream,
}

use iroh::endpoint::{Connection, RecvStream, SendStream};

impl Stranger {
    async fn calls(pc: &Pc, name: &str) -> Self {
        let endpoint = loopback().await;
        let conn = endpoint.connect(at(&pc.endpoint), NEARBY).await.unwrap();
        let (tx, rx) = conn.open_bi().await.unwrap();
        let mut new = Self { endpoint, conn, tx, rx };
        new.say(&name).await;
        new
    }

    /// Waits for a call of this computer, which finds it under this name.
    async fn is_called(pc: &Pc, name: &str) -> Self {
        Self::is_called_at(loopback().await, pc, name).await
    }

    async fn is_called_at(endpoint: Endpoint, pc: &Pc, name: &str) -> Self {
        pc.sees(&endpoint, name).await;
        pc.look.connect(&endpoint.id().to_string());
        let conn = endpoint.accept().await.unwrap().await.unwrap();
        let (tx, rx) = conn.accept_bi().await.unwrap();
        let mut new = Self { endpoint, conn, tx, rx };
        new.hear::<String>().await;
        new
    }

    async fn say(&mut self, message: &impl serde::Serialize) {
        send(&mut self.tx, message).await.unwrap();
    }

    async fn hear<T: serde::de::DeserializeOwned>(&mut self) -> T {
        receive(&mut self.rx, MAX_SHORT, MESSAGE_WAIT).await.unwrap()
    }

    fn id(&self) -> String {
        self.endpoint.id().to_string()
    }

    async fn code(&self) -> VarInt {
        match timeout(Duration::from_secs(5), self.conn.closed()).await.expect("an end") {
            iroh::endpoint::ConnectionError::ApplicationClosed(close) => close.error_code,
            other => panic!("{other}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_people_compare_and_are_in_one_team() {
    let net = Net::without_servers();
    let (ana, ben) = (pc(&net, "ana").await, pc(&net, "ben").await);
    compare(&ana, &ben).await;
    let ((digits, ..), found) = (ana.comparing().await, ana.look.now().found);
    assert!(digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit()) && found.len() == 1);
    assert_eq!(ben.look.now().found[0].name, "ana");
    ana.look.answer(true);
    ana.is(Step::Confirmed).await;
    for one in [&ana, &ben] {
        assert_eq!(one.team.reach().await, Reach::Off, "no server was asked yet");
        assert!(held(&one.team.invites).is_empty() && one.team.peers().await.unwrap().is_empty());
    }
    ben.look.answer(true);
    assert!(connected(&ana.ends().await) && connected(&ben.ends().await));
    assert!(knows(&ana.team, &ben.team.id()).await && knows(&ben.team, &ana.team.id()).await);
    assert!(ana.team.reach().await != Reach::Off && ben.look.now().over.is_none());
    // Whoever just joined is not offered again, also not when it is announced again. Others are.
    let cy = loopback().await;
    for (one, other) in [(&ana, &ben), (&ben, &ana)] {
        eventually("the row to be gone", async || one.look.now().found.is_empty()).await;
        one.seen.send(Seen::There(at(&other.endpoint), "again".into())).await.unwrap();
        one.sees(&cy, "cy").await;
        assert_eq!(one.look.now().found.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["cy"]);
    }
    ana.look.cancel();
    ana.is(Step::Looking).await;
    assert_eq!(ana.look.now().found.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_in_the_middle_causes_other_digits() {
    let net = Net::without_servers();
    let (ana, ben) = (pc(&net, "ana").await, pc(&net, "ben").await);
    let mut to_ana = Stranger::is_called(&ana, "ben").await;
    let mut to_ben = Stranger::calls(&ben, "ana").await;
    ben.called_by(&to_ben.id()).await;
    ben.look.compare(&to_ben.id());
    let _: [u8; 32] = to_ben.hear().await;
    // It passes on what it can: ana gets a number of the stranger, and ben gets that of ana.
    let number = [7; 32];
    to_ana.say(&commitment(&to_ana.endpoint.id(), &ana.endpoint.id(), &number)).await;
    let anas: ([u8; 32], usize) = to_ana.hear().await;
    to_ana.say(&(number, 1)).await;
    to_ben.say(&anas).await;
    assert_ne!(ana.comparing().await.0, ben.comparing().await.0);
    ana.look.answer(false);
    assert_eq!((ana.ends().await, to_ana.code().await), (Step::Failed(Why::Differs), DIFFERS));
    to_ben.conn.close(DIFFERS, b"");
    assert_eq!(ben.ends().await, Step::Failed(Why::DiffersThere));
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_who_only_passes_everything_on_is_noticed() {
    let net = Net::without_servers();
    let (ana, ben) = (pc(&net, "ana").await, pc(&net, "ben").await);
    let mut to_ana = Stranger::is_called(&ana, "ben").await;
    let mut to_ben = Stranger::calls(&ben, "ana").await;
    ben.called_by(&to_ben.id()).await;
    ben.look.compare(&to_ben.id());
    let promise: [u8; 32] = to_ben.hear().await;
    to_ana.say(&promise).await;
    let anas: ([u8; 32], usize) = to_ana.hear().await;
    to_ben.say(&anas).await;
    let bens: ([u8; 32], usize) = to_ben.hear().await;
    to_ana.say(&bens).await;
    // The promise names both keys, and ana talks to another one than ben has.
    assert_eq!(ana.ends().await, Step::Failed(Why::Stopped));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_digits_are_made_of_the_keys_that_really_talk() {
    let net = Net::without_servers();
    let (ana, ben) = (pc(&net, "ana").await, pc(&net, "ben").await);
    let (me, number) = (ana.endpoint.id(), [7; 32]);
    let mut stranger = Stranger::is_called(&ana, "ben").await;
    let key = stranger.endpoint.id();
    stranger.say(&commitment(&key, &me, &number)).await;
    let (anas, _): ([u8; 32], usize) = stranger.hear().await;
    stranger.say(&(number, 1)).await;
    assert_eq!(ana.comparing().await.0, digits(&me, &key, &anas, &number));

    let mut stranger = Stranger::calls(&ben, "ana").await;
    let (me, key) = (ben.endpoint.id(), stranger.endpoint.id());
    ben.called_by(&stranger.id()).await;
    ben.look.compare(&stranger.id());
    let promise: [u8; 32] = stranger.hear().await;
    stranger.say(&(number, 1)).await;
    let (bens, _): ([u8; 32], usize) = stranger.hear().await;
    assert_eq!((ben.comparing().await.0, promise), (digits(&key, &me, &number, &bens), commitment(&me, &key, &bens)));
}

#[tokio::test(flavor = "multi_thread")]
async fn they_match_counts_only_once_there_are_digits() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    let mut stranger = Stranger::is_called(&ana, "ben").await;
    ana.look.answer(true);
    sleep(Duration::from_millis(200)).await;
    stranger.say(&commitment(&stranger.endpoint.id(), &ana.endpoint.id(), &[7; 32])).await;
    let _: ([u8; 32], usize) = stranger.hear().await;
    stranger.say(&([7u8; 32], 1)).await;
    ana.comparing().await;
    assert!(timeout(Duration::from_millis(300), stranger.hear::<bool>()).await.is_err());
    assert!(matches!(ana.step(), Step::Comparing { .. }));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_crosses_gives_no_second_guess() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    // Of two calls that cross, that of the smaller key counts.
    let mut endpoint = loopback().await;
    while endpoint.id() > ana.endpoint.id() {
        endpoint = loopback().await;
    }
    let mut stranger = Stranger::is_called_at(endpoint.clone(), &ana, "ben").await;
    stranger.say(&commitment(&endpoint.id(), &ana.endpoint.id(), &[7; 32])).await;
    // It has ana's number, and could compute whether its own is a match.
    let _: ([u8; 32], usize) = stranger.hear().await;
    let conn = endpoint.connect(at(&ana.endpoint), NEARBY).await.unwrap();
    let (tx, rx) = conn.open_bi().await.unwrap();
    let mut again = Stranger { endpoint, conn, tx, rx };
    again.say(&"ben").await;
    assert_eq!(again.code().await, BUSY);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_announced_address_that_could_be_somebody_elses_service_is_not_called() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    let endpoint = loopback().await;
    let service = EndpointAddr::from_parts(endpoint.id(), [TransportAddr::Ip("127.0.0.1:631".parse().unwrap())]);
    ana.seen.send(Seen::There(service, "ben".into())).await.unwrap();
    eventually("a row", async || ana.look.now().found.len() == 1).await;
    ana.look.connect(&endpoint.id().to_string());
    // A call that nobody answers would take ten seconds.
    eventually_in(5, "an end at once", async || ana.step() == Step::Failed(Why::NoAnswer)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_number_that_was_not_promised_or_a_strange_size_shows_no_digits() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    for (number, size) in [([8; 32], 1), ([7; 32], 1001), ([7; 32], 0)] {
        let mut ben = Stranger::is_called(&ana, "ben").await;
        ben.say(&commitment(&ben.endpoint.id(), &ana.endpoint.id(), &[7; 32])).await;
        let _: ([u8; 32], usize) = ben.hear().await;
        ben.say(&(number, size)).await;
        ben.conn.closed().await;
        assert_eq!(ana.ends().await, Step::Failed(Why::Stopped));
    }
    eventually("looking to end", async || ana.look.now().over == Some(Over::Attempts)).await;
}

#[test]
fn the_digits_never_change() {
    let key = |byte| SecretKey::from_bytes(&[byte; 32]).public();
    let show = |n: u8| digits(&key(1), &key(2), &[n; 32], &[4; 32]);
    assert_eq!((show(3), digits(&key(2), &key(1), &[3; 32], &[4; 32])), ("598066".into(), "619206".into()));
    assert!((0..=255).map(show).all(|digits| digits.len() == 6));
    assert!((0..=255).map(show).any(|digits| digits.starts_with('0')));
}

#[test]
fn digits_and_quotation_marks_in_a_name_are_hidden() {
    for (name, shown) in [
        ("Ana's MacBook Pro 16", "Ana's MacBook Pro 16"),
        ("Ana's MacBook 482 913", "Ana's MacBook ### ###"),
        ("DESKTOP-4F7K21A", "DESKTOP-#F#K##A"),
        ("٤٨٢٩ ४८२९ ４８ ④ 𝟜", "#### #### ## # #"),
        ("\"Ben\" “482\" 1»", "Ben ### #"),
        ("\"\"", "Unnamed computer"),
    ] {
        assert_eq!(shown_name(name), shown);
    }
    assert!(shown_name(&"𝟜".repeat(500)).len() <= 240);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_guess_needs_a_click_and_three_end_the_looking() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    // Calls alone get nothing, and count for nothing.
    for _ in 0..5 {
        let mut eve = Stranger::calls(&ana, "ben").await;
        ana.called_by(&eve.id()).await;
        assert!(timeout(Duration::from_millis(100), eve.hear::<[u8; 32]>()).await.is_err());
        eve.conn.close(VarInt::from_u32(0), b"");
        eventually("the call to be gone", async || ana.look.now().found.is_empty()).await;
    }
    // Nor does one that hangs up before ana's number left.
    let mut eve = Stranger::calls(&ana, "ben").await;
    ana.called_by(&eve.id()).await;
    ana.look.compare(&eve.id());
    let _: [u8; 32] = eve.hear().await;
    eve.conn.close(VarInt::from_u32(0), b"");
    assert_eq!(ana.ends().await, Step::Failed(Why::Stopped));
    // A match does not count either.
    let ben = pc(&net, "ben").await;
    let (a, b) = both(&ben, &ana).await;
    assert!(connected(&a) && connected(&b));
    for guess in 1..=3 {
        assert_eq!(ana.look.now().over, None, "before guess {guess}");
        let mut eve = Stranger::calls(&ana, "ben").await;
        ana.called_by(&eve.id()).await;
        ana.look.compare(&eve.id());
        let _: [u8; 32] = eve.hear().await;
        eve.say(&([1u8; 32], 1)).await;
        let _: ([u8; 32], usize) = eve.hear().await;
        ana.comparing().await;
        if guess == 2 {
            ana.look.cancel();
            ana.is(Step::Looking).await;
        } else {
            eve.conn.close(VarInt::from_u32(0), b"");
            assert_eq!(ana.ends().await, Step::Failed(Why::Stopped));
        }
    }
    eventually("looking to end", async || ana.look.now().over == Some(Over::Attempts)).await;
    let late = loopback().await;
    assert!(!matches!(timeout(Duration::from_secs(2), late.connect(at(&ana.endpoint), NEARBY)).await, Ok(Ok(_))), "nobody can call any more");
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_and_rows_have_limits() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    let mut calls = Vec::new();
    for _ in 0..MAX_CALLS {
        let eve = Stranger::calls(&ana, "ben").await;
        ana.called_by(&eve.id()).await;
        calls.push(eve);
    }
    let again = calls[0].endpoint.connect(at(&ana.endpoint), NEARBY).await.unwrap();
    let (tx, rx) = again.open_bi().await.unwrap();
    let mut again = Stranger { endpoint: calls[0].endpoint.clone(), conn: again, tx, rx };
    again.say(&"ben").await;
    assert_eq!((again.code().await, Stranger::calls(&ana, "ben").await.code().await), (BUSY, BUSY));
    assert_eq!(ana.look.now().found.len(), MAX_CALLS);
    // One that found this computer and calls it hears the same.
    let ben = pc(&net, "ben").await;
    ben.sees(&ana.endpoint, "ana").await;
    ben.look.connect(&ana.id());
    assert_eq!(ben.ends().await, Step::Failed(Why::Busy));

    // A call does not rename a row that was found.
    calls.iter().for_each(|call| call.conn.close(VarInt::from_u32(0), b""));
    eventually("the calls to be gone", async || ana.look.now().found.is_empty()).await;
    let endpoint = loopback().await;
    ana.sees(&endpoint, "ben").await;
    let conn = endpoint.connect(at(&ana.endpoint), NEARBY).await.unwrap();
    let (mut tx, _rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &"cy").await.unwrap();
    ana.called_by(&endpoint.id().to_string()).await;
    let now = ana.look.now();
    assert!(now.found.len() == 1 && now.found[0].name == "ben" && !now.full);

    let made_up = || EndpointAddr::from(SecretKey::generate().public());
    for _ in 0..MAX_ROWS {
        ana.seen.send(Seen::There(made_up(), "x".into())).await.unwrap();
    }
    eventually("a full list", async || ana.look.now().full).await;
    assert_eq!(ana.look.now().found.len(), MAX_ROWS);
    assert_eq!(Stranger::calls(&ana, "ben").await.code().await, BUSY, "nobody could see it");
    ana.seen.send(Seen::Nobody { crowded: true }).await.unwrap();
    eventually("only the one that calls", async || ana.look.now().found.len() == 1).await;
    assert!(ana.look.now().full && ana.look.now().found[0].calls);
}

#[test]
fn every_name_on_the_network_counts_also_one_that_is_no_key() {
    let (notice, mut noticed) = mpsc::channel(8);
    let (mut names, at) = (Names::new(notice), [("192.168.1.7".parse().unwrap(), 5000)]);
    let key = SecretKey::generate().public();
    assert!(names.hear(&key.to_string(), &at, "ben"));
    assert!(matches!(noticed.try_recv().unwrap(), Seen::There(addr, name) if addr.id == key && name == "ben" && addr.ip_addrs().count() == 1));
    // One that says the same again and again takes no more room, and neither does one that is gone.
    for i in 0..3 * MAX_SEEN {
        assert!(names.hear(&key.to_string(), &at, "ben") && names.hear("no key", &at, ""));
        assert!(names.hear(&format!("gone {i}"), &at, "") && names.hear(&format!("gone {i}"), &[], ""));
    }
    while noticed.try_recv().is_ok() {}
    assert!(names.hear(&key.to_string(), &[], "") && matches!(noticed.try_recv().unwrap(), Seen::Gone(id) if id == key));

    let last = (0..2 * MAX_SEEN).find(|i| !names.hear(&format!("made up {i}"), &at, "")).unwrap();
    assert_eq!(last + 2, MAX_SEEN + 1, "with the one that is no key");
    assert!(!names.hear(&key.to_string(), &at, "ben") && noticed.is_closed());

    // Nobody would hear again that it is gone, so without room for that it starts again too.
    let (notice, mut noticed) = mpsc::channel(1);
    let mut names = Names::new(notice);
    assert!(names.hear(&key.to_string(), &at, "ben") && !names.hear(&key.to_string(), &[], ""));
    assert!(noticed.try_recv().is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn both_press_connect_at_once() {
    let net = Net::without_servers();
    let (ana, ben) = (pc(&net, "ana").await, pc(&net, "ben").await);
    ana.sees(&ben.endpoint, "ben").await;
    ben.sees(&ana.endpoint, "ana").await;
    // Somebody else calls too, and pushes nothing aside.
    let eve = Stranger::calls(&ana, "ben").await;
    ana.called_by(&eve.id()).await;
    ana.look.connect(&ben.id());
    ben.look.connect(&ana.id());
    assert_eq!(ana.comparing().await.0, ben.comparing().await.0);
    ana.look.answer(true);
    ben.look.answer(true);
    assert!(connected(&ana.ends().await) && connected(&ben.ends().await));

    // The one with the larger key cannot be called, so the call of the other one counts.
    let (cy, dan) = (pc(&net, "cy").await, pc(&net, "dan").await);
    let (small, large) = if cy.endpoint.id() < dan.endpoint.id() { (cy, dan) } else { (dan, cy) };
    let nowhere = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let blocked = EndpointAddr::from_parts(large.endpoint.id(), [TransportAddr::Ip(nowhere.local_addr().unwrap())]);
    small.seen.send(Seen::There(blocked, "blocked".into())).await.unwrap();
    eventually("a row", async || small.look.now().found.len() == 1).await;
    large.sees(&small.endpoint, "small").await;
    small.look.connect(&large.id());
    small.is(Step::Calling(large.id())).await;
    large.look.connect(&small.id());
    eventually_in(15, "digits", async || matches!(small.step(), Step::Comparing { .. })).await;
    assert_eq!(small.comparing().await.0, large.comparing().await.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_alone_shares_nothing() {
    let net = Net::without_servers();
    let (ana, ben) = (pc(&net, "ana").await, pc(&net, "ben").await);
    for (yes, no) in [(&ana, &ben), (&ben, &ana)] {
        compare(&ana, &ben).await;
        yes.look.answer(true);
        yes.is(Step::Confirmed).await;
        assert!(matches!(no.step(), Step::Comparing { .. }));
        no.look.answer(false);
        assert_eq!((yes.ends().await, no.ends().await), (Step::Failed(Why::DiffersThere), Step::Failed(Why::Differs)));
    }
    compare(&ana, &ben).await;
    ana.look.answer(true);
    ana.is(Step::Confirmed).await;
    // Until here nobody joined, so the row is still there.
    assert_eq!(ana.look.now().found.len(), 1);
    ana.look.cancel();
    assert_eq!(ben.ends().await, Step::Failed(Why::Stopped));
    for one in [&ana, &ben] {
        assert!(held(&one.team.invites).is_empty() && one.team.reach().await == Reach::Off);
        eventually("looking to end", async || one.look.now().over == Some(Over::Attempts)).await;
    }
}

/// Plays the side that joins, up to the invite.
async fn invited_by(ben: &Pc) -> (Stranger, String) {
    let mut eve = Stranger::calls(ben, "ana").await;
    ben.called_by(&eve.id()).await;
    ben.look.compare(&eve.id());
    let _: [u8; 32] = eve.hear().await;
    eve.say(&([1u8; 32], 1)).await;
    let _: ([u8; 32], usize) = eve.hear().await;
    ben.comparing().await;
    eve.say(&true).await;
    ben.look.answer(true);
    assert!(eve.hear::<bool>().await);
    let invite = eve.hear().await;
    (eve, invite)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_side_that_invites_believes_only_itself() {
    let net = Net::without_servers();
    let ben = pc(&net, "ben").await;
    // It says that it joined, and did not.
    let (eve, invite) = invited_by(&ben).await;
    eve.conn.close(VarInt::from_u32(0), b"");
    assert_eq!(ben.ends().await, Step::Failed(Why::NotJoinedThere));
    let late = net.open("late", ()).await;
    assert!(late.join(&invite).await.is_err() && held(&ben.team.invites).is_empty());
    // It joined, and says that the digits differ.
    let (eve, invite) = invited_by(&ben).await;
    late.join(&invite).await.unwrap();
    eve.conn.close(DIFFERS, b"");
    assert!(connected(&ben.ends().await) && knows(&ben.team, &late.id()).await);
    assert_eq!(ben.look.now().over, None, "both confirmed, so neither counts");
    // It never joins, and its line breaks without a word. The person has closed the page.
    let short = look_as(&ben.team, Times { join: Duration::from_millis(500), ..TIMES }).await;
    let (_eve, invite) = invited_by(&short).await;
    drop(short.look);
    eventually("the invite to be cancelled", async || held(&ben.team.invites).values().all(|made| made.used)).await;
    assert!(net.open("later", ()).await.join(&invite).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn it_finishes_although_the_page_is_closed() {
    let net = Net::without_servers();
    for closes in ["ana", "ben", "both"] {
        let (ana, ben) = (pc(&net, &format!("ana-{closes}")).await, pc(&net, &format!("ben-{closes}")).await);
        compare(&ana, &ben).await;
        ana.look.answer(true);
        ana.is(Step::Confirmed).await;
        ben.look.answer(true);
        eventually("both to have confirmed", async || {
            let sure = |pc: &Pc| matches!(pc.step(), Step::Connecting | Step::Connected { .. });
            sure(&ana) && sure(&ben)
        })
        .await;
        let (Pc { team: a, look: at_a, .. }, Pc { team: b, look: at_b, .. }) = (ana, ben);
        let _kept = [(closes == "ben").then_some(at_a), (closes == "ana").then_some(at_b)];
        eventually("both to be in one team", async || a.peers().await.unwrap().len() == 1 && b.peers().await.unwrap().len() == 1).await;
        eventually("no open invite", async || held(&b.invites).values().all(|made| made.used)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sizes_of_the_teams_are_read_when_the_comparison_starts() {
    let net = Net::without_servers();
    let (ben, cy, dan) = (pc(&net, "ben").await, pc(&net, "cy").await, pc(&net, "dan").await);
    compare(&cy, &ben).await;
    let sizes = |(_, here, there, removed)| (here, there, removed);
    assert_eq!((sizes(cy.comparing().await), sizes(ben.comparing().await)), ((1, 1, 0), (1, 1, 0)));
    cy.look.answer(true);
    ben.look.answer(true);
    assert!(connected(&cy.ends().await) && connected(&ben.ends().await));
    // Made while it looks.
    ben.team.db(|s| Ok(s.update_team(&[], &["old".into()])?)).await.unwrap();
    compare(&dan, &ben).await;
    assert_eq!((sizes(dan.comparing().await), sizes(ben.comparing().await)), ((1, 2, 0), (2, 1, 1)));
    dan.look.answer(true);
    ben.look.answer(true);
    assert!(connected(&dan.ends().await) && connected(&ben.ends().await));

    // Two teams, on either side.
    let (eve, fay) = (pc(&net, "eve").await, pc(&net, "fay").await);
    let (a, b) = both(&eve, &fay).await;
    assert!(connected(&a) && connected(&b));
    let (a, b) = both(&eve, &ben).await;
    let Step::Failed(Why::NotJoined(text)) = a else { panic!("{a:?}") };
    assert!(text.starts_with("Both computers already have a team, and two teams cannot be connected. To join"), "{text}");
    assert_eq!(b, Step::Failed(Why::NotJoinedThere));
    assert!(held(&ben.team.invites).values().all(|made| made.used), "no invite stays open");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_that_are_in_one_team_already_hear_that() {
    let net = Net::without_servers();
    let (ana, ben) = (pc(&net, "ana").await, pc(&net, "ben").await);
    let (a, b) = both(&ana, &ben).await;
    assert!(connected(&a) && connected(&b));
    eventually("both to be online", async || link(&ana.team, &ben.team.id()).await == Some(Link::Online)).await;
    // They look once more, so nobody recognizes the other.
    let (ana, ben) = (look_as(&ana.team, TIMES).await, look_as(&ben.team, TIMES).await);
    ana.sees(&ben.endpoint, "ben").await;
    eventually("the name to be known", async || ana.look.now().found[0].same_name).await;
    let (a, b) = both(&ana, &ben).await;
    assert_eq!(a, Step::Failed(Why::NotJoined("Both computers are already in one team.".into())));
    assert!(connected(&b) && held(&ben.team.invites).values().all(|made| made.used));
}

#[tokio::test(flavor = "multi_thread")]
async fn those_that_drop_out_are_named() {
    let net = Net::without_servers();
    let (ana, ben, cy) = (pc(&net, "ana").await, pc(&net, "ben").await, pc(&net, "cy").await);
    let (a, b) = both(&cy, &ben).await;
    assert!(connected(&a) && connected(&b));
    // Ana removed it long ago.
    let gone = cy.team.id();
    ana.team.db(move |s| Ok(s.update_team(&[], &[gone])?)).await.unwrap();
    let (a, b) = both(&ana, &ben).await;
    assert!(connected(&a) && connected(&b));
    ben.is(Step::Connected { dropped: vec!["cy".into()] }).await;
    assert!(!knows(&ben.team, &cy.team.id()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_has_time_but_not_for_ever() {
    let net = Net::without_servers();
    let times = Times { person: Duration::from_millis(1500), ..TIMES };
    let (ana, ben) = (net.quiet("ana", ()), net.quiet("ben", ()));
    let (ana, ben) = (look_as(&ana, times).await, look_as(&ben, times).await);
    // Nobody presses Compare.
    ana.sees(&ben.endpoint, "ben").await;
    ana.look.connect(&ben.id());
    ben.called_by(&ana.id()).await;
    assert_eq!(ana.ends().await, Step::Failed(Why::TooLong));
    eventually("the call to be gone", async || ben.look.now().found.is_empty()).await;
    // One of them presses nothing.
    compare(&ana, &ben).await;
    ana.look.answer(true);
    assert_eq!((ana.ends().await, ben.ends().await), (Step::Failed(Why::TooLong), Step::Failed(Why::TooLong)));
    // Late, and still in time.
    ana.look.connect(&ben.id());
    ben.called_by(&ana.id()).await;
    sleep(Duration::from_millis(900)).await;
    ben.look.compare(&ana.id());
    ana.comparing().await;
    sleep(Duration::from_millis(900)).await;
    ana.look.answer(true);
    ana.is(Step::Confirmed).await;

    let short = look_as(&ana.team, Times { visible: Duration::from_millis(100), ..TIMES }).await;
    eventually("ten minutes to pass", async || short.look.now().over == Some(Over::Time)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_and_a_newer_version_say_so_nearby() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    let other = way().unwrap().alpns(vec![b"agentmind/nearby/0".to_vec()]).clear_ip_transports().bind_addr("127.0.0.1:0").unwrap().bind().await.unwrap();
    ana.sees(&other, "ben").await;
    let answering = other.clone();
    tokio::spawn(async move { while let Some(incoming) = answering.accept().await { drop(incoming.await) } });
    ana.look.connect(&other.id().to_string());
    assert_eq!(ana.ends().await, Step::Failed(Why::OtherVersion));
}

/// Sends small messages to everyone on this network, for some seconds.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a network that carries mDNS, which build servers often lack"]
async fn two_find_each_other_by_themselves() {
    let net = Net::without_servers();
    let (ana, ben) = (net.quiet("ana", ()), net.quiet("ben", ()));
    set_name(&held(&ana.store), "Test ana").unwrap();
    set_name(&held(&ben.store), "Test ben").unwrap();
    let (at_ana, at_ben) = (ana.look_nearby().await.unwrap(), ben.look_nearby().await.unwrap());
    let row = |look: &Looking, name: &str| look.now().found.into_iter().find(|row| row.name == name);
    let begun = Instant::now();
    eventually("both to be found", async || row(&at_ana, "Test ben").is_some() && row(&at_ben, "Test ana").is_some()).await;
    println!("found after {:?}: {:?}", begun.elapsed(), at_ana.now());
    at_ana.connect(&row(&at_ana, "Test ben").unwrap().id);
    eventually("the call", async || row(&at_ben, "Test ana").is_some_and(|row| row.calls)).await;
    println!("called after {:?}", begun.elapsed());
    at_ben.compare(&row(&at_ben, "Test ana").unwrap().id);
    eventually("digits", async || matches!(at_ana.now().step, Step::Comparing { .. }) && matches!(at_ben.now().step, Step::Comparing { .. })).await;
    println!("digits after {:?}", begun.elapsed());
    drop(at_ben);
    eventually_in(30, "it to be gone", async || row(&at_ana, "Test ben").is_none()).await;
    println!("gone after {:?}", begun.elapsed());
}
