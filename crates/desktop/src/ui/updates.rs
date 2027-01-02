use super::parts::Tone;
use agentmind_desktop::layout::Layout;
use agentmind_desktop::update::{NO_RELEASE, New, Program, ProviderUpdate, Ready, Source};
pub use agentmind_engine::start::VERSION;
use agentmind_engine::start::newer;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

/// Not while the first sessions are being read.
const FIRST: Duration = Duration::from_secs(20);
const AGAIN: Duration = Duration::from_secs(6 * 60 * 60);

pub enum State {
    /// Nobody has looked, or looking by itself failed.
    Unknown,
    Checking,
    Newest,
    /// Nobody can see a release yet.
    NoRelease,
    Found(New),
    Loading(New, u8),
    Ready(Ready),
    /// Somebody put this newer version in place of the one that runs.
    Replaced(String),
    /// With the version that is out, when one was found.
    Failed(Option<New>, String),
}

pub struct Updates {
    /// None while new versions only come as packages.
    source: Option<Source>,
    program: Option<Program>,
    looking: bool,
    /// The newest one that a look found.
    found: Option<New>,
    pub state: State,
    /// Issue 144 fills them, and notifies.
    pub providers: Vec<ProviderUpdate>,
    /// As `Kept::seen`.
    seen: BTreeMap<String, String>,
}

