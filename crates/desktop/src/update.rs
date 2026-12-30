//! Nothing here runs on the window's thread.

use agentmind_engine::start::{VERSION, newer};
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

pub const RELEASES: &str = "https://github.com/nabinkhair42/agent-mind/releases/latest";
/// A file of the newest release.
#[cfg_attr(feature = "driver", allow(dead_code))]
const LIST: &str = "https://github.com/nabinkhair42/agent-mind/releases/latest/download/versions";
/// The public half of the key that signs the list and the packages, as 64 hex digits: packaging/README.md.
#[cfg_attr(feature = "driver", allow(dead_code))]
const KEY: &str = "465ccc059f1dc75f33b33405fdbbdd29f2035a34fed575972ffcf6f5fed3198d";

const LIST_BYTES: u64 = 1 << 20;
/// More than any package, because it is kept in memory until its signature is checked.
const MOST_BYTES: u64 = 1 << 30;
const LIST_TIME: Duration = Duration::from_secs(30);
const PACKAGE_TIME: Duration = Duration::from_secs(60 * 60);
/// After so many seconds without a byte the connection counts as lost.
const SILENT: &str = if cfg!(test) { "1" } else { "30" };
const TRY_TIME: Duration = Duration::from_secs(60);
const PROGRAM: &str = if cfg!(windows) { "agentmind-desktop.exe" } else { "agentmind-desktop" };

type Res<T> = Result<T, String>;

/// What follows the signature in the first line of the list.
#[derive(Serialize, Deserialize)]
struct List {
    version: String,
    /// What is new in it, as Markdown. Lists up to 0.8.9 have none, and AgentMind up to 0.8.9 does not look at it.
    #[serde(default)]
    notes: String,
    /// By system and processor, as in "macos-aarch64".
    packages: BTreeMap<String, Package>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Package {
    url: String,
    size: u64,
    signature: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct New {
    pub version: String,
    /// Empty when the list says nothing.
    pub notes: String,
    /// None when it has to be installed by hand on this system.
    package: Option<Package>,
}

impl New {
    pub fn by_hand(&self) -> bool {
        self.package.is_none()
    }

    /// In bytes.
    pub fn size(&self) -> Option<u64> {
        self.package.as_ref().map(|package| package.size)
    }

    /// What the person does when AgentMind cannot install it.
    pub fn how(&self) -> String {
        let program = std::env::current_exe().unwrap_or_default();
        how(std::env::consts::OS, std::env::consts::ARCH, &program, &self.version, |path| Path::new(path).exists())
    }
}

/// The way in which this one was installed, by the names of the files in packaging/linux/build.sh.
fn how(system: &str, arch: &str, program: &Path, version: &str, there: impl Fn(&str) -> bool) -> String {
    if system != "linux" {
        return "Download it, and put it in place of this one.".into();
    }
    if !program.starts_with("/usr") {
        let name = format!("agentmind-{version}-linux-{arch}");
        return format!("Download {name}.tar.gz, unpack it, and run ./{name}/install.sh");
    }
    if there("/var/lib/dpkg/info/agentmind.list") {
        let arch = if arch == "x86_64" { "amd64" } else { "arm64" };
        let name = format!("agentmind_{version}_{arch}.deb");
        return format!("Download {name}, and run: sudo apt install ./{name}");
    }
    let name = format!("agentmind-{version}-1.{arch}.rpm");
    let install = if there("/usr/bin/zypper") { "zypper install --allow-unsigned-rpm" } else { "dnf install" };
    format!("Download {name}, and run: sudo {install} ./{name}")
}

/// What is new in the version that runs. The release has the same text, and its first line names the version.
pub fn notes() -> &'static str {
    NOTES.split_once('\n').map_or("", |(_, notes)| notes.trim())
}

const NOTES: &str = include_str!("../../../packaging/notes.md");

/// The page that says what is new in it.
pub fn news(version: &str) -> String {
    format!("https://github.com/nabinkhair42/agent-mind/releases/tag/v{version}")
}

#[derive(Clone)]
pub struct Source {
    list: String,
    key: VerifyingKey,
}

/// Checked, and beside the app.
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
    /// None for a key that is none, and in an app for a test without a list of its own.
    pub fn find() -> Option<Self> {
        // An app for a test never asks the real one, and a published app is built without this feature.
        #[cfg(feature = "driver")]
        return Self::new(&std::env::var("AGENTMIND_TEST_LIST").ok()?, &std::env::var("AGENTMIND_TEST_KEY").ok()?);
        #[cfg(not(feature = "driver"))]
        Self::new(LIST, KEY)
    }

