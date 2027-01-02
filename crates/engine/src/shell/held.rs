//! A shell that the system holds in one folder, for a device that gets only that project here (issue 80, ADR 0035). What
//! it starts and all that those start inherit the border, also after the shell has ended.

use std::io;
use std::path::{Path, PathBuf};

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
}

impl Border {
    pub fn of(folder: &Path, scratch: &Path) -> io::Result<Self> {
        let git = agentmind::worktree::of(folder).and_then(|tree| tree.main).map(|main| main.join(".git"));
        Ok(Self {
            folder: folder.canonicalize()?,
            scratch: scratch.canonicalize()?,
            git: git.and_then(|git| git.canonicalize().ok()),
            developer: cfg!(target_os = "macos")
                .then(|| {
                    let links = ["/private/var/select/developer_dir", "/private/var/db/xcode_select_link"];
                    let chosen = links.into_iter().find_map(|link| std::fs::read_link(link).ok());
                    let usual = ["/Applications/Xcode.app/Contents/Developer", "/Library/Developer/CommandLineTools"];
                    chosen.into_iter().chain(usual.map(PathBuf::from)).find(|path| path.is_dir())
                })
                .flatten()
                .and_then(|path| path.canonicalize().ok()),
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
        if cfg!(target_os = "macos") {
            args.extend(["/usr/bin/sandbox-exec".into(), "-p".into(), self.profile()]);
            let mut params = vec![("FOLDER", text(&self.folder)), ("SCRATCH", scratch)];
            params.extend(self.git.as_deref().map(|git| ("GIT", text(git))));
            let own = std::env::var_os("HOME").map(PathBuf::from).and_then(|home| home.canonicalize().ok());
            params.push(("HOME", own.as_deref().map(text).unwrap_or("/Users".into())));
            params.push(("DEVELOPER", self.developer.as_deref().map(text).unwrap_or("/usr".into())));
            // So that its tools need not look for it.
            args.splice(1..1, self.developer.as_deref().map(|developer| format!("DEVELOPER_DIR={}", text(developer))));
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

    fn path(&self) -> String {
        let developer = self.developer.iter().flat_map(|developer| {
            ["usr/bin", "Toolchains/XcodeDefault.xctoolchain/usr/bin"].map(|tools| developer.join(tools))
        });
        let all = ["/opt/homebrew/bin", "/opt/homebrew/sbin"].map(PathBuf::from).into_iter().chain(developer);
        let all = all.chain(["/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from));
        std::env::join_paths(all).map(|path| path.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// Paths come as parameters, so no name of a folder can change the rules.
    fn profile(&self) -> String {
        let mut profile = PROFILE.to_string();
        // `cd ..` and tools that look at where they are need the folders above it to exist, but nothing in them.
        let above: Vec<String> = [&self.folder, &self.scratch]
            .into_iter()
            .chain(&self.git)
            .flat_map(|path| path.ancestors().skip(1))
            .map(|path| format!("(literal {:?})", path.to_string_lossy()))
            .collect();
        profile.push_str(&format!("(allow file-read-metadata file-test-existence {})\n", above.join(" ")));
        profile.push_str("(allow file-read* file-test-existence (subpath (param \"DEVELOPER\")))\n");
        let git = self.git.as_ref().map(|_| "GIT");
        let writable: Vec<_> =
            ["FOLDER", "SCRATCH"].into_iter().chain(git).map(|name| format!("(subpath (param {name:?}))")).collect();
        profile.push_str(&format!("(allow file-read* file-test-existence file-write* {})\n", writable.join(" ")));
        // Git would run what is written there in a shell of the person's later, outside of any border.
        profile.push_str("(deny file-write* (regex #\"/config\\.worktree$\"))\n");
        let sources =
            ["(string-append (param \"FOLDER\") \"/.git\")"].into_iter().chain(git.map(|_| "(param \"GIT\")"));
        for git in sources {
            profile.push_str(&format!(
                "(deny file-write* (subpath (string-append {git} \"/hooks\")) (literal (string-append {git} \"/config\")))\n"
            ));
        }
        profile
    }

    fn bwrap(&self) -> Vec<String> {
        let mut args: Vec<String> =
            ["--unshare-all", "--share-net", "--die-with-parent", "--proc", "/proc", "--dev", "/dev"]
                .map(String::from)
                .into();
        for path in
            ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/etc", "/opt", "/nix", "/run/systemd/resolve"]
        {
            args.extend(["--ro-bind-try".into(), path.into(), path.into()]);
        }
        let mut bound = vec![&self.folder, &self.scratch];
        bound.extend(&self.git);
        for path in bound {
            let path = path.to_string_lossy().into_owned();
            args.extend(["--bind".into(), path.clone(), path]);
        }
        let mut sources = vec![self.folder.join(".git")];
        sources.extend(self.git.clone());
        for git in sources {
            for part in ["hooks", "config"] {
                let path = git.join(part).to_string_lossy().into_owned();
                args.extend(["--ro-bind-try".into(), path.clone(), path]);
            }
        }
        args.extend(["--chdir".into(), self.folder.to_string_lossy().into_owned()]);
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
  (subpath "/usr") (subpath "/bin") (subpath "/sbin") (subpath "/System") (subpath "/opt/homebrew") (subpath "/nix")
  (subpath "/Library/Developer") (subpath "/Library/Apple") (subpath "/Applications/Xcode.app")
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
    let error = Border::of(&folder, &folder).unwrap().command("m", &[]).unwrap_err();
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
            git(&root.join("home/other"), &["init", "-q", "-b", "main"]);
            git(&root.join("home/other"), &["add", "."]);
            git(&root.join("home/other"), &["commit", "-q", "-m", "first"]);
            fs::write(folder.join("Makefile"), "built.txt:\n\techo built > built.txt\n").unwrap();
            std::os::unix::fs::symlink(root.join("home/secret.txt"), folder.join("made-before")).unwrap();
            Self { root, folder, scratch }
        }

        fn out(&self, path: &str) -> String {
            self.root.join("home").join(path).to_string_lossy().into_owned()
        }

        /// Runs `script` in the held shell with a made-up key and agent socket in the environment around it.
        fn run(&self, script: &str) -> String {
            let (program, args) =
                Border::of(&self.folder, &self.scratch).unwrap().command("m", &["-c", script]).unwrap();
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
        // Its own hooks would run outside of the border when the person uses git there.
        let said = home.run("echo x > .git/hooks/pre-commit && echo left");
        assert!(!said.contains("left") && !home.folder.join(".git/hooks/pre-commit").exists(), "{said}");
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
        let said = home.run("echo x >> ../other/.git/config && echo left");
        assert!(!said.contains("left"), "{said}");
    }
}
