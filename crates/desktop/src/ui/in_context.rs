//! What stands in the context window of a session, by kind, and how it grew. It opens with the ring in the prompt box.

use super::{PAGE, PageDown, PageUp, Shared, parts, scroll, settings};
use crate::changes_view::note;
use crate::theme;
use agentmind_desktop::app::{Bar, Breakdown, Part, Reply, Window as Size};
use agentmind_desktop::graph::Session;
use agentmind_desktop::{chart, words};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Toggle, ToggleGroup};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::{Duration, Instant};

/// A long transcript takes a moment to read, and most of the time nobody is doing that.
const REST: u32 = 20;
const LEAST_REST: Duration = Duration::from_secs(1);

/// So many parts have a name on the card of the ring.
const NAMED: usize = 3;

const ABOUT: &str = "The total is what the agent wrote down. The parts are worked out from the length of each text.";

/// What the bars show.
#[derive(Clone, Copy, PartialEq)]
enum Shows {
    Added,
    Total,
    Cache,
}

const SHOWS: [(Shows, &str); 3] = [(Shows::Added, "Added"), (Shows::Total, "Total"), (Shows::Cache, "Cache")];

pub struct InContext {
    shared: Shared,
    session: String,
    /// Nothing until it was read.
    found: Option<Reply<Option<Breakdown>>>,
    shows: Shows,
    width: Pixels,
    scroll: ScrollHandle,
    /// The session did more while it was read.
    again: bool,
    reading: Option<Task<()>>,
}

