//! Measures what the window's thread needs to draw, with made-up sessions. Nothing here is a real person's.
//!
//! `cargo run --release -p agentmind-desktop --example window_speed`
//!
//! The window is a large one that nobody sees, with the fonts of this computer. Each time holds the change, laying out and
//! painting what is on screen, and handing it to the graphics card. It leaves out what the card does then, the start of the
//! program and the window of the system. The engine is open but not started, so no agent is asked. What the app does in the
//! background runs on the same thread here, one after the other. Only the first screen and opening a session count it.
//! Pictures of what was drawn are in the folder that is printed first.

#![expect(clippy::unwrap_used, reason = "a measurement ends where something fails")]
#![expect(dead_code, reason = "the window has more than is measured")]

#[path = "../src/changes_view/mod.rs"]
mod changes_view;
// Its parts are in a folder beside it, which a path to the file itself would not find.
#[path = "../src"]
mod src {
    pub mod files_view;
}
#[path = "../src/theme/mod.rs"]
mod theme;
#[path = "../src/ui/mod.rs"]
mod ui;

use agentmind::store::{Store, put_edge, put_node};
use agentmind_desktop::app::App as Backend;
use agentmind_desktop::graph::{Doing, State};
use agentmind_desktop::layout::Layout;
use agentmind_desktop::live::Live;
use gpui_kit::platform::{current_headless_renderer, current_platform};
use gpui_kit::*;
use src::files_view;
use std::cell::Cell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ui::live::Picture;
use ui::sidebar::Go;
use ui::updates::Updates;
use ui::{Icons, Shared, Shell};

const SESSIONS: i64 = 1_800;
const PROJECTS: i64 = 40;
/// Of each of the first two sessions. The others have ten.
const MESSAGES: i64 = 2_000;
/// As large as the screen of a 16 inch laptop.
const WINDOW: Size<Pixels> = Size { width: px(1728.), height: px(1117.) };

/// Says how long it takes to hand a frame to the graphics card.
struct Card(Box<dyn PlatformHeadlessRenderer>, Rc<Cell<Duration>>);

impl PlatformHeadlessRenderer for Card {
    fn render_scene_to_image(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<image::RgbaImage> {
        let begun = Instant::now();
        self.0.render_scene(scene, size)?;
        self.1.set(begun.elapsed());
        self.0.render_scene_to_image(scene, size)
    }

    fn render_scene(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<()> {
        self.0.render_scene(scene, size)
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.0.sprite_atlas()
    }
}

struct Seen {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    backend: Arc<Backend>,
    handed: Rc<Cell<Duration>>,
}

impl Seen {
    /// From the start of the engine to the first board, as `main` does it.
    fn start(root: &Path) -> (Self, Duration) {
        let begun = Instant::now();
        let folders = agentmind_engine::Folders::find().unwrap();
        assert!(folders.data.starts_with(root), "never a real folder");
        let backend = Arc::new(Backend::open(folders).unwrap());
        let handed = Rc::new(Cell::new(Duration::ZERO));
        let card = handed.clone();
        let mut cx =
            HeadlessAppContext::with_platform(current_platform(true).text_system(), Arc::new(Icons), move || {
                Ok(current_headless_renderer()?.map(|real| Box::new(Card(real, card.clone())) as _))
            });
        let (layout, sessions) = (Rc::new(Cell::new(Layout::default())), Rc::default());
        let shared = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::apply(cx);
            theme::show(layout.get().look, None, cx);
            changes_view::bind_keys(cx);
            ui::bind_keys(Default::default(), cx);
            Shared {
                backend: backend.clone(),
                drafts: Arc::default(),
                said: Rc::default(),
                saving: Rc::default(),
                busy: Rc::default(),
                updates: cx.new(|cx| Updates::new(layout.clone(), cx)),
                layout,
                listed: Rc::default(),
                name: Rc::default(),
                last: Rc::default(),
                starters: Rc::default(),
                sessions: Rc::clone(&sessions),
                tabs: Rc::default(),
                tab_row: Default::default(),
                kept: Arc::default(),
                gone: Rc::default(),
                terminals: Rc::default(),
            }
        });
        let mut shell = None;
        let build = |window: &mut Window, cx: &mut App| {
            let new = cx.new(|cx| Shell::new(shared, async_channel::bounded(1), window, cx));
            shell = Some(new.clone());
            // As `gpui_kit::open_window` does it.
            cx.new(|cx| base::Root::new(new, window, cx))
        };
        let window = cx.open_window(WINDOW, build).unwrap().into();
        let mut seen = Self { cx, window, shell: shell.unwrap(), backend, handed };
        seen.cx.run_until_parked();
        let took = begun.elapsed() + seen.hand();
        assert_eq!(sessions.borrow().len(), SESSIONS as usize, "the board is there");
        (seen, took)
    }

