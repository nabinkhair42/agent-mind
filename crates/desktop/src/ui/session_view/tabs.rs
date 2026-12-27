//! The tabs of the side panel. Each has its name while there is room for all of them, then only the open one, and then none.
//! What still does not fit is scrolled into view.

use super::{SessionView, Tab};
use crate::theme;
use crate::ui::{in_bar, parts};
use agentmind_desktop::words;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The space at the sides of a tab, and between what is in it.
const SIDE: Pixels = px(10.);
const GAP: Pixels = px(6.);
/// The most of a page that the tabs keep for themselves beside its title.
const SHARE: f32 = 0.5;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Named {
    All,
    Open,
    None,
}

/// Which tabs have their name in so much room. `named` is how wide each one is then, and `bare` how wide without it.
fn named(room: Pixels, named: &[Pixels], bare: Pixels, open: usize) -> Named {
    let all = |named: Pixels, bare_ones: usize| named + bare * bare_ones as f32;
    let more = named.len().saturating_sub(1);
    match named.get(open) {
        _ if named.iter().copied().fold(px(0.), |sum, one| sum + one) <= room => Named::All,
        Some(one) if all(*one, more) <= room => Named::Open,
        _ => Named::None,
    }
}

struct Head {
    tab: Tab,
    name: &'static str,
    icon: assets::IconName,
    /// How many things its page lists. Zero is not shown.
    count: usize,
}

impl SessionView {
    fn tab_list(&self, cx: &App) -> Vec<Head> {
        use assets::IconName::*;
        let agents = self.agents.read(cx).count();
        let head = |tab, name, icon, count| Head { tab, name, icon, count };
        let mut tabs = vec![
            head(Tab::Changes, "Changes", FileDiff, self.changes.read(cx).count()),
            head(Tab::Commits, "Commits", GitCommitHorizontal, self.commits.read(cx).count()),
        ];
        tabs.extend(self.files.read(cx).here().then(|| head(Tab::Files, "Files", Folder, 0)));
        let session = &self.session;
        let shell = session.folder.is_some() && session.computer.is_none();
        tabs.extend(shell.then(|| head(Tab::Terminal, "Terminal", SquareTerminal, 0)));
        // Only for a session that has any, or may have some while older ones are still read.
        tabs.extend(agents.map(|count| head(Tab::Agents, "Agents", Bot, count)));
        tabs.extend(self.with_context.then(|| head(Tab::Context, "Context", Gauge, 0)));
        tabs
    }

