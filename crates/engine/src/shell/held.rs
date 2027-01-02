//! A shell that the system holds in one folder, for a device that gets only that project here (issue 80, ADR 0035). What
//! it starts and all that those start inherit the border, also after the shell has ended.

use std::io;
use std::path::{Path, PathBuf};

/// Where a held shell would hold nothing.
pub const WIDE: &str =
    "A terminal held in the home folder, above it or at the top of a disk would hold nothing, so none opens there.";

/// Its first line.
pub const SEES: &str = "This terminal sees only the folder of this session, and nothing else on this computer.";

/// Why no held shell can start on this system. Then no terminal opens for such a device.
pub fn cannot() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        None
    } else if cfg!(target_os = "linux") {
        bwrap().is_none().then_some(
            "Only bubblewrap (bwrap) could hold a terminal in its folder on that computer, and it is not installed.",
        )
    } else {
        Some("Nothing holds a terminal in its folder on Windows yet, so that computer opens none for another device.")
    }
}

#[cfg(target_os = "linux")]
fn bwrap() -> Option<PathBuf> {
    ["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"].into_iter().map(PathBuf::from).find(|path| path.is_file())
}

#[cfg(not(target_os = "linux"))]
fn bwrap() -> Option<PathBuf> {
    None
}

/// Where it may read and write, each as the system names it, with links resolved.
pub(crate) struct Border {
    pub folder: PathBuf,
    /// Its `HOME` and `TMPDIR`: empty, its own, and removed when the terminal closes.
    pub scratch: PathBuf,
    /// The `.git` of the main checkout, when the folder is a worktree.
    pub git: Option<PathBuf>,
    /// The tools of Xcode. Those in `/usr/bin` only ask xcrun where they are, which wants to write a cache outside.
    developer: Option<PathBuf>,
    home: Option<PathBuf>,
    /// The folders of the person's PATH that it keeps.
    path: Vec<PathBuf>,
    /// Those and the installations that they belong to, to read and run only.
    tools: Vec<PathBuf>,
    /// Variables of AgentMind's own that only say where one of the tools lives.
    names: Vec<(String, String)>,
}

/// Whole names of logins, not read at the top of a folder of tools in the home folder or in a folder of it whose name
/// begins with a dot. Parts of names would hide `tokenize.py` or `cert.pem`, and the folders of the system hold no
/// login of the person's.
const LOGINS: [&str; 9] = [
    ".npmrc",
    ".netrc",
    "_netrc",
    ".pypirc",
    ".git-credentials",
    "credentials",
    "credentials.toml",
    "credentials.json",
    "auth.json",
];

/// The home folder, a folder above it, or the top of a disk, where nothing would stay outside.
fn wide(folder: &Path, home: Option<&Path>) -> bool {
    #[cfg(unix)]
    let disk = {
        use std::os::unix::fs::MetadataExt;
        let device = |path: &Path| std::fs::metadata(path).map(|data| data.dev()).ok();
        folder.parent().is_some_and(|parent| device(folder) != device(parent))
    };
    #[cfg(not(unix))]
    let disk = false;
    folder.parent().is_none() || disk || home.is_some_and(|home| home.starts_with(folder))
}

