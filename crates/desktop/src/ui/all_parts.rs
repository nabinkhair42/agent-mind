//! One page with the shared parts of the window, each once, so that what does not fit together shows at a glance. A tool
//! for us: it is built only with the feature `driver`, which no published app has, and opened by the variable
//! `AGENTMIND_ALL_PARTS` (see `main.rs`). The theme is global, so one window draws one look, and a switch on the page
//! changes it.

use super::command;
use super::popup::{self, Item, Opens, Row};
use super::settings::{card, line, row};
use super::{icons, panel, parts};
use crate::theme;
use agentmind_desktop::app::Tokens;
use agentmind_desktop::layout::Look;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::TitleBar;
use gpui_kit::component::button::{Toggle, ToggleGroup};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use parts::Tone;

pub struct AllParts {
    field: Entity<InputState>,
    choice: usize,
    scroll: ScrollHandle,
}

impl AllParts {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("Search").default_value("cart"));
        Self { field, choice: 0, scroll: ScrollHandle::new() }
    }
}

/// `name` is what the part is called in the code.
fn one(name: &'static str, part: impl IntoElement, cx: &App) -> Div {
    let name =
        div().text_size(theme::SMALL).text_color(cx.theme().muted_foreground).font_family("Paper Mono").child(name);
    v_flex().gap(theme::CLOSE).child(name).child(part)
}

fn section(title: &'static str, parts: impl IntoIterator<Item = Div>, cx: &App) -> Div {
    let title = div().id(title).role(Role::Heading).px(theme::CLOSE).font_weight(FontWeight::MEDIUM).child(title);
    let surface = panel::surface(cx).p(theme::NEAR).gap(theme::WIDE).children(parts);
    panel::tray(cx).w(px(620.)).flex_none().gap(theme::TIGHT).child(title).child(surface)
}

fn wrap() -> Div {
    h_flex().flex_wrap().items_center().gap(theme::CLOSE)
}

