//! What matters about a session, as a column beside the conversation or as a card over it.

use super::{SessionView, Tab};
use crate::theme;
use crate::ui::composer::other::rows_while;
use crate::ui::popup::Opens;
use crate::ui::session_menu::{self, Asked, What};
use crate::ui::{OpenSession, background, icons, now, panel, parts, preview, secret, talks};
use agentmind_desktop::app::shown_path;
use agentmind_desktop::exchanges;
use agentmind_desktop::{wishes, words};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

/// More rows of one kind stand behind "Show more", and "Show less" folds them again.
const FEW: usize = 3;

type Act = fn(&mut SessionView, &mut Window, &mut Context<SessionView>);
type Click = Box<dyn Fn(&mut SessionView, &mut Window, &mut Context<SessionView>)>;

#[derive(Default)]
struct Line {
    id: SharedString,
    icon: Icon,
    name: String,
    /// Drawn in place of the name.
    drawn: Option<AnyElement>,
    second: String,
    value: String,
    /// For the pointer.
    about: String,
    act: Option<Act>,
    /// The session that a click opens, where `act` is None.
    opens: Option<String>,
    /// A button of its own at the end.
    button: Option<AnyElement>,
}

impl Line {
    fn new(id: impl Into<SharedString>, icon: impl Into<Icon>, name: impl Into<String>) -> Self {
        Self { id: id.into(), icon: icon.into(), name: name.into(), ..Self::default() }
    }

    fn draw(self, cx: &mut Context<SessionView>) -> AnyElement {
        let quiet = cx.theme().muted_foreground;
        let label = [&*self.name, &*self.second, &*self.value].into_iter().filter(|part| !part.is_empty());
        let label = label.collect::<Vec<_>>().join(", ");
        let name = self.drawn.unwrap_or_else(|| secret::line("name", &self.name, cx));
        let second = (!self.second.is_empty()).then(|| secret::line("second", &format!("· {}", self.second), cx));
        let value = div().flex_none().text_color(quiet).font_features(theme::numbers()).child(self.value);
        let words = h_flex()
            .flex_1()
            .min_w_0()
            .gap(theme::TIGHT)
            .child(div().min_w_0().child(name))
            // From no width it takes only what the name leaves, so the name is cut only when it alone does not fit.
            .children(second.map(|second| div().flex_1().min_w_0().text_color(quiet).child(second)));
        let words = h_flex()
            .w_full()
            .min_w_0()
            .gap(theme::NEAR)
            .text_size(theme::BODY)
            .child(self.icon.with_size(theme::ICON).flex_none().text_color(quiet))
            .child(words)
            .child(value);
        let about = SharedString::from(self.about);
        let act: Option<Click> = match (self.act, self.opens) {
            (Some(act), _) => Some(Box::new(act)),
            (None, Some(id)) => Some(Box::new(move |_, _, cx| cx.emit(OpenSession { id: id.clone(), hit: None }))),
            (None, None) => None,
        };
        let row = match act {
            Some(act) => Button::new(self.id)
                .ghost()
                .flex_1()
                .min_w_0()
                .h(theme::AGENT_ROW)
                .px(theme::CLOSE)
                .rounded(theme::ROW_RADIUS)
                .accessibility_label(label)
                .when(!about.is_empty(), |b| b.tooltip(about))
                .child(words)
                .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
                .into_any_element(),
            None => h_flex()
                .id(self.id)
                .test_support()
                .role(Role::ListItem)
                .aria_label(label)
                .flex_1()
                .min_w_0()
                .h(theme::AGENT_ROW)
                .px(theme::CLOSE)
                .when(!about.is_empty(), |d| {
                    d.tooltip(move |window, cx| {
                        Tooltip::new(about.clone()).max_w(theme::DIALOG_WIDTH).build(window, cx)
                    })
                })
                .child(words)
                .into_any_element(),
        };
        h_flex().w_full().child(row).children(self.button).into_any_element()
    }
}

/// What closes the card, as a menu closes.
#[derive(Default)]
pub(super) struct Card {
    /// A menu of the card is open. It lies outside of the card, but a press in it belongs to the card.
    menu: Rc<Cell<bool>>,
    /// Where the press was that closed it. The click of its button that follows must not open it again.
    closed_at: Option<Point<Pixels>>,
}

/// A section without rows is not there.
#[derive(Default)]
struct Section {
    title: &'static str,
    /// How old its numbers are.
    told: Option<String>,
    rows: Vec<AnyElement>,
}

