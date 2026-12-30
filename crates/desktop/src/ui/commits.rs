use super::parts::{self, Lit};
use super::{Back, Down, Open, Up, secret, still};
use crate::changes_view::{Changes, Of, Place, Source, note};
use crate::theme;
use agentmind_desktop::app::{App as Backend, Went, shown_path};
use agentmind_desktop::graph::Commit;
use agentmind_desktop::words;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A session does many things a second, and a push changes no commit.
const PACE: Duration = Duration::from_secs(2);

pub struct Commits {
    backend: Arc<Backend>,
    list: Option<Vec<Commit>>,
    /// It has older ones than those.
    more: bool,
    today: String,
    /// By the ids of the commits. Without those of which git knows nothing.
    went: HashMap<String, Went>,
    /// The commits of which it was asked last, and when.
    asked: Option<(Instant, Vec<Commit>)>,
    asking: Task<()>,
    /// The other device that has the session.
    on: Option<String>,
    session: String,
    place: Place,
    selected: usize,
    pointed: bool,
    open: Option<Commit>,
    changes: Entity<Changes>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl Focusable for Commits {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.open.is_some() { self.changes.focus_handle(cx) } else { self.focus.clone() }
    }
}

impl Commits {
    pub fn new(backend: Arc<Backend>, changes: Entity<Changes>, cx: &mut Context<Self>) -> Self {
        let (focus, scroll) = (cx.focus_handle().tab_stop(true), UniformListScrollHandle::new());
        Self {
            backend,
            list: None,
            more: false,
            today: String::new(),
            went: HashMap::new(),
            asked: None,
            asking: Task::ready(()),
            on: None,
            session: String::new(),
            place: Place::Here,
            selected: 0,
            pointed: false,
            open: None,
            changes,
            focus,
            scroll,
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.list = None;
        self.went.clear();
        (self.asked, self.asking) = (None, Task::ready(()));
        self.open = None;
        self.selected = 0;
        self.scroll = UniformListScrollHandle::new();
        cx.notify();
    }

    pub fn show(
        &mut self,
        session: String,
        place: Place,
        (list, more): (Vec<Commit>, bool),
        today: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A new commit comes first, so the selected one moves down.
        let chosen = self.list.as_ref().and_then(|old| old.get(self.selected)).map(|c| c.hash.clone());
        self.selected = list.iter().position(|c| Some(&c.hash) == chosen.as_ref()).unwrap_or(0);
        self.session = session;
        self.list = Some(list);
        self.more = more;
        self.today = today;
        if std::mem::replace(&mut self.place, place) != self.place
            && let Some(commit) = self.open.clone()
        {
            self.read(&commit, window, cx);
        }
        cx.notify();
    }

    /// How far the commits went, while somebody looks at them. `on` is the other device that has the session.
    pub fn look(&mut self, on: Option<String>, cx: &mut Context<Self>) {
        self.on = on;
        let Some(list) = self.list.as_ref().filter(|list| !list.is_empty() && self.place == Place::Here) else {
            return;
        };
        if self.asked.as_ref().is_some_and(|(at, of)| at.elapsed() < PACE && of == list) {
            return;
        }
        self.asked = Some((Instant::now(), list.clone()));
        let (backend, session) = (self.backend.clone(), self.session.clone());
        self.asking = cx.spawn(async move |this, cx| {
            let Ok(around) = cx.background_spawn(async move { backend.around(&session) }).await else { return };
            let _ = this.update(cx, |this, cx| {
                this.went = around.commits.into_iter().collect();
                cx.notify();
            });
        });
    }

    fn read(&mut self, commit: &Commit, window: &mut Window, cx: &mut Context<Self>) {
        let source = Source {
            of: Of::Session(self.session.clone()),
            place: self.place.clone(),
            commit: Some(commit.hash.clone()),
        };
        self.changes.update(cx, |changes, cx| changes.show(source, window, cx));
    }

    /// Something that was read can be seen.
    pub fn holds(&self, cx: &App) -> bool {
        self.open.is_none() || self.changes.read(cx).holds()
    }

    pub fn more(&self) -> bool {
        self.more
    }

    pub fn count(&self) -> usize {
        self.list.as_ref().map_or(0, Vec::len)
    }

    /// "3 commits not on GitHub". None when all went there, and while nobody knows.
    pub fn unpushed(&self) -> Option<String> {
        let left = || self.went.values().filter(|went| matches!(went, Went::OnlyHere | Went::NotPushed));
        let to = if left().any(|went| *went == Went::OnlyHere) { "on GitHub" } else { "pushed" };
        (left().next().is_some()).then(|| format!("{} not {to}", words::count(left().count(), "commit")))
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix.min(self.count().saturating_sub(1));
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(commit) = self.list.as_ref().and_then(|list| list.get(ix)).cloned() else { return };
        self.read(&commit, window, cx);
        (self.selected, self.open) = (ix, Some(commit));
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// The one that a search found, by its id and what it says.
    pub fn open_named(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = words::commit_of(self.list.as_deref().unwrap_or_default(), name) {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            self.open(ix, window, cx);
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn row(&self, ix: usize, lit: Lit, cx: &mut Context<Self>) -> Option<AnyElement> {
        let commit = self.list.as_ref()?.get(ix)?;
        let message = first_line(commit);
        let when = words::clock(&commit.at, &self.today);
        let theme = cx.theme();
        let ringed = lit == Lit::Ringed;
        let (quiet, lit) = (theme.muted_foreground, lit != Lit::No && ix == self.selected);
        let whole = SharedString::from(whole(commit));
        let went = self.went.get(&commit.hash).map(|went| says(*went, self.on.as_deref()));
        let small = || h_flex().gap(theme::CLOSE).text_size(theme::SMALL).text_color(quiet);
        let first = h_flex()
            .gap(theme::NEAR)
            .child(div().flex_1().min_w_0().child(secret::line("commit", &message, cx)))
            .child(small().flex_none().font_features(theme::numbers()).child(when.clone()));
        let second = small()
            .child(div().flex_none().font_family(theme.mono_font_family.clone()).child(short(commit)))
            .children(went.clone().map(|went| div().min_w_0().truncate().child(format!("· {went}"))));
        let label = [Some(message.clone()), Some(short(commit)), Some(when), went].into_iter().flatten();
        let row = h_flex()
            .id(("commit", ix))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(label.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", "))
            .aria_selected(ix == self.selected)
            .aria_position_in_set(ix + 1)
            .aria_size_of_set(self.count())
            .when(ix == self.selected, |d| d.aria_active_descendant())
            .w_full()
            .h(theme::FINISHED_ROW)
            .px(px(10.))
            .gap(theme::PALETTE_ICON_GAP)
            .rounded(theme::ROW_RADIUS)
            .text_size(theme::BODY)
            .border_1()
            .border_color(if lit && ringed { theme.ring } else { transparent_black() })
            .when(lit, |d| d.bg(theme.sidebar_accent))
            .cursor_pointer()
            .child(
                Icon::new(assets::IconName::GitCommitHorizontal)
                    .with_size(theme::SMALL_ICON)
                    .flex_none()
                    .text_color(quiet),
            )
            .child(v_flex().flex_1().min_w_0().child(first).child(second))
            .tooltip(move |window, cx| Tooltip::new(whole.clone()).max_w(theme::DIALOG_WIDTH).build(window, cx))
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.selected != ix || !this.pointed {
                    (this.selected, this.pointed) = (ix, true);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.open(ix, window, cx)));
        Some(div().w_full().px(theme::ROW_SIDE).child(row).into_any_element())
    }

    fn one(&self, commit: &Commit, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let back = parts::back("Back to the commits", cx.listener(|this, _, window, cx| this.close(window, cx)));
        let copy = Clipboard::new("copy-id")
            .label(short(commit))
            .value(commit.hash.clone())
            .tooltip("Copy the whole ID")
            .accessibility_label(format!("Copy the ID {}", short(commit)));
        let when = words::clock(&commit.at, &self.today);
        let end = h_flex()
            .text_size(theme::SMALL)
            .text_color(cx.theme().muted_foreground)
            .font_features(theme::numbers())
            // The kit has it in the colour of the text.
            .child(div().opacity(0.7).child(copy))
            .children((!when.is_empty()).then(|| format!("· {when}")));
        v_flex()
            .size_full()
            .on_action(cx.listener(|this, _: &Back, window, cx| this.close(window, cx)))
            .child(parts::opened(back, &whole(commit), String::new(), None, end, cx))
            .child(div().flex_1().min_h_0().child(still(&self.changes, window)))
            .into_any_element()
    }
}

fn says(went: Went, on: Option<&str>) -> String {
    match went {
        Went::GitHub => "On GitHub".into(),
        Went::OnlyHere => format!("Only on {}", on.unwrap_or("this device")),
        Went::Pushed => "Pushed".into(),
        Went::NotPushed => "Not pushed".into(),
    }
}

fn short(commit: &Commit) -> String {
    commit.hash.chars().take(7).collect()
}

fn first_line(commit: &Commit) -> String {
    let line = shown_path(commit.message.lines().next().unwrap_or_default());
    if line.trim().is_empty() { "No message".into() } else { line }
}

fn whole(commit: &Commit) -> String {
    let lines = commit.message.lines().map(shown_path).collect::<Vec<_>>().join("\n");
    if lines.trim().is_empty() { "No message".into() } else { lines }
}

impl Render for Commits {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(commit) = self.open.clone() {
            return self.one(&commit, window, cx);
        }
        let page = v_flex().id("commits").key_context("Cards").track_focus(&self.focus).size_full();
        let Some(list) = &self.list else {
            let shape = parts::shape("commits", window, cx, |cx| {
                let row = |width: f32| {
                    h_flex().h(theme::FINISHED_ROW).px(theme::APART).child(parts::bar(relative(width), cx))
                };
                v_flex().py(theme::ROW_SIDE).children([0.6, 0.45, 0.7, 0.5].map(row)).into_any_element()
            });
            return page.role(Role::Status).aria_label("Reading the commits").child(shape).into_any_element();
        };
        if list.is_empty() {
            return page
                .child(note(Some("No commits"), "This session has not committed anything.", cx))
                .into_any_element();
        }
        let lit = Lit::of(&self.focus, self.pointed, window);
        let rows = cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            range.filter_map(|ix| this.row(ix, lit, cx)).collect::<Vec<_>>()
        });
        let rows = uniform_list("rows", list.len(), rows);
        page.role(Role::ListBox)
            .aria_label("Commits")
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over {
                    this.pointed = false;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.select(this.selected.saturating_sub(1), cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.select(this.selected + 1, cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| this.open(this.selected, window, cx)))
            .child(
                div()
                    .flex_none()
                    .px(theme::APART)
                    .pt(theme::NEAR)
                    .text_size(theme::SMALL)
                    .text_color(cx.theme().muted_foreground)
                    .child("What this session committed"),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(rows.track_scroll(&self.scroll).size_full().py(theme::ROW_SIDE))
                    .child(parts::fades(&self.scroll, cx.theme().title_bar, px(0.)))
                    .child(Scrollbar::vertical(&self.scroll)),
            )
            .children(self.more.then(|| parts::foot("Older commits are not listed.", cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn an_open_commit_is_read_when_its_device_is_back(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-commit-{}", std::process::id()));
        let shared = super::super::Shared::made_up(data.clone(), cx);
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::apply(cx);
        });
        let (commits, cx) = cx.add_window_view(|window, cx| {
            let changes = cx.new(|cx| Changes::new(shared.backend.clone(), shared.layout.get(), window, cx));
            Commits::new(shared.backend.clone(), changes, cx)
        });
        let away = Place::Elsewhere { why: "Studio is offline".into(), reconnect: None };
        let mut look = |place: Place, open: bool| {
            commits.update_in(cx, |commits, window, cx| {
                let one = Commit { hash: "1a2b3c4".into(), message: "Add".into(), at: String::new() };
                commits.show("session:a".into(), place, (vec![one], false), String::new(), window, cx);
                if open {
                    commits.open(0, window, cx);
                }
                commits.changes.read(cx).of().is_some()
            })
        };
        assert_eq!([look(away, true), look(Place::Here, false)], [false, true]);
        let mut left = |went: &[Went]| {
            commits.update(cx, |commits, _| {
                commits.went = went.iter().enumerate().map(|(ix, went)| (ix.to_string(), *went)).collect();
                commits.unpushed().unwrap_or_default()
            })
        };
        assert_eq!(left(&[Went::GitHub, Went::Pushed]), "");
        assert_eq!(left(&[Went::GitHub, Went::OnlyHere, Went::OnlyHere]), "2 commits not on GitHub");
        assert_eq!(left(&[Went::NotPushed]), "1 commit not pushed", "it has no remote there");
        let _ = std::fs::remove_dir_all(data);
    }
}
