use super::{SessionView, Tab};
use crate::theme;
use crate::ui::popup::{Item, Opens, Row};
use crate::ui::{ShowChanges, ShowFiles, ToggleTerminal, in_bar, parts};
use agentmind_desktop::{wishes, words};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const SIDE: Pixels = px(10.);
const GAP: Pixels = px(6.);
/// The most of a page that the tabs keep for themselves beside its title.
const SHARE: f32 = 0.5;
/// A session names no more of its commands in the background than that.
const MOST_BEHIND: usize = 20;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Named {
    All,
    Open,
    None,
}

/// `named` is how wide each one is with its name, and `bare` how wide without it.
fn named(room: Pixels, named: &[Pixels], bare: Pixels, open: usize) -> Named {
    match named.get(open) {
        _ if named.iter().copied().fold(px(0.), |sum, one| sum + one) <= room => Named::All,
        Some(one) if *one + bare * named.len().saturating_sub(1) as f32 <= room => Named::Open,
        _ => Named::None,
    }
}

struct Head {
    tab: Tab,
    name: &'static str,
    icon: assets::IconName,
    /// Zero is not shown.
    count: usize,
    /// There are more than that.
    more: bool,
    keys: Option<Keystroke>,
}

/// None for a tab without a number.
fn counted(count: usize, more: bool) -> Option<String> {
    (count > 0).then(|| format!("{}{}", words::number(count), if more { "+" } else { "" }))
}

impl SessionView {
    fn every_tab(&self, cx: &App) -> Vec<Head> {
        use assets::IconName::*;
        let agents = self.agents.read(cx).count();
        let head = |tab, name, icon, count| {
            let keys = match tab {
                Tab::Changes => parts::keys(&ShowChanges, cx),
                Tab::Files => parts::keys(&ShowFiles, cx),
                Tab::Terminal => parts::keys(&ToggleTerminal, cx),
                Tab::Commits | Tab::Agents | Tab::Context | Tab::Background | Tab::Aside | Tab::Talks | Tab::Wishes => {
                    None
                }
            };
            Head { tab, name, icon, count, more: false, keys }
        };
        let mut tabs = vec![
            head(Tab::Changes, "Changes", FileDiff, self.changes.read(cx).count()),
            Head {
                more: self.commits.read(cx).more(),
                ..head(Tab::Commits, "Commits", GitCommitHorizontal, self.commits.read(cx).count())
            },
        ];
        tabs.extend(self.files.read(cx).here().then(|| head(Tab::Files, "Files", Folder, 0)));
        let session = &self.session;
        tabs.extend(words::no_terminal(session).is_none().then(|| head(Tab::Terminal, "Terminal", SquareTerminal, 0)));
        // Only for a session that has any, or may have some while older ones are still read.
        tabs.extend(agents.map(|count| head(Tab::Agents, "Agents", Bot, count)));
        tabs.extend(self.talks.read(cx).count().map(|count| head(Tab::Talks, "Talks", ArrowLeftRight, count)));
        // For an agent that does not tell what it runs there, the tab says so.
        let shows = session.agent.is_some() && (session.computer.is_none() || session.shows);
        let behind = session.behind.len();
        tabs.extend(
            shows.then(|| Head { more: behind == MOST_BEHIND, ..head(Tab::Background, "Background", Layers, behind) }),
        );
        tabs.push(head(Tab::Context, "Context", Gauge, 0));
        tabs.push(head(Tab::Aside, "Side chat", MessagesSquare, 0));
        tabs.extend(
            wishes::has_list(session)
                .then(|| head(Tab::Wishes, "Wishes", Lightbulb, self.shared.wishes.read(cx).of(session).len())),
        );
        if self.task.is_some() {
            let of_folder = |tab| matches!(tab, Tab::Changes | Tab::Files | Tab::Terminal);
            tabs.retain(|head| session.folder.is_some() && of_folder(head.tab));
        }
        tabs
    }

    pub(super) fn has_tab(&self, tab: Tab, cx: &App) -> bool {
        self.every_tab(cx).iter().any(|head| head.tab == tab)
    }

    fn tab_list(&self, cx: &App) -> Vec<Head> {
        self.every_tab(cx).into_iter().filter(|head| self.open[head.tab as usize]).collect()
    }

    pub(super) fn shown(&self, cx: &App) -> Option<Tab> {
        let open = self.tab_list(cx);
        open.iter().find(|head| head.tab == self.tab).or(open.first()).map(|head| head.tab)
    }