impl SessionView {
    /// The person wants it, and the conversation that it belongs to can be seen.
    pub fn panel_seen(&self, window: &Window, cx: &App) -> bool {
        let layout = self.shared.layout.get();
        let wants = if self.panel_floats(window) { layout.session_card } else { !layout.session_panel_off };
        // A task that went out is the session's page already, so the conversation does not move when that comes.
        let sent = self.task.as_ref().is_some_and(|task| task.read(cx).sent().is_some()) && !self.covered(window);
        wants && (self.reads(window) || sent)
    }

    /// A column would lie over the conversation or leave it too little room.
    pub(super) fn panel_floats(&self, window: &Window) -> bool {
        self.changes_seen(window) || self.shared.page_width(window) < theme::SESSION_ROOM
    }

    /// For a test without a made-up account to switch to.
    #[cfg(test)]
    pub fn card_menu(&self) -> Rc<Cell<bool>> {
        self.card.menu.clone()
    }

    #[cfg(test)]
    pub fn talks(&self) -> Entity<crate::ui::talks::Talks> {
        self.talks.clone()
    }

    fn toggle_panel_by(&mut self, click: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let down = match click {
            ClickEvent::Mouse(click) => Some(click.down.position),
            _ => None,
        };
        if self.card.closed_at.take().is_none_or(|at| Some(at) != down) {
            self.toggle_panel(window, cx);
        }
    }