    /// Hands the last frame to the graphics card.
    fn hand(&mut self) -> Duration {
        self.cx.capture_screenshot(self.window).unwrap();
        self.handed.get()
    }

    /// A change, and the frame that shows it.
    fn frame(&mut self, change: impl FnOnce(&Entity<Shell>, &mut Window, &mut App)) -> Duration {
        let (shell, begun) = (self.shell.clone(), Instant::now());
        self.cx.update_window(self.window, |_, window, cx| change(&shell, window, cx)).unwrap();
        begun.elapsed() + self.hand()
    }

    /// Everything drawn again, and nothing from its last picture.
    fn whole(&mut self) -> Duration {
        self.frame(|_, window, _| window.refresh())
    }

    /// Does what follows a change, until nothing is left to do or this is there: the longest piece of it on the window's
    /// thread, with the frame after it, and all of it with what the app does beside that thread.
    fn run(&mut self, until: impl Fn(&App) -> bool) -> [Duration; 2] {
        let runs = self.cx.background_executor().dispatcher().as_test().unwrap().clone();
        let [mut longest, mut all] = [Duration::ZERO; 2];
        while !self.cx.update(|cx| until(cx)) {
            let begun = Instant::now();
            let beside = runs.tick(true);
            if !beside && !runs.tick(false) {
                break;
            }
            let took = begun.elapsed();
            all += took;
            longest = if beside { longest } else { longest.max(took) };
        }
        let handed = self.hand();
        [longest + handed, all + handed]
    }

    /// The longest piece of all that follows. Then what moves comes to rest, which does not count.
    fn rest(&mut self) -> Duration {
        let [longest, _] = self.run(|_| false);
        while self.cx.update_window(self.window, |_, window, cx| window.simulate_next_frame(cx)).unwrap() > 0 {
            self.cx.run_until_parked();
        }
        longest
    }

    /// The times of its page without the messages, of the longest piece after that, and of all until the messages are there.
    fn open(&mut self, n: i64) -> [Duration; 3] {
        let open = ui::menu::to(Go::Session(id(n)));
        let first = self.frame(|shell, window, cx| shell.update(cx, |shell, cx| open(shell, window, cx)));
        let shell = self.shell.clone();
        let there = move |cx: &App| {
            let page = shell.read(cx).session.as_ref().unwrap().read(cx);
            page.session().id == id(n) && page.transcript.read(cx).asked().is_some()
        };
        let [longest, all] = self.run(&there);
        assert!(self.cx.update(|cx| there(cx)), "its messages are there");
        [first, longest.max(self.rest()), first + all]
    }

    /// Turns the wheel over a place, and gives the times of the frames and of the longest piece after each.
    fn scroll(&mut self, at: Point<Pixels>, by: f32, times: usize) -> [Vec<Duration>; 2] {
        let delta = ScrollDelta::Pixels(point(px(0.), px(by)));
        let event = ScrollEvent { position: at, delta, ..Default::default() };
        let mut all = [Vec::new(), Vec::new()];
        for _ in 0..times {
            let event = event.clone().to_platform_input();
            all[0].push(self.frame(|_, window, cx| {
                window.dispatch_event(event, cx);
            }));
            all[1].push(self.rest());
        }
        all
    }

    fn picture(&mut self, root: &Path, name: &str) {
        self.cx.capture_screenshot(self.window).unwrap().save(root.join(format!("{name}.png"))).unwrap();
    }
}

/// The first one is told too, because what is drawn for the first time takes longer.
fn say(name: &str, mut times: Vec<Duration>) {
    let first = times[0];
    times.sort();
    let (best, middle, worst) = (times[0], times[times.len() / 2], times[times.len() - 1]);
    println!("{name}: first {first:.2?}, median {middle:.2?}, best {best:.2?}, worst {worst:.2?} of {}", times.len());
}

