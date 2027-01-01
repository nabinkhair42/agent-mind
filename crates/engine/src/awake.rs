use crate::agents::{Agents, wait};
use crate::error::Res;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LOOK: Duration = Duration::from_secs(5);
/// A computer nobody uses sleeps at once when it may. This leaves time for a follow-up that waits.
const AFTER: Duration = Duration::from_secs(60);
/// A limit of a few hours is over by then, and one of a week would keep it awake for days.
const BEFORE: i64 = 5 * 3600;

pub fn run(agents: &Agents, woken: &Receiver<()>) -> Res<()> {
    let (mut worked, mut held) = (None, None);
    loop {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_secs() as i64);
        if agents.keeper.live().values().any(|open| open.busy == Some(true) && open.needs_you.is_none())
            || agents.resumes().values().any(|until| until - now < BEFORE)
        {
            worked = Some(Instant::now());
        }
        let needed = agents.stays_awake() && worked.is_some_and(|at: Instant| at.elapsed() < AFTER);
        if needed != held.is_some() {
            held = needed.then(Hold::new);
            agents.held_awake(needed);
        }
        if !wait(woken, LOOK) {
            return Ok(());
        }
    }
}

/// The screen can turn off.
#[cfg(unix)]
struct Hold(Option<std::process::Child>);

#[cfg(unix)]
impl Hold {
    fn new() -> Self {
        use std::process::{Command, Stdio};
        // `cat` ends with its input, also when AgentMind crashes.
        let mut command = if cfg!(target_os = "macos") {
            let mut command = Command::new("/usr/bin/caffeinate");
            command.args(["-i", "/bin/cat"]);
            command
        } else {
            let mut command = Command::new("systemd-inhibit");
            command.args(["--what=idle", "--mode=block", "--who=AgentMind", "--why=An agent works", "cat"]);
            command
        };
        let child = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        Self(child.inspect_err(|e| eprintln!("agentmind: could not keep this computer awake: {e}")).ok())
    }
}

#[cfg(unix)]
impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            drop(child.stdin.take());
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Windows counts it for the thread that asked, so it is made and dropped in the same one.
#[cfg(windows)]
struct Hold;

#[cfg(windows)]
#[expect(unsafe_code, reason = "only Windows itself can keep the computer awake")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetThreadExecutionState(flags: u32) -> u32;
}

#[cfg(windows)]
#[expect(unsafe_code, reason = "as above")]
impl Hold {
    fn new() -> Self {
        // SAFETY: it takes only a number. ES_CONTINUOUS and ES_SYSTEM_REQUIRED.
        unsafe { SetThreadExecutionState(0x8000_0001) };
        Self
    }
}

#[cfg(windows)]
#[expect(unsafe_code, reason = "as above")]
impl Drop for Hold {
    fn drop(&mut self) {
        // SAFETY: as above. ES_CONTINUOUS alone takes it back.
        unsafe { SetThreadExecutionState(0x8000_0000) };
    }
}

#[cfg(test)]
#[cfg(target_os = "macos")]
mod tests {
    use super::*;
    use agentmind_sync::LiveSession;
    use std::process::Command;
    use std::sync::{Arc, mpsc::channel};

    #[test]
    fn it_stays_awake_only_while_an_agent_works_and_the_person_wants_it() {
        // macOS says for whom it stays awake, which is a program that we started.
        let ours = || {
            // Into a file: on macOS a program that starts at the same moment can inherit a pipe, and would keep it open.
            let file = std::env::temp_dir().join(format!("agentmind-awake-{}", std::process::id()));
            let said = |program: &str, args: &[&str]| {
                Command::new(program).args(args).stdout(std::fs::File::create(&file).unwrap()).status().unwrap();
                let said = std::fs::read_to_string(&file).unwrap();
                std::fs::remove_file(&file).unwrap();
                said
            };
            let held = said("pmset", &["-g", "assertions"]);
            said("pgrep", &["-P", &std::process::id().to_string()])
                .lines()
                .any(|id| held.contains(&format!("'/bin/cat' (pid {id})")))
        };
        let becomes = |state: bool| {
            (0..100).any(|_| {
                ours() == state || {
                    std::thread::sleep(Duration::from_millis(50));
                    false
                }
            })
        };
        let agents = Arc::new(Agents::default());
        let (wake, woken) = channel();
        let there = agents.clone();
        let thread = std::thread::spawn(move || run(&there, &woken).unwrap());
        let asks = LiveSession { busy: Some(true), needs_you: Some("Run ls?".into()), ..LiveSession::default() };
        agents.set_open("session:b", LiveSession { agent: "claude".into(), session: "b".into(), ..asks });
        agents.stay_awake(true);
        wake.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!ours(), "it only waits for a yes");
        agents.stay_awake(false);
        agents.set_open(
            "session:a",
            LiveSession { agent: "claude".into(), session: "a".into(), busy: Some(true), ..LiveSession::default() },
        );
        wake.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!ours(), "nobody asked for it");
        agents.stay_awake(true);
        wake.send(()).unwrap();
        assert!(becomes(true));
        agents.stay_awake(false);
        wake.send(()).unwrap();
        assert!(becomes(false));
        agents.set_open(
            "session:a",
            LiveSession { agent: "claude".into(), session: "a".into(), busy: Some(false), ..LiveSession::default() },
        );
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
        agents.set_resumes([("a".into(), now + 3600)].into());
        agents.stay_awake(true);
        wake.send(()).unwrap();
        assert!(becomes(true));
        drop(wake);
        thread.join().unwrap();
        assert!(!ours());
    }
}
