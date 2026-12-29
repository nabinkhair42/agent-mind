//! A real shell of one made-up computer, shown on the other. `HOME` is a made-up folder here too.

use super::{Computer, direct, open, session, until, work_in};
use agentmind_engine::app::{Link, Shown, Typed};
use agentmind_engine::shell::Size;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

type Heard = Arc<Mutex<(String, Vec<String>)>>;
type Types = Box<dyn Fn(Typed) + Send + Sync>;

fn show(from: &Computer, id: &str) -> (Types, Heard) {
    let heard = Heard::default();
    let hears = heard.clone();
    let size = Size { columns: 60, lines: 10, cell: (8, 16) };
    let tell = move |shown: Shown| {
        let mut heard = hears.lock().unwrap();
        match shown {
            Shown::Printed(bytes) => heard.0.push_str(&String::from_utf8_lossy(bytes)),
            Shown::Here(system) => heard.1.push(system.into()),
            Shown::Away(why) | Shown::Refused(why) => heard.1.push(why),
            Shown::Ended => heard.1.push("ended".into()),
        }
    };
    (from.app.shell_there(id, "mark", size, tell).unwrap(), heard)
}

pub fn a_shell_on_the_other_device(root: &Path) {
    println!("A terminal on the person's other device:");
    let folder = root.join("shop");
    fs::create_dir_all(&folder).unwrap();
    // Nobody else looks for this program while this runs.
    let shell = std::env::var_os("SHELL").unwrap();
    std::os::unix::fs::symlink("/bin/sh", &shell).unwrap();
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    work_in(&ben.folders.claude, 2, 3, folder.to_str().unwrap());
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    let there = format!("session:@1/{}", session(2));
    let system = || ana.app.overview().unwrap().sessions.iter().find(|s| s.id == there).and_then(|s| s.system.clone());
    let mine = |mine| ben.app.set_mine(&ben.app.computers()[1].id.clone(), mine).unwrap();
    let says = |heard: &Heard, word: &str| heard.lock().unwrap().1.last().is_some_and(|last| last.contains(word));
    let prints = |heard: &Heard, word: &str| heard.lock().unwrap().0.contains(word);

    assert_eq!(system(), None, "a teammate has no terminal");
    let (_, heard) = show(&ana, &there);
    until("a teammate is refused", 10, || says(&heard, "My device"));

    mine(true);
    until("ana knows ben's system", 10, || system().as_deref() == Some(std::env::consts::OS));
    let (types, heard) = show(&ana, &there);
    until("the shell is there", 10, || says(&heard, std::env::consts::OS));
    let line = |line: &str| types(Typed::Bytes(format!("{line}\r").into()));
    // The test has no programs in its `PATH`. Only on a Mac does a shell find them by itself, because it is a login shell.
    line("PATH=/usr/bin:/bin");
    line("echo \"$(basename \"$PWD\") $((6*7)) $(basename \"$HOME\")\"");
    until("it runs in the folder of the session", 10, || prints(&heard, "shop 42 home"));
    types(Typed::Grid([50, 12, 8, 16]));
    line("stty size");
    until("its size", 10, || prints(&heard, "12 50"));
    line("yes");
    until("a flood", 10, || heard.lock().unwrap().0.len() > 2_000_000);
    types(Typed::Bytes(b"\x03".into()));
    line("echo quiet$((1+1))");
    until("Ctrl+C ends it", 10, || prints(&heard, "quiet2"));

    line("echo pid=$$.; sleep 1000");
    let pid = || {
        let all = heard.lock().unwrap().0.clone();
        all.rsplit("pid=").next().and_then(|rest| rest.split_once('.')).map(|(pid, _)| pid.to_string())
    };
    until("something runs", 10, || pid().is_some_and(|pid| pid.parse::<u32>().is_ok()));
    let runs = || Command::new("/bin/kill").args(["-0", &pid().unwrap()]).output().unwrap().status.success();
    assert!(runs());
    mine(false);
    until("ben's shell has ended", 2, || !runs());
    until("ana hears that it was taken back", 10, || says(&heard, "My device"));
    until("ana has no terminal there any more", 10, || system().is_none());

    mine(true);
    until("ana knows it again", 10, || system().is_some());
    let (types, heard) = show(&ana, &there);
    until("a new shell", 10, || says(&heard, std::env::consts::OS));
    types(Typed::Bytes("exit\r".into()));
    until("it ends with its own exit", 10, || says(&heard, "ended"));
    drop(ben);
    until("ben is offline", 10, || ana.link() == Some(Link::Offline));
    assert_eq!(system().as_deref(), Some(std::env::consts::OS), "it is still his own");
    let (types, heard) = show(&ana, &there);
    until("ana hears that", 15, || says(&heard, "is offline"));
    types(Typed::End);
    fs::remove_file(shell).unwrap();
}