fn id(n: i64) -> String {
    format!("session:made-up-{n}")
}

/// A long answer of an agent, with a list, code and a table. The newest one is in the language that takes longest to prepare.
fn answer(n: i64) -> String {
    let words = "The cart counts in cents now, so `total()` never **rounds** twice, and [the test](https://example.test/cart) says so. ";
    let code =
        "    let total: u64 = lines.iter().map(|line| line.price * u64::from(line.count)).sum(); // whole cents\n";
    let long = if n % 10 == 0 { 5 } else { 1 };
    let language = ["rust", "typescript", "python", "swift", "sql", "bash"][n as usize % 6];
    let part = format!(
        "## Part {n}\n\n{}\n\n- One coupon for each cart\n- No coupon below **zero**\n\n```{language}\nfn total(lines: &[Line]) -> u64 {{\n{}}}\n```\n\n| File | Lines |\n|---|---|\n{}\n",
        words.repeat(4),
        code.repeat(12),
        "| `src/cart/total.rs` | 120 |\n".repeat(4)
    );
    part.repeat(long)
}

fn lines(version: i64) -> String {
    // Every third line differs between two versions.
    let line = |n: i64| {
        let value = if n % 3 == 0 { n * version } else { n };
        format!(
            "    pub fn step_{n}(&self, input: &str) -> Option<u32> {{ self.steps.get(input).map(|s| s + {value}) }}\n"
        )
    };
    (0..1_500).map(line).collect()
}

fn make(root: &Path, data: &Path) {
    let folder = |n: i64| root.join("projects").join(format!("shop-{n}"));
    (0..PROJECTS).for_each(|n| std::fs::create_dir_all(folder(n)).unwrap());
    let git = |args: &[&str]| {
        let who = ["-c", "user.name=Made Up", "-c", "user.email=made@up.invalid"];
        assert!(Command::new("git").current_dir(folder(0)).args(who).args(args).status().unwrap().success());
    };
    let files = ["cart.rs", "coupon.rs", "price.rs"];
    let write = |version| files.iter().for_each(|file| std::fs::write(folder(0).join(file), lines(version)).unwrap());
    git(&["init", "-q"]);
    write(1);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "Start the shop"]);
    write(2);

    let mut store = Store::open(&data.join("graph.db")).unwrap();
    let tx = store.conn.transaction().unwrap();
    let time = |ago: i64| -> String {
        let ask = "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?1 || ' seconds')";
        tx.query_row(ask, [-ago], |row| row.get(0)).unwrap()
    };
    for n in 0..SESSIONS {
        // All of the last week, so that the board has them all.
        let (session, project, ago) = (id(n), format!("project:shop-{}", n % PROJECTS), n * 300);
        let messages = if n < 2 { MESSAGES } else { 10 };
        for m in 0..messages {
            let (message, at) = (format!("message:{}:{m}", &session[8..]), time(ago + (messages - m) * 5));
            let (who, text) = if m % 2 == 0 {
                ("user", "And the coupon? It must never go below zero.".into())
            } else {
                ("assistant", answer(m / 2))
            };
            put_node(&tx, &message, "message", who, &text, &at).unwrap();
            put_edge(&tx, &message, "said_in", &session, &at).unwrap();
        }
        let at = time(ago);
        put_node(&tx, &session, "session", &format!("Count the prices of cart {n} in whole cents"), "", &at).unwrap();
        put_node(&tx, &project, "project", &project[8..], "", &at).unwrap();
        put_edge(&tx, &session, "in", &project, &at).unwrap();
        for file in files {
            let file = format!("file:shop-{}:{file}", n % PROJECTS);
            put_node(&tx, &file, "file", file.rsplit(':').next().unwrap(), "", &at).unwrap();
            put_edge(&tx, &session, "edited", &file, &at).unwrap();
        }
        let path = root.join("claude").join("projects").join("shop").join(format!("{}.jsonl", &session[8..]));
        tx.execute(
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, ?3, '', 0)",
            [path.to_str().unwrap(), &session[8..], folder(n % PROJECTS).to_str().unwrap()],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}

