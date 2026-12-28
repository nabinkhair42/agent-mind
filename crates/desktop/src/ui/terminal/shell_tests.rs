use super::*;

const SIZE: Size = Size { columns: 60, lines: 10, cell: (8, 16) };

#[test]
fn only_a_mac_without_a_language_gets_one() {
    assert_eq!(environment(|_| false).contains_key("LANG"), cfg!(target_os = "macos"));
    assert!(!environment(|name| name == "LC_ALL").contains_key("LANG"));
    assert_eq!(environment(|_| true)["TERM"], "xterm-256color");
}

#[test]
fn a_folder_that_is_gone_is_said() {
    let started = Shell::start(Path::new("/none/at/all"), &[], SIZE, true, async_channel::unbounded().0);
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
