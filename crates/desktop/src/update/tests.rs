use super::*;
use agentmind_release::{Built, list, public};
use std::io::Write as _;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt as _;
use std::sync::{Arc, Mutex};

const SECRET: [u8; 32] = [7; 32];
const INSIDE: &str = if cfg!(target_os = "macos") { "Contents/MacOS" } else { "" };

fn serve(pages: Arc<Mutex<BTreeMap<String, Vec<u8>>>>) -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let mut said = [0; 2000];
            let n = stream.read(&mut said).unwrap_or(0);
            let path = String::from_utf8_lossy(&said[..n]).split(' ').nth(1).unwrap_or_default().to_string();
            let page = pages.lock().unwrap().get(&path).cloned();
            let head = if page.is_some() { "200 OK" } else { "404 Not Found" };
            let page = page.unwrap_or_default();
            let _ = write!(stream, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", page.len());
            let _ = stream.write_all(&page);
        }
    });
    address
}

fn app(at: &Path, version: &str) {
    fs::create_dir_all(at.join(INSIDE)).unwrap();
    let program = at.join(INSIDE).join(PROGRAM);
    fs::write(&program, format!("#!/bin/sh\necho {version}\n")).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
}

fn says(app: &Path) -> String {
    fs::read_to_string(app.join(INSIDE).join(PROGRAM)).unwrap()
}

fn pack(folder: &Path, version: &str) -> Vec<u8> {
    let from = folder.join(format!("made-{version}"));
    app(&from.join("AgentMind.app"), version);
    let file = folder.join("made.tar.gz");
    assert!(
        Command::new("tar")
            .arg("-czf")
            .arg(&file)
            .arg("-C")
            .arg(&from)
            .arg("AgentMind.app")
            .status()
            .unwrap()
            .success()
    );
    fs::read(file).unwrap()
}