    pub(super) fn toggle_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let floats = self.panel_floats(window);
        self.shared.keep_layout(
            |layout| match floats {
                true => layout.session_card ^= true,
                false => layout.session_panel_off ^= true,
            },
            cx,
        );
        self.show_changes(window, cx);
        cx.notify();
    }

    pub(super) fn panel_toggle(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let shown = self.panel_seen(window, cx);
        let words = if shown { "Hide the session panel" } else { "Show the session panel" };
        self.reads(window).then(|| {
            let button = parts::icon("toggle-session-panel", assets::IconName::List, words)
                .aria_expanded(shown)
                .when(shown, |b| b.bg(cx.theme().sidebar_accent))
                .on_click(cx.listener(|this, click, window, cx| this.toggle_panel_by(click, window, cx)));
            div().id("session-panel-button").flex_none().child(button)
        })
    }

    /// The first ones of a kind, and the button that shows the others or hides them again.
    fn few(&self, kind: &'static str, lines: Vec<Line>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (many, open) = (lines.len() > FEW, self.unfolded.contains(&kind));
        let most = if many && !open { FEW } else { lines.len() };
        let mut rows: Vec<_> = lines.into_iter().take(most).map(|line| line.draw(cx)).collect();
        rows.extend(many.then(|| {
            let words = if open { "Show less" } else { "Show more" };
            let more = parts::quiet(kind, words).px(theme::CLOSE).text_color(cx.theme().muted_foreground);
            let more = more.aria_expanded(open).on_click(cx.listener(move |this, _, _, cx| {
                this.unfold(kind);
                cx.notify();
            }));
            h_flex().child(more).into_any_element()
        }));
        rows
    }

    fn unfold(&mut self, kind: &'static str) {
        match self.unfolded.iter().position(|open| *open == kind) {
            Some(at) => drop(self.unfolded.remove(at)),
            None => self.unfolded.push(kind),
        }
    }

    fn where_it_runs(&self, cx: &mut Context<Self>) -> Vec<Line> {
        // What the box below chose, and from Enter on the agent that goes on with it.
        let composer = self.composer.read(cx);
        let chosen = composer.chosen();
        let starts = composer.starting().is_some();
        let (session, [holds, done]) = chosen.unwrap_or_else(|| (self.session.clone(), [None, None]));
        let session = &session;
        let later = |name: String, when: Option<String>| match when {
            Some(when) => format!("{name} · {when}"),
            None => name,
        };
        let mut lines = Vec::new();
        if let (Some(agent), Some(name)) = (session.agent, words::agent(session.agent)) {
            let model = session.model.as_ref().filter(|model| !model.is_empty()).map(|_| words::doer(session));
            lines.push(Line {
                second: model.map(|model| later(model, holds)).unwrap_or_default(),
                ..Line::new("panel-agent", icons::agent(session.agent), name)
            });
            let all = self.shared.backend.accounts_for(&session.id, agent);
            let usual = all.iter().find(|login| login.id.is_none());
            let (name, why) = match self.shared.in_vscode(session, cx) {
                Ok(true) => (words::IN_VSCODE.into(), None),
                Err(why) => (why.into(), None),
                Ok(false) => words::account(session, usual, all.len() > 1),
            };
            let gone = |folder| self.shared.gone.borrow().contains(folder);
            let there = session.computer.is_some() || session.folder.as_ref().is_some_and(|folder| !gone(folder));
            let switch = (there && !self.shared.other_accounts(session).is_empty()).then(|| {
                let (session, shared) = (session.clone(), self.shared.clone());
                let rows = move |from: &Entity<Self>, _: &mut App| match session.agent.filter(|_| starts) {
                    Some(agent) => rows_while(words::speaker(Some(agent))),
                    None => session_menu::accounts(from, &session, &shared),
                };
                let button = parts::small(parts::quiet("switch-account", "Switch"));
                let menu = self.card.menu.clone();
                Opens::new("switch-account-menu", "Other accounts", &cx.entity(), rows, button)
                    .anchor(Anchor::TopRight)
                    .on_open_change(move |open, _, _| menu.set(open))
                    .into_any_element()
            });
            lines.push(Line {
                about: std::iter::once(name.clone()).chain(why).collect::<Vec<_>>().join("\n"),
                second: done.unwrap_or_default(),
                button: switch,
                ..Line::new("panel-account", assets::IconName::User, name)
            });
        }
        let device = words::computer(session).map_or_else(|| preview::here(&self.shared), String::from);
        lines.push(Line::new("panel-device", icons::computer(session.computer.is_none()), device));
        let files: Act = |this, window, cx| this.show_tab(Tab::Files, window, cx);
        let folder = session.folder.as_ref().map(|folder| shown_path(&folder.to_string_lossy())).unwrap_or_default();
        lines.push(Line {
            about: folder.clone(),
            second: folder,
            act: self.has_tab(Tab::Files, cx).then_some(files),
            ..Line::new("panel-folder", assets::IconName::Folder, words::project(&session.project))
        });
        let tree = session.worktree.as_ref();
        let branch = tree.and_then(|tree| tree.branch.as_deref()).or(self.changes.read(cx).branch()).map(shown_path);
        let icon = if tree.is_some() { assets::IconName::FolderGit2 } else { assets::IconName::GitBranch };
        lines.extend(branch.or(words::worktree(session)).map(|name| Line {
            about: words::worktree(session).unwrap_or_else(|| name.clone()),
            act: Some(|this, window, cx| this.show_the_changes(window, cx)),
            ..Line::new("panel-branch", icon, name)
        }));
        lines
    }

    /// The work that this session gave others: what needs its person first, then what goes on, then what is done.
    fn tasks(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let session = self.session.clone();
        let all = self.talks.read(cx).known().to_vec();
        let mine = exchanges::tasks(&all, &session);
        let sessions = self.shared.sessions.borrow().clone();
        let lines = mine.into_iter().map(|(one, count)| {
            let other = exchanges::other(one, &session);
            let known = exchanges::known(&sessions, other);
            let name = known.as_ref().map_or_else(|| other.title.clone(), |known| known.title.clone());
            let state = exchanges::state(one);
            let quiet = cx.theme().muted_foreground;
            let drawn = h_flex()
                .min_w_0()
                .gap(theme::TIGHT)
                .child(parts::sign(talks::tone(state), cx))
                .child(div().min_w_0().child(secret::line("name", &name, cx)))
                .when(count > 1, |d| d.child(div().flex_none().text_color(quiet).child(format!("×{count}"))))
                .into_any_element();
            let ago = words::ago(one.last_at, now());
            let label = if count > 1 { format!("{name}, {}", words::count(count, "message")) } else { name.clone() };
            Line {
                drawn: Some(drawn),
                second: exchanges::last(one),
                value: [state, &ago].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · "),
                about: [name.clone(), exchanges::why(one)].join("\n").trim().into(),
                opens: known.map(|known| known.id.clone()),
                ..Line::new(format!("panel-task-{}", one.key), assets::IconName::ArrowLeftRight, label)
            }
        });
        self.few("more-tasks", lines.collect(), cx)
    }

    fn sections(&self, cx: &mut Context<Self>) -> Vec<Section> {
        use assets::IconName::{Activity, ArrowLeftRight, Bot, ChartColumn, FileDiff, Gauge, GitCommitHorizontal};
        use assets::IconName::{Layers, Lightbulb, SquareTerminal};
        let session = self.session.clone();
        let place = self.where_it_runs(cx).into_iter().map(|line| line.draw(cx)).collect();

        let composer = self.composer.read(cx);
        let begun = composer.receiver().filter(|next| next.fresh && !composer.is_chosen());
        let window = composer.usage.as_ref().filter(|_| begun.is_none()).and_then(|usage| usage.window.as_ref());
        let context = window.map(|window| Line {
            value: words::full(window)
                .map_or_else(|| format!("{} tokens", words::tokens(window.used)), |full| format!("{full}%")),
            about: words::window(window),
            act: Some(Self::show_context),
            ..Line::new("panel-context", Gauge, "Context window")
        });
        let context = context.or_else(|| {
            let about = words::starts_fresh(begun.as_ref()?.agent);
            Some(Line { value: "Empty".into(), about, ..Line::new("panel-context", Gauge, "Context window") })
        });
        let left = composer.left.as_ref().filter(|_| begun.is_none());
        let told = left.and_then(|left| words::told(left, now()));
        let spans = left.into_iter().flat_map(|left| &left.windows).enumerate().map(|(ix, span)| Line {
            value: words::used(span, now()),
            ..Line::new(format!("panel-left-{ix}"), ChartColumn, words::span(span.minutes))
        });
        let spans = spans.collect();
        let mut usage: Vec<_> = context.into_iter().map(|line| line.draw(cx)).collect();
        usage.extend(self.few("more-limits", spans, cx));

        let size = self.changes.read(cx).size();
        let files = words::count(size.files, "file");
        let lined = size.added + size.removed > 0;
        let changed = (size.files > 0).then(|| Line {
            drawn: lined.then(|| panel::lines(size.added, size.removed, cx).into_any_element()),
            value: if lined { files.clone() } else { String::new() },
            act: Some(|this, window, cx| this.show_the_changes(window, cx)),
            ..Line::new(
                "panel-changes",
                FileDiff,
                if lined {
                    format!("+{} −{}", words::number(size.added), words::number(size.removed))
                } else {
                    files
                },
            )
        });
        let commits = self.commits.read(cx).unpushed().map(|commits| Line {
            act: Some(|this, window, cx| this.show_tab(Tab::Commits, window, cx)),
            ..Line::new("panel-commits", GitCommitHorizontal, commits)
        });
        let changes = changed.into_iter().chain(commits).map(|line| line.draw(cx)).collect();

        let agents = self.agents.read(cx).working().map(|agent| Line {
            value: words::agent_time(agent, "", now()),
            about: agent.task.clone(),
            act: Some(|this, window, cx| this.show_tab(Tab::Agents, window, cx)),
            ..Line::new(format!("panel-{}", agent.id), Bot, agent.task.clone())
        });
        let tasks = self.background.read(cx);
        let open: Act = |this, window, cx| this.show_tab(Tab::Background, window, cx);
        let commands = tasks.running().map(|task| Line {
            value: background::time(task),
            about: [shown_path(&task.name), shown_path(&task.stays)].join("\n").trim().into(),
            act: Some(open),
            button: tasks.ends(task, &self.background).map(IntoElement::into_any_element),
            ..Line::new(format!("panel-{}", task.id), SquareTerminal, shown_path(&task.name))
        });
        let running = agents.chain(commands).collect();
        let finished = Some(tasks.finished()).filter(|count| *count > 0).map(|count| Line {
            act: Some(open),
            ..Line::new("panel-finished", Layers, format!("{} finished", words::number(count)))
        });
        // As in its tab: once nothing runs any more, it does not matter.
        let failed = tasks
            .not_ended(cx)
            .filter(|_| tasks.running().next().is_some())
            .map(|why| why.px(theme::CLOSE).into_any_element());
        let mut behind = self.few("more-running", running, cx);
        behind.extend(failed);
        behind.extend(finished.map(|line| line.draw(cx)));

        let count = if wishes::has_list(&session) { self.shared.wishes.read(cx).of(&session).len() } else { 0 };
        let listed = (count > 0).then(|| Line {
            value: words::number(count),
            act: Some(|this, window, cx| this.show_tab(Tab::Wishes, window, cx)),
            ..Line::new("panel-wishes", Lightbulb, "Wishes")
        });
        let talks = self.talks.read(cx).count().filter(|count| *count > 0).map(|count| Line {
            value: words::number(count),
            act: Some(|this, window, cx| this.show_tab(Tab::Talks, window, cx)),
            ..Line::new("panel-talks", ArrowLeftRight, "Talks")
        });
        let others = listed.into_iter().chain(talks).map(|line| line.draw(cx)).collect();

        let happened = Line {
            act: Some(|this, _, cx| cx.emit(Asked { id: this.session.id.clone(), what: What::Happened, at: None })),
            ..Line::new("panel-happened", Activity, "What happened here")
        };
        let section = |title, rows| Section { title, rows, ..Section::default() };
        let mut all = vec![
            section("Session", place),
            Section { told, ..section("Usage", usage) },
            section("Changes", changes),
            section("Runs in the background", behind),
            section("Tasks", self.tasks(cx)),
            section("Wishes and Talks", others),
            section("", vec![happened.draw(cx)]),
        ];
        all.retain(|section| !section.rows.is_empty());
        all
    }

    fn panel_list(&self, ground: Hsla, round: Pixels, cx: &mut Context<Self>) -> Div {
        let (quiet, line) = (cx.theme().muted_foreground, cx.theme().border);
        let sections = self.sections(cx).into_iter().enumerate().map(|(ix, Section { title, told, rows })| {
            let head = (!title.is_empty()).then(|| {
                let told = told.map(|told| div().flex_none().text_size(theme::SMALL).text_color(quiet).child(told));
                h_flex()
                    .id(title)
                    .role(Role::Heading)
                    .aria_label(title)
                    .h(theme::AGENT_ROW)
                    .px(theme::CLOSE)
                    .text_size(theme::BODY)
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .children(told)
            });
            let rule = (ix > 0).then(|| div().h(px(1.)).mx(theme::CLOSE).mb(theme::CLOSE).bg(line));
            v_flex().w_full().flex_none().pb(theme::CLOSE).children(rule).children(head).children(rows)
        });
        let list = v_flex()
            .id("session-panel")
            .role(Role::Group)
            .aria_label("Session panel")
            .flex_shrink_1()
            .min_h_0()
            .w_full()
            .px(theme::CLOSE)
            .pt(theme::CLOSE)
            .overflow_y_scroll()
            .track_scroll(&self.panel_scroll)
            .children(sections);
        v_flex()
            .relative()
            .child(list)
            .child(parts::fades(&self.panel_scroll, ground, round))
            .child(Scrollbar::vertical(&self.panel_scroll))
    }

    pub(super) fn panel_column(&self, cx: &mut Context<Self>) -> Div {
        let (ground, line) = (cx.theme().title_bar, cx.theme().border);
        self.panel_list(ground, px(0.), cx)
            .flex_none()
            .w(theme::SESSION_COLUMN)
            .h_full()
            .border_t_1()
            .border_l_1()
            .border_color(line)
    }

    pub(super) fn panel_card(&self, cx: &mut Context<Self>) -> Div {
        let (ground, line) = (cx.theme().popover, cx.theme().border);
        let card = self
            .panel_list(ground, theme::DIALOG_RADIUS, cx)
            .occlude()
            .w(theme::SESSION_CARD)
            .max_w_full()
            .max_h_full()
            .rounded(theme::DIALOG_RADIUS)
            .border_1()
            .border_color(line)
            .bg(ground)
            .shadow_lg()
            // The press still does what it does there.
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if !this.card.menu.get() {
                    this.card.closed_at = Some(event.position);
                    this.shared.keep_layout(|layout| layout.session_card = false, cx);
                    cx.notify();
                }
            }));
        // The prompt box begins that much higher.
        let below = theme::OVERLAP + theme::SESSION_CARD_EDGE;
        let place = div().absolute().inset_0().flex().justify_end().items_start();
        place.p(theme::SESSION_CARD_EDGE).pb(below).child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn more_than_three_rows_of_a_kind_wait_behind_a_button(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-few-{}", std::process::id()));
        let shared = crate::ui::Shared::made_up(data.clone(), cx);
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::apply(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| SessionView::new(shared, Default::default(), window, cx));
        let mut rows = |count: usize, unfolded: bool| {
            let lines = (0..count).map(|ix| Line::new(format!("row-{ix}"), assets::IconName::Bot, "Cart")).collect();
            view.update(cx, |view, cx| {
                view.unfolded = if unfolded { vec!["made-up"] } else { Vec::new() };
                view.few("made-up", lines, cx).len()
            })
        };
        assert_eq!([rows(3, false), rows(5, false), rows(5, true)], [3, 4, 6], "three or all, and the button");
        view.update(cx, |view, _| {
            view.unfolded.clear();
            view.unfold("made-up");
            assert_eq!(view.unfolded, ["made-up"], "Show more");
            view.unfold("made-up");
            assert!(view.unfolded.is_empty(), "Show less folds them again");
        });
        let _ = std::fs::remove_dir_all(data);
    }
}
