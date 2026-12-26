//! New versions of AgentMind: finds them in a signed list, downloads them and puts them in place of this one. Nothing here
//! runs on the window's thread.

use agentmind_engine::start::{VERSION, newer};
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime};

/// Where the signed list of versions is, as https. Empty until the project has a public place: then nothing goes to the
/// network, and a newer version comes as a package.
const LIST: &str = "";
/// The public half of the key that signs the list and the packages, as 64 hex digits. packaging/README.md says how to
/// make one.
const KEY: &str = "";

/// The largest list that is read, in bytes.
const LIST_BYTES: u64 = 1 << 20;
const LIST_TIME: Duration = Duration::from_secs(30);
const PACKAGE_TIME: Duration = Duration::from_secs(60 * 60);
const TRY_TIME: Duration = Duration::from_secs(20);
const PROGRAM: &str = if cfg!(windows) { "agentmind-desktop.exe" } else { "agentmind-desktop" };

type Res<T> = Result<T, String>;

/// What follows the signature in the first line of the list.
#[derive(Serialize, Deserialize)]
struct List {
    version: String,
    /// By system and processor, as in "macos-aarch64".
    packages: BTreeMap<String, Package>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Package {
    url: String,
    size: u64,
    signature: String,
}

/// A version that is newer than this one.
#[derive(Clone, PartialEq, Debug)]
pub struct New {
    pub version: String,
    /// None when it has to be installed by hand on this system.
    package: Option<Package>,
}

impl New {
    pub fn by_hand(&self) -> bool {
        self.package.is_none()
    }
}

/// Where new versions come from, and who may sign them.
#[derive(Clone)]
pub struct Source {
    list: String,
    key: VerifyingKey,
}

/// A checked package that lies beside the app, ready to take its place.
#[derive(Debug)]
pub struct Ready {
    pub version: String,
    stage: PathBuf,
    app: PathBuf,
}

fn system() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

impl Source {
    /// None while there is no public place for new versions.
    pub fn find() -> Option<Self> {
        // Never in a published app, which is built without this feature.
        #[cfg(feature = "driver")]
        if let (Ok(list), Ok(key)) = (std::env::var("AGENTMIND_TEST_LIST"), std::env::var("AGENTMIND_TEST_KEY")) {
            return Self::new(&list, &key);
        }
        Self::new(LIST, KEY)
    }

    fn new(list: &str, key: &str) -> Option<Self> {
        let key = VerifyingKey::from_bytes(&bytes(key)?.try_into().ok()?).ok()?;
        (!list.is_empty()).then(|| Self { list: list.into(), key })
    }

    /// The newest version, when that is newer than this one.
    pub fn look(&self) -> Res<Option<New>> {
        self.look_as(VERSION)
    }

    fn look_as(&self, this: &str) -> Res<Option<New>> {
        let got = self.fetch(&self.list, LIST_BYTES, LIST_TIME, None, |_| {})?;
        let cut = got.iter().position(|byte| *byte == b'\n').ok_or("The list of versions cannot be read.")?;
        let (signature, list) = (&got[..cut], &got[cut + 1..]);
        self.check(list, &String::from_utf8_lossy(signature))
            .map_err(|()| "The list of versions is not signed by AgentMind.")?;
        let mut list: List = serde_json::from_slice(list).map_err(|_| "The list of versions cannot be read.")?;
        let package = list.packages.remove(&system());
        Ok(newer(&list.version, this).then_some(New { version: list.version, package }))
    }

    fn check(&self, what: &[u8], signature: &str) -> Result<(), ()> {
        let signature = bytes(signature.trim()).and_then(|bytes| Signature::from_slice(&bytes).ok()).ok_or(())?;
        self.key.verify_strict(what, &signature).map_err(drop)
    }

    /// Downloads and checks a new version, and tells how many percent there are.
    pub fn download(&self, new: &New, percent: impl Fn(u8)) -> Res<Ready> {
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        self.download_for(new, &root(&program).ok_or(NOT_HERE)?, percent)
    }