impl InContext {
    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
            session: String::new(),
            found: None,
            shows: Shows::Added,
            width: px(0.),
            scroll: ScrollHandle::new(),
            again: false,
            reading: None,
        }
    }

    /// Reads it, or once more after it was read.
    pub fn show(&mut self, session: &Session, cx: &mut Context<Self>) {
        if self.session != session.id {
            self.session = session.id.clone();
            self.found = None;
            self.reading = None;
            cx.notify();
        }
        self.again = true;
        if self.reading.is_some() {
            return;
        }
        let (backend, id) = (self.shared.backend.clone(), session.id.clone());
        self.reading = Some(cx.spawn(async move |this, cx| {
            while this.update(cx, |this, _| std::mem::take(&mut this.again)).unwrap_or_default() {
                let backend = backend.clone();
                let id = id.clone();
                let begun = Instant::now();
                let found = cx.background_spawn(async move { backend.context(&id) }).await;
                let _ = this.update(cx, |this, cx| {
                    // What is there already stays when it cannot be read now.
                    if found.is_ok() || !matches!(this.found, Some(Ok(_))) {
                        this.found = Some(found);
                        cx.notify();
                    }
                });
                cx.background_executor().timer((begun.elapsed() * REST).max(LEAST_REST)).await;
            }
            let _ = this.update(cx, |this, _| this.reading = None);
        }));
    }

    /// How full it is, and the whole window as one line.
    fn top(&self, found: &Breakdown, cx: &App) -> Div {
        let (theme, used) = (cx.theme(), found.used());
        let full = words::full(&Size { used, size: found.size });
        let color = full.map_or(theme.link, |full| theme::fullness(full, theme));
        let ring =
            full.map(|full| ProgressCircle::new("full").with_size(theme::SMALL_ICON).color(color).value(full as f32));
        let first = full.map_or_else(|| format!("{} tokens", words::tokens(used)), |full| format!("{full}%"));
        let of = found.size.map(|size| format!("{} of {}", words::tokens(used), words::tokens(size)));
        let cached = found.bars.last().map(|bar| format!("{}% from the cache", bar.cached));
        let rest = of.into_iter().chain(cached).collect::<Vec<_>>().join(" · ");
        let head = h_flex()
            .gap(theme::CLOSE)
            .children(ring)
            .child(div().text_size(theme::READING).font_weight(FontWeight::MEDIUM).child(first));
        let head = head.child(div().min_w_0().truncate().text_color(theme.muted_foreground).child(rest));
        v_flex().gap(theme::NEAR).child(head).child(line(found, cx))
    }

    /// The same line and the largest parts, for the card of the ring. None when nobody knows them.
    pub fn largest(&self, cx: &App) -> Option<Div> {
        let (quiet, row) = (cx.theme().muted_foreground, || h_flex().h(theme::CODE_LINE).gap(theme::CLOSE));
        let card = v_flex().gap(theme::CLOSE);
        let found = match &self.found {
            Some(Ok(Some(found))) => found,
            // As high as what comes.
            None if self.reading.is_some() => {
                let rows = [0.5, 0.35, 0.4].map(|width| row().child(parts::bar(relative(width), cx)));
                return Some(
                    card.child(div().h(theme::TIGHT).rounded_full().bg(cx.theme().muted))
                        .child(v_flex().children(rows)),
                );
            }
            _ => return None,
        };
        let mut parts = found.parts.clone();
        parts.sort_by_key(|(_, n)| -n);
        let rows = parts.into_iter().take(NAMED).map(|(part, n)| {
            let dot = div().flex_none().size(theme::DOT).rounded(px(2.)).bg(theme::part(part, cx.theme()));
            row()
                .child(dot)
                .child(div().flex_1().min_w_0().truncate().text_color(quiet).child(words::part(part)))
                .child(words::tokens(n))
        });
        Some(card.child(line(found, cx)).child(v_flex().children(rows)))
    }

    /// Each kind as large as its share.
    fn map(&self, found: &Breakdown, cx: &App) -> Div {
        let theme = cx.theme();
        let used = found.used().max(1);
        let width = self.width;
        let columns = chart::columns(&found.parts, |(_, n)| *n).into_iter().map(|column| {
            let all = column.iter().map(|(_, n)| n).sum::<i64>();
            let wide = width * (all as f32 / used as f32);
            let alone = column.len() == 1;
            let tiles = column.into_iter().map(|(part, n)| {
                let color = theme::part(part, theme);
                let icon = Icon::new(sign(part)).with_size(theme::MARK).flex_none().text_color(color);
                let named = wide >= theme::NAMED_TILE;
                let name = h_flex().w_full().min_w_0().gap(theme::ROW_SIDE).child(icon).when(named, |d| {
                    d.child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(words::part(part)))
                });
                let share = div()
                    .text_color(theme.muted_foreground)
                    .font_features(theme::numbers())
                    .child(words::share(n, used));
                let tile = v_flex()
                    .id(words::part(part))
                    .min_h_0()
                    .w_full()
                    .flex_basis(relative(n as f32 / all.max(1) as f32))
                    .flex_shrink_1()
                    .overflow_hidden();
                let tile = tile
                    .rounded(theme::SMALL_RADIUS)
                    .bg(theme::tint(color))
                    .border_1()
                    .border_color(color.opacity(0.25))
                    .text_size(theme::SMALL);
                let tile = if named {
                    tile.px(theme::ROW_SIDE)
                        .py(theme::TIGHT)
                        .when(alone, |d| d.justify_between())
                        .child(name)
                        .child(share)
                } else {
                    tile.items_center().justify_center().when(wide >= theme::ICON, |d| d.child(name.w_auto()))
                };
                let says = said(part, n, used);
                tile.role(Role::Image)
                    .aria_label(says.clone())
                    .tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx))
            });
            v_flex()
                .h_full()
                .min_w(px(4.))
                .flex_basis(relative(all as f32 / used as f32))
                .flex_shrink_1()
                .gap(px(2.))
                .children(tiles)
        });
        div().flex().w_full().h(theme::PARTS_MAP).gap(px(2.)).children(columns)
    }

    fn bars(&self, bars: &[Bar], cx: &mut Context<Self>) -> Div {
        let shows = self.shows;
        let picked = ToggleGroup::new("shows")
            .accessibility_label("The bars show")
            .children(SHOWS.iter().map(|(one, name)| Toggle::new(*name).label(*name).checked(*one == shows)))
            .on_click(cx.listener(|this, picked: &Vec<bool>, _, cx| {
                if let Some(ix) = picked.iter().position(|picked| *picked) {
                    this.shows = SHOWS[ix].0;
                    cx.notify();
                }
            }));
        let theme = cx.theme();
        let value = |bar: &Bar| match shows {
            Shows::Added => bar.added,
            Shows::Total => bar.used,
            Shows::Cache => bar.cached,
        };
        let most = if shows == Shows::Cache { 100 } else { bars.iter().map(value).max().unwrap_or_default().max(1) };
        let drawn = bars.iter().map(|bar| {
            let color = if shows == Shows::Added { theme::part(bar.part, theme) } else { theme.link };
            let says = match shows {
                Shows::Added => format!(
                    "Answer {}: {} added, mostly {}",
                    bar.answer,
                    words::tokens(bar.added),
                    words::part(bar.part).to_lowercase()
                ),
                Shows::Total => format!("Answer {}: {} in all", bar.answer, words::tokens(bar.used)),
                Shows::Cache => format!("Answer {}: {}% read from the cache", bar.answer, bar.cached),
            };
            // The whole height finds the pointer, also above a low bar.
            let bar =
                div().w_full().min_h(px(2.)).h(relative(value(bar) as f32 / most as f32)).rounded_t(px(2.)).bg(color);
            (div().flex().flex_1().h_full().items_end().child(bar), SharedString::from(says))
        });
        let columns = drawn.enumerate().map(|(ix, (column, says))| {
            column
                .id(("answer", ix))
                .max_w(theme::WIDE)
                .hover(|d| d.bg(theme.secondary))
                .tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx))
        });
        let label = bars
            .last()
            .map(|last| format!("How the context grew in {}", words::count(last.answer, "answer")))
            .unwrap_or_default();
        let chart = div()
            .id("grew")
            .role(Role::Image)
            .aria_label(label)
            .flex()
            .items_end()
            .w_full()
            .h(theme::GREW)
            .gap(px(2.))
            .children(columns);
        let foot = |text: String| div().child(text);
        let peak = (shows == Shows::Added).then(|| foot(format!("most at once {}", words::tokens(most))));
        let last = bars.last().map(|bar| foot(format!("Answer {}", words::number(bar.answer))));
        let foot = h_flex()
            .justify_between()
            .text_size(theme::SMALL)
            .text_color(theme.muted_foreground)
            .font_features(theme::numbers())
            .child(foot("Answer 1".into()))
            .children(peak)
            .children(last.filter(|_| bars.len() > 1));
        let surface = v_flex()
            .gap(theme::CLOSE)
            .p(theme::PANEL_SIDE)
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(theme.border)
            .child(chart)
            .child(foot);
        v_flex()
            .gap(theme::CLOSE)
            .child(h_flex().justify_between().child(title("Over time", cx)).child(settings::choice(picked, cx)))
            .child(surface)
    }

    fn rows(&self, name: &'static str, all: &[Part], found: &Breakdown, cx: &App) -> Option<Div> {
        let (theme, used) = (cx.theme(), found.used().max(1));
        let mut parts: Vec<_> = found.parts.iter().filter(|(part, _)| all.contains(part)).copied().collect();
        parts.sort_by_key(|(_, n)| -n);
        let sum = parts.iter().map(|(_, n)| n).sum::<i64>();
        let numbers =
            |n: String| div().flex_none().w(theme::NUMBER).text_right().font_features(theme::numbers()).child(n);
        let quiet = theme.muted_foreground;
        let rows = parts.iter().enumerate().map(|(ix, (part, n))| {
            let color = theme::part(*part, theme);
            let track = div().flex_none().w(relative(0.2)).h(px(3.)).rounded_full().bg(theme.muted);
            let track =
                track.child(div().h_full().min_w(px(3.)).rounded_full().bg(color).w(relative(*n as f32 / used as f32)));
            h_flex()
                .id(words::part(*part))
                .role(Role::ListItem)
                .aria_label(said(*part, *n, used))
                .h(theme::AGENT_ROW)
                .px(theme::PANEL_SIDE)
                .gap(theme::CLOSE)
                .when(ix > 0, |d| d.border_t_1().border_color(theme.border))
                .child(Icon::new(sign(*part)).with_size(theme::SMALL_ICON).flex_none().text_color(quiet))
                .child(div().flex_1().min_w_0().truncate().child(words::part(*part)))
                .child(track)
                .child(numbers(words::tokens(*n)))
                .child(numbers(words::share(*n, used)).text_color(quiet))
        });
        let head = h_flex()
            .justify_between()
            .child(title(name, cx))
            .child(div().text_color(quiet).font_features(theme::numbers()).child(words::tokens(sum)));
        let list = v_flex()
            .id(name)
            .role(Role::List)
            .aria_label(name)
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(theme.border)
            .children(rows);
        (!parts.is_empty()).then(|| v_flex().gap(theme::CLOSE).child(head).child(list))
    }
}