    pub fn new(list: &str, key: &str) -> Option<Self> {
        let key = VerifyingKey::from_bytes(&bytes(key)?.try_into().ok()?).ok()?;
        Some(Self { list: list.into(), key })
    }

    pub fn look(&self) -> Res<Option<New>> {
        self.look_as(VERSION)
    }

    fn look_as(&self, this: &str) -> Res<Option<New>> {
        let got = self.fetch(&self.list, LIST_BYTES, LIST_TIME, |_| {})?;
        let cut = got.iter().position(|byte| *byte == b'\n').ok_or(NO_LIST)?;
        let (signature, list) = (&got[..cut], &got[cut + 1..]);
        self.check(list, &String::from_utf8_lossy(signature))
            .map_err(|()| "The list of versions is not signed by AgentMind, so it was not used. Try again later.")?;
        let mut list: List = serde_json::from_slice(list).map_err(|_| NO_LIST)?;
        let package = list.packages.remove(&system());
        Ok(newer(&list.version, this).then_some(New { version: list.version, notes: list.notes, package }))
    }

    fn check(&self, what: &[u8], signature: &str) -> Result<(), ()> {
        let signature = bytes(signature.trim()).and_then(|bytes| Signature::from_slice(&bytes).ok()).ok_or(())?;
        self.key.verify_strict(what, &signature).map_err(drop)
    }

    pub fn download(&self, new: &New, percent: impl Fn(u8)) -> Res<Ready> {
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        self.download_for(new, &root(&program).ok_or(NOT_HERE)?, percent)
    }

    fn download_for(&self, new: &New, app: &Path, percent: impl Fn(u8)) -> Res<Ready> {
        let package = new.package.as_ref().ok_or("There is no package for this system.")?;
        let stage = stage(app).ok_or(NOT_HERE)?;
        // Finds out now that this app must not be changed, and not after it was closed.
        let probe = app.join(".agentmind-update");
        fs::create_dir(&probe).and_then(|()| fs::remove_dir(&probe)).map_err(refused)?;
        let unpacked = stage.join("new");
        for left in [&unpacked, &stage] {
            let _ = fs::remove_dir_all(left);
        }
        fs::create_dir_all(&unpacked).map_err(refused)?;
        let ready = Ready { version: new.version.clone(), stage, app: app.into() };

        let size = package.size.max(1);
        let got =
            self.fetch(&package.url, package.size, PACKAGE_TIME, |got| percent((got.min(size) * 100 / size) as u8))?;
        self.check(&got, &package.signature)
            .map_err(|()| "The new version is not signed by AgentMind, so it was not installed. Try again later.")?;
        let file = ready.stage.join("package.tar.gz");
        fs::write(&file, got).map_err(refused)?;
        let mut unpack = Command::new(tool("tar"));
        run(unpack.arg("-xzf").arg(&file).arg("-C").arg(&unpacked), TRY_TIME).ok_or(NOT_UNPACKED)?;
        // It must start on this computer, and be what the list says.
        let program =
            ready.inside().map(|new| if cfg!(target_os = "macos") { new.join("Contents/MacOS") } else { new });
        let program = program.ok_or(NOT_UNPACKED)?.join(PROGRAM);
        let said = run(Command::new(program).arg("--version"), TRY_TIME)
            .ok_or("The new version does not start on this device, so it was not installed. Keep this one.")?;
        if said != new.version {
            return Err(
                "The package holds another version than it says, so it was not installed. Try again later.".into()
            );
        }
        Ok(ready)
    }