impl Updates {
    /// Only the app itself has the real `source`: no test and no example asks it. `failed` says why the version that lay
    /// ready was not installed. `seen` is `Kept::seen`.
    pub fn new(
        source: Option<Source>,
        layout: Rc<Cell<Layout>>,
        failed: Option<String>,
        seen: BTreeMap<String, String>,
        cx: &mut Context<Self>,
    ) -> Self {
        if source.is_some() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(FIRST).await;
                while this.update(cx, |this, cx| layout.get().updates.then(|| this.look(true, cx))).is_ok() {
                    cx.background_executor().timer(AGAIN).await;
                }
            })
            .detach();
        }
        let state = failed.map_or(State::Unknown, |why| State::Failed(None, why));
        let providers = Vec::new();
        Self { source, program: Program::this(), looking: false, found: None, state, providers, seen }
    }

    pub fn can_look(&self) -> bool {
        self.source.is_some()
    }

    pub fn waiting(&self) -> Option<&str> {
        match &self.state {
            State::Ready(ready) => Some(&ready.version),
            State::Replaced(version) => Some(version),
            _ => None,
        }
    }

    /// The version that is newer than this one.
    pub fn out(&self) -> Option<&str> {
        match &self.state {
            State::Found(new) | State::Loading(new, _) | State::Failed(Some(new), _) => Some(&new.version),
            _ => self.waiting(),
        }
    }

    /// The version that is out, with what is new in it. None for one that somebody put here by hand.
    pub fn found(&self) -> Option<&New> {
        self.found.as_ref().filter(|new| self.out() == Some(&new.version))
    }

    /// Whether the sidebar has a button for it: a version is out, or something failed that the person began.
    pub fn matters(&self) -> bool {
        self.out().is_some() || self.can_look() && matches!(self.state, State::Failed(..)) || !self.providers.is_empty()
    }

    /// Each version that is out, AgentMind's and the providers'.
    fn news(&self) -> impl Iterator<Item = (&str, &str)> {
        let providers = self.providers.iter().map(|p| (p.agent.name(), p.to.as_str()));
        self.out().map(|version| ("agentmind", version)).into_iter().chain(providers)
    }

    /// The dot on the button for updates, while it stands: red for a failed one, blue for a version the person has not
    /// looked at.
    pub fn dot(&self) -> Option<Tone> {
        match self.state {
            State::Failed(..) => Some(Tone::Bad),
            _ if self.news().any(|(who, version)| self.seen.get(who).is_none_or(|seen| newer(version, seen))) => {
                Some(Tone::You)
            }
            _ => None,
        }
    }

    /// The person opened the window for updates. Returns what to keep.
    pub fn looked(&mut self, cx: &mut Context<Self>) -> BTreeMap<String, String> {
        let mut seen = self.seen.clone();
        for (who, version) in self.news() {
            if seen.get(who).is_none_or(|before| newer(version, before)) {
                seen.insert(who.into(), version.into());
            }
        }
        self.seen = seen.clone();
        cx.notify();
        seen
    }

    /// The tooltip of the button for updates.
    pub fn tip(&self) -> String {
        match &self.state {
            _ if self.waiting().is_some() => "Restart to update".into(),
            State::Failed(_, why) => why.clone(),
            _ => match self.out() {
                Some(version) => format!("Update to AgentMind {version}"),
                None => {
                    let names: Vec<_> = self.providers.iter().map(|provider| provider.agent.title()).collect();
                    format!("Update {}", names.join(", "))
                }
            },
        }
    }

    /// By itself it also downloads the version, and changes nothing when it cannot look.
    pub fn look(&mut self, by_itself: bool, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else {
            return self.turn(State::NoRelease, cx);
        };
        if self.has_it() {
            return;
        }
        if !by_itself {
            self.turn(State::Checking, cx);
        }
        // The look that is on its way answers the person too.
        if std::mem::replace(&mut self.looking, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move { source.look() }).await;
            let _ = this.update(cx, |this, cx| {
                this.looking = false;
                if this.has_it() {
                    return;
                }
                let asked = matches!(this.state, State::Checking);
                if let Ok(Some(new)) = &found {
                    this.found = Some(new.clone());
                }
                match found {
                    Ok(Some(new)) if !asked && !new.by_hand() => this.load(new, cx),
                    Ok(Some(new)) => this.turn(State::Found(new), cx),
                    Ok(None) => this.turn(State::Newest, cx),
                    Err(why) if asked && why == NO_RELEASE => this.turn(State::NoRelease, cx),
                    Err(why) if asked => this.turn(State::Failed(None, why), cx),
                    Err(why) => eprintln!("agentmind: no look for a new version: {why}"),
                }
            });
        })
        .detach();
    }

    fn has_it(&self) -> bool {
        matches!(self.state, State::Loading(..)) || self.waiting().is_some()
    }

    pub fn load(&mut self, new: New, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else { return };
        self.turn(State::Loading(new.clone(), 0), cx);
        let (tell, told) = async_channel::bounded(1);
        let wanted = new.clone();
        // It ends when the download does, and a full channel only means that the window is slower.
        let done = cx.background_spawn(async move {
            let done = source.download(&wanted, |percent| {
                let _ = tell.try_send(percent);
            });
            done.map_or_else(|why| State::Failed(Some(wanted), why), State::Ready)
        });
        cx.spawn(async move |this, cx| {
            while let Ok(percent) = told.recv().await {
                let _ = this.update(cx, |this, cx| match &this.state {
                    State::Loading(_, before) if *before == percent => {}
                    _ => this.turn(State::Loading(new.clone(), percent), cx),
                });
            }
            let state = done.await;
            let _ = this.update(cx, |this, cx| this.turn(state, cx));
        })
        .detach();
    }

    pub fn notice(&mut self, cx: &mut Context<Self>) {
        let Some(program) = self.program.clone().filter(|_| !matches!(self.state, State::Replaced(_))) else { return };
        cx.spawn(async move |this, cx| {
            if let Some(version) = cx.background_spawn(async move { program.replaced() }).await {
                let _ = this.update(cx, |this, cx| this.turn(State::Replaced(version), cx));
            }
        })
        .detach();
    }

    fn turn(&mut self, state: State, cx: &mut Context<Self>) {
        // A download that ends now would take the place of the version that somebody installed.
        if matches!(self.state, State::Replaced(_)) {
            return;
        }
        self.state = state;
        cx.notify();
    }

    /// The last thing that this program does. `stopped` is false while a message is still being sent.
    pub fn install(&self, stopped: bool) {
        if let State::Ready(ready) = &self.state {
            ready.at_the_end(self.program.as_ref(), stopped);
        }
    }

    pub fn restart(&self, cx: &mut App) {
        // Linux names a program that was replaced "… (deleted)". A Mac needs the app, and finds it by itself.
        if let Some(program) = self.program.as_ref().filter(|_| cfg!(target_os = "linux")) {
            cx.set_restart_path(program.path().into());
        }
        cx.restart();
    }

    pub fn words(&self) -> Result<String, String> {
        Ok(match &self.state {
            State::Replaced(version) | State::Ready(Ready { version, .. }) => {
                format!("AgentMind {version} is ready. It starts when AgentMind starts again.")
            }
            State::Unknown => String::new(),
            State::Checking => "Looking for a newer version.".into(),
            State::Newest => "This is the newest version.".into(),
            State::NoRelease => NO_RELEASE.into(),
            State::Found(new) if new.by_hand() => {
                format!("AgentMind {} is out. {}", new.version, new.how())
            }
            State::Found(new) => format!("AgentMind {} is out.", new.version),
            State::Loading(new, percent) => format!("Getting AgentMind {}, {percent}%", new.version),
            State::Failed(_, why) => return Err(why.clone()),
        })
    }
}

