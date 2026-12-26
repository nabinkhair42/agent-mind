//! The code that connects two computers, and those who guess it.

use super::*;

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
    assert!(
        !same("012346", &ben, &ana)
            && !same("12345", &ben, &ana)
            && !same("012345", &eve, &ana)
            && !same("012345", &ben, &eve)
            && !same("012345", &ana, &ben)
    );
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
    assert!(
        !matches!(timeout(Duration::from_secs(2), late.connect(at(&ana.endpoint), NEARBY)).await, Ok(Ok(_))),
        "nobody can call any more"
    );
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
        assert!(
            held(&one.team.invites).is_empty() && one.team.reach().await == Reach::Off && one.look.now().over.is_none()
        );
    }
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