    pub(super) fn front(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.keep_tab(tab, true, cx);
    }

    /// Which ones are open is the same for every session. Only a shell is not started for the next one.
    pub(super) fn keep_tab(&mut self, tab: Tab, open: bool, cx: &mut Context<Self>) {
        if self.open[tab as usize] != open {
            self.open[tab as usize] = open;
            if tab != Tab::Terminal {
                self.shared.keep_layout(|layout| layout.tabs[tab as usize] = open, cx);
            }
        }
    }

    /// What is in it stays, also a shell and what runs there.
    pub(super) fn close_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.keep_tab(tab, false, cx);
        if let Some(next) = self.shown(cx) {
            // Its page may be out of date.
            (self.tab, self.unread) = (next, true);
        }
        cx.notify();
    }

    fn tab_rows(this: &Entity<Self>, cx: &mut App) -> Vec<Row> {
        let view = this.read(cx);
        let front = view.shown(cx) == Some(Tab::Terminal);
        let rows = view.every_tab(cx).into_iter().map(|Head { tab, name, icon, keys, .. }| {
            let another = tab == Tab::Terminal && front;
            let this = this.clone();
            let open = move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    if another { drop(this.new_terminal(window, cx)) } else { this.open_tab(tab, window, cx) }
                })
            };
            let (name, keys) = if another { ("New terminal", None) } else { (name, keys) };
            Row::Item(Item { keys, ..Item::new(name, icon, open) })
        });
        let missing = view.no_terminal().map(|why| {
            let icon = Some(Box::new(assets::IconName::SquareTerminal.into()));
            Row::Item(Item { name: "Terminal".into(), icon, note: Some(why.into()), off: true, ..Item::default() })
        });
        rows.chain(missing).collect()
    }

    pub(super) fn to_open(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let quiet = cx.theme().muted_foreground;
        let rows = self.every_tab(cx).into_iter().map(|Head { tab, name, icon, count, more, keys }| {
            let row = h_flex()
                .w_full()
                .gap(theme::CLOSE)
                .text_size(theme::BODY)
                .child(Icon::new(icon).with_size(theme::ICON))
                .child(name)
                .children(
                    counted(count, more)
                        .map(|count| div().text_color(quiet).font_features(theme::numbers()).child(count)),
                )
                .child(div().flex_1())
                .children(keys.map(|keys| parts::caps(&keys, cx)));
            Button::new(name)
                .ghost()
                .w_full()
                .h(theme::TO_OPEN_ROW)
                .px(theme::NEAR)
                .rounded(theme::RADIUS)
                .accessibility_label(name)
                .child(row)
                .on_click(cx.listener(move |this, _, window, cx| this.open_tab(tab, window, cx)))
        });
        let rows = v_flex().w(theme::TO_OPEN).max_w_full().children(rows);
        v_flex().id("to-open").size_full().items_center().justify_center().p(theme::NEAR).child(rows)
    }

    pub(super) fn tabs(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let list = self.tab_list(cx);
        let front = self.shown(cx);
        let open = list.iter().position(|head| Some(head.tab) == front).unwrap_or(0);
        let long = |text: SharedString| {
            let run = TextRun {
                len: text.len(),
                font: font(cx.theme().font_family.clone()),
                color: cx.theme().foreground,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(text, theme::BODY, &[run], None).width().ceil()
        };
        // Each with the space after it.
        let bare = SIDE * 2. + theme::SMALL_ICON + theme::TIGHT;
        let wide: Vec<_> = list
            .iter()
            .map(|head| {
                bare + GAP
                    + long(head.name.into())
                    + counted(head.count, head.more).map_or(px(0.), |count| GAP + long(count.into()))
            })
            .collect();
        let (room, more) = self.room;
        // Nobody knows the room before the tabs were drawn once.
        let names = if room == px(0.) { Named::Open } else { named(room - theme::CROSS, &wide, bare, open) };
        if self.reached.replace((front, room)) != (front, room) {
            self.tab_scroll.scroll_to_item(open);
        }
        let tabs = list.into_iter().map(|head| self.tab(head, front, names, cx)).collect::<Vec<_>>();
        let row = h_flex()
            .id("tabs")
            .role(Role::TabList)
            .aria_label("Right panel")
            .min_w_0()
            .gap(theme::TIGHT)
            .p(theme::TIGHT);
        let row = row.overflow_x_scroll().track_scroll(&self.tab_scroll).children(tabs);
        let (canvas, gone) = (cx.theme().title_bar, -self.tab_scroll.offset().x);
        let view = cx.entity();
        let scroll = self.tab_scroll.clone();
        // The space around the tabs is for the focus ring.
        // Around the whole row, so the wheel reaches it. As wide as the tabs: beside them the bar moves the window.
        let row = in_bar(row).flex().flex_shrink_1().min_w_0();
        let row = h_flex().relative().flex_shrink_1().min_w_0().child(row).children(parts::fade_sides(
            gone,
            more - gone,
            canvas,
        ));
        let plus = parts::icon("open-tab", IconName::Plus, "Open a tab");
        let plus = Opens::new("open-tab-menu", "Open a tab", &cx.entity(), Self::tab_rows, plus);
        let row = h_flex().flex_1().min_w_0().ml(-theme::TIGHT).child(row).child(in_bar(div().flex_none().child(plus)));
        let row = row.on_prepaint(move |bounds, window, _| {
            let now = (bounds.size.width - theme::TIGHT - theme::BUTTON, scroll.max_offset().x);
            if now != (room, more) {
                window.on_next_frame(move |_, cx| {
                    view.update(cx, |this, cx| {
                        this.room = now;
                        cx.notify();
                    })
                });
            }
        });
        let (buttons, most) =
            (theme::BUTTON * 3. + theme::APART + theme::CROSS, self.shared.page_width(window) * SHARE);
        let whole = wide.iter().fold(buttons, |sum, one| sum + *one);
        // Without room for all names, what the open one does not need is for the title.
        let first = wide.get(open).map_or(px(0.), |one| *one + bare * (wide.len() - 1) as f32);
        let least = if whole <= most { whole } else { most.min(buttons + first) };
        h_flex()
            .gap(theme::TIGHT)
            // Beside the title of the page, which is cut before the tabs are.
            .when(self.in_one_row(window), |d| d.flex_1().min_w(least))
            .child(row)
            .children((!self.narrow(window)).then(|| in_bar(self.widen(cx))))
            .child(in_bar(self.toggle(window, cx)))
    }

    fn tab(
        &self,
        Head { tab, name, icon, count, more, .. }: Head,
        front: Option<Tab>,
        names: Named,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (here, theme) = (front == Some(tab), cx.theme());
        let quiet = theme.muted_foreground;
        let count = counted(count, more);
        let says = SharedString::from(count.as_ref().map_or(name.into(), |count| format!("{name}, {count}")));
        let shown = names == Named::All || names == Named::Open && here;
        let words = h_flex()
            .gap(GAP)
            .text_size(theme::BODY)
            .child(Icon::new(icon).with_size(theme::SMALL_ICON).text_color(if here { theme.foreground } else { quiet }))
            .when(shown, |d| d.child(div().when(!here, |d| d.text_color(quiet)).child(name)))
            .children(
                count
                    .filter(|_| shown)
                    .map(|count| div().text_color(quiet).font_features(theme::numbers()).child(count)),
            );
        let button = Button::new(name)
            .ghost()
            .h(theme::TAB)
            .px(SIDE)
            .rounded(theme::RADIUS)
            .role(Role::Tab)
            .aria_selected(here)
            .accessibility_label(says.clone())
            .when(!shown, |b| b.tooltip(says))
            .child(words)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_tab(tab, window, cx);
                if matches!(tab, Tab::Changes | Tab::Context | Tab::Background) {
                    this.side.focus(window, cx);
                }
            }));
        let close = here.then(|| {
            Button::new("close-tab")
                .ghost()
                .size(theme::CROSS)
                .mr(theme::TIGHT)
                .rounded(theme::SMALL_RADIUS)
                .icon(Icon::new(IconName::Close).with_size(theme::MARK))
                .accessibility_label(format!("Close {name}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_tab(tab, cx);
                    this.side.focus(window, cx);
                }))
        });
        h_flex()
            .flex_none()
            .rounded(theme::RADIUS)
            .when(here, |d| d.bg(theme.sidebar_accent))
            .child(button)
            .children(close)
    }

    pub(super) fn open_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.shown(cx);
        if was == Some(tab) {
            // A second click leaves the commit or the agent that is open.
            match tab {
                Tab::Commits => self.commits.update(cx, |commits, cx| commits.close(window, cx)),
                Tab::Files => self.files.update(cx, |files, cx| files.browse(window, cx)),
                Tab::Agents => self.agents.update(cx, |agents, cx| agents.close(window, cx)),
                Tab::Talks => self.talks.update(cx, |talks, cx| talks.close(window, cx)),
                Tab::Changes | Tab::Terminal | Tab::Context | Tab::Background | Tab::Aside | Tab::Wishes => {}
            }
        }
        self.front(tab, cx);
        if was != Some(tab) && matches!(tab, Tab::Changes | Tab::Commits | Tab::Files | Tab::Context) {
            self.show_changes(window, cx);
        }
        if tab == Tab::Terminal {
            self.open_terminal(window, cx);
        }
        match tab {
            Tab::Commits => self.commits.focus_handle(cx).focus(window, cx),
            Tab::Files => self.files.focus_handle(cx).focus(window, cx),
            Tab::Agents => self.agents.focus_handle(cx).focus(window, cx),
            Tab::Aside => self.aside.focus_handle(cx).focus(window, cx),
            Tab::Talks => self.talks.focus_handle(cx).focus(window, cx),
            Tab::Wishes => self.wishes.focus_handle(cx).focus(window, cx),
            Tab::Terminal => {
                self.terminals.iter().for_each(|(terminals, _)| terminals.focus_handle(cx).focus(window, cx))
            }
            Tab::Changes | Tab::Context | Tab::Background => {}
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn the_names_go_when_there_is_no_room_for_them() {
        let wide = [px(100.), px(80.), px(120.)];
        let of = |room, open| named(px(room), &wide, px(40.), open);
        assert_eq!(
            [of(300., 0), of(299., 0), of(180., 0), of(179., 0)],
            [Named::All, Named::Open, Named::Open, Named::None]
        );
        assert_eq!([of(199., 2), of(160., 1)], [Named::None, Named::Open], "the open one decides");
    }

    #[test]
    fn a_number_that_is_a_limit_says_so() {
        assert_eq!(
            [counted(0, false), counted(1_234, false), counted(500, true)],
            [None, Some("1,234".into()), Some("500+".into())]
        );
    }

    #[gpui_kit::test]
    fn the_background_is_read_again_when_the_session_did_something(cx: &mut TestAppContext) {
        use agentmind_desktop::graph::Session;
        use std::{cell::Cell, rc::Rc, sync::Arc};
        let data = std::env::temp_dir().join(format!("agentmind-behind-{}", std::process::id()));
        let shared = crate::ui::Shared::made_up(data.clone(), cx);
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::apply(cx);
        });
        let session = Session { id: "session:a".into(), ..Session::default() };
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let page = cx.new(|cx| SessionView::new(shared, Arc::new(session.clone()), window, cx));
            view = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        cx.run_until_parked();
        let (view, told) = (view.unwrap(), Rc::new(Cell::new(false)));
        let hears = told.clone();
        let background = view.read_with(cx, |view, _| view.background.clone());
        cx.update(|_, cx| cx.observe(&background, move |_, _| hears.set(true)).detach());
        let mut after = |session: Session| {
            cx.update(|window, cx| view.update(cx, |view, cx| view.update(&[Arc::new(session)], window, cx)));
            cx.run_until_parked();
            told.replace(false)
        };
        let more = Session { behind: vec!["Run all tests".into()], ..session.clone() };
        assert_eq!([after(session), after(more)], [false, true]);
        let _ = std::fs::remove_dir_all(data);
    }
    #[gpui_kit::test]
    fn the_files_move_with_the_session(cx: &mut TestAppContext) {
        use agentmind_desktop::graph::Session;
        use std::sync::Arc;
        let data = std::env::temp_dir().join(format!("agentmind-moves-{}", std::process::id()));
        let shared = crate::ui::Shared::made_up(data.clone(), cx);
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::apply(cx);
        });
        let at = |folder: &str| {
            Arc::new(Session { id: "session:a".into(), folder: Some(folder.into()), ..Session::default() })
        };
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let page = cx.new(|cx| SessionView::new(shared, at("/none/shop"), window, cx));
            page.update(cx, |page, cx| page.open(at("/none/shop"), None, window, cx));
            view = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        let view = view.unwrap();
        let root = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| matches!(view.root(cx), Some(agentmind_desktop::files::Root::Here(at)) if at.ends_with("tree")))
        };
        assert!(!root(cx));
        cx.update(|window, cx| view.update(cx, |view, cx| view.update(&[at("/none/tree")], window, cx)));
        assert!(root(cx));
        let _ = std::fs::remove_dir_all(data);
    }
}