/// The whole window, with a piece for each part.
fn line(found: &Breakdown, cx: &App) -> Div {
    let whole = found.size.unwrap_or_default().max(found.used()).max(1);
    let pieces = found.parts.iter().map(|(part, n)| {
        div()
            .h_full()
            .flex_basis(relative(*n as f32 / whole as f32))
            .flex_shrink_1()
            .min_w(px(2.))
            .rounded(px(1.))
            .bg(theme::part(*part, cx.theme()))
    });
    h_flex().w_full().h(theme::TIGHT).gap(px(2.)).rounded_full().overflow_hidden().bg(cx.theme().muted).children(pieces)
}

fn title(name: &'static str, cx: &App) -> impl IntoElement + use<> {
    div()
        .id(SharedString::from(format!("{name}, title")))
        .role(Role::Heading)
        .text_color(cx.theme().muted_foreground)
        .child(name)
}

/// "Files: 69k tokens, 54.0%".
fn said(part: Part, n: i64, used: i64) -> SharedString {
    format!("{}: {} tokens, {}", words::part(part), words::tokens(n), words::share(n, used)).into()
}

fn sign(part: Part) -> Icon {
    use assets::IconName as More;
    match part {
        Part::Files => Icon::new(More::File),
        Part::Rules => Icon::new(More::ScrollText),
        Part::Tools => Icon::new(More::Wrench),
        Part::Thinking => Icon::new(More::Brain),
        Part::Skills => Icon::new(More::BookOpen),
        Part::Shell => Icon::new(IconName::SquareTerminal),
        Part::Messages => Icon::new(More::MessageSquare),
        Part::Notices => Icon::new(IconName::Info),
        Part::System => Icon::new(More::Cpu),
    }
}