    /// The tabs of the panel, and at the end the buttons that widen and close it.
    pub(super) fn tabs(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let list = self.tab_list(cx);
        let open = list.iter().position(|head| head.tab == self.tab).unwrap_or(0);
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
                    + if head.count > 0 { GAP + long(words::number(head.count).into()) } else { px(0.) }
            })
            .collect();
        let (room, more) = self.room;
        // Nobody knows the room before the tabs were drawn once.
        let names = if room == px(0.) { Named::Open } else { named(room, &wide, bare, open) };
        if self.reached.replace((Some(self.tab), room)) != (Some(self.tab), room) {
            self.tab_scroll.scroll_to_item(open);
        }
        let tabs = list.into_iter().map(|head| self.tab(head, names, cx)).collect::<Vec<_>>();
        let row = h_flex()
            .id("tabs")
            .role(Role::TabList)
            .aria_label("Changes, commits, files, terminal, agents and context")
            .min_w_0()
            .gap(theme::TIGHT)
            .p(theme::TIGHT);
        let row = row.overflow_x_scroll().track_scroll(&self.tab_scroll).children(tabs);
        let (canvas, gone) = (cx.theme().title_bar, -self.tab_scroll.offset().x);
        let fade = |angle: f32| {
            div().absolute().top_0().h_full().w(theme::TAB_FADE).bg(linear_gradient(
                angle,
                linear_color_stop(canvas, 0.),
                linear_color_stop(canvas.opacity(0.), 1.),
            ))
        };
        let view = cx.entity();
        let scroll = self.tab_scroll.clone();
        // The space around the tabs is for the focus ring.
        // Around the whole row, so that the wheel still reaches it. It is as wide as the tabs: beside them the bar moves the window.
        let row = in_bar(row).flex().flex_shrink_1().min_w_0();
        let row = h_flex().relative().flex_1().min_w_0().ml(-theme::TIGHT).child(row).on_prepaint(
            move |bounds, window, _| {
                let now = (bounds.size.width - theme::TIGHT, scroll.max_offset().x);
                if now != (room, more) {
                    window.on_next_frame(move |_, cx| {
                        view.update(cx, |this, cx| {
                            this.room = now;
                            cx.notify();
                        })
                    });
                }
            },
        );
        let row = row
            .children((gone > px(0.5)).then(|| fade(90.).left_0()))
            .children((more - gone > px(0.5)).then(|| fade(270.).right_0()));
        let another = (self.tab == Tab::Terminal).then(|| {
            parts::icon("new-terminal", IconName::Plus, "New terminal")
                .on_click(cx.listener(|this, _, window, cx| drop(this.new_terminal(window, cx))))
        });
        let count = 2. + another.is_some() as u8 as f32;
        let (buttons, most) = (theme::BUTTON * count + theme::APART, self.page_width(window) * SHARE);
        let whole = wide.iter().fold(buttons, |sum, one| sum + *one);
        // Without room for all names, what the open one does not need is for the title.
        let least = if whole <= most { whole } else { most.min(buttons + wide[open] + bare * (wide.len() - 1) as f32) };
        h_flex()
            .gap(theme::TIGHT)
            // Beside the title of the page, which is cut before the tabs are.
            .when(self.in_one_row(window), |d| d.flex_1().min_w(least))
            .child(row)
            .children(another.map(in_bar))
            .children((!self.narrow(window)).then(|| in_bar(self.widen(cx))))
            .child(in_bar(self.toggle(window, cx)))
    }

    fn tab(
        &self,
        Head { tab, name, icon, count }: Head,
        names: Named,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (here, theme) = (self.tab == tab, cx.theme());
        let quiet = theme.muted_foreground;
        let says =
            SharedString::from(if count > 0 { format!("{name}, {}", words::number(count)) } else { name.into() });
        let shown = names == Named::All || names == Named::Open && here;
        let words = h_flex()
            .gap(GAP)
            .text_size(theme::BODY)
            .child(Icon::new(icon).with_size(theme::SMALL_ICON).text_color(if here { theme.foreground } else { quiet }))
            .when(shown, |d| d.child(div().when(!here, |d| d.text_color(quiet)).child(name)))
            .when(shown && count > 0, |d| {
                d.child(div().text_color(quiet).font_features(theme::numbers()).child(words::number(count)))
            });
        let button = Button::new(name)
            .ghost()
            .h(theme::TAB)
            .px(SIDE)
            .rounded(theme::RADIUS)
            .role(Role::Tab)
            .aria_selected(here)
            .accessibility_label(says.clone())
            .when(here, |b| b.bg(theme.sidebar_accent))
            .when(!shown, |b| b.tooltip(says))
            .child(words)
            .on_click(cx.listener(move |this, _, window, cx| this.open_tab(tab, window, cx)));
        div().flex_none().child(button)
    }

    pub(super) fn open_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == tab {
            // A second click leaves the commit or the agent that is open.
            match tab {
                Tab::Commits => self.commits.update(cx, |commits, cx| commits.close(window, cx)),
                Tab::Files => self.files.update(cx, |files, cx| files.browse(window, cx)),
                Tab::Agents => self.agents.update(cx, |agents, cx| agents.close(window, cx)),
                Tab::Changes | Tab::Terminal | Tab::Context => {}
            }
        }
        if std::mem::replace(&mut self.tab, tab) != tab && matches!(tab, Tab::Files | Tab::Context) {
            self.show_changes(window, cx);
        }
        if tab == Tab::Terminal {
            self.open_terminal(cx);
        }
        // The arrow keys work in a list at once.
        match tab {
            Tab::Commits => self.commits.focus_handle(cx).focus(window, cx),
            Tab::Files => self.files.focus_handle(cx).focus(window, cx),
            Tab::Agents => self.agents.focus_handle(cx).focus(window, cx),
            Tab::Terminal => {
                self.terminals.iter().for_each(|(terminals, _)| terminals.focus_handle(cx).focus(window, cx))
            }
            Tab::Changes | Tab::Context => {}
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
}