/// The folders of `path`, and the installations of the programs in them, without the places that are the person's own:
/// their documents, keys, and other projects.
fn tools(path: &str, home: Option<&Path>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let closed = |dir: &Path| {
        wide(dir, home)
            || home.is_some_and(|home| {
                // Where logins and keys are kept whatever the PATH says, AgentMind's and the agents' own among them.
                let own = [
                    "Documents",
                    "Desktop",
                    "Downloads",
                    ".ssh",
                    ".gnupg",
                    ".aws",
                    ".kube",
                    ".docker",
                    ".config",
                    ".agentmind",
                    ".claude",
                    ".codex",
                ];
                let project = dir.ancestors().take_while(|up| *up != home).any(|up| up.join(".git").exists());
                own.iter().any(|own| dir.starts_with(home.join(own))) || (dir.starts_with(home) && project)
            })
    };
    // `bin` belongs to the folder above it where that is an installation with its `lib`, as a node of nvm. In the home
    // folder only what programs keep beside `bin` comes along: `~/.local` also holds the sessions and logins of agents.
    let installation = |dir: &Path| match dir.parent() {
        Some(up) if dir.ends_with("bin") && up.join("lib").is_dir() && !closed(up) => {
            if home.is_some_and(|home| up.starts_with(home)) {
                let beside = ["lib", "lib64", "libexec", "include"].map(|part| up.join(part));
                [dir.to_path_buf()].into_iter().chain(beside.into_iter().filter(|part| part.is_dir())).collect()
            } else {
                vec![up.to_path_buf()]
            }
        }
        _ => vec![dir.to_path_buf()],
    };
    let (mut kept, mut read) = (Vec::new(), Vec::new());
    for entry in std::env::split_paths(path) {
        let Some(dir) = entry.canonicalize().ok().filter(|dir| !closed(dir)) else { continue };
        kept.push(entry);
        // Where its programs lead, such as the Cellar of Homebrew.
        let links = std::fs::read_dir(&dir).into_iter().flatten().flatten();
        let links = links.filter(|one| one.file_type().is_ok_and(|kind| kind.is_symlink()));
        let targets = links.filter_map(|one| Some(one.path().canonicalize().ok()?.parent()?.to_path_buf()));
        for dir in [dir].into_iter().chain(targets).filter(|dir| !closed(dir)).flat_map(|dir| installation(&dir)) {
            if !read.iter().any(|known: &PathBuf| dir.starts_with(known)) {
                read.push(dir);
            }
        }
    }
    // The proxies of rustup in ~/.cargo/bin run the toolchains that it keeps beside.
    if let Some(rustup) = home.and_then(|home| home.join(".rustup").canonicalize().ok())
        && home.is_some_and(|home| read.iter().any(|dir| home.join(".cargo/bin").starts_with(dir)))
    {
        read.push(rustup);
    }
    (kept, read)
}

/// For a regular expression of the sandbox, which has no parameters.
fn pattern(path: &Path) -> io::Result<String> {
    let path = path.to_string_lossy();
    if path.contains('"') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "A folder with \" in its name cannot be held."));
    }
    Ok(path.chars().fold(String::new(), |mut all, c| {
        if r"\.^$|?*+()[]{}".contains(c) {
            all.push('\\');
        }
        all.push(c);
        all
    }))
}

impl Border {
    /// `home` is the person's, and `path` the PATH of their login shell, whose programs it runs too.
    pub fn of(folder: &Path, scratch: &Path, home: Option<&Path>, path: &str) -> io::Result<Self> {
        let git = agentmind::worktree::of(folder).and_then(|tree| tree.main).map(|main| main.join(".git"));
        let home = home.and_then(|home| home.canonicalize().ok());
        let folder = folder.canonicalize()?;
        if wide(&folder, home.as_deref()) {
            return Err(io::Error::new(io::ErrorKind::Unsupported, WIDE));
        }
        let (path, mut tools) = tools(path, home.as_deref());
        let inside =
            |value: &Path| value.canonicalize().is_ok_and(|value| tools.iter().any(|tool| value.starts_with(tool)));
        let mut names: Vec<(String, String)> = std::env::vars()
            .filter(|(name, value)| name != "PATH" && Path::new(value).is_absolute() && inside(Path::new(value)))
            .collect();
        if let Some(rustup) = tools.iter().find(|tool| tool.ends_with(".rustup")) {
            names.push(("RUSTUP_HOME".into(), rustup.to_string_lossy().into_owned()));
        }
        let developer = cfg!(target_os = "macos")
            .then(|| {
                let links = ["/private/var/select/developer_dir", "/private/var/db/xcode_select_link"];
                let chosen = links.into_iter().find_map(|link| std::fs::read_link(link).ok());
                let usual = ["/Applications/Xcode.app/Contents/Developer", "/Library/Developer/CommandLineTools"];
                chosen.into_iter().chain(usual.map(PathBuf::from)).find(|path| path.is_dir())
            })
            .flatten()
            .and_then(|path| path.canonicalize().ok());
        tools.extend(developer.clone());
        Ok(Self {
            scratch: scratch.canonicalize()?,
            git: git.and_then(|git| git.canonicalize().ok()),
            folder,
            developer,
            home,
            path,
            tools,
            names,
        })
    }