    fn download_for(&self, new: &New, app: &Path, percent: impl Fn(u8)) -> Res<Ready> {
        let package = new.package.as_ref().ok_or("There is no package for this system.")?;
        let stage = stage(app).ok_or(NOT_HERE)?;
        // Finds out now that this app must not be changed, and not after it was closed.
        let probe = app.join(".agentmind-update");
        fs::create_dir(&probe).and_then(|()| fs::remove_dir(&probe)).map_err(|_| NOT_HERE)?;
        let unpacked = stage.join("new");
        for left in [&unpacked, &stage] {
            let _ = fs::remove_dir_all(left);
        }
        fs::create_dir_all(&unpacked).map_err(|_| NOT_HERE)?;
        let ready = Ready { version: new.version.clone(), stage, app: app.into() };

        let file = ready.stage.join("package.tar.gz");
        let size = package.size.max(1);
        let got = self.fetch(&package.url, package.size, PACKAGE_TIME, Some(&file), |got| {
            percent((got.min(size) * 100 / size) as u8)
        })?;
        self.check(&got, &package.signature)
            .map_err(|()| "The new version is not signed by AgentMind, so it was not installed.")?;
        let broken = |_| "The new version cannot be unpacked.".to_string();
        let mut unpack = Command::new(tool("tar"));
        finish(unpack.arg("-xzf").arg(&file).arg("-C").arg(&unpacked), TRY_TIME, || {}).map_err(broken)?;
        // It must start on this computer, and be what the list says.
        let program =
            ready.inside().map(|new| if cfg!(target_os = "macos") { new.join("Contents/MacOS") } else { new });
        let program = program.ok_or("The new version cannot be unpacked.")?.join(PROGRAM);
        let said = finish(Command::new(program).arg("--version"), TRY_TIME, || {})
            .map_err(|_| "The new version does not start on this device.")?;
        if String::from_utf8_lossy(&said.stdout).trim() != new.version {
            return Err("The package holds another version than it says.".into());
        }
        Ok(ready)
    }

    /// Reads an address with the system's own `curl`, which knows its certificates and proxies.
    fn fetch(&self, url: &str, limit: u64, time: Duration, to: Option<&Path>, got: impl Fn(u64)) -> Res<Vec<u8>> {
        // Only a test has a list without https, on this computer.
        let safe = if self.list.starts_with("https:") { "=https" } else { "=http" };
        let mut curl = Command::new(tool("curl"));
        curl.args([
            "--disable",
            "--fail",
            "--silent",
            "--location",
            "--proto",
            safe,
            "--proto-redir",
            safe,
            "--connect-timeout",
            "20",
        ]);
        curl.arg("--max-filesize")
            .arg(limit.to_string())
            .args(to.iter().flat_map(|to| [OsStr::new("--output"), to.as_os_str()]));
        curl.arg("--").arg(url);
        let done =
            finish(&mut curl, time, || got(to.and_then(|to| fs::metadata(to).ok()).map_or(0, |file| file.len())));
        let done = done.map_err(|_| "The new version could not be loaded. Check the connection to the internet.")?;
        to.map_or(Ok(done.stdout), |to| fs::read(to).map_err(|e| e.to_string()))
    }
}

const NOT_HERE: &str = if cfg!(target_os = "macos") {
    "AgentMind cannot be replaced where it is now. Move it to Applications, and open it from there."
} else {
    "AgentMind cannot be replaced where it is now. Its folder must be yours to change."
};

/// The folder that a new version replaces: the app on a Mac, and on Windows the folder with the programs. None on Linux,
/// where the system's own package manager does it.
fn root(program: &Path) -> Option<PathBuf> {
    match std::env::consts::OS {
        "macos" => {
            program.ancestors().find(|folder| folder.extension() == Some(OsStr::new("app"))).map(Path::to_path_buf)
        }
        "windows" => program.parent().map(Path::to_path_buf),
        _ => None,
    }
}

/// Beside the app, because a folder can only be moved within one disk.
fn stage(app: &Path) -> Option<PathBuf> {
    Some(app.parent()?.join(".agentmind-update"))
}

/// Removes what the last update left. Windows cannot do that while the old version still runs.
pub fn clean() {
    if let Some(stage) = std::env::current_exe().ok().and_then(|program| stage(&root(&program)?)) {
        let _ = fs::remove_dir_all(stage);
    }
}

impl Ready {
    /// The one folder in the package.
    fn inside(&self) -> Option<PathBuf> {
        let mut found =
            fs::read_dir(self.stage.join("new")).ok()?.flatten().map(|entry| entry.path()).filter(|path| path.is_dir());
        found.next().filter(|_| found.next().is_none())
    }

