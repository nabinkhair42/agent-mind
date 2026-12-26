//! How the list above the box looks.

use super::chips::icon;
use super::{Add, Chooser, Line, Open, Row};
use crate::theme;
use crate::ui::command::Says;
use crate::ui::composer::tipped;
use crate::ui::{command, panel};
use agentmind_desktop::mention::Asks;
use agentmind_desktop::{mention, words};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, ElementExt as _, Icon, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::ops::Range;

impl Chooser {
    fn line(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let bar = |width: f32| {
            div().h(theme::SECRET_HEIGHT).w(relative(width)).rounded(theme::SMALL_RADIUS).bg(theme.sidebar_accent)
        };
        match self.lines.get(at) {
            None => div().into_any_element(),
            Some(Line::Heading(words)) => {
                h_flex().h(theme::PALETTE_ROW).items_end().child(command::heading(words.clone(), cx)).into_any_element()
            }
            Some(Line::Note(words, error)) => {
                let color = if *error { theme::danger(theme) } else { quiet };
                let note = h_flex().h(theme::PALETTE_ROW).px(theme::CLOSE).text_size(theme::READING).text_color(color);
                note.child(div().min_w_0().truncate().child(words.clone())).into_any_element()
            }
            Some(Line::Soon(ix)) => {
                let row = h_flex().h(theme::PALETTE_ROW).px(theme::CLOSE).gap(theme::PALETTE_ICON_GAP);
                row.child(div().flex_none().size(theme::ICON).rounded(theme::SMALL_RADIUS).bg(theme.sidebar_accent))
                    .child(bar([0.45, 0.3, 0.38][ix % 3]))
                    .into_any_element()
            }
            Some(Line::Row(ix)) => self.row(*ix, cx),
            Some(Line::Said(ix)) => {
                let Some(Row::Session(session, Some(hit))) = self.rows.get(*ix) else {
                    return div().into_any_element();
                };
                let from = command::from(hit, session).to_string();
                let line = command::row(
                    ("said", *ix),
                    *ix == self.selected,
                    command::icon(Icon::empty(), cx).into_any_element(),
                    command::found(&hit.text, cx),
                    Some((from.into_any_element(), String::new())),
                    cx,
                );
                // The session above says it all to a screen reader.
                self.choosable(line.text_color(quiet).rounded_t(px(0.)), *ix, cx).into_any_element()
            }
        }
    }

