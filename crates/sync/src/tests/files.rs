use super::*;
use crate::files::NEEDS_NEW;
use agentmind::attached::{Attached, LARGEST_FILE, take, wants};

/// Keeps what comes like the app, and has one message with pictures.
#[derive(Clone)]
struct Folder {
    data: PathBuf,
    new: bool,
    taken: Arc<AtomicUsize>,
    pictures: Vec<Option<Vec<u8>>>,
}

impl Handler for Folder {
    fn live(&self) -> Live {
        Live { takes_files: self.new, ..Live::default() }
    }
    fn wants(&self, file: &Attached, sender: &Peer) -> Result<bool, String> {
        wants(&self.data, &sender.id, file).map_err(|e| e.to_string())
    }
    fn take(&self, file: &Attached, bytes: &[u8], sender: &Peer) -> Result<(), String> {
        self.taken.fetch_add(1, Ordering::SeqCst);
        take(&self.data, &sender.id, file, bytes).map_err(|e| e.to_string())
    }
    fn pictures(&self, message: &str) -> Result<Vec<Option<Vec<u8>>>, String> {
        if message == "message:s:1" { Ok(self.pictures.clone()) } else { Err("not here".into()) }
    }
    fn step_pictures(&self, id: &str, step: &str) -> crate::questions::Pictures {
        if (id, step) == ("session:s", "t") { Ok(self.pictures.clone()) } else { Err("not here".into()) }
    }
}

fn file(nr: usize, name: &str, bytes: &[u8]) -> Attached {
    Attached { id: format!("{nr:032x}"), name: name.into(), size: bytes.len() as u64 }
}

#[tokio::test(flavor = "multi_thread")]
async fn files_and_pictures_cross_and_only_inside_the_team() {
    let net = Net::new();
    let picture = [b"\x89PNG\r\n\x1a\n".to_vec(), vec![7; 3_000_000]].concat();
    let ana = Folder {
        data: net.dir("ana's data"),
        new: true,
        taken: Arc::default(),
        pictures: vec![Some(picture.clone()), None, Some(picture.clone())],
    };
    let (a, b) = (net.open("ana", ana.clone()).await, net.open("ben", ()).await);
    let running = tokio::spawn(a.clone().run());
    b.join(&invite(&a)).await.unwrap();
    let (id, here) = (a.id(), net.dir("ben's data"));
    let given = |file: Attached, bytes: &[u8]| {
        let path = here.join(&file.id);
        std::fs::write(&path, bytes).unwrap();
        (file, path)
    };

    let log = vec![b'x'; 2_000_000];
    let both = [given(file(1, "", &picture), &picture), given(file(2, "../../run.log", &log), &log)];
    for _ in 0..2 {
        assert_eq!(b.give_files(&id, &both).await, Ok(()));
    }
    assert_eq!(ana.taken.load(Ordering::SeqCst), 2, "what is there is not sent again");
    let there =
        |place: &str, name: &str| std::fs::read(agentmind::attached::theirs(&ana.data.join(place), &b.id()).join(name));
    assert_eq!(there("pictures", &format!("agentmind-{:032x}.png", 1)).unwrap(), picture);
    assert_eq!(there("files", &format!("agentmind-{:032x}-run.log", 2)).unwrap(), log);

    // A refusal and a lost copy end it, and they say why.
    let large = (Attached { size: LARGEST_FILE + 1, ..file(3, "a.zip", b"") }, here.join("none"));
    let gone = (file(4, "a.zip", b"hi"), here.join("none"));
    let words = given(file(5, "", b"words"), b"words");
    for (wrong, why) in [(large, "50 MB"), (gone, "gone"), (words, "Only PNG")] {
        let said = b.give_files(&id, &[wrong]).await;
        assert!(matches!(&said, Err(Delivery::Refused(said)) if said.contains(why)), "{said:?}");
    }

    assert_eq!(b.pictures(&id, "message:s:1").await.unwrap(), ana.pictures);
    assert_eq!(b.step_pictures(&id, "session:s", "t").await.unwrap(), ana.pictures);
    assert!(b.pictures(&id, "message:s:2").await.unwrap_err().to_string().contains("not here"));

    // Out of the team it gives and gets nothing.
    let before = ana.taken.load(Ordering::SeqCst);
    a.remove(&b.id()).await.unwrap();
    assert!(b.give_files(&id, &[given(file(6, "late.txt", b"hi"), b"hi")]).await.is_err());
    assert!(b.pictures(&id, "message:s:1").await.is_err());
    assert_eq!(ana.taken.load(Ordering::SeqCst), before);
    stop(a, running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_or_an_older_computer_leaves_the_message_here() {
    let net = Net::new();
    let old = Folder { data: net.dir("ana's data"), new: false, taken: Arc::default(), pictures: Vec::new() };
    let (a, b) = (net.open("ana", old.clone()).await, net.open("ben", ()).await);
    let running = tokio::spawn(a.clone().run());
    b.join(&invite(&a)).await.unwrap();
    let path = net.dir("ben's data").join("a.txt");
    std::fs::write(&path, "hello").unwrap();
    let one = file(1, "a.txt", b"hello");
    let files = [(one.clone(), path)];
    assert_eq!(b.give_files(&a.id(), &files).await, Err(Delivery::Refused(NEEDS_NEW.into())));

    // It hangs up in the middle of the bytes. Nothing of them stays.
    let (conn, _) = b.connect(&a.id(), ASK).await.unwrap();
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &Ask::Give { file: one }).await.unwrap();
    assert_eq!(receive::<Result<bool, String>>(&mut rx, MAX_SHORT, MESSAGE_WAIT).await.unwrap(), Ok(true));
    tx.write_all(b"hel").await.unwrap();
    conn.close(VarInt::from_u32(0), b"");
    sleep(Duration::from_millis(200)).await;
    assert!(old.taken.load(Ordering::SeqCst) == 0 && !old.data.join("files").exists());

    let id = a.id();
    stop(a, running).await;
    assert_eq!(b.give_files(&id, &files).await, Err(Delivery::NotSent(Link::Offline)));
}