pub fn name() -> String {
    format!("Version {VERSION}")
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use agentmind_desktop::kept::Kept;
    use agentmind_release::{Built, list, public};
    // The kit has a `test` of its own.
    use core::prelude::v1::test;
    use std::io::{Read as _, Write as _};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SECRET: [u8; 32] = [7; 32];

    /// A list for this system on this computer, and how often somebody asked for it.
    fn serve(version: &str) -> (Source, Arc<AtomicUsize>) {
        serve_as("200 OK", version)
    }

    fn serve_as(answer: &'static str, version: &str) -> (Source, Arc<AtomicUsize>) {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let name = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let list = list(&SECRET, version, "", &[Built { name, url: format!("{address}/package"), bytes: vec![1; 9] }]);
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                count.fetch_add(1, Ordering::SeqCst);
                let _ = stream.read(&mut [0; 2000]);
                let head = format!("HTTP/1.1 {answer}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", list.len());
                let _ = stream.write_all((head + &list).as_bytes());
            }
        });
        (Source::new(&format!("{address}/list"), &public(&SECRET)).unwrap(), asked)
    }

    fn updates(source: Source, by_itself: bool, cx: &mut TestAppContext) -> Entity<Updates> {
        cx.executor().allow_parking();
        let layout = Rc::new(Cell::new(Layout { updates: by_itself, ..Layout::default() }));
        cx.new(|cx| Updates::new(Some(source), layout, None, BTreeMap::new(), cx))
    }

    #[gpui_kit::test]
    fn it_looks_by_itself_unless_the_person_does_not_want_that(cx: &mut TestAppContext) {
        let (source, asked) = serve("99.0.0");
        let off = updates(source.clone(), false, cx);
        cx.executor().advance_clock(FIRST + AGAIN);
        cx.run_until_parked();
        assert_eq!(asked.load(Ordering::SeqCst), 0);
        assert!(matches!(off.read_with(cx, |all, _| all.words()), Ok(words) if words.is_empty()));

        let on = updates(source, true, cx);
        cx.executor().advance_clock(FIRST - Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(asked.load(Ordering::SeqCst), 0);
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        // A test is no app that could be replaced, so it says why, and that there is a newer one.
        on.read_with(cx, |all, _| assert_eq!((all.out(), all.words().is_err()), (Some("99.0.0"), true)));
        let before = asked.load(Ordering::SeqCst);
        cx.executor().advance_clock(AGAIN);
        cx.run_until_parked();
        assert!(asked.load(Ordering::SeqCst) > before);
    }

    #[gpui_kit::test]
    fn a_person_who_asks_gets_an_answer_and_a_look_by_itself_takes_nothing_away(cx: &mut TestAppContext) {
        let (source, asked) = serve(VERSION);
        let all = updates(source, false, cx);
        all.update(cx, |all, cx| {
            all.look(true, cx);
            // While that look is on its way.
            all.look(false, cx);
            assert!(matches!(all.state, State::Checking));
        });
        cx.run_until_parked();
        assert!(matches!(all.read_with(cx, |all, _| all.words()), Ok(words) if words == "This is the newest version."));
        assert_eq!(asked.load(Ordering::SeqCst), 1);

        let nobody = Source::new("http://127.0.0.1:1/list", &public(&SECRET)).unwrap();
        all.update(cx, |all, cx| {
            all.source = Some(nobody);
            all.look(true, cx)
        });
        cx.run_until_parked();
        assert!(all.read_with(cx, |all, _| matches!(all.state, State::Newest)), "nobody asked, so nothing is said");
        all.update(cx, |all, cx| all.look(false, cx));
        cx.run_until_parked();
        assert!(all.read_with(cx, |all, _| all.words().is_err() && all.out().is_none() && all.matters()));
    }

    #[gpui_kit::test]
    fn before_the_first_public_release_only_a_click_says_so(cx: &mut TestAppContext) {
        let (source, asked) = serve_as("404 Not Found", VERSION);
        let all = updates(source, true, cx);
        cx.executor().advance_clock(FIRST);
        cx.run_until_parked();
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert!(all.read_with(cx, |all, _| matches!(all.state, State::Unknown) && !all.matters()));
        all.update(cx, |all, cx| all.look(false, cx));
        cx.run_until_parked();
        all.read_with(cx, |all, _| assert_eq!((all.words().as_deref(), all.matters()), (Ok(NO_RELEASE), false)));
    }

    #[gpui_kit::test]
    fn the_blue_dot_waits_until_the_person_looked_and_comes_with_the_next_version(cx: &mut TestAppContext) {
        let all = updates(serve("99.0.0").0, false, cx);
        assert_eq!(all.read_with(cx, |all, _| all.dot()), None);
        all.update(cx, |all, cx| all.look(false, cx));
        cx.run_until_parked();
        all.update(cx, |all, cx| {
            assert_eq!((all.out(), all.dot()), (Some("99.0.0"), Some(Tone::You)));
            all.looked(cx);
            assert_eq!(all.dot(), None);
            all.source = Some(serve("99.0.1").0);
            all.look(false, cx);
        });
        cx.run_until_parked();
        all.update(cx, |all, cx| {
            assert_eq!((all.out(), all.dot()), (Some("99.0.1"), Some(Tone::You)));
            all.looked(cx);
            all.providers.push(ProviderUpdate {
                agent: agentmind_desktop::graph::Agent::Codex,
                from: "1.0.0".into(),
                to: "1.1.0".into(),
                state: agentmind_desktop::update::ProviderState::Out,
                update: Rc::new(|_| {}),
            });
            assert_eq!((all.dot(), all.tip().as_str()), (Some(Tone::You), "Update to AgentMind 99.0.1"));
            all.looked(cx);
            assert_eq!(all.dot(), None);
            all.turn(State::Failed(None, "No room.".into()), cx);
            assert_eq!(all.dot(), Some(Tone::Bad), "red wins");
        });
    }

    #[gpui_kit::test]
    fn what_was_seen_outlasts_a_quit(cx: &mut TestAppContext) {
        let look = |all: &Entity<Updates>, version: &str, cx: &mut TestAppContext| {
            all.update(cx, |all, cx| {
                all.source = Some(serve(version).0);
                all.look(false, cx)
            });
            cx.run_until_parked();
            all.read_with(cx, |all, _| all.dot())
        };
        let before = updates(serve("99.0.0").0, false, cx);
        assert_eq!(look(&before, "99.0.0", cx), Some(Tone::You));
        let mut kept = Kept::default();
        kept.seen = before.update(cx, |all, cx| all.looked(cx));
        let kept: Kept = serde_json::from_slice(&serde_json::to_vec(&kept).unwrap()).unwrap();

        let after = cx.new(|cx| Updates::new(None, Rc::default(), None, kept.seen, cx));
        assert_eq!(look(&after, "99.0.0", cx), None);
        assert_eq!(look(&after, "99.0.1", cx), Some(Tone::You));
    }

    #[gpui_kit::test]
    fn an_app_that_somebody_replaced_stays_replaced(cx: &mut TestAppContext) {
        let updates = cx.new(|cx| Updates::new(None, Rc::default(), None, BTreeMap::new(), cx));
        updates.update(cx, |updates, cx| {
            updates.turn(State::Replaced("9.0.0".into()), cx);
            // A download that was on its way ends.
            updates.turn(State::Newest, cx);
            assert!(matches!(updates.state, State::Replaced(_)));
        });
    }
}