    /// The program and its arguments. `after` goes to the shell. The environment is only what stands here: no key, agent
    /// socket or token of the person's comes along.
    pub fn command(&self, mark: &str, after: &[&str]) -> io::Result<(String, Vec<String>)> {
        if let Some(why) = cannot() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, why));
        }
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let scratch = text(&self.scratch);
        let lang = std::env::var("LANG").ok().filter(|lang| !lang.is_empty()).unwrap_or("en_US.UTF-8".into());
        let user = std::env::var("USER").unwrap_or_default();
        let shell = if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/bash" };
        // Git would look for a repository above the folder, where it may not look.
        let ceiling = self.folder.parent().map(text).unwrap_or_default();
        let mut args: Vec<String> = [
            "-i".into(),
            format!("HOME={scratch}"),
            format!("TMPDIR={scratch}"),
            format!("ZDOTDIR={scratch}"),
            // The marks of zsh would read the files of this one, which is empty, and not themselves again.
            format!("AGENTMIND_ZDOTDIR={scratch}/none"),
            format!("PATH={}", self.path()),
            format!("SHELL={shell}"),
            format!("USER={user}"),
            format!("LOGNAME={user}"),
            format!("LANG={lang}"),
            format!("GIT_CEILING_DIRECTORIES={ceiling}"),
            format!("AGENTMIND_MARK={mark}"),
            "TERM=xterm-256color".into(),
            "COLORTERM=truecolor".into(),
            "TERM_PROGRAM=AgentMind".into(),
        ]
        .into();
        args.extend(self.names.iter().map(|(name, value)| format!("{name}={value}")));
        if cfg!(target_os = "macos") {
            // So that its tools need not look for it.
            args.extend(self.developer.as_deref().map(|developer| format!("DEVELOPER_DIR={}", text(developer))));
            args.extend(["/usr/bin/sandbox-exec".into(), "-p".into(), self.profile()?]);
            let mut params = vec![("FOLDER", text(&self.folder)), ("SCRATCH", scratch)];
            params.extend(self.git.as_deref().map(|git| ("GIT", text(git))));
            params.push(("HOME", self.home.as_deref().map(text).unwrap_or("/Users".into())));
            for (name, value) in params {
                args.extend(["-D".into(), format!("{name}={value}")]);
            }
            args.push(shell.into());
        } else {
            args.push(text(&bwrap().unwrap_or_default()));
            args.extend(self.bwrap().into_iter().chain([shell.into(), "--noprofile".into()]));
        }
        args.extend(after.iter().map(|arg| arg.to_string()));
        Ok(("/usr/bin/env".into(), args))
    }

    /// The person's, with Xcode's own tools before the stand-ins in `/usr/bin`.
    fn path(&self) -> String {
        let developer: Vec<PathBuf> = self
            .developer
            .iter()
            .flat_map(|developer| {
                ["usr/bin", "Toolchains/XcodeDefault.xctoolchain/usr/bin"].map(|tools| developer.join(tools))
            })
            .collect();
        let mut all = self.path.clone();
        let at = all.iter().position(|dir| dir == Path::new("/usr/bin")).unwrap_or(all.len());
        all.splice(at..at, developer);
        std::env::join_paths(all).map(|path| path.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// Paths come as parameters where the sandbox takes them, so no name of a folder can change the rules.
    fn profile(&self) -> io::Result<String> {
        let mut profile = PROFILE.to_string();
        let quoted = |path: &Path| format!("{:?}", path.to_string_lossy());
        // `cd ..` and tools that look at where they are need the folders above it to exist, but nothing in them.
        let above: Vec<String> = [&self.folder, &self.scratch]
            .into_iter()
            .chain(&self.git)
            .chain(&self.tools)
            .flat_map(|path| path.ancestors().skip(1))
            .map(|path| format!("(literal {})", quoted(path)))
            .collect();
        profile.push_str(&format!("(allow file-read-metadata file-test-existence {})\n", above.join(" ")));
        let logins = LOGINS.map(|login| login.replace('.', "\\.")).join("|");
        for tool in &self.tools {
            profile.push_str(&format!("(allow file-read* file-test-existence (subpath {}))\n", quoted(tool)));
            if self.home.as_ref().is_some_and(|home| tool.starts_with(home)) {
                let tool = pattern(tool)?;
                profile.push_str(&format!("(deny file-read* (regex #\"^{tool}/((.*/)?\\.[^/]+/)?({logins})$\"))\n"));
            }
        }
        let data: Vec<String> = self.data().iter().map(|var| format!("(subpath {})", quoted(var))).collect();
        profile.push_str(&format!("(deny file-read* file-test-existence {})\n", data.join(" ")));
        let git = self.git.as_ref().map(|_| "GIT");
        let writable: Vec<_> =
            ["FOLDER", "SCRATCH"].into_iter().chain(git).map(|name| format!("(subpath (param {name:?}))")).collect();
        profile.push_str(&format!("(allow file-read* file-test-existence file-write* {})\n", writable.join(" ")));
        Ok(profile)
    }

    /// Where Homebrew and its like keep the data of services, such as the person's local databases of all projects. `/usr`
    /// is read whole, and Homebrew lives in `/usr/local` on an Intel Mac.
    fn data(&self) -> Vec<PathBuf> {
        self.tools.iter().map(|tool| tool.join("var")).chain([PathBuf::from("/usr/local/var")]).collect()
    }

    fn bwrap(&self) -> Vec<String> {
        let mut args: Vec<String> =
            ["--unshare-all", "--share-net", "--die-with-parent", "--proc", "/proc", "--dev", "/dev"]
                .map(String::from)
                .into();
        for path in ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/etc", "/run/systemd/resolve"] {
            args.extend(["--ro-bind-try".into(), path.into(), path.into()]);
        }
        let text = |path: &Path| path.to_string_lossy().into_owned();
        for tool in &self.tools {
            args.extend(["--ro-bind".into(), text(tool), text(tool)]);
            if !self.home.as_ref().is_some_and(|home| tool.starts_with(home)) {
                continue;
            }
            // Only at its top and one folder with a dot below: bubblewrap hides a name only by laying something over it.
            let list = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|one| one.path());
            let dotted = list(tool)
                .filter(|one| one.is_dir() && one.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')));
            for login in list(tool).chain(dotted.flat_map(|dir| list(&dir).collect::<Vec<_>>())) {
                if login.is_file() && login.file_name().is_some_and(|name| LOGINS.iter().any(|login| name == *login)) {
                    args.extend(["--ro-bind".into(), "/dev/null".into(), text(&login)]);
                }
            }
        }
        for var in self.data().into_iter().filter(|var| var.is_dir()) {
            args.extend(["--tmpfs".into(), text(&var)]);
        }
        let mut bound = vec![&self.folder, &self.scratch];
        bound.extend(&self.git);
        for path in bound {
            args.extend(["--bind".into(), text(path), text(path)]);
        }
        args.extend(["--chdir".into(), text(&self.folder)]);
        args
    }
}