    /// With the system's own `curl`, which knows its certificates. It writes to this program and not to a file, so it
    /// ends when this program does.
    fn fetch(&self, url: &str, limit: u64, time: Duration, got: impl Fn(u64)) -> Res<Vec<u8>> {
        // Only a test has a list without https, on this computer.
        let safe = if self.list.starts_with("https:") { "=https" } else { "=http" };
        let mut curl = Command::new(tool("curl"));
        curl.args(["--disable", "--fail", "--silent", "--location", "--connect-timeout", "20"]);
        curl.args(["--proto", safe, "--proto-redir", safe, "--speed-limit", "1", "--speed-time", SILENT]);
        // Only after an error, when there is nothing else in the output.
        curl.args(["--write-out", "%{onerror}%{http_code}"]);
        curl.arg("--max-filesize").arg(limit.to_string()).arg("--").arg(url);
        let done = finish(&mut curl, time, got).map_err(|_| OFFLINE)?;
        match done.status.code() {
            Some(0) => Ok(done.stdout),
            // As GitHub answers for a release that nobody can see.
            Some(22) if url == self.list && done.stdout.ends_with(b"404") => Err(NO_RELEASE.into()),
            Some(22) => Err("The server for new versions has a problem. Try again later.".into()),
            _ => Err(OFFLINE.into()),
        }
    }
}

pub const NO_RELEASE: &str = "AgentMind has no public release yet, so there is nothing to look for.";
const OFFLINE: &str = "The server for new versions cannot be reached. Check the internet connection, then try again.";
const NO_LIST: &str = "The list of versions cannot be read. Try again later.";
const NOT_UNPACKED: &str = "The new version could not be unpacked. Make room on the disk, then try again.";
const FULL: &str = "The disk is full. Make room, then try again.";
const NOT_HERE: &str = if cfg!(target_os = "macos") {
    "AgentMind cannot be replaced where it is now. Move it to Applications, and open it from there."
} else {
    "AgentMind cannot be replaced where it is now. Its folder must be yours to change."
};

fn refused(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::StorageFull { FULL } else { NOT_HERE }.into()
}

/// The app on a Mac, and on Windows the folder with the programs. None on Linux, where the package manager does it.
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

/// Removes what the last update left. Windows cannot do that while the old version still runs. Returns why the version
/// that lay ready was not installed.
pub fn clean() -> Option<String> {
    let app = std::env::current_exe().ok().and_then(|program| root(&program))?;
    #[cfg(windows)]
    let _ = list_version(&app);
    left(&stage(&app)?)
}

fn left(stage: &Path) -> Option<String> {
    let why = fs::read_to_string(stage.join(WHY)).ok();
    let _ = fs::remove_dir_all(stage);
    why
}

/// In the folder beside the app, for the next start: when it is written, there is no window any more.
const WHY: &str = "why.txt";

/// Puts this version into Windows' list of apps, where packaging/windows/agentmind.nsi wrote the one that it installed.
/// Not for a copy in another folder, and None without an installer's entry.
#[cfg(windows)]
fn list_version(app: &Path) -> Option<()> {
    let list = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AgentMind";
    let entry = windows_registry::CURRENT_USER.options().read().write().open(list).ok()?;
    let installed = fs::canonicalize(entry.get_string("InstallLocation").ok()?).ok()?;
    (installed == fs::canonicalize(app).ok()?).then_some(())?;
    entry.set_string("DisplayVersion", VERSION).ok()
}