    /// There is one lit row for the pointer and the arrow keys together.
    fn choosable(&self, row: Stateful<Div>, ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        row.on_mouse_move(cx.listener(move |this, _, _, cx| {
            if this.selected != ix {
                this.selected = ix;
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.selected = ix;
            this.take(window, cx);
        }))
    }

    fn row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let quiet = cx.theme().muted_foreground;
        let Some(row) = self.rows.get(ix) else { return div().into_any_element() };
        let words = if let Some(Open::Fitting(_, _, words)) = &self.open { words.as_str() } else { "" };
        let plain = |words: String| words.into_any_element();
        let Says { icon, name, beside, label } = match row {
            Row::Add(what, why) => {
                let (icon, key) = match what {
                    Add::Picture => (Lucide::Paperclip, ""),
                    Add::File => (Lucide::File, "@"),
                    Add::Session => (Lucide::MessageSquare, "#"),
                    Add::Command => (Lucide::SquareSlash, "/"),
                };
                let beside = why.clone().unwrap_or(key.into());
                Says {
                    icon: Icon::new(icon),
                    name: command::name(what.name(), Vec::new(), cx),
                    label: [what.name(), &beside].join(", ").trim_end_matches(", ").to_string(),
                    beside: Some((beside.into_any_element(), String::new())),
                }
            }
            Row::Session(session, _) => {
                let (place, ago) = command::about(session, &self.shared.kept());
                let label = [&session.title, words::agent(session.agent).unwrap_or_default(), &place, &ago].join(", ");
                Says {
                    icon: command::agent(session, cx),
                    name: command::name(&session.title, mention::marks(&session.title, words), cx),
                    beside: Some((plain(place), ago)),
                    label,
                }
            }
            Row::File(file) => {
                let ((name, folder), words) = (file.parts(), words.trim_end_matches('/'));
                // What fits in the name is marked there, and else in the folder.
                let marks = mention::marks(name, words.rsplit('/').next().unwrap_or_default());
                let place = if marks.is_empty() || words.contains('/') {
                    mention::marks(folder, words.rsplit_once('/').map_or(words, |(folder, _)| folder))
                } else {
                    Vec::new()
                };
                let beside = (!folder.is_empty()).then(|| (command::name(folder, place, cx), String::new()));
                Says { icon: icon(&file.path), name: command::name(name, marks, cx), beside, label: file.path.clone() }
            }
            Row::Command(command) => {
                let (name, about) =
                    (format!("/{}", command.name), command.about.split_whitespace().collect::<Vec<_>>().join(" "));
                let marks = mention::marks(&name, words);
                Says {
                    icon: Icon::new(Lucide::SquareSlash),
                    name: command::name(&name, marks, cx),
                    label: format!("{name}, {about}"),
                    beside: Some((plain(about), String::new())),
                }
            }
        };
        let off = row.off();
        let icon = command::icon(icon, cx).when(off, |icon| icon.text_color(quiet.opacity(0.5)));
        let line = command::row(("choice", ix), ix == self.selected && !off, icon.into_any_element(), name, beside, cx)
            .role(Role::ListBoxOption)
            .aria_label(label)
            .when(off, |d| d.text_color(quiet.opacity(0.7)))
            .when(matches!(row, Row::Session(_, Some(_))), |d| d.rounded_b(px(0.)));
        if off { line.into_any_element() } else { self.choosable(line, ix, cx).into_any_element() }
    }
}

impl Render for Chooser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.shown() {
            return div().into_any_element();
        }
        let theme = cx.theme();
        let menu = self.open == Some(Open::Menu);
        let label = match &self.open {
            Some(Open::Menu) | None => "Add to the text",
            Some(Open::Fitting(Asks::File, ..)) => "Files and folders",
            Some(Open::Fitting(Asks::Session, ..)) => "Sessions",
            Some(Open::Fitting(Asks::Command, ..)) => "Commands",
        };
        // The cursor stays in the text, so the lit row is said here.
        let said = match (self.rows.get(self.selected), self.lines.first()) {
            (Some(Row::File(file)), _) => file.path.clone(),
            (Some(Row::Command(command)), _) => format!("/{}, {}", command.name, command.about),
            (Some(Row::Session(session, _)), _) => {
                format!("Session {}, {}", session.title, words::project(&session.project))
            }
            (Some(Row::Add(what, _)), _) => what.name().into(),
            (None, Some(Line::Note(words, _))) => words.to_string(),
            (None, _) => String::new(),
        };
        // As many whole lines as there is room for between the box and the edge, and the keys only when some are left.
        let around = theme::TIGHT * 4. + px(4.);
        let above = self.around.top() - theme::HEADER - theme::CLOSE * 2. - around;
        // A message that is edited can stand at the top of the page. Then the list opens below it.
        let below = window.viewport_size().height - self.around.bottom() - theme::CLOSE * 2. - around;
        let under = above < theme::PALETTE_ROW * 4. && below > above;
        let room = if under { below } else { above };
        let rows = !matches!(self.lines[..], [Line::Note(..)]);
        let keys = !menu && rows && room > theme::PALETTE_KEYS + theme::TIGHT + theme::PALETTE_ROW * 3.;
        let room = if keys { room - theme::PALETTE_KEYS - theme::TIGHT } else { room };
        let high = ((room / theme::PALETTE_ROW) as usize).clamp(1, theme::CHOICES).min(self.lines.len());
        let list = uniform_list(
            "choices",
            self.lines.len(),
            cx.processor(|this, range: Range<usize>, _, cx| range.map(|at| this.line(at, cx)).collect()),
        )
        .w_full()
        .h(theme::PALETTE_ROW * high as f32)
        .track_scroll(&self.scroll);
        let goes_on = (self.searching && !self.rows.is_empty()).then_some("Searching…");
        let floating = v_flex()
            .id("chooser")
            .occlude()
            .w_full()
            .absolute()
            .left_0()
            .map(|d| if under { d.top(relative(1.)).mt(theme::CLOSE) } else { d.bottom(relative(1.)).mb(theme::CLOSE) })
            .p(theme::TIGHT)
            .gap(theme::TIGHT)
            .rounded(theme::TRAY_RADIUS)
            .bg(theme.muted)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.foreground.opacity(0.1))
            .shadow_lg()
            .when(menu, |d| d.max_w(theme::ADD_MENU))
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if !this.around.contains(&event.position) {
                    this.close(cx);
                }
            }))
            .child(
                panel::card(cx)
                    .p(theme::TIGHT)
                    .child(div().id("list").role(Role::ListBox).aria_label(label).w_full().child(list)),
            )
            .children(keys.then(|| command::keys(goes_on, cx)))
            .child(LiveRegion::new("chosen", said).absolute().size_0().overflow_hidden());
        deferred(floating).into_any_element()
    }
}