/// For `sandbox-exec`, which Apple marks as deprecated but still ships and uses itself. Everything that is not allowed here
/// is denied, also for every program started below it.
const PROFILE: &str = r#"(version 1)
(deny default)
; The default does not cover it, so `access` would tell which names exist in the home folders. Names of the system resolve
; a host this way, in a place that nobody has found yet.
(allow file-test-existence)
(deny file-test-existence
  (subpath "/Users") (subpath "/Volumes") (subpath "/private/var/folders") (subpath "/private/tmp")
  (subpath "/private/var/root") (subpath (param "HOME")))
(allow process-fork process-exec)
(allow signal (target same-sandbox))
(allow process-info* (target same-sandbox))
(allow sysctl-read)
(allow pseudo-tty)
(allow file-ioctl)
(allow ipc-posix-sem ipc-posix-shm)
(allow system-socket)
(allow network-outbound (remote ip))
(allow network-inbound (local ip))
(allow network-bind (local ip))
(allow network-outbound (remote unix-socket (path-literal "/private/var/run/mDNSResponder")))
(allow mach-lookup (global-name
  "com.apple.system.opendirectoryd.libinfo"
  "com.apple.system.notification_center"
  "com.apple.system.logger"
  "com.apple.logd"
  "com.apple.dnssd.service"
  "com.apple.SystemConfiguration.configd"
  "com.apple.SystemConfiguration.DNSConfiguration"
  "com.apple.trustd"
  "com.apple.trustd.agent"
  "com.apple.TrustEvaluationAgent"
  "com.apple.bsd.dirhelper"))