impl Ready {
    /// The one folder in the package.
    fn inside(&self) -> Option<PathBuf> {
        let mut found =
            fs::read_dir(self.stage.join("new")).ok()?.flatten().map(|entry| entry.path()).filter(|path| path.is_dir());
        found.next().filter(|_| found.next().is_none())
    }

    /// Installs it, or leaves for the next start why it did not. `stopped` is false while a message is still being sent.
    pub fn at_the_end(&self, program: Option<&Program>, stopped: bool) {
        // Somebody installed another one meanwhile, which stays.
        if program.is_some_and(Program::is_other) {
            return;
        }
        let sends = || format!("AgentMind {} was not installed, because a message was still being sent.", self.version);
        if let Err(why) = stopped.then_some(()).ok_or_else(sends).and_then(|()| self.install()) {
            eprintln!("agentmind: {why}");
            let _ = fs::write(self.stage.join(WHY), why);
        }
    }

    /// All of it or nothing. Only names change, so this works while the old one still runs, also on Windows.
    fn install(&self) -> Res<()> {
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
            return Err(format!("AgentMind {} could not be installed: {e}", self.version));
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

    fn is_other(&self) -> bool {
        fs::metadata(&self.0).and_then(|file| file.modified()).is_ok_and(|at| at != self.1)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// On a Mac a click on a newer AgentMind that was put in its place only brings this one to the front.
    pub fn replaced(&self) -> Option<String> {
        let version = self.is_other().then(|| run(Command::new(&self.0).arg("--version"), TRY_TIME))??;
        newer(&version, VERSION).then_some(version)
    }
}

fn tool(name: &str) -> PathBuf {
    match std::env::consts::OS {
        "windows" => PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into()))
            .join("System32")
            .join(format!("{name}.exe")),
        "macos" => Path::new("/usr/bin").join(name),
        _ => name.into(),
    }
}

/// What it printed, when it ended well.
fn run(command: &mut Command, limit: Duration) -> Option<String> {
    let done = finish(command, limit, |_| {}).ok().filter(|done| done.status.success())?;
    Some(String::from_utf8_lossy(&done.stdout).trim().to_string())
}

/// Tells `got` again and again how many bytes the program has printed.
fn finish(command: &mut Command, limit: Duration, got: impl Fn(u64)) -> Res<Output> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000); // No console window.
    let mut child =
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let mut stdout = child.stdout.take().expect("a pipe").take(MOST_BYTES);
    let so_far = Arc::new(AtomicU64::new(0));
    let count = so_far.clone();
    let reading = std::thread::spawn(move || {
        let (mut said, mut part) = (Vec::new(), vec![0; 1 << 16]);
        while let Ok(n @ 1..) = stdout.read(&mut part) {
            said.extend_from_slice(&part[..n]);
            count.store(said.len() as u64, Ordering::Relaxed);
        }
        said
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
        got(so_far.load(Ordering::Relaxed));
        std::thread::sleep(Duration::from_millis(50));
    };
    Ok(Output { status, stdout: reading.join().unwrap_or_default(), stderr: Vec::new() })
}

pub struct Built {
    pub name: String,
    pub url: String,
    pub bytes: Vec<u8>,
}

/// A line with the signature, then the version, what is new in it, and the packages. `examples/release.rs` calls it.
pub fn list(key: &[u8; 32], version: &str, notes: &str, packages: &[Built]) -> String {
    let key = SigningKey::from_bytes(key);
    let sign = |what: &[u8]| hex(&key.sign(what).to_bytes());
    let package = |Built { name, url, bytes }: &Built| {
        (name.clone(), Package { url: url.clone(), size: bytes.len() as u64, signature: sign(bytes) })
    };
    let packages = packages.iter().map(package).collect();
    let list = List { version: version.into(), notes: notes.into(), packages };
    let list = serde_json::to_string_pretty(&list).expect("only text and numbers");
    format!("{}\n{list}", sign(list.as_bytes()))
}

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

#[cfg(test)]
#[cfg(unix)]
mod tests;
