use super::*;
#[cfg(unix)]
use alacritty_terminal::grid::Dimensions as _;

const SIZE: Size = Size { columns: 60, lines: 10, cell: (8, 16) };

#[test]
fn a_folder_that_is_gone_is_said() {
    let started =
        Shell::start(Path::new("/none/at/all"), (Path::new(""), vec![]), SIZE, true, async_channel::unbounded().0);
    assert_eq!(started.err().map(|e| e.kind()), Some(io::ErrorKind::NotFound));
}

#[cfg(unix)]
#[test]
fn a_program_runs_in_the_folder_and_ends_with_the_terminal() {
    use alacritty_terminal::index::{Column, Point};
    use std::time::{Duration, Instant};
    let folder = std::env::temp_dir().join(format!("agentmind-shell-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (tell, told) = async_channel::unbounded();
    let shell = Shell::start_in_sh(&folder, SIZE, tell).unwrap();
    let shows = |words: &str| {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let screen = shell.screen.lock();
            let (first, last) = (Point::new(screen.topmost_line(), Column(0)), screen.bottommost_line());
            let text = screen.bounds_to_string(first, Point::new(last, screen.last_column()));
            drop(screen);
            if text.contains(words) {
                return;
            }
            assert!(Instant::now() < until, "{words} is not in: {text}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    shell.write("echo \"$(basename \"$PWD\") $COLUMNS$TERM_PROGRAM $((6*7))\"\r".as_bytes());
    shows(&format!("agentmind-shell-{} ", std::process::id()));
    shows("AgentMind 42");
    shell.resize(Size { columns: 40, ..SIZE });
    shell.write("stty size\r".as_bytes());
    shows("10 40");
    shell.write("exit\r".as_bytes());
    let until = Instant::now() + Duration::from_secs(20);
    while told.try_recv() != Ok(Told::Ended) {
        assert!(Instant::now() < until, "nobody said that it ended");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[cfg(unix)]
mod runs {
    use super::*;
    use agentmind_desktop::ran::Output;
    use alacritty_terminal::term::TermMode;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    const BLOCK: (i64, usize) = (1, 0);

    /// A real shell with a made-up HOME, which has files of its own there.
    struct Real {
        shell: Shell,
        home: PathBuf,
    }

    impl Real {
        fn new(program: &str, files: &[(&str, &str)]) -> Self {
            let name = program.rsplit('/').next().unwrap();
            let home =
                std::env::temp_dir().join(format!("agentmind-run-{name}-{}-{}", files.len(), std::process::id()));
            std::fs::create_dir_all(&home).unwrap();
            for (file, text) in files {
                std::fs::write(home.join(file), text).unwrap();
            }
            let more = vec![("HOME".into(), home.to_string_lossy().into())];
            let tell = async_channel::unbounded().0;
            let shell = Shell::start_with(Some(program), &home, (&home.join("data"), more), SIZE, true, tell).unwrap();
            Self { shell, home }
        }

        fn until(&self, what: &str, is: impl Fn(&Shell) -> bool) {
            let until = Instant::now() + Duration::from_secs(20);
            while !is(&self.shell) {
                assert!(Instant::now() < until, "timed out: {what}. {}", self.shows());
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn shows(&self) -> String {
            use alacritty_terminal::index::{Column, Point};
            let screen = self.shell.screen.lock();
            let first = Point::new(screen.topmost_line(), Column(0));
            screen.bounds_to_string(first, Point::new(screen.bottommost_line(), screen.last_column()))
        }

        fn free(&self) {
            self.until("the prompt", |shell| shell.marks().is_free());
            std::thread::sleep(Duration::from_millis(200)); // It reads what is typed a moment later.
        }

        /// As a click on "Run".
        fn begin(&self, command: &str) {
            self.free();
            self.shell.marks().begin(BLOCK, true);
            self.shell.write(format!("{command}\r").into_bytes());
        }

        fn types(&self, keys: &'static str) {
            self.shell.marks().typed(keys.as_bytes());
            self.shell.write(keys.as_bytes());
        }

        fn ended(&self) -> Output {
            self.until("the end", |shell| shell.marks().now() == Some((true, true)));
            self.shell.marks().take(BLOCK).unwrap()
        }

        fn run(&self, command: &str) -> (String, Option<i64>) {
            self.begin(command);
            let Output { text, code, .. } = self.ended();
            (text, code)
        }
    }

    impl Drop for Real {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    fn is_told_how_it_ended(real: &Real) {
        assert_eq!(real.run("echo $OWN; false"), ("mine".into(), Some(1)), "the person's own files were read");
        assert_eq!(real.run("(exit 3)"), (String::new(), Some(3)));
        assert_eq!(real.run("printf 'a\\033[31mb\\033[0m\\r\\nno end'"), ("ab\nno end".into(), Some(0)));
        assert_eq!(real.run("printf 'half\\rdone\\n'"), ("done".into(), Some(0)), "what was drawn over is gone");
        // No pipe: under load the bash 3.2 of a Mac can print "child setpgid" when the first program of one has ended
        // before the next began, in any terminal.
        assert_eq!(real.run("[[ $(env) != *AGENTMIND_MARK* ]]"), (String::new(), Some(0)), "no program hears the mark");
        assert_eq!(real.run("printf '\\033]7717;x;0\\a'; sleep 0.1; echo on; false"), ("on".into(), Some(1)));
        let long = "for n in $(seq 1 3000); do echo $n; done";
        real.begin(long);
        let long = real.ended();
        assert!(long.lines == 3000 && long.text.ends_with("\n2999\n3000"), "{}", long.lines);
    }

    fn keeps_a_password_to_itself(real: &Real) {
        real.begin("stty -echo; printf 'Password: '; read word; stty echo; echo; echo thanks ${#word}");
        real.until("the question", |_| real.shows().trim_end().ends_with("Password:"));
        real.types("hunter22\r");
        let Output { text, code, .. } = real.ended();
        assert_eq!((text.as_str(), code), ("Password:\nthanks 8", Some(0)));
    }

    fn says_nothing_of_the_person(real: &Real) {
        real.free();
        assert!(real.shell.marks().is_free());
        real.types("echo so");
        assert!(!real.shell.marks().is_free(), "a command would stand behind these words");
        real.types("me\r");
        real.until("its output", |_| real.shows().contains("\nsome\n"));
        assert_eq!(real.shell.marks().now(), None);
        assert_eq!(real.shell.marks().take(BLOCK), None);
        real.until("the next prompt", |shell| shell.marks().is_free());
        real.begin("cat");
        std::thread::sleep(Duration::from_millis(300)); // It has begun.
        real.types("one\r");
        real.until("cat said it", |_| real.shows().contains("one\none"));
        real.types("\x03");
        assert_eq!(real.ended().code, Some(130));
        real.types("echo after\r");
        real.until("its output", |_| real.shows().contains("\nafter\n"));
        assert_eq!(real.shell.marks().take(BLOCK), None);
    }

    #[test]
    fn bash_says_when_a_command_ended() {
        let real =
            Real::new("/bin/bash", &[(".bash_profile", ". ~/.bashrc"), (".bashrc", "OWN=mine; PROMPT_COMMAND=true")]);
        is_told_how_it_ended(&real);
        keeps_a_password_to_itself(&real);
        says_nothing_of_the_person(&real);
    }

    #[test]
    fn zsh_says_when_a_command_ended() {
        if !Path::new("/bin/zsh").exists() {
            return;
        }
        let real = Real::new("/bin/zsh", &[(".zshenv", "OWN=mine"), (".zshrc", "precmd() { true }"), (".zlogin", "")]);
        is_told_how_it_ended(&real);
        keeps_a_password_to_itself(&real);
        says_nothing_of_the_person(&real);
        assert!(!real.home.join("data/shell/.zsh_history").exists(), "its files stay where they were");
        // Several lines wait for Enter, and one that the person changes is their own.
        let pastes = |lines: &str| {
            real.until("marks", |shell| shell.screen.lock().mode().contains(TermMode::BRACKETED_PASTE));
            real.shell.marks().begin(BLOCK, false);
            real.shell.write(super::super::super::keys::pasted(lines, TermMode::BRACKETED_PASTE));
        };
        real.free();
        pastes("echo first\necho second");
        real.until("the lines", |_| real.shows().contains("echo second"));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(real.shell.marks().now(), Some((false, false)), "nothing ran");
        real.types("\r");
        assert_eq!(real.ended().text, "first\nsecond");
        real.free();
        pastes("echo third\necho fourth");
        real.types("x\r");
        real.until("the output", |_| real.shows().contains("fourthx\n"));
        assert_eq!(real.shell.marks().now(), None);
    }

    #[test]
    fn a_shell_that_says_nothing_tells_only_what_came_before_the_next_command() {
        let real = Real::new("/bin/sh", &[]);
        // What comes before the prompt is shown twice. The prompt can have the name of the computer in it, such as `4149-b24e`,
        // so the words are none that stand in such a name.
        real.until("the prompt", |_| real.shows().trim_end().ends_with(['$', '#']));
        real.shell.marks().begin(BLOCK, true);
        real.shell.write("echo one$((1+1))\r".as_bytes());
        real.until("its output", |_| real.shows().contains("one2"));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(real.shell.marks().now(), Some((true, false)));
        real.types("echo two$((1+1))\r");
        real.until("the next output", |_| real.shows().contains("two2"));
        let output = real.shell.marks().take(BLOCK).unwrap();
        assert!(
            output.text.starts_with("one2") && !output.text.contains("two2") && output.code.is_none(),
            "{output:?}"
        );
        assert_eq!(real.shell.marks().take(BLOCK), None, "it goes only once");
    }
}
