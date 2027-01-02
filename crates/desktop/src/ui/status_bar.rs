//! A thin row below everything (issue 131). All of it has a place elsewhere, and a click goes there.

use super::icons;
use super::menu::ShowUpdates;
use super::parts::{self, Tone};
use super::settings::Page;
use super::sidebar::Go;
use crate::theme;
use agentmind_desktop::status::{self, Facts, LOW, Part};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, tooltip::Tooltip};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Default)]
pub struct StatusBar {
    facts: Facts,
}

impl EventEmitter<Go> for StatusBar {}

impl StatusBar {
    pub fn says(&self) -> bool {
        self.facts.says()
    }

    /// Draws it again only when something in it changed.
    pub fn take(&mut self, facts: Facts, cx: &mut Context<Self>) {
        if self.facts != facts {
            self.facts = facts;
            cx.notify();
        }
    }

    fn go(&self, part: Part) -> Option<Go> {
        Some(match part {
            Part::Update => return None,
            Part::Need => match &*self.facts.need {
                [(id, _)] => Go::Session(id.clone()),
                _ => Go::Board,
            },
            Part::Left(_) => Go::Settings(Page::Usage),
            Part::Working => Go::Board,
            Part::Devices => Go::Settings(Page::Computers),
            Part::Awake => Go::Settings(Page::General),
        })
    }

    fn sign(&self, part: Part, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let (quiet, lucide) = (theme::label(theme), |name| Icon::new(name).with_size(theme::SMALL_ICON));
        match part {
            Part::Update => lucide(assets::IconName::CircleArrowDown).text_color(theme.link).into_any_element(),
            Part::Need => parts::sign(Tone::You, cx),
            Part::Left(ix) => {
                let left = &self.facts.left[ix];
                let color = if left.left < LOW { theme::low(theme) } else { quiet };
                icons::agent(Some(left.agent)).with_size(theme::MARK).text_color(color).into_any_element()
            }
            Part::Working => icons::works(theme::SMALL_ICON, quiet).into_any_element(),
            Part::Devices => icons::computer(false).with_size(theme::SMALL_ICON).text_color(quiet).into_any_element(),
            Part::Awake => lucide(assets::IconName::Coffee).text_color(quiet).into_any_element(),
        }
    }

    fn part(&self, part: Part, cx: &mut Context<Self>) -> Stateful<Div> {
        let (words, about) = (self.facts.words(part), SharedString::from(self.facts.about(part)));
        let theme = cx.theme();
        let low = matches!(part, Part::Left(ix) if self.facts.left[ix].left < LOW);
        let id = match part {
            Part::Left(ix) => SharedString::from(format!("status-left-{}", self.facts.left[ix].agent.name())),
            _ => format!("status-{part:?}").to_lowercase().into(),
        };
        let tip = about.clone();
        let part_of = h_flex()
            .id(id)
            .flex_none()
            .h(theme::STATUS_PART)
            .px(theme::ROW_SIDE)
            .gap(theme::TIGHT)
            .rounded(theme::SMALL_RADIUS)
            .text_color(if low { theme::low(theme) } else { theme::label(theme) })
            .hover(|d| d.bg(theme.list_hover))
            .role(Role::Button)
            .aria_label(about)
            .child(self.sign(part, cx))
            .when(!words.is_empty(), |d| d.child(words))
            .on_click(cx.listener(move |this, _, window, cx| match this.go(part) {
                Some(go) => cx.emit(go),
                None => window.dispatch_action(Box::new(ShowUpdates), cx),
            }));
        parts::above(parts::reached(part_of, cx), move || Tooltip::new(tip.clone()))
    }

    /// What its sign, words and space need.
    fn width(&self, part: Part, window: &Window, cx: &App) -> f32 {
        let words = SharedString::from(self.facts.words(part));
        let run = TextRun {
            len: words.len(),
            font: font(cx.theme().font_family.clone()),
            color: cx.theme().foreground,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let text = if words.is_empty() {
            px(0.)
        } else {
            window.text_system().shape_line(words, theme::SMALL, &[run], None).width().ceil() + theme::TIGHT
        };
        (theme::ROW_SIDE * 2. + theme::SMALL_ICON + text).into()
    }
}

impl Render for StatusBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let widths: Vec<_> = self.facts.parts().into_iter().map(|part| (part, self.width(part, window, cx))).collect();
        let room = window.viewport_size().width - theme::CLOSE * 2. - theme::NEAR;
        let kept = status::fitting(&widths, room.into());
        let (left, right): (Vec<_>, Vec<_>) = kept.into_iter().partition(|part| matches!(part, Part::Left(_)));
        // In the order in which they stand, which is not the order in which they go.
        let order = [Part::Need, Part::Working, Part::Devices, Part::Awake, Part::Update];
        let mut right = right;
        right.sort_by_key(|part| order.iter().position(|one| one == part));
        let theme = cx.theme();
        let quiet =
            self.facts.quiet().map(|quiet| div().px(theme::ROW_SIDE).text_color(theme::label(theme)).child(quiet));
        h_flex()
            .id("status-bar")
            .role(Role::Group)
            .aria_label("Status bar")
            .size_full()
            .px(theme::CLOSE)
            .gap(theme::NEAR)
            .justify_between()
            .bg(theme.sidebar)
            .border_t_1()
            .border_color(theme.border)
            .text_size(theme::SMALL)
            .font_features(theme::numbers())
            .child(h_flex().min_w_0().children(left.into_iter().map(|part| self.part(part, cx))).children(quiet))
            .child(h_flex().flex_none().children(right.into_iter().map(|part| self.part(part, cx))))
    }
}
