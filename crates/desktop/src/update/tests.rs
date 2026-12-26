use super::*;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt as _;
use std::sync::{Arc, Mutex};

const SECRET: [u8; 32] = [7; 32];
const INSIDE: &str = if cfg!(target_os = "macos") { "Contents/MacOS" } else { "" };

/// Serves what `pages` holds, by its path.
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

/// An app whose program says its version.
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
            list(key, version, &[Built { name: system(), url: format!("{address}/package"), bytes: package.to_vec() }])
                .into(),
        );
    };
    let look = || source.look_as("0.1.0");
    let nothing_changed = || says(&installed).contains("0.1.0");
    let good = pack(&folder, "0.2.0");

    assert!(look().unwrap_err().contains("could not be loaded"));
    release(&[8; 32], "0.2.0", &good);
    assert_eq!(look().unwrap_err(), "The list of versions is not signed by AgentMind.");
    for old in ["0.1.0", "0.0.9"] {
        release(&SECRET, old, &good);
        assert_eq!(look(), Ok(None), "{old} is not newer");
    }

    release(&SECRET, "0.2.0", &good);
    let new = look().unwrap().unwrap();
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
fn without_a_public_place_nothing_is_asked() {
    assert!(Source::new("", &public(&SECRET)).is_none());
    assert!(
        LIST.is_empty() || Source::new(LIST, KEY).is_some_and(|source| source.list.starts_with("https://")),
        "a list needs a key and https"
    );
}