impl Render for AllParts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let dark = cx.theme().is_dark();
        let switch = ToggleGroup::new("look")
            .children([
                Toggle::new("Light").label("Light").checked(!dark),
                Toggle::new("Dark").label("Dark").checked(dark),
            ])
            .on_click(move |chosen, window, cx| {
                let look = if chosen.get(1) == Some(&true) { Look::Dark } else { Look::Light };
                theme::show(look, Some(window), cx);
            })
            .single();
        let header = h_flex()
            .flex_none()
            .h(theme::HEADER)
            .px(theme::NEAR)
            .gap(theme::NEAR)
            .justify_between()
            .child(div().font_weight(FontWeight::MEDIUM).child("All parts"))
            .child(switch);

        let buttons = section(
            "Buttons",
            [
                one(
                    "parts::main, normal, quiet, danger",
                    wrap()
                        .child(parts::main("b1", "Main"))
                        .child(parts::normal("b2", "Normal"))
                        .child(parts::quiet("b3", "Quiet"))
                        .child(parts::danger("b4", "Delete session", cx)),
                    cx,
                ),
                one(
                    "parts::small, icon, takes_away, starts, disabled",
                    wrap()
                        .child(parts::small(parts::normal("s1", "Small")))
                        .child(parts::icon("i1", Lucide::Plus, "Add"))
                        .child(parts::takes_away(parts::icon("i2", IconName::Delete, "Delete"), cx))
                        .child(parts::starts(parts::normal("st1", "Starts"), Lucide::Play, false))
                        .child(parts::starts(parts::normal("st2", "Running"), Lucide::Play, true))
                        .child(parts::normal("d1", "Off").disabled(true))
                        .child(parts::main("d2", "Main off").disabled(true)),
                    cx,
                ),
            ],
            cx,
        );

        let controls = section(
            "Controls",
            [
                one(
                    "Switch",
                    wrap().child(Switch::new("sw1").checked(true)).child(Switch::new("sw2").checked(false)),
                    cx,
                ),
                one(
                    "settings::choice",
                    super::settings::choice(
                        ToggleGroup::new("seg")
                            .children(
                                ["System", "Light", "Dark"]
                                    .iter()
                                    .enumerate()
                                    .map(|(at, name)| Toggle::new(*name).label(*name).checked(at == self.choice)),
                            )
                            .on_click({
                                let this = this.clone();
                                move |chosen, _, cx| {
                                    let at = chosen.iter().position(|on| *on).unwrap_or(0);
                                    this.update(cx, |this, cx| {
                                        this.choice = at;
                                        cx.notify();
                                    });
                                }
                            }),
                        cx,
                    ),
                    cx,
                ),
                one("Input", Input::new(&self.field).small().w(theme::FIELD).aria_label("Search"), cx),
            ],
            cx,
        );

        let rows = section(
            "Settings",
            [one(
                "settings::card, row, line",
                card(
                    "Window",
                    None,
                    [
                        row(
                            "r1",
                            "With a line below",
                            Ok("A quiet line that says more.".into()),
                            Switch::new("r1s").checked(true),
                            cx,
                        )
                        .into_any_element(),
                        line("Without a line", div(), Switch::new("r2s")).into_any_element(),
                        row("r3", "With a problem", Err("It failed.".into()), parts::normal("r3b", "Try again"), cx)
                            .into_any_element(),
                    ],
                    Some("What stands on the tray below."),
                    cx,
                ),
                cx,
            )],
            cx,
        );

        let boxes = section(
            "Card, note, empty, heading",
            [
                one("panel::card", panel::card(cx).p(theme::NEAR).child("A card"), cx),
                one(
                    "changes_view::note",
                    div().h(px(120.)).child(crate::changes_view::note(
                        Some("No changes"),
                        "Nothing differs from main.",
                        cx,
                    )),
                    cx,
                ),
                one(
                    "changes_view::strip",
                    crate::changes_view::strip(IconName::Info, "A line below a list.".into(), cx),
                    cx,
                ),
                one("command::heading", command::heading("Sessions", cx), cx),
                one("parts::foot", parts::foot("Showing 20 of 300", cx), cx),
            ],
            cx,
        );

        let tokens = Tokens { fresh: 1200, cached: 800, ..Tokens::default() };
        let marks = section(
            "Marks and numbers",
            [
                one(
                    "parts::sign (every Tone)",
                    wrap().children(
                        [Tone::You, Tone::Busy, Tone::Good, Tone::Bad, Tone::Calm].map(|tone| parts::sign(tone, cx)),
                    ),
                    cx,
                ),
                one(
                    "parts::badge",
                    wrap().children(
                        [
                            (Tone::You, "Needs you"),
                            (Tone::Busy, "Working"),
                            (Tone::Good, "Done"),
                            (Tone::Bad, "Failed"),
                            (Tone::Calm, "Idle"),
                        ]
                        .map(|(tone, word)| parts::badge(tone, word, cx)),
                    ),
                    cx,
                ),
                one("icons::works", icons::works(theme::ICON, cx.theme().muted_foreground), cx),
                one(
                    "parts::short, money, panel::size",
                    wrap()
                        .child(parts::short("n1", 12_400))
                        .child(parts::money("n2", 1_250_000))
                        .child(panel::size(6, 214, 18, cx)),
                    cx,
                ),
                one("parts::tokens", parts::tokens("Tokens", &tokens, cx), cx),
                one("ProgressCircle", ProgressCircle::new("pc").with_size(theme::SMALL_ICON).value(60.), cx),
                one(
                    "parts::bar",
                    v_flex()
                        .gap(theme::CLOSE)
                        .child(parts::bar(relative(0.5), cx))
                        .child(parts::bar(relative(0.3), cx)),
                    cx,
                ),
            ],
            cx,
        );

        let open = |id: &'static str, label: &'static str| parts::normal(id, label);
        let popups = section(
            "Menu, popup, tooltip, dialog, toast",
            [
                one(
                    "popup::Opens with a submenu",
                    wrap().child(Opens::new(
                        "menu",
                        "Menu",
                        &this,
                        |_, _| {
                            let inner = vec![
                                Row::Item(Item::new("VS Code", Lucide::Code, |_, _| {})),
                                Row::Item(Item::new("Terminal", Lucide::Terminal, |_, _| {})),
                            ];
                            vec![
                                Row::Item(Item::new("Rename", Lucide::Pencil, |_, _| {})),
                                Row::Item(Item {
                                    note: Some("A second quiet line".into()),
                                    ..Item::new("Copy path", Lucide::Copy, |_, _| {})
                                }),
                                Row::Item(Item {
                                    beside: inner,
                                    ..Item::new("Open in", Lucide::ExternalLink, |_, _| {})
                                }),
                                Row::Item(Item {
                                    off: true,
                                    note: Some("Not possible now".into()),
                                    ..Item::new("Off", Lucide::Ban, |_, _| {})
                                }),
                                Row::Rule,
                                Row::Item(Item { loses: true, ..Item::new("Delete", Lucide::Trash, |_, _| {}) }),
                            ]
                        },
                        open("menu-button", "Open menu"),
                    )),
                    cx,
                ),
                one(
                    "parts::keyed (tooltip with keys)",
                    parts::keyed(parts::icon("tip", Lucide::Search, "Search"), "Search", &crate::ui::Back, cx),
                    cx,
                ),
                one(
                    "parts::asking, asking_to_lose, Content",
                    wrap()
                        .child(open("q1", "Question").on_click(|_, window, cx| {
                            parts::asking("Stop this session?", "It keeps what it has done.", "Stop session").open(
                                window,
                                cx,
                                |_, _| Task::ready(Ok(())),
                            )
                        }))
                        .child(open("q2", "Question to lose").on_click(|_, window, cx| {
                            parts::asking_to_lose("Delete this session?", "It is gone for good.", "Delete session")
                                .open(window, cx, |_, _| Task::ready(Ok(())))
                        })),
                    cx,
                ),
                one(
                    "parts::Toast (each Tone)",
                    wrap().children(
                        [
                            (Tone::Good, "Done"),
                            (Tone::Bad, "Failed"),
                            (Tone::Calm, "Hint"),
                            (Tone::You, "New"),
                            (Tone::Busy, "Working"),
                        ]
                        .map(|(tone, word)| {
                            open(word, word).on_click(move |_, window, cx| {
                                let toast = parts::Toast::new(word, tone, word).about("One line about it.");
                                let toast = if tone == Tone::Calm { toast.act("Undo", |_, _| {}) } else { toast };
                                toast.show(window, cx)
                            })
                        }),
                    ),
                    cx,
                ),
            ],
            cx,
        );

        let files = section(
            "Rows",
            [one(
                "command::row, icon_of, name",
                v_flex().children([false, true].map(|lit| {
                    command::row(
                        ("file", usize::from(lit)),
                        lit,
                        command::icon(command::icon_of("src/cart.ts"), cx).into_any_element(),
                        command::name("cart.ts", std::iter::once(0..4).collect(), cx),
                        Some((command::name("src/checkout", Vec::new(), cx), "2 h".into())),
                        cx,
                    )
                })),
                cx,
            )],
            cx,
        );
        let note = div()
            .text_size(theme::SMALL)
            .text_color(cx.theme().muted_foreground)
            .child("Not here, because they are drawn by a view with a live session: a row of the sidebar, a tab, a message, a table, a code block, a diff line, the prompt box. There is no select, hover card or progress bar in the code.");

        let body = h_flex()
            .flex_wrap()
            .items_start()
            .gap(theme::NEAR)
            .p(theme::NEAR)
            .child(buttons)
            .child(controls)
            .child(rows)
            .child(boxes)
            .child(marks)
            .child(popups)
            .child(files)
            .child(note);
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(theme::BODY)
            .child(TitleBar::new())
            .child(header)
            .child(div().id("all-parts").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scroll).child(body))
            .child(popup::place(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn the_page_draws_in_both_looks(cx: &mut TestAppContext) {
        cx.update(|cx| {
            theme::apply(cx);
            gpui_kit::init(cx);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let page = cx.new(|cx| AllParts::new(window, cx));
            gpui_kit::component::Root::new(page, window, cx)
        });
        for look in [Look::Light, Look::Dark] {
            cx.update(|window, cx| {
                theme::show(look, Some(window), cx);
                window.refresh();
            });
            cx.run_until_parked();
            assert_eq!(cx.update(|_, cx| cx.theme().is_dark()), look == Look::Dark);
        }
    }
}