/// Puts the list above a box and gives it the keys first while it is open.
pub fn with_list(chooser: &Entity<Chooser>, field: Div) -> Div {
    fn on<A: Action>(
        body: Div,
        chooser: &Entity<Chooser>,
        does: impl Fn(&mut Chooser, &A, &mut Window, &mut Context<Chooser>) -> bool + 'static,
    ) -> Div {
        let chooser = chooser.clone();
        body.capture_action(move |action: &A, window, cx| {
            if chooser.update(cx, |chooser, cx| does(chooser, action, window, cx)) {
                cx.stop_propagation();
            }
        })
    }
    let body = on(div().relative().w_full(), chooser, |c, _: &MoveUp, _, cx| c.move_by(-1, cx));
    let body = on(body, chooser, |c, _: &MoveDown, _, cx| c.move_by(1, cx));
    let body = on(body, chooser, |c, _: &IndentInline, window, cx| c.take(window, cx));
    // With another key held, Enter makes a new line or sends, as always.
    let body = on(body, chooser, |c, enter: &Enter, window, cx| !enter.shift && !enter.secondary && c.take(window, cx));
    let body = on(body, chooser, |c, _: &Escape, _, cx| c.escape(cx));
    let place = chooser.clone();
    body.child(field.on_prepaint(move |bounds, _, cx| {
        place.update(cx, |chooser, _| chooser.around = bounds);
    }))
    .child(chooser.clone())
}

const ADDS: &str = "Add pictures, files and more";

/// The button at the start of the line below the text.
pub fn add_button(chooser: &Entity<Chooser>, enabled: bool, cx: &App) -> AnyElement {
    let (open, chooser) = (chooser.read(cx).open == Some(Open::Menu), chooser.clone());
    let quiet = cx.theme().muted_foreground;
    let button = Button::new("add")
        .ghost()
        .size(theme::SEND)
        .p_0()
        .rounded(theme::SEND / 2.)
        .icon(Icon::new(IconName::Plus).with_size(theme::ICON).text_color(if enabled {
            quiet
        } else {
            quiet.opacity(0.4)
        }))
        .when(open, |b| b.bg(theme::idle(cx.theme())))
        .accessibility_label(ADDS)
        .disabled(!enabled)
        .on_click(move |_, window, cx| {
            chooser.update(cx, |chooser, cx| {
                if open {
                    chooser.close(cx);
                } else {
                    chooser.open = Some(Open::Menu);
                    chooser.read(Asks::Command, cx);
                    chooser.fill(cx);
                }
                chooser.text.clone().update(cx, |text, cx| text.focus(window, cx));
            });
        });
    if open { button.into_any_element() } else { tipped(ADDS, button).into_any_element() }
}