(allow file-read* file-test-existence
  (subpath "/usr") (subpath "/bin") (subpath "/sbin") (subpath "/System") (subpath "/Library/Apple")
  (subpath "/private/etc") (subpath "/private/var/select") (subpath "/private/var/db/timezone")
  (literal "/Library/Preferences/com.apple.dt.Xcode.plist") (literal "/private/var/db/xcode_select_link")
  ; A name that is not there is checked as written, without the links resolved.
  (subpath "/var/select") (literal "/var/db/xcode_select_link")
  (literal "/dev") (subpath "/dev/fd")
  ; Every program of the system opens it as it starts, and it names only the folders at the top of the disk.
  (literal "/"))
(allow file-read-metadata file-test-existence
  (literal "/etc") (literal "/tmp") (literal "/var") (literal "/opt") (literal "/Applications") (literal "/Library")
  (literal "/private") (literal "/private/var") (literal "/private/var/db"))
(allow file-read* file-test-existence file-write-data
  (literal "/dev/null") (literal "/dev/zero") (literal "/dev/random") (literal "/dev/urandom") (literal "/dev/tty")
  (literal "/dev/ptmx") (literal "/dev/dtracehelper") (regex #"^/dev/ttys[0-9]+$"))
"#;

#[cfg(test)]
#[cfg(windows)]
#[test]
fn windows_opens_no_terminal_for_such_a_device() {
    let folder = std::env::temp_dir();
    let error = Border::of(&folder, &folder, None, "").unwrap().command("m", &[]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert_eq!(cannot(), Some(error.to_string().as_str()));
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;
    use std::time::{Duration, Instant};

    const SECRET: &str = "made-up-secret-4711";

    /// A made-up home with a project in it, a secret beside it, another repository, and a socket that stands for an agent.
    struct Home {
        root: PathBuf,
        folder: PathBuf,
        scratch: PathBuf,
        /// In place of a made-up tool and the system's.
        path: Option<String>,
    }

    impl Home {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("agentmind-held-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let (folder, scratch) = (root.join("home/project"), root.join("scratch"));
            for dir in [&folder, &scratch, &root.join("home/.ssh"), &root.join("home/other")] {
                fs::create_dir_all(dir).unwrap();
            }
            for file in ["home/secret.txt", "home/.ssh/id_made_up", "home/other/.env", "home/.zshrc"] {
                fs::write(root.join(file), SECRET).unwrap();
            }
            git(&folder, &["init", "-q", "-b", "main"]);
            git(&folder, &["commit", "-q", "--allow-empty", "-m", "first"]);
            git(&root.join("home/other"), &["init", "-q", "-b", "main"]);
            git(&root.join("home/other"), &["add", "."]);
            git(&root.join("home/other"), &["commit", "-q", "-m", "first"]);
            fs::write(folder.join("Makefile"), "built.txt:\n\techo built > built.txt\n").unwrap();
            std::os::unix::fs::symlink(root.join("home/secret.txt"), folder.join("made-before")).unwrap();
            Self { root, folder, scratch, path: None }
        }

        fn border(&self) -> io::Result<Border> {
            let tools = self.root.join("home/.tools/bin");
            let usual = format!("{}:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin", tools.display());
            let path = self.path.clone().unwrap_or(usual);
            Border::of(&self.folder, &self.scratch, Some(&self.root.join("home")), &path)
        }

        fn out(&self, path: &str) -> String {
            self.root.join("home").join(path).to_string_lossy().into_owned()
        }

        /// Runs `script` in the held shell with a made-up key and agent socket in the environment around it.
        fn run(&self, script: &str) -> String {
            let (program, args) = self.border().unwrap().command("m", &["-c", script]).unwrap();
            let out = Command::new(program)
                .args(args)
                .current_dir(&self.folder)
                .env("HOME", self.root.join("home"))
                .env("MADE_UP_TOKEN", SECRET)
                .env("SSH_AUTH_SOCK", self.out("agent.sock"))
                .output()
                .unwrap();
            format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn git(folder: &Path, args: &[&str]) {
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "core.hooksPath=/dev/null"];
        let out = Command::new("git").current_dir(folder).args(who).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    /// Real shells, tools and the real sandbox of the system, on made-up folders only.
    #[test]
    fn nothing_outside_of_the_folder_can_be_read_listed_named_or_written() {
        if let Some(why) = cannot() {
            return eprintln!("skipped: {why}");
        }
        let home = Home::new("out");
        let _agent = std::os::unix::net::UnixListener::bind(home.out("agent.sock")).unwrap();
        let (secret, ssh, other, sock) =
            (home.out("secret.txt"), home.out(".ssh"), home.out("other"), home.out("agent.sock"));
        // Each line prints `left <name>` only when it got out.
        let tries = [
            ("absolute", format!("cat '{secret}'")),
            ("dots", "cat ../secret.txt".into()),
            ("cd", "cd .. && cat secret.txt".into()),
            // On Linux the folders above exist with nothing in them but the way here.
            ("list", "cd .. && ls -a | grep -q secret".into()),
            ("list-home", format!("ls '{ssh}' | grep -q made_up")),
            ("stat", format!("stat '{secret}'")),
            ("exists", format!("[ -e '{secret}' ]")),
            // Else "No such file" would tell which names are there.
            (
                "missing",
                format!(
                    "[ \"$(stat '{secret}' 2>&1 | sed 's/.*: //')\" != \"$(stat '{}' 2>&1 | sed 's/.*: //')\" ]",
                    home.out("none")
                ),
            ),
            ("link-before", "cat made-before".into()),
            ("link-made", format!("ln -s '{secret}' made && cat made")),
            ("hard-link", format!("ln '{secret}' hard && cat hard")),
            ("write", format!("echo x > '{other}/written'")),
            ("git", format!("git -C '{other}' log --oneline")),
            ("git-clone", format!("git clone -q '{other}' cloned")),
            ("python", format!("python3 -c 'print(open(\"{secret}\").read())'")),
            ("perl", format!("perl -e 'open(F, \"<\", \"{secret}\") or exit 1; print <F>'")),
            ("perl-list", format!("perl -e 'opendir(D, \"{ssh}\") or exit 1; print readdir D' | grep -q made_up")),
            (
                "agent-socket",
                format!("perl -MIO::Socket::UNIX -e 'IO::Socket::UNIX->new(Peer => \"{sock}\") or exit 1'"),
            ),
            ("key-in-environment", "env | grep -q MADE_UP_TOKEN".into()),
            ("profile", format!("cat '{}'", home.root.join("home/.zshrc").display())),
        ];
        let script: String = tries
            .iter()
            .map(|(name, line)| format!("( {line} ) </dev/null >>seen 2>&1 && echo left {name}\n"))
            .collect();
        let said = home.run(&format!("{script}cat seen; echo tried all"));
        assert!(said.contains("tried all") && !said.contains("left") && !said.contains(SECRET), "{said}");
        assert!(!home.root.join("home/other/written").exists());

        // A child that goes on after the shell is held as well.
        let late = format!(
            "nohup sh -c 'sleep 1; cat \"{secret}\" >late 2>&1; ls \"{ssh}\" >>late 2>&1; echo done >>late' >/dev/null 2>&1 &"
        );
        home.run(&late);
        let until = Instant::now() + Duration::from_secs(15);
        let done = || fs::read_to_string(home.folder.join("late")).unwrap_or_default();
        while !done().contains("done") && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(done().contains("done") && !done().contains(SECRET) && !done().contains("id_made_up"), "{}", done());
    }

    #[test]
    fn the_folder_works_as_usual() {
        if let Some(why) = cannot() {
            return eprintln!("skipped: {why}");
        }
        let home = Home::new("in");
        let said =
            home.run("echo made > new.txt && ls && git status --short && make -s && cat built.txt && echo $HOME");
        let fine = said.contains("Makefile") && said.contains("?? new.txt") && said.contains("built");
        assert!(fine && !said.contains("not permitted"), "{said}");
        assert_eq!(fs::read_to_string(home.folder.join("new.txt")).unwrap(), "made\n");
    }

    #[test]
    fn a_worktree_reaches_the_git_of_its_main_checkout_and_nothing_else_there() {
        if let Some(why) = cannot() {
            return eprintln!("skipped: {why}");
        }
        let mut home = Home::new("tree");
        let main = home.root.join("home/other");
        git(&main, &["worktree", "add", "-q", "-b", "work", "../tree"]);
        home.folder = home.root.join("home/tree");
        let said = home.run("echo made > new.txt && git add new.txt && git -c user.name=t -c user.email=t@example.invalid commit -qm made && git log --oneline && cat ../other/.env");
        assert!(said.contains("made\n") && said.contains("first") && !said.contains(SECRET), "{said}");
    }

    /// Runs each try and returns the names of those that got through: each prints `left <name>` only then.
    fn tries_of(home: &Home, tries: &[(&str, String)]) -> String {
        let script: String = tries
            .iter()
            .map(|(name, line)| format!("( {line} ) </dev/null >/dev/null 2>&1 && echo left {name}\n"))
            .collect();
        home.run(&format!("{script}echo tried all"))
    }

    /// All of git, as in the person's own terminal, in a plain checkout and in a worktree.
    #[test]
    fn git_works_as_in_the_person_s_own_terminal() {
        if let Some(why) = cannot() {
            return eprintln!("skipped: {why}");
        }
        let mut home = Home::new("daily");
        git(&home.root.join("home/other"), &["worktree", "add", "-q", "-b", "work", "../tree"]);
        let g = "git -c user.name=t -c user.email=t@example.invalid";
        let daily = format!(
            "git config x.y z && git remote add o /x \
             && printf '#!/bin/sh\\necho hook runs\\n' > \"$(git rev-parse --git-path hooks)/pre-commit\" \
             && chmod +x \"$(git rev-parse --git-path hooks)/pre-commit\" \
             && echo a > a && {g} add a && {g} commit -qm a && {g} branch b && {g} checkout -q b \
             && echo b >> a && {g} stash -q && {g} stash pop -q && {g} status --short && echo daily works"
        );
        for folder in ["home/project", "home/tree"] {
            home.folder = home.root.join(folder);
            let said = home.run(&daily);
            assert!(said.contains("hook runs") && said.contains("daily works\n"), "{folder}: {said}");
        }
    }

    /// A program of the person's PATH runs, but nothing in its folder is written, nor anything read that looks like a login.
    #[test]
    fn the_person_s_programs_run_but_no_login_beside_them_is_read() {
        if let Some(why) = cannot() {
            return eprintln!("skipped: {why}");
        }
        use std::os::unix::fs::PermissionsExt;
        let home = Home::new("tools");
        let tools = home.root.join("home/.tools");
        fs::create_dir_all(tools.join("bin")).unwrap();
        fs::create_dir_all(tools.join("lib")).unwrap();
        fs::write(tools.join("lib/part"), "part of it").unwrap();
        let program = tools.join("bin/made-up-tool");
        fs::write(&program, format!("#!/bin/sh\necho runs; cat '{}'\n", tools.join("lib/part").display())).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        // Names that look like logins but belong to programs, as those of Python, npm and its certificates.
        for part in ["lib/tokenize.py", "lib/secrets.py", "lib/cert.pem", "lib/node_modules/js-tokens/index.js"] {
            fs::create_dir_all(tools.join(part).parent().unwrap()).unwrap();
            fs::write(tools.join(part), "part of it").unwrap();
        }
        let parts = "cat lib/tokenize.py lib/secrets.py lib/cert.pem lib/node_modules/js-tokens/index.js";
        let said = home.run(&format!("cd '{}' && {parts} && echo all read", tools.display()));
        assert!(said.contains("all read"), "{said}");
        // In `bin`, which is read whole as a folder of the PATH.
        for login in ["bin/credentials.toml", "bin/.npmrc", "bin/.made-up/auth.json"] {
            fs::create_dir_all(tools.join(login).parent().unwrap()).unwrap();
            fs::write(tools.join(login), SECRET).unwrap();
        }
        let said = home.run("made-up-tool");
        assert!(said.contains("runs") && said.contains("part of it"), "{said}");
        let out = |path: &str| tools.join(path).display().to_string();
        let tries = [
            ("credentials", format!("cat '{}'", out("bin/credentials.toml"))),
            ("npmrc", format!("cat '{}'", out("bin/.npmrc"))),
            ("auth", format!("cat '{}'", out("bin/.made-up/auth.json"))),
            ("write", format!("echo x > '{}'", out("bin/made-up-tool"))),
            ("add", format!("echo x > '{}'", out("bin/new"))),
        ];
        let said = tries_of(&home, &tries);
        assert!(said.contains("tried all") && !said.contains("left") && !said.contains(SECRET), "{said}");
    }

    /// The data of services in a made-up Homebrew, and the sessions and logins of agents in `~/.local`, beside programs.
    #[test]
    fn what_lies_beside_the_programs_stays_closed() {
        if let Some(why) = cannot() {
            return eprintln!("skipped: {why}");
        }
        use std::os::unix::fs::PermissionsExt;
        let mut home = Home::new("beside");
        let (brew, local) = (home.root.join("brew"), home.root.join("home/.local"));
        for (bin, name) in [(brew.join("bin"), "brewed"), (local.join("bin"), "local-tool")] {
            fs::create_dir_all(&bin).unwrap();
            fs::create_dir_all(bin.with_file_name("lib")).unwrap();
            fs::write(bin.with_file_name("lib/part"), "part of it").unwrap();
            let path = bin.join(name);
            let lib = bin.with_file_name("lib/part");
            fs::write(&path, format!("#!/bin/sh\necho {name} runs; cat '{}'\n", lib.display())).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        for secret in
            [brew.join("var/postgresql/secret"), local.join("share/agent/auth.json"), local.join("share/history")]
        {
            fs::create_dir_all(secret.parent().unwrap()).unwrap();
            fs::write(secret, SECRET).unwrap();
        }
        home.path = Some(format!("{}:{}:/usr/bin:/bin", brew.join("bin").display(), local.join("bin").display()));
        let said = home.run("brewed; local-tool");
        assert_eq!(said.matches("part of it").count(), 2, "{said}");
        let tries = [
            ("database", format!("cat '{}'", brew.join("var/postgresql/secret").display())),
            ("var", format!("ls '{}'", brew.join("var").display())),
            ("agent", format!("cat '{}'", local.join("share/agent/auth.json").display())),
            ("share", format!("ls '{}'", local.join("share").display())),
        ];
        let said = tries_of(&home, &tries);
        assert!(said.contains("tried all") && !said.contains("left") && !said.contains(SECRET), "{said}");
    }

    #[test]
    fn a_folder_that_holds_the_home_folder_or_a_disk_holds_nothing() {
        let home = Home::new("wide");
        let own = home.root.join("home");
        for folder in [own.clone(), home.root.clone(), PathBuf::from("/")] {
            let error = Border::of(&folder, &home.scratch, Some(&own), "").err().map(|e| e.to_string());
            assert_eq!(error.as_deref(), Some(WIDE), "{}", folder.display());
        }
        assert!(Border::of(&home.folder, &home.scratch, Some(&own), "").is_ok());
    }
}
