//! Two people connect computers on one network. What finds them is played by the test, except in the last one.

use super::*;
use crate::nearby::*;
use crate::nearby::Turn;
use iroh::EndpointId;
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
    let look = team.look(endpoint.clone(), Finder { seen: found, calling: watch::channel(None).0, log: Default::default(), _task: JoinSet::new() }, times);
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

    /// The code that it shows to one that called.
    async fn shows(&self) -> String {
        eventually("a code", async || matches!(self.step(), Step::Showing { .. })).await;
        let Step::Showing { code, .. } = self.step() else { panic!("it is gone again") };
        code
    }

    /// Until it asks for a code, after so many wrong ones.
    async fn asks(&self, after: usize) {
        eventually("a field", async || matches!(self.step(), Step::Typing { wrong, .. } if wrong == after)).await;
    }

    fn sizes(&self) -> (usize, usize, usize) {
        match self.step() {
            Step::Showing { here, there, removed, .. } | Step::Typing { here, there, removed, .. } => (here, there, removed),
            other => panic!("{other:?}"),
        }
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

/// `a` presses Connect. Returns the code that `b` shows.
async fn call(a: &Pc, b: &Pc) -> String {
    a.sees(&b.endpoint, "b").await;
    a.look.connect(&b.id());
    a.asks(0).await;
    b.shows().await
}

async fn both(a: &Pc, b: &Pc) -> (Step, Step) {
    let code = call(a, b).await;
    a.look.code(&code);
    (a.ends().await, b.ends().await)
}

/// Six digits that are not these.
fn other(code: &str) -> String {
    format!("{:06}", (code.parse::<usize>().unwrap() + 1) % 1_000_000)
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
    async fn calls(pc: &Pc) -> Self {
        let endpoint = loopback().await;
        let conn = endpoint.connect(at(&pc.endpoint), NEARBY).await.unwrap();
        let (tx, rx) = conn.open_bi().await.unwrap();
        let mut new = Self { endpoint, conn, tx, rx };
        new.say(&1).await;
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
        new.hear::<usize>().await;
        new
    }

    /// After it called: tries a code, and hears whether it was right.
    async fn types(&mut self, pc: &Pc, code: &str) -> bool {
        let Turn::Type(theirs) = self.hear().await else { panic!("nothing to type") };
        let (half, mine) = Half::typed(code, &pc.endpoint.id(), &self.endpoint.id());
        let (proof, expected) = half.proofs(&theirs).unwrap();
        self.say(&(mine, proof)).await;
        matches!(receive(&mut self.rx, MAX_SHORT, Duration::from_millis(300)).await, Ok(Turn::Right(proof)) if proof == expected)
    }

    /// After it was called: tries a code, and learns whether the typed one is the same.
    async fn guesses(&mut self, pc: &Pc, code: &str, typed: &str) -> bool {
        let (half, mine) = Half::shown(code, &self.endpoint.id(), &pc.endpoint.id());
        self.say(&1).await;
        self.say(&Turn::Type(mine)).await;
        pc.asks(0).await;
        pc.look.code(typed);
        let (theirs, proof): (Vec<u8>, [u8; 32]) = self.hear().await;
        half.proofs(&theirs).unwrap().0 == proof
    }

    async fn say(&mut self, message: &impl serde::Serialize) {
        send(&mut self.tx, message).await.unwrap();
    }

    async fn hear<T: serde::de::DeserializeOwned>(&mut self) -> T {
        receive(&mut self.rx, MAX_SHORT, MESSAGE_WAIT).await.unwrap()
    }

    async fn code(&self) -> VarInt {
        match timeout(Duration::from_secs(5), self.conn.closed()).await.expect("an end") {
            iroh::endpoint::ConnectionError::ApplicationClosed(close) => close.error_code,
            other => panic!("{other}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_shows_a_code_and_the_other_takes_it() {
    let net = Net::without_servers();
    let (ana, ben) = (pc(&net, "ana").await, pc(&net, "ben").await);
    let code = call(&ana, &ben).await;
    assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
    for one in [&ana, &ben] {
        assert_eq!(one.team.reach().await, Reach::Off, "no server was asked yet");
        assert!(held(&one.team.invites).is_empty() && one.team.peers().await.unwrap().is_empty());
    }
    // As a person may write it.
    ana.look.code(&format!(" {} {}", &code[..3], &code[3..]));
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
async fn a_wrong_code_can_be_typed_again_until_the_third() {
    let net = Net::without_servers();
    let (ana, ben) = (pc(&net, "ana").await, pc(&net, "ben").await);
    let code = call(&ana, &ben).await;
    for wrong in 1..=2 {
        ana.look.code(&other(&code));
        ana.asks(wrong).await;
        assert_eq!(ben.shows().await, code, "it stays the same");
    }
    ana.look.code(&code);
    assert!(connected(&ana.ends().await) && connected(&ben.ends().await));
    assert!(ana.look.now().over.is_none() && ben.look.now().over.is_none());

    let (cy, dan) = (pc(&net, "cy").await, pc(&net, "dan").await);
    let code = call(&cy, &dan).await;
    for wrong in 0..3 {
        cy.asks(wrong).await;
        cy.look.code(&other(&code));
    }
    assert_eq!((cy.ends().await, dan.ends().await), (Step::Failed(Why::WrongCode), Step::Failed(Why::WrongCode)));
    for one in [&cy, &dan] {
        eventually("looking to end", async || one.look.now().over == Some(Over::Attempts)).await;
        assert!(held(&one.team.invites).is_empty() && one.team.reach().await == Reach::Off);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_in_the_middle_does_not_get_in() {
    let net = Net::without_servers();
    let (ana, ben) = (pc(&net, "ana").await, pc(&net, "ben").await);
    let mut to_ana = Stranger::is_called(&ana, "ben").await;
    let mut to_ben = Stranger::calls(&ben).await;
    // Ben shows a code to the stranger, and ana types it for the stranger. Everything is passed on.
    let (_, first): (usize, Turn) = (to_ben.hear().await, to_ben.hear().await);
    to_ana.say(&1).await;
    to_ana.say(&first).await;
    ana.asks(0).await;
    ana.look.code(&ben.shows().await);
    let anas: (Vec<u8>, [u8; 32]) = to_ana.hear().await;
    to_ben.say(&anas).await;
    // The code was right, but not for these keys.
    assert!(matches!(to_ben.hear().await, Turn::Type(_)));
    // Nor does it help to claim that it was right.
    to_ana.say(&Turn::Right([7; 32])).await;
    assert_eq!(ana.ends().await, Step::Failed(Why::Stopped));
    // With a code of its own, it learns only that ana typed another one.
    let mut to_ana = Stranger::is_called(&ana, "ben").await;
    assert!(!to_ana.guesses(&ana, "482914", "482913").await);
    for one in [&ana, &ben] {
        assert!(held(&one.team.invites).is_empty() && one.team.peers().await.unwrap().is_empty());
    }
}

#[test]
fn a_key_exchange_holds_for_one_code_and_two_keys() {
    let key = |byte| SecretKey::from_bytes(&[byte; 32]).public();
    let (ana, ben, eve) = (key(1), key(2), key(3));
    let same = |code: &str, shows: &EndpointId, types: &EndpointId| {
        let ((shown, a), (typed, b)) = (Half::shown("012345", &ben, &ana), Half::typed(code, shows, types));
        let (shown, typed) = (shown.proofs(&b).unwrap(), typed.proofs(&a).unwrap());
        assert!(shown.0 != shown.1);
        shown == typed
    };
    assert!(same("012345", &ben, &ana));
    assert!(!same("012346", &ben, &ana) && !same("12345", &ben, &ana) && !same("012345", &eve, &ana) && !same("012345", &ben, &eve) && !same("012345", &ana, &ben));
    // What is sent back is no answer, and neither is nonsense.
    let ((half, mine), (other, _)) = (Half::shown("012345", &ben, &ana), Half::shown("012345", &ben, &ana));
    assert!(half.proofs(&mine).is_none() && other.proofs(&[]).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_counts_only_once_there_is_a_field() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    let mut ben = Stranger::is_called(&ana, "ben").await;
    ana.look.code("111111");
    sleep(Duration::from_millis(200)).await;
    ben.say(&1).await;
    let (half, mine) = Half::shown("222222", &ben.endpoint.id(), &ana.endpoint.id());
    ben.say(&Turn::Type(mine)).await;
    ana.asks(0).await;
    assert!(timeout(Duration::from_millis(300), ben.hear::<(Vec<u8>, [u8; 32])>()).await.is_err());
    ana.look.code("222222");
    let (theirs, proof): (Vec<u8>, [u8; 32]) = ben.hear().await;
    assert_eq!(half.proofs(&theirs).unwrap().0, proof);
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
    stranger.say(&1).await;
    let (_half, mine) = Half::shown("222222", &endpoint.id(), &ana.endpoint.id());
    stranger.say(&Turn::Type(mine)).await;
    ana.asks(0).await;
    let conn = endpoint.connect(at(&ana.endpoint), NEARBY).await.unwrap();
    let (tx, rx) = conn.open_bi().await.unwrap();
    let mut again = Stranger { endpoint, conn, tx, rx };
    again.say(&1).await;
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
async fn a_strange_size_shows_nothing() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    for size in [0, 1001] {
        let mut ben = Stranger::is_called(&ana, "ben").await;
        ben.say(&size).await;
        assert_eq!(ana.ends().await, Step::Failed(Why::Stopped));
        ana.look.cancel();
        ana.is(Step::Looking).await;
        let mut ben = Stranger { endpoint: loopback().await, ..ben };
        ben.conn = ben.endpoint.connect(at(&ana.endpoint), NEARBY).await.unwrap();
        (ben.tx, ben.rx) = ben.conn.open_bi().await.unwrap();
        ben.say(&size).await;
        assert_eq!(ana.ends().await, Step::Failed(Why::Stopped));
    }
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
async fn three_guesses_end_the_looking() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    // Whoever calls and leaves guessed nothing.
    for _ in 0..5 {
        let mut eve = Stranger::calls(&ana).await;
        ana.shows().await;
        let _: (usize, Turn) = (eve.hear().await, eve.hear().await);
        eve.conn.close(VarInt::from_u32(0), b"");
        assert_eq!(ana.ends().await, Step::Failed(Why::Stopped));
    }
    // A right code does not count either.
    let ben = pc(&net, "ben").await;
    let (a, b) = both(&ben, &ana).await;
    assert!(connected(&a) && connected(&b));
    // Each time another code, and another stranger.
    let mut codes = std::collections::HashSet::new();
    for guess in 1..=3 {
        assert_eq!(ana.look.now().over, None, "before guess {guess}");
        let mut eve = Stranger::calls(&ana).await;
        let code = ana.shows().await;
        assert_eq!(eve.hear::<usize>().await, 2);
        assert!(!eve.types(&ana, &other(&code)).await);
        codes.insert(code);
        if guess == 3 {
            ana.look.cancel();
            ana.is(Step::Looking).await;
        } else {
            eve.conn.close(VarInt::from_u32(0), b"");
            assert!(matches!(ana.ends().await, Step::Failed(Why::Stopped | Why::WrongCode)));
        }
    }
    assert!(codes.len() > 1);
    eventually("looking to end", async || ana.look.now().over == Some(Over::Attempts)).await;
    let late = loopback().await;
    assert!(!matches!(timeout(Duration::from_secs(2), late.connect(at(&ana.endpoint), NEARBY)).await, Ok(Ok(_))), "nobody can call any more");
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_and_rows_have_limits() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    let eve = Stranger::calls(&ana).await;
    let code = ana.shows().await;
    assert_eq!(Stranger::calls(&ana).await.code().await, BUSY);
    // One that found this computer and calls it hears the same.
    let ben = pc(&net, "ben").await;
    ben.sees(&ana.endpoint, "ana").await;
    ben.look.connect(&ana.id());
    assert_eq!((ben.ends().await, ana.shows().await), (Step::Failed(Why::Busy), code));
    eve.conn.close(VarInt::from_u32(0), b"");
    assert_eq!(ana.ends().await, Step::Failed(Why::Stopped));

    // The row of one that calls stays, also when it is not found any more.
    let endpoint = loopback().await;
    ana.sees(&endpoint, "ben").await;
    let conn = endpoint.connect(at(&ana.endpoint), NEARBY).await.unwrap();
    let (mut tx, _rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &1).await.unwrap();
    ana.shows().await;
    assert!(!ana.look.now().full);

    let made_up = || EndpointAddr::from(SecretKey::generate().public());
    for _ in 0..MAX_ROWS {
        ana.seen.send(Seen::There(made_up(), "x".into())).await.unwrap();
    }
    eventually("a full list", async || ana.look.now().full).await;
    assert_eq!(ana.look.now().found.len(), MAX_ROWS);
    ana.seen.send(Seen::Nobody { crowded: true }).await.unwrap();
    eventually("only the one that calls", async || ana.look.now().found.len() == 1).await;
    assert!(ana.look.now().full);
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
    ana.look.connect(&ben.id());
    ben.look.connect(&ana.id());
    let (small, large) = if ana.endpoint.id() < ben.endpoint.id() { (&ana, &ben) } else { (&ben, &ana) };
    small.asks(0).await;
    small.look.code(&large.shows().await);
    assert!(connected(&ana.ends().await) && connected(&ben.ends().await));

    // The one with the larger key cannot be called. Its own call opens the way, and one of the two shows a code.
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
    let shows = |pc: &Pc| matches!(pc.step(), Step::Showing { .. });
    eventually_in(15, "a code", async || shows(&small) || shows(&large)).await;
    let (shown, typed) = if shows(&small) { (&small, &large) } else { (&large, &small) };
    typed.asks(0).await;
    typed.look.code(&shown.shows().await);
    assert!(connected(&small.ends().await) && connected(&large.ends().await));
}

#[tokio::test(flavor = "multi_thread")]
async fn either_can_stop_before_the_code_is_right() {
    let net = Net::without_servers();
    let (ana, ben) = (pc(&net, "ana").await, pc(&net, "ben").await);
    for (stops, other) in [(&ana, &ben), (&ben, &ana)] {
        call(&ana, &ben).await;
        // Until here nobody joined, so the row is still there.
        assert_eq!(ana.look.now().found.len(), 1);
        stops.look.cancel();
        assert_eq!(other.ends().await, Step::Failed(Why::Stopped));
        stops.is(Step::Looking).await;
        other.look.cancel();
        other.is(Step::Looking).await;
    }
    // Ben cancelled a call, so nobody can call ben again. Ben can still call.
    ana.look.connect(&ben.id());
    assert_eq!(ana.ends().await, Step::Failed(Why::Busy));
    ana.look.cancel();
    ana.is(Step::Looking).await;
    call(&ben, &ana).await;
    for one in [&ana, &ben] {
        assert!(held(&one.team.invites).is_empty() && one.team.reach().await == Reach::Off && one.look.now().over.is_none());
    }
}

/// Plays the side that joins, up to the invite.
async fn invited_by(ben: &Pc) -> (Stranger, String) {
    let mut eve = Stranger::calls(ben).await;
    let _: usize = eve.hear().await;
    let code = ben.shows().await;
    assert!(eve.types(ben, &code).await);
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
    // It joined, and says that the code was wrong.
    let (eve, invite) = invited_by(&ben).await;
    late.join(&invite).await.unwrap();
    eve.conn.close(WRONG, b"");
    assert!(connected(&ben.ends().await) && knows(&ben.team, &late.id()).await);
    assert_eq!(ben.look.now().over, None, "the code was right, so neither counts");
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
        let code = call(&ana, &ben).await;
        ana.look.code(&code);
        eventually("the code to be right for both", async || {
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
async fn the_sizes_of_the_teams_are_read_when_it_calls() {
    let net = Net::without_servers();
    let (ben, cy, dan) = (pc(&net, "ben").await, pc(&net, "cy").await, pc(&net, "dan").await);
    let code = call(&cy, &ben).await;
    assert_eq!((cy.sizes(), ben.sizes()), ((1, 1, 0), (1, 1, 0)));
    cy.look.code(&code);
    assert!(connected(&cy.ends().await) && connected(&ben.ends().await));
    // Made while it looks.
    ben.team.db(|s| Ok(s.update_team(&[], &["old".into()])?)).await.unwrap();
    let code = call(&dan, &ben).await;
    assert_eq!((dan.sizes(), ben.sizes()), ((1, 2, 0), (2, 1, 1)));
    dan.look.code(&code);
    assert!(connected(&dan.ends().await) && connected(&ben.ends().await));

    // Two teams, on either side.
    let (eve, fay) = (pc(&net, "eve").await, pc(&net, "fay").await);
    let (a, b) = both(&eve, &fay).await;
    assert!(connected(&a) && connected(&b));
    let (a, b) = both(&eve, &ben).await;
    let Step::Failed(Why::NotJoined(text)) = a else { panic!("{a:?}") };
    assert!(text.starts_with("Both devices already have a team, and two teams cannot be connected. To join"), "{text}");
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
    let code = call(&ana, &ben).await;
    ana.look.code(&code);
    let (a, b) = (ana.ends().await, ben.ends().await);
    assert_eq!(a, Step::Failed(Why::NotJoined("Both devices are already in one team.".into())));
    assert!(connected(&b) && held(&ben.team.invites).values().all(|made| made.used));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_known_name_is_still_marked_when_the_graph_cannot_be_read() {
    let net = Net::without_servers();
    let team = net.quiet("ana", ());
    held(&team.store).update_team(&["made up".into()], &[]).unwrap();
    held(&team.store).hint_name("made up", "ben").unwrap();
    let ana = look_as(&team, TIMES).await;
    ana.sees(&loopback().await, "ben").await;
    assert!(ana.look.now().found[0].same_name);
    held(&team.store).conn.execute_batch("ALTER TABLE computer RENAME TO gone").unwrap();
    team.changed.send_replace(());
    sleep(Duration::from_millis(500)).await;
    assert!(ana.look.now().found[0].same_name);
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
    // Nobody types anything.
    call(&ana, &ben).await;
    assert_eq!((ana.ends().await, ben.ends().await), (Step::Failed(Why::TooLong), Step::Failed(Why::TooLong)));
    // Late, and still in time. A wrong code gives as much time again.
    let code = call(&ana, &ben).await;
    sleep(Duration::from_millis(900)).await;
    ana.look.code(&other(&code));
    ana.asks(1).await;
    sleep(Duration::from_millis(900)).await;
    ana.look.code(&code);
    ana.is(Step::Connecting).await;

    let short = look_as(&ana.team, Times { visible: Duration::from_millis(100), ..TIMES }).await;
    eventually("ten minutes to pass", async || short.look.now().over == Some(Over::Time)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_and_a_newer_version_say_so_nearby() {
    let net = Net::without_servers();
    let ana = pc(&net, "ana").await;
    let other = way().unwrap().alpns(vec![b"agentmind/nearby/1".to_vec()]).clear_ip_transports().bind_addr("127.0.0.1:0").unwrap().bind().await.unwrap();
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
    eventually("a code", async || matches!(at_ana.now().step, Step::Typing { .. }) && matches!(at_ben.now().step, Step::Showing { .. })).await;
    println!("a code after {:?}", begun.elapsed());
    drop(at_ben);
    eventually_in(30, "it to be gone", async || row(&at_ana, "Test ben").is_none()).await;
    println!("gone after {:?}", begun.elapsed());
}