    /// Puts the new version in place of the old one, all of it or nothing. Only names change, so this is quick and works
    /// while the old one still runs, also on Windows.
    pub fn install(&self) -> Res<()> {
        let new = self.inside().ok_or("The new version is gone.")?;
        // Named by its version: on Windows, an agent that still runs the `agentmind` before it keeps that folder there.
        let old = self.stage.join(VERSION);
        fs::create_dir_all(&old).map_err(|e| e.to_string())?;
        let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut swap = || {
            for entry in fs::read_dir(&new)? {
                let name = entry?.file_name();
                let here = self.app.join(&name);
                let steps = [(here.clone(), old.join(&name)), (new.join(&name), here)];
                for (from, to) in steps.into_iter().filter(|(from, _)| from.symlink_metadata().is_ok()) {
                    fs::rename(&from, &to)?;
                    moved.push((from, to));
                }
            }
            std::io::Result::Ok(())
        };
        if let Err(e) = swap() {
            for (from, to) in moved.iter().rev() {
                let _ = fs::rename(to, from);
            }
            return Err(format!("The new version could not be installed: {e}"));
        }
        let _ = fs::remove_dir_all(&self.stage);
        Ok(())
    }
}

/// The file that this AgentMind was started from, as it was then.
#[derive(Clone)]
pub struct Program(PathBuf, SystemTime);

impl Program {
    pub fn this() -> Option<Self> {
        let path = std::env::current_exe().ok()?;
        let at = fs::metadata(&path).and_then(|file| file.modified()).ok()?;
        Some(Self(path, at))
    }

    /// The version of a newer AgentMind that somebody put in its place meanwhile. On a Mac a click on that one only
    /// brings this one to the front.
    pub fn replaced(&self) -> Option<String> {
        fs::metadata(&self.0).and_then(|file| file.modified()).ok().filter(|at| *at != self.1)?;
        let said = finish(Command::new(&self.0).arg("--version"), TRY_TIME, || {}).ok()?;
        let version = String::from_utf8_lossy(&said.stdout).trim().to_string();
        newer(&version, VERSION).then_some(version)
    }
}

/// A program that comes with the system, by its full path where that is known.
fn tool(name: &str) -> PathBuf {
    match std::env::consts::OS {
        "windows" => PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into()))
            .join("System32")
            .join(format!("{name}.exe")),
        "macos" => Path::new("/usr/bin").join(name),
        _ => name.into(),
    }
}

/// Runs a program to its end, and calls `meanwhile` again and again. What it prints must be short.
fn finish(command: &mut Command, limit: Duration, meanwhile: impl Fn()) -> Res<Output> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000); // No console window.
    let mut child =
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let mut stdout = child.stdout.take().expect("a pipe");
    let reading = std::thread::spawn(move || {
        let mut said = Vec::new();
        std::io::Read::read_to_end(&mut stdout, &mut said).map(|_| said)
    });
    let begun = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if begun.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err("It took too long.".into());
        }
        meanwhile();
        std::thread::sleep(Duration::from_millis(50));
    };
    let stdout = reading.join().ok().and_then(Result::ok).unwrap_or_default();
    if status.success() { Ok(Output { status, stdout, stderr: Vec::new() }) } else { Err(status.to_string()) }
}

/// A package for a release.
pub struct Built {
    /// Its name in the list.
    pub name: String,
    pub url: String,
    pub bytes: Vec<u8>,
}

/// Makes the list for a release: a line with its signature, then the version and the packages. `examples/release.rs`
/// calls it.
pub fn list(key: &[u8; 32], version: &str, packages: &[Built]) -> String {
    let key = SigningKey::from_bytes(key);
    let sign = |what: &[u8]| hex(&key.sign(what).to_bytes());
    let package = |Built { name, url, bytes }: &Built| {
        (name.clone(), Package { url: url.clone(), size: bytes.len() as u64, signature: sign(bytes) })
    };
    let list = List { version: version.into(), packages: packages.iter().map(package).collect() };
    let list = serde_json::to_string_pretty(&list).expect("only text and numbers");
    format!("{}\n{list}", sign(list.as_bytes()))
}

/// The public half of a key, as `KEY` holds it.
pub fn public(key: &[u8; 32]) -> String {
    hex(SigningKey::from_bytes(key).verifying_key().as_bytes())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn bytes(hex: &str) -> Option<Vec<u8>> {
    let digits = hex.as_bytes().chunks(2).map(|two| str::from_utf8(two).ok().filter(|two| two.len() == 2));
    digits.map(|two| u8::from_str_radix(two?, 16).ok()).collect()
}

// The stand-in programs are shell scripts.
#[cfg(test)]
#[cfg(unix)]
mod tests {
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
                let _ =
                    write!(stream, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", page.len());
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
                list(
                    key,
                    version,
                    &[Built { name: system(), url: format!("{address}/package"), bytes: package.to_vec() }],
                )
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
        let ready =
            source.download_for(&look().unwrap().unwrap(), &installed, |percent| assert!(percent <= 100)).unwrap();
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
}
