use agentmind_desktop::layout::Layout;
use agentmind_desktop::update::{New, Program, Ready, Source};
pub use agentmind_engine::start::VERSION;
use gpui_kit::*;
use std::cell::Cell;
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
    Found(New),
    Loading(New, u8),
    Ready(Ready),
    /// Somebody put this newer version in place of the one that runs.
    Replaced(String),
    Failed(String),
}

pub struct Updates {
    /// None while new versions only come as packages.
    source: Option<Source>,
    program: Option<Program>,
    pub state: State,
}

impl Updates {
    pub fn new(layout: Rc<Cell<Layout>>, cx: &mut Context<Self>) -> Self {
        let source = Source::find();
        if source.is_some() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(FIRST).await;
                while this.update(cx, |this, cx| layout.get().updates.then(|| this.look(true, cx))).is_ok() {
                    cx.background_executor().timer(AGAIN).await;
                }
            })
            .detach();
        }
        Self { source, program: Program::this(), state: State::Unknown }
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

    /// There is a newer version, also while it is on its way.
    pub fn is_out(&self) -> bool {
        self.waiting().is_some() || matches!(self.state, State::Found(_) | State::Loading(..))
    }

    /// Looks for a newer version. By itself it also downloads it, and says nothing when it fails.
    pub fn look(&mut self, by_itself: bool, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else {
            return self.turn(
                State::Failed("AgentMind has no public release yet, so there is nothing to look for.".into()),
                cx,
            );
        };
        if matches!(self.state, State::Checking | State::Loading(..)) || self.waiting().is_some() {
            return;
        }
        self.turn(State::Checking, cx);
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move { source.look() }).await;
            let _ = this.update(cx, |this, cx| match found {
                Ok(Some(new)) if by_itself && !new.by_hand() => this.load(new, cx),
                Ok(Some(new)) => this.turn(State::Found(new), cx),
                Ok(None) => this.turn(State::Newest, cx),
                Err(why) if by_itself => {
                    eprintln!("agentmind: no look for a new version: {why}");
                    this.turn(State::Unknown, cx)
                }
                Err(why) => this.turn(State::Failed(why), cx),
            });
        })
        .detach();
    }

    pub fn load(&mut self, new: New, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else { return };
        self.turn(State::Loading(new.clone(), 0), cx);
        let (tell, told) = async_channel::bounded(1);
        let wanted = new.clone();
        // It ends when the download does, and a full channel only means that the window is slower.
        let done = cx.background_spawn(async move {
            source.download(&wanted, |percent| {
                let _ = tell.try_send(percent);
            })
        });
        cx.spawn(async move |this, cx| {
            while let Ok(percent) = told.recv().await {
                let _ = this.update(cx, |this, cx| match &this.state {
                    State::Loading(_, before) if *before == percent => {}
                    _ => this.turn(State::Loading(new.clone(), percent), cx),
                });
            }
            let state = done.await.map_or_else(State::Failed, State::Ready);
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

    /// Puts a downloaded version in place, as the last thing this program does.
    pub fn install(&self) {
        if let State::Ready(ready) = &self.state
            && let Err(why) = ready.install()
        {
            eprintln!("agentmind: {why}");
        }
    }

    pub fn words(&self) -> Result<String, String> {
        Ok(match &self.state {
            State::Replaced(version) | State::Ready(Ready { version, .. }) => {
                format!("AgentMind {version} is ready. It starts when AgentMind starts again.")
            }
            State::Unknown => String::new(),
            State::Checking => "Looking for a newer version.".into(),
            State::Newest => "This is the newest version.".into(),
            State::Found(new) if new.by_hand() => {
                format!("AgentMind {} is out. Install its package to update.", new.version)
            }
            State::Found(new) => format!("AgentMind {} is out.", new.version),
            State::Loading(new, percent) => format!("Getting AgentMind {}, {percent}%", new.version),
            State::Failed(why) => return Err(why.clone()),
        })
    }
}

/// What `--version` and the message about AgentMind say.
pub fn name() -> String {
    format!("Version {VERSION}")
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn an_app_that_somebody_replaced_stays_replaced(cx: &mut TestAppContext) {
        let updates = cx.new(|cx| Updates::new(Rc::default(), cx));
        updates.update(cx, |updates, cx| {
            updates.turn(State::Replaced("9.0.0".into()), cx);
            // A download that was on its way ends.
            updates.turn(State::Newest, cx);
            assert!(matches!(updates.state, State::Replaced(_)));
        });
    }
}