#[test]
fn a_signed_newer_version_takes_the_place_of_the_old_one_and_nothing_else_does() {
    let folder = std::env::temp_dir().join(format!("agentmind-update-{}", std::process::id()));
    let installed = folder.join("installed/AgentMind.app");
    app(&installed, "0.1.0");
    let pages = Arc::new(Mutex::new(BTreeMap::new()));
    let address = serve(pages.clone());
    let source = Source::new(&format!("{address}/list"), &public(&SECRET)).unwrap();
    let put = |path: &str, bytes: Vec<u8>| drop(pages.lock().unwrap().insert(path.to_string(), bytes));
    let release = |key: &[u8; 32], version: &str, package: &[u8]| {
        put("/package", package.to_vec());
        put(
            "/list",
            list(
                key,
                version,
                "**New**",
                &[Built { name: system(), url: format!("{address}/package"), bytes: package.to_vec() }],
            )
            .into(),
        );
    };
    let look = || source.look_as("0.1.0");
    let nothing_changed = || says(&installed).contains("0.1.0");
    let good = pack(&folder, "0.2.0");

    assert_eq!(look().unwrap_err(), NO_RELEASE, "the server is there, the list is not");
    release(&[8; 32], "0.2.0", &good);
    assert_eq!(
        look().unwrap_err(),
        "The list of versions is not signed by AgentMind, so it was not used. Try again later."
    );
    for old in ["0.1.0", "0.0.9"] {
        release(&SECRET, old, &good);
        assert_eq!(look(), Ok(None), "{old} is not newer");
    }

    release(&SECRET, "0.2.0", &good);
    let new = look().unwrap().unwrap();
    assert_eq!((new.notes.as_str(), new.size()), ("**New**", Some(good.len() as u64)));
    let mut changed = good.clone();
    *changed.last_mut().unwrap() ^= 1;
    put("/package", changed);
    assert!(source.download_for(&new, &installed, |_| {}).unwrap_err().contains("is not signed"));
    assert!(nothing_changed());

    release(&SECRET, "0.3.0", &good);
    let lies = look().unwrap().unwrap();
    assert!(source.download_for(&lies, &installed, |_| {}).unwrap_err().contains("another version"));
    assert!(nothing_changed());

    release(&SECRET, "0.2.0", &good);
    fs::write(installed.join("own.txt"), "a file of the person").unwrap();
    let ready = source.download_for(&look().unwrap().unwrap(), &installed, |percent| assert!(percent <= 100)).unwrap();
    assert!(nothing_changed(), "it only lies ready");
    ready.install().unwrap();
    assert!(says(&installed).contains("0.2.0"));
    assert!(installed.join("own.txt").exists() && !ready.stage.exists());

    let mut program = Program(installed.join(INSIDE).join(PROGRAM), SystemTime::UNIX_EPOCH);
    assert_eq!(program.replaced().as_deref(), newer("0.2.0", VERSION).then_some("0.2.0"));
    program.1 = fs::metadata(&program.0).unwrap().modified().unwrap();
    assert_eq!(program.replaced(), None, "the same file");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn each_fault_says_what_to_do() {
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let source = |address: String| Source::new(&address, &public(&SECRET)).unwrap();
    assert_eq!(source(format!("http://{nobody}/list")).look().unwrap_err(), OFFLINE);

    // The connection stays open and nothing comes any more, as when a laptop leaves its network.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/list", silent.local_addr().unwrap());
    let holds = std::thread::spawn(move || {
        let (mut stream, _) = silent.accept().unwrap();
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nhalf").unwrap();
        let _ = stream.read_to_end(&mut Vec::new());
    });
    let begun = Instant::now();
    let got = source(address.clone()).fetch(&address, 1000, PACKAGE_TIME, |_| {});
    assert_eq!(got.unwrap_err(), OFFLINE);
    assert!(begun.elapsed() < Duration::from_secs(15));
    holds.join().unwrap();

    assert_eq!(refused(std::io::ErrorKind::StorageFull.into()), FULL);
    assert_eq!(refused(std::io::ErrorKind::ReadOnlyFilesystem.into()), NOT_HERE);
}

#[test]
fn what_lies_ready_is_installed_at_the_end_or_the_next_start_says_why_not() {
    let folder = std::env::temp_dir().join(format!("agentmind-update-why-{}", std::process::id()));
    let (installed, stage) = (folder.join("AgentMind.app"), folder.join(".agentmind-update"));
    app(&installed, "0.1.0");
    let ready = || {
        app(&stage.join("new/AgentMind.app"), "0.2.0");
        Ready { version: "0.2.0".into(), stage: stage.clone(), app: installed.clone() }
    };
    let path = installed.join(INSIDE).join(PROGRAM);
    let program = |at| Program(path.clone(), at);
    let same = || program(fs::metadata(&path).unwrap().modified().unwrap());

    ready().at_the_end(Some(&same()), false);
    assert_eq!(left(&stage).unwrap(), "AgentMind 0.2.0 was not installed, because a message was still being sent.");
    assert!(says(&installed).contains("0.1.0") && !stage.exists());

    ready().at_the_end(Some(&program(SystemTime::UNIX_EPOCH)), true);
    assert_eq!(left(&stage), None);
    assert!(says(&installed).contains("0.1.0"), "what somebody installed by hand stays");

    ready().at_the_end(Some(&same()), true);
    assert_eq!(left(&stage), None);
    assert!(says(&installed).contains("0.2.0"));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_linux_package_is_updated_the_way_it_came() {
    let how = |arch, program: &str, there: &'static [&str]| {
        how("linux", arch, Path::new(program), "0.9.0", |path| there.contains(&path))
    };
    let system = "/usr/bin/agentmind-desktop";
    for (said, command) in [
        (how("x86_64", system, &["/var/lib/dpkg/info/agentmind.list"]), "sudo apt install ./agentmind_0.9.0_amd64.deb"),
        (
            how("aarch64", system, &["/var/lib/dpkg/info/agentmind.list"]),
            "sudo apt install ./agentmind_0.9.0_arm64.deb",
        ),
        (how("x86_64", system, &[]), "sudo dnf install ./agentmind-0.9.0-1.x86_64.rpm"),
        (
            how("aarch64", system, &["/usr/bin/zypper"]),
            "sudo zypper install --allow-unsigned-rpm ./agentmind-0.9.0-1.aarch64.rpm",
        ),
        (
            how("x86_64", "/home/ana/.local/bin/agentmind-desktop", &["/var/lib/dpkg/info/agentmind.list"]),
            "./agentmind-0.9.0-linux-x86_64/install.sh",
        ),
    ] {
        assert!(said.ends_with(command), "{said}");
    }
}

#[test]
fn an_app_that_cannot_be_replaced_stays_whole() {
    let folder = std::env::temp_dir().join(format!("agentmind-update-half-{}", std::process::id()));
    let (installed, stage) = (folder.join("AgentMind.app"), folder.join(".agentmind-update"));
    for (at, version) in [(&installed, "0.1.0"), (&stage.join("new/AgentMind.app"), "0.2.0")] {
        app(at, version);
        fs::create_dir_all(at.join("a")).unwrap();
    }
    // The second step fails: something that is not empty stands where an old part goes.
    let name = if INSIDE.is_empty() { PROGRAM } else { "Contents" };
    fs::create_dir_all(stage.join(VERSION).join(name).join("in the way")).unwrap();
    let ready = Ready { version: "0.2.0".into(), stage, app: installed.clone() };
    assert!(ready.install().is_err());
    assert!(says(&installed).contains("0.1.0") && installed.join("a").exists());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_list_is_checked_with_a_key() {
    assert!(LIST.starts_with("https://") && Source::new(LIST, KEY).is_some());
    assert!(["", "00", "no key"].iter().all(|key| Source::new(LIST, key).is_none()));
}

/// A version that is out has to read the lists of all later ones.
#[test]
fn a_list_may_have_more_or_less_than_this_version_knows() {
    let list = |text: &str| serde_json::from_str::<List>(text).unwrap();
    assert_eq!(list(r#"{"version":"9.0.0","packages":{},"later":{"a":[1]}}"#).notes, "");
    assert_eq!(list(r#"{"version":"9.0.0","packages":{},"notes":"New"}"#).notes, "New");
}

#[test]
fn the_notes_are_about_this_version() {
    let (first, _) = NOTES.split_once('\n').unwrap();
    assert_eq!(first, format!("# AgentMind {VERSION}"), "packaging/notes.md says what is new, also in the window");
    assert!(!notes().is_empty());
}