impl Render for InContext {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let found = match &self.found {
            None => {
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(parts::spinner(theme::ICON, cx.theme().muted_foreground))
                    .into_any_element();
            }
            Some(Err(why)) => return note(Some("The context cannot be read"), why.clone(), cx).into_any_element(),
            Some(Ok(None)) => {
                return note(None, "The agent wrote down no tokens for this session, or its transcript is gone.", cx)
                    .into_any_element();
            }
            Some(Ok(Some(found))) => found.clone(),
        };
        let (view, width) = (cx.entity(), self.width);
        let map = div().w_full().child(self.map(&found, cx)).on_prepaint(move |bounds, window, _| {
            if bounds.size.width != width {
                window.on_next_frame(move |_, cx| {
                    view.update(cx, |this, cx| {
                        this.width = bounds.size.width;
                        cx.notify();
                    })
                });
            }
        });
        let bars = self.bars(&found.bars, cx);
        let setup = [Part::System, Part::Skills, Part::Rules];
        let session: Vec<_> = Part::ALL.into_iter().filter(|part| !setup.contains(part)).collect();
        let page = div().id("in-context").size_full().overflow_y_scroll().track_scroll(&self.scroll).child(
            v_flex()
                .p(theme::APART)
                .gap(theme::PAGE)
                .text_size(theme::BODY)
                .child(self.top(&found, cx))
                .child(v_flex().gap(theme::CLOSE).child(title("What it holds", cx)).child(map))
                .child(bars)
                .children(self.rows("Session", &session, &found, cx))
                .children(self.rows("Setup and rules", &setup, &found, cx))
                .child(div().text_size(theme::SMALL).text_color(cx.theme().muted_foreground).child(ABOUT)),
        );
        let fades = parts::fades(&self.scroll, cx.theme().title_bar, px(0.));
        div()
            .relative()
            .size_full()
            .on_action(cx.listener(|this, _: &PageUp, _, cx| {
                scroll(&this.scroll, -PAGE);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| {
                scroll(&this.scroll, PAGE);
                cx.notify();
            }))
            .child(page)
            .child(fades)
            .into_any_element()
    }
}
