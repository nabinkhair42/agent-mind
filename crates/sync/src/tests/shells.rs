use super::*;
use crate::shells::{AWAY, Grid, MOST, Printed, Program, Shown, Typed, WAITS};
use std::sync::atomic::AtomicU64;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

const GRID: Grid = [80, 24, 8, 16];

/// Stands in for a shell: a test prints into it and reads what was typed.
struct Stand {
    out: Arc<Printed>,
    typed: Mutex<String>,
    grid: Mutex<Grid>,
    ended: AtomicBool,
}

struct Runs(Arc<Stand>);

impl Program for Runs {
    fn write(&self, bytes: Vec<u8>) {
        held(&self.0.typed).push_str(std::str::from_utf8(&bytes).unwrap());
    }
    fn resize(&self, grid: Grid) {
        *held(&self.0.grid) = grid;
    }
    fn end(&self) {
        self.0.ended.store(true, Ordering::SeqCst);
        self.0.out.over();
        // So that this word would be there before the connection is closed.
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[derive(Clone, Default)]
struct Shells {
    mine: Arc<AtomicBool>,
    all: Arc<Mutex<Vec<Arc<Stand>>>>,
}

impl Handler for Shells {
    fn trusts(&self, _: &Peer) -> bool {
        self.mine.load(Ordering::SeqCst)
    }
    fn shell(&self, session: &str, _: &str, grid: Grid, out: Arc<Printed>) -> Result<Box<dyn Program>, String> {
        if session != "s" {
            return Err("that session is not on this computer".into());
        }
        let (typed, ended) = Default::default();
        let stand = Arc::new(Stand { out, typed, grid: Mutex::new(grid), ended });
        held(&self.all).push(stand.clone());
        Ok(Box::new(Runs(stand)))
    }
}

/// What the other computer sees of one.
struct Seen {
    types: UnboundedSender<Typed>,
    printed: Arc<Mutex<String>>,
    news: Arc<Mutex<Vec<String>>>,
}

impl Seen {
    fn last(&self) -> String {
        held(&self.news).last().cloned().unwrap_or_default()
    }
}

fn show(from: &Arc<Team>, at: &str, session: &str, slow: Duration) -> Seen {
    let (types, typed) = unbounded_channel();
    let (printed, news) = (Arc::<Mutex<String>>::default(), Arc::<Mutex<Vec<String>>>::default());
    let (prints, hears) = (printed.clone(), news.clone());
    let tell = move |shown: Shown| {
        let word = match shown {
            Shown::Printed(bytes) => {
                std::thread::sleep(slow);
                return held(&prints).push_str(std::str::from_utf8(bytes).unwrap());
            }
            Shown::Here(system) => format!("here: {system}"),
            Shown::Away(why) => format!("away: {why}"),
            Shown::Ended => "ended".into(),
            Shown::Refused(why) => format!("refused: {why}"),
        };
        held(&hears).push(word);
    };
    let (from, at, session) = (from.clone(), at.to_string(), session.to_string());
    tokio::spawn(async move { from.show_shell(&at, &session, "mark", GRID, typed, tell).await });
    Seen { types, printed, news }
}

/// Ana has the shells and ben shows them.
async fn two(net: &Net) -> (Shells, Arc<Team>, Arc<Team>) {
    let app = Shells::default();
    let ana = net.open("ana", app.clone()).await;
    tokio::spawn(ana.clone().run());
    let (ben, _) = net.start("ben").await;
    ben.join(&invite(&ana)).await.unwrap();
    both_online(&ana, &ben).await;
    (app, ana, ben)
}

async fn is_here(seen: &Seen) {
    eventually("the shell to be there", async || seen.last().starts_with("here")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_device_of_the_person_gets_a_shell_and_loses_it_at_once() {
    let net = Net::new();
    let (app, ana, ben) = two(&net).await;
    let teammate = show(&ben, &ana.id(), "s", Duration::ZERO);
    eventually("a no", async || teammate.last().starts_with("refused")).await;
    assert!(teammate.last().contains("Choose “My device” for this one there."), "{}", teammate.last());
    // It does not depend on what ben asks before.
    let (conn, _) = ben.connect(&ana.id(), ASK).await.unwrap();
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    let wanted =
        crate::shells::Wanted { id: "one".into(), session: "s".into(), mark: "mark".into(), grid: GRID, has: None };
    send(&mut tx, &Ask::Shell(wanted)).await.unwrap();
    let answer: Result<(String, u64), String> = receive(&mut rx, 4096, MESSAGE_WAIT).await.unwrap();
    assert!(answer.is_err() && held(&app.all).is_empty(), "nothing was started");

    app.mine.store(true, Ordering::SeqCst);
    let seen = show(&ben, &ana.id(), "s", Duration::ZERO);
    is_here(&seen).await;
    assert_eq!(seen.last(), format!("here: {}", std::env::consts::OS));
    let stand = held(&app.all)[0].clone();
    stand.out.add(b"$ password = \"hunter2hunter2\"");
    seen.types.send(Typed::Bytes(b"ls\r".into())).unwrap();
    seen.types.send(Typed::Grid([100, 30, 8, 16])).unwrap();
    eventually("both ways", async || {
        held(&seen.printed).ends_with("\"hunter2hunter2\"")
            && *held(&stand.typed) == "ls\r"
            && held(&stand.grid)[0] == 100
    })
    .await;

    app.mine.store(false, Ordering::SeqCst);
    ana.set_mine(&ben.id(), false).await.unwrap();
    assert!(stand.ended.load(Ordering::SeqCst), "when the call returns");
    eventually("ben to hear why", async || seen.last().contains("Choose “My device”")).await;
    assert_eq!(held(&app.all).len(), 1);

    app.mine.store(true, Ordering::SeqCst);
    for act in ["disconnect", "remove"] {
        let seen = show(&ben, &ana.id(), "s", Duration::ZERO);
        is_here(&seen).await;
        let stand = held(&app.all).last().unwrap().clone();
        if act == "remove" {
            ana.remove(&ben.id()).await.unwrap();
        } else {
            ana.disconnect(&ben.id()).await.unwrap();
        }
        assert!(stand.ended.load(Ordering::SeqCst), "{act}");
        if act == "disconnect" {
            ana.reconnect(&ben.id()).await.unwrap();
            both_online(&ana, &ben).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_or_comes_twice_when_the_connection_breaks() {
    let net = Net::new();
    let (app, ana, ben) = two(&net).await;
    app.mine.store(true, Ordering::SeqCst);
    let seen = show(&ben, &ana.id(), "s", Duration::ZERO);
    is_here(&seen).await;
    let stand = held(&app.all)[0].clone();
    let numbers = |n: std::ops::Range<u32>| n.map(|n| format!("{n}\n")).collect::<String>();
    for part in 0..4 {
        let (out, lines) = (stand.out.clone(), numbers(part * 50_000..(part + 1) * 50_000));
        tokio::task::spawn_blocking(move || lines.as_bytes().chunks(1000).for_each(|piece| out.add(piece)));
        for n in part * 500..(part + 1) * 500 {
            seen.types.send(Typed::Bytes(format!("{n}\n").into())).unwrap();
        }
        // In the middle of it, once on each side.
        sleep(Duration::from_millis(5)).await;
        if part % 2 == 0 {
            ana.woke_up()
        } else {
            ben.woke_up()
        }
        let (all, typed) = (numbers(0..(part + 1) * 50_000), numbers(0..(part + 1) * 500));
        eventually_in(30, "all of it", async || {
            held(&seen.printed).len() >= all.len() && held(&stand.typed).len() >= typed.len()
        })
        .await;
        assert!(*held(&seen.printed) == all && *held(&stand.typed) == typed, "part {part}");
    }
    assert!(held(&seen.news).iter().any(|word| word.starts_with("away")), "it did break");
    assert_eq!(held(&app.all).len(), 1, "the same shell");
    stand.out.add(b"exit\n");
    stand.out.over();
    eventually("the end", async || seen.last() == "ended").await;
    assert!(held(&seen.printed).ends_with("exit\n"));
    eventually("ana to forget it", async || held(&ana.shells.all).is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_waits_and_holds_up_nothing_else() {
    let net = Net::new();
    let (app, ana, ben) = two(&net).await;
    app.mine.store(true, Ordering::SeqCst);
    let seen = show(&ben, &ana.id(), "s", Duration::from_millis(20));
    is_here(&seen).await;
    let stand = held(&app.all)[0].clone();
    let (out, printed) = (stand.out.clone(), Arc::<AtomicU64>::default());
    let counts = printed.clone();
    std::thread::spawn(move || {
        while !out.is_dropped() {
            out.add(&[b'y'; 4096]);
            counts.fetch_add(4096, Ordering::SeqCst);
        }
    });
    sleep(Duration::from_secs(1)).await;
    let waits = || printed.load(Ordering::SeqCst) as usize - held(&seen.printed).len();
    assert!(!held(&seen.printed).is_empty() && waits() <= WAITS + 2 * 4096, "{}", waits());
    let begun = Instant::now();
    ben.live(&ana.id()).await.unwrap();
    seen.types.send(Typed::Bytes(b"\x03".into())).unwrap();
    eventually_in(1, "Ctrl+C to arrive", async || *held(&stand.typed) == "\x03").await;
    assert!(begun.elapsed() < Duration::from_secs(1), "{:?}", begun.elapsed());

    // Nobody shows it now.
    ben.close().await;
    eventually("ana to notice", async || held(&ana.shells.all)[0].conn.is_none()).await;
    sleep(Duration::from_millis(300)).await;
    let before = printed.load(Ordering::SeqCst);
    sleep(Duration::from_millis(500)).await;
    assert_eq!(printed.load(Ordering::SeqCst), before, "it stands still");
    assert!(stand.out.waiting() <= WAITS + 4096);
    ana.end_left_shells();
    assert!(!stand.ended.load(Ordering::SeqCst), "ben may come back");
    held(&ana.shells.all)[0].since = Instant::now().checked_sub(AWAY * 2).unwrap();
    ana.end_left_shells();
    assert!(stand.ended.load(Ordering::SeqCst) && stand.out.waiting() == 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_device_has_only_so_many() {
    let net = Net::new();
    let (app, ana, ben) = two(&net).await;
    app.mine.store(true, Ordering::SeqCst);
    let mut all = Vec::new();
    for _ in 0..MOST {
        let seen = show(&ben, &ana.id(), "s", Duration::ZERO);
        is_here(&seen).await;
        all.push(seen);
    }
    let more = show(&ben, &ana.id(), "s", Duration::ZERO);
    eventually("a no", async || more.last().contains("too many terminals")).await;
    all[0].types.send(Typed::End).unwrap();
    eventually("the first one to end", async || held(&app.all)[0].ended.load(Ordering::SeqCst)).await;
    is_here(&show(&ben, &ana.id(), "s", Duration::ZERO)).await;
    let wrong = show(&ben, &ana.id(), "other", Duration::ZERO);
    eventually("a no", async || wrong.last().starts_with("refused")).await;
}