fn main() {
    let root = std::env::temp_dir().join("agentmind-window-speed");
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    // SAFETY: called before any other thread exists.
    #[expect(unsafe_code, reason = "no safe way to keep it away from the person's own folders and agents")]
    unsafe {
        std::env::vars_os().filter(|(name, _)| name != "TMPDIR").for_each(|(name, _)| std::env::remove_var(name));
        for (name, value) in [("HOME", &root), ("AGENTMIND_HOME", &data), ("SHELL", &root.join("none"))] {
            std::env::set_var(name, value);
        }
        std::env::set_var("PATH", "/usr/bin:/bin");
    }
    println!("{}", root.display());
    make(&root, &data);

    let mut starts = Vec::new();
    for _ in 0..5 {
        starts.push(Seen::start(&root).1);
    }
    say("first screen", starts);

    let (mut seen, _) = Seen::start(&root);
    let mut taken = Vec::new();
    for round in 0..20 {
        let mut overview = seen.backend.overview().unwrap();
        for (ix, session) in overview.sessions.iter_mut().enumerate() {
            let session = Arc::make_mut(session);
            session.state = [State::Working, State::Ready, State::Ready].get(ix % 18).copied().unwrap_or(State::Closed);
            session.needs_you = (ix % 18 == 2).then(|| "Can I run the tests?".into());
            session.at += round;
        }
        taken.push(seen.frame(|shell, window, cx| shell.update(cx, |shell, cx| shell.show(Ok(overview), window, cx))));
        seen.rest();
    }
    say("a new board of 1,800 sessions", taken);
    say("the whole board again", (0..100).map(|_| seen.whole()).collect());
    seen.picture(&root, "board");
    let [frames, rest] = seen.scroll(point(px(1500.), px(600.)), -300., 100);
    say("the board, scrolled", frames);
    say("  the longest piece after it", rest);

    println!("the first session, the same three times as below: {:.2?}", seen.open(0));
    let opened: Vec<_> = (1..=20).map(|n| seen.open(n % 2)).collect();
    let of = |ix: usize| opened.iter().map(|times| times[ix]).collect();
    say("another session, its page without the messages", of(0));
    say("  the longest piece after it", of(1));
    say("  all until its messages are there", of(2));
    say("the whole conversation again", (0..100).map(|_| seen.whole()).collect());
    seen.picture(&root, "conversation");
    let [frames, rest] = seen.scroll(point(px(1000.), px(400.)), 150., 400);
    say("the conversation, scrolled", frames);
    say("  the longest piece after it", rest);
    seen.picture(&root, "scrolled");

    seen.open(1);
    let text = answer(10);
    let [mut frames, mut rest] = [Vec::new(), Vec::new()];
    for end in (100..text.len().min(agentmind_desktop::BODY)).step_by(50) {
        let words = vec![text[..end].to_string()];
        let picture = Picture::of(Live { doing: Some(Doing::Works), told: true, words, ..Live::default() });
        frames.push(seen.frame(|shell, _, cx| {
            let page = shell.read(cx).session.clone().unwrap().read(cx).transcript.clone();
            page.update(cx, |page, cx| page.live(picture, cx))
        }));
        rest.push(seen.rest());
    }
    say("an answer that grows to 8,000 letters", frames);
    say("  the longest piece after it", rest);
    seen.picture(&root, "live");

    seen.frame(|shell, window, cx| {
        let page = shell.read(cx).session.clone().unwrap();
        page.update(cx, |page, cx| page.toggle_changes(window, cx))
    });
    let mut pieces = Vec::new();
    for _ in 0..10 {
        seen.open(1);
        let [_, first, _] = seen.open(0);
        // The lines wait a moment for their colors.
        seen.cx.advance_clock(Duration::from_secs(1));
        pieces.push(first.max(seen.rest()));
    }
    say("a session with 3,000 changed lines, the longest piece", pieces);
    seen.picture(&root, "changes");
    say("the whole page with 3,000 changed lines again", (0..100).map(|_| seen.whole()).collect());
    let [frames, rest] = seen.scroll(point(px(1500.), px(600.)), -300., 200);
    say("the changes, scrolled", frames);
    say("  the longest piece after it", rest);
    seen.picture(&root, "changes-scrolled");
}
