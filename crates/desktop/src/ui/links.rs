//! An agent wrote the link, so its card says where it really leads. Only a pull request or an issue on GitHub is looked
//! up, see `github::Address`.

use super::files::{Files, InFile, InPicture, Spot};
use super::transcript::Transcript;
use super::{OpenSession, OpenSkill, Shared, now, preview, secret};
use crate::theme;
use agentmind_desktop::app::shown_path;
use agentmind_desktop::github::{self, Address, Item, Refused, State};
use agentmind_desktop::graph::Session;
use agentmind_desktop::{files, pictures, words};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::text::{CaretAffinity, TextView, TextViewState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const REST: Duration = Duration::from_millis(400);
/// For the way from the link onto its card.
const LINGER: Duration = Duration::from_millis(300);
const FRESH: Duration = Duration::from_secs(60);

/// Whether a click may give it to the browser.
pub fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// A footnote of this text, or the way back from it. The kit names them so, and goes there itself.
fn is_footnote(url: &str, body: &str) -> bool {
    let place = url.strip_prefix("#fnref-").or(url.strip_prefix("#fn-"));
    body.contains("[^") && place.is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == '-'))
}

/// What a link leads to. A click on it and one on its card do the same.
#[derive(Clone)]
enum Leads {
    Web(SharedString),
    Session(Arc<Session>, Box<Shared>, WeakEntity<Transcript>),
    /// A skill that the list found a `SKILL.md` for.
    /// With the session that read it: two projects can have a skill of the same name.
    Skill(SharedString, String, WeakEntity<Transcript>),
}

impl Leads {
    fn of(url: &SharedString, view: &Entity<Transcript>, cx: &App) -> Option<Self> {
        if is_web(url) {
            return Some(Self::Web(url.clone()));
        }
        let of = view.read(cx);
        Some(Self::Session(of.linked(url)?, Box::new(of.shared()), view.downgrade()))
    }

    fn go(&self, cx: &mut App) {
        match self {
            Self::Web(url) => cx.open_url(url),
            Self::Session(session, _, view) => {
                let _ = view.update(cx, |_, cx| cx.emit(OpenSession { id: session.id.clone(), hit: None }));
            }
            Self::Skill(name, _, view) => {
                let open = OpenSkill { name: name.to_string(), task: None, paste: None };
                let _ = view.update(cx, |_, cx| cx.emit(open));
            }
        }
    }

    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Web(url), Self::Web(other)) => url == other,
            (Self::Session(session, ..), Self::Session(other, ..)) => session.id == other.id,
            (Self::Skill(name, of, _), Self::Skill(other, there, _)) => (name, of) == (other, there),
            _ => false,
        }
    }
}

#[derive(Clone)]
pub struct Rich {
    pub files: Entity<Files>,
    pub card: Entity<LinkCard>,
}

impl Rich {
    pub fn new(cx: &mut App) -> Self {
        Self { files: cx.new(|_| Files::default()), card: cx.new(|_| LinkCard::default()) }
    }

    /// `body` is the source of the text, with its state to find the place of a link. `view` knows the sessions that it links.
    pub fn show(
        &self,
        text: TextView,
        (body, state): (SharedString, Option<Entity<TextViewState>>),
        view: &Entity<Transcript>,
        spot: Option<Spot>,
    ) -> TextView {
        let (hovered, clicked) = (self.card.clone(), self.card.clone());
        let ([drawn, rested, opened], source) = ([(); 3].map(|()| view.clone()), body.clone());
        text.plugin(InFile(self.files.clone()))
            .plugin(InPicture { files: self.files.clone(), alone: false, spot: None })
            .plugin(InPicture { files: self.files.clone(), alone: true, spot })
            // A link to nowhere is text.
            .link(move |link, cx| {
                let goes = is_web(&link.url) || is_footnote(&link.url, &body);
                (goes || drawn.read(cx).linked(&link.url).is_some()).then(|| link.clone())
            })
            .on_link_hover(move |url, window, cx| {
                let leads = url.and_then(|url| Leads::of(url, &rested, cx));
                let pointer = window.mouse_position();
                let place = leads.as_ref().and(state.as_ref()).and_then(|on| place(on.read(cx), &source, pointer));
                let place = place.unwrap_or(Bounds::new(pointer, size(px(0.), theme::APART)));
                hovered.update(cx, |card, cx| card.rest(leads.map(|leads| (leads, place)), cx));
            })
            .on_link_click(move |url, event, _, cx| {
                clicked.update(cx, |card, cx| card.put_away(cx));
                if event.is_right_click() {
                    return;
                }
                if let Some(leads) = Leads::of(url, &opened, cx) {
                    leads.go(cx);
                }
            })
    }
}

/// The name of a skill that has a `SKILL.md`: resting on it opens the card, as on a link.
pub fn on_skill(
    name: Stateful<Div>,
    skill: SharedString,
    view: &Entity<Transcript>,
    card: &Entity<LinkCard>,
) -> Stateful<Div> {
    let place = Rc::new(Cell::new(Bounds::default()));
    let (now, card, view) = (place.clone(), card.clone(), view.downgrade());
    name.on_prepaint(move |bounds, _, _| now.set(bounds)).on_hover(move |over, _, cx| {
        let session = view.read_with(cx, |view, _| view.session_id()).ok().flatten().unwrap_or_default();
        let leads = over.then(|| (Leads::Skill(skill.clone(), session, view.clone()), place.get()));
        card.update(cx, |card, cx| card.rest(leads, cx));
    })
}

fn place(state: &TextViewState, source: &str, pointer: Point<Pixels>) -> Option<Bounds<Pixels>> {
    let at = state.source_offset_for_point(pointer)?.offset();
    let line = state.bounds_for_source_offset(at, CaretAffinity::Downstream)?;
    let start = start(source, at).and_then(|start| state.bounds_for_source_offset(start, CaretAffinity::Downstream));
    // A link can begin on the line above.
    let left = start.filter(|start| start.top() == line.top()).map_or(pointer.x, |start| start.left());
    Some(Bounds::new(point(left, line.top()), line.size))
}

fn start(source: &str, at: usize) -> Option<usize> {
    let before = source.get(..at)?;
    let named = before.rfind('[').filter(|open| !before[*open..].contains(']')).map(|open| open + 1);
    let mut signs = before.char_indices().filter(|(_, c)| c.is_whitespace() || "(<|".contains(*c));
    Some(named.or_else(|| signs.next_back().map(|(at, c)| at + c.len_utf8())).unwrap_or(0))
}

struct Known {
    at: Instant,
    asked: bool,
    item: Option<Item>,
}

/// A view of its own, so that nothing else is drawn again with it.
pub struct LinkCard {
    open: Option<(Leads, Bounds<Pixels>)>,
    /// The pointer is on the card.
    over: bool,
    resting: Task<()>,
    known: HashMap<Address, Known>,
    /// The pictures of the authors. None for one without.
    faces: HashMap<String, Option<Arc<RenderImage>>>,
    /// The icons of the sites. None for one without, and while it is asked for.
    icons: HashMap<String, Option<Arc<RenderImage>>>,
    /// When `gh` was found to be missing, or without a login.
    refused: Option<Instant>,
    /// By name: the folder and what the front matter of the `SKILL.md` says it does. None for one that was not read.
    skills: HashMap<(String, String), Option<(String, String)>>,
}

impl Default for LinkCard {
    fn default() -> Self {
        Self {
            open: None,
            over: false,
            resting: Task::ready(()),
            known: HashMap::new(),
            faces: HashMap::new(),
            icons: HashMap::new(),
            refused: None,
            skills: HashMap::new(),
        }
    }
}

impl LinkCard {
    fn rest(&mut self, on: Option<(Leads, Bounds<Pixels>)>, cx: &mut Context<Self>) {
        let Some((leads, place)) = on else {
            // The link says only at the next paint that the pointer left it. By then it can be on the card.
            if !self.over {
                self.linger(cx);
            }
            return;
        };
        if self.open.as_ref().is_some_and(|(open, at)| open.is(&leads) && *at == place) {
            self.resting = Task::ready(());
            return;
        }
        self.put_away(cx);
        self.resting = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let read = this.update(cx, |this, cx| {
                let read = match &leads {
                    Leads::Skill(name, session, view) => {
                        let read = view.read_with(cx, |view, _| view.skill_reader(name)).ok().flatten();
                        read.map(|read| ((session.clone(), name.to_string()), read))
                    }
                    _ => None,
                };
                // A skill's card opens with its words, so it does not grow. Where they are known it opens now, and
                // the words are read again for the next rest.
                let known = read.as_ref().is_none_or(|(key, _)| this.skills.contains_key(key));
                if known {
                    this.show(&leads, place, cx);
                }
                read.map(|read| (known, read))
            });
            let Ok(Some((known, (key, read)))) = read else { return };
            let read = cx.background_spawn(async move { read() }).await;
            let _ = this.update(cx, |this, cx| {
                this.hear_skill(key, read, cx);
                if !known {
                    this.show(&leads, place, cx);
                }
            });
        });
    }

    fn show(&mut self, leads: &Leads, place: Bounds<Pixels>, cx: &mut Context<Self>) {
        if let Leads::Web(url) = leads {
            if let Some(address) = Address::parse(url) {
                self.ask(address, cx);
            }
            if url.starts_with("https://") {
                self.visit(files::site(url), cx);
            }
        }
        self.open = Some((leads.clone(), place));
        cx.notify();
    }

    fn hear_skill(
        &mut self,
        key: (String, String),
        read: Result<Option<(String, String)>, String>,
        cx: &mut Context<Self>,
    ) {
        let page = read.ok().flatten().map(|(file, text)| {
            let folder = std::path::Path::new(&file).parent().map_or(file.clone(), |at| at.to_string_lossy().into());
            (shown_path(&folder), secret::markdown(&about(&text)))
        });
        self.skills.insert(key, page);
        cx.notify();
    }

    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    fn linger(&mut self, cx: &mut Context<Self>) {
        self.resting = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LINGER).await;
            let _ = this.update(cx, |this, cx| this.put_away(cx));
        });
    }

    fn point(&mut self, over: bool, cx: &mut Context<Self>) {
        if over {
            (self.over, self.resting) = (true, Task::ready(()));
        } else if std::mem::take(&mut self.over) {
            self.linger(cx);
        }
    }

    pub fn put_away(&mut self, cx: &mut Context<Self>) {
        (self.over, self.resting) = (false, Task::ready(()));
        if self.open.take().is_some() {
            cx.notify();
        }
    }

    fn ask(&mut self, address: Address, cx: &mut Context<Self>) {
        let now = Instant::now();
        let fresh = |at: Instant| now.duration_since(at) < FRESH;
        if self.refused.is_some_and(fresh)
            || self.known.get(&address).is_some_and(|known| known.asked || fresh(known.at))
        {
            return;
        }
        self.known.entry(address.clone()).or_insert(Known { at: now, asked: true, item: None }).asked = true;
        cx.spawn(async move |this, cx| {
            let of = address.clone();
            let answer = cx
                .background_spawn(async move {
                    github::ask(&of).map(|item| Item { title: shown_path(&item.title), ..item })
                })
                .await;
            let _ = this.update(cx, |this, cx| this.hear(address, answer, cx));
        })
        .detach();
    }

    fn hear(&mut self, address: Address, answer: Result<Item, Refused>, cx: &mut Context<Self>) {
        if answer == Err(Refused::All) {
            self.refused = Some(Instant::now());
        }
        let author = answer.as_ref().ok().map(|item| item.author.clone());
        let item = answer.ok().or_else(|| self.known.remove(&address)?.item);
        self.known.insert(address, Known { at: Instant::now(), asked: false, item });
        cx.notify();
        if let Some(author) = author.filter(|author| !self.faces.contains_key(author)) {
            self.meet(author, cx);
        }
    }

    fn meet(&mut self, author: String, cx: &mut Context<Self>) {
        self.faces.insert(author.clone(), None);
        cx.spawn(async move |this, cx| {
            let of = author.clone();
            let face = cx.background_spawn(async move { pictures::decode(&github::face(&of)?, 64) }).await;
            let _ = this.update(cx, |this, cx| {
                this.faces.insert(author, face);
                cx.notify();
            });
        })
        .detach();
    }

    // shortcut: a site that names another file for its icon keeps the globe, read its first page when many do.
    fn visit(&mut self, site: &str, cx: &mut Context<Self>) {
        if self.icons.contains_key(site) {
            return;
        }
        let site = site.to_string();
        self.icons.insert(site.clone(), None);
        cx.spawn(async move |this, cx| {
            let of = site.clone();
            let icon = cx.background_spawn(async move { pictures::decode(&github::icon(&of)?, 64) }).await;
            let _ = this.update(cx, |this, cx| {
                this.icons.insert(site, icon);
                cx.notify();
            });
        })
        .detach();
    }

    fn skill(&self, name: &str, session: &str, cx: &App) -> Div {
        let quiet = cx.theme().muted_foreground;
        let (folder, about) =
            self.skills.get(&(session.to_string(), name.to_string())).cloned().flatten().unwrap_or_default();
        v_flex()
            .gap(theme::TIGHT)
            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(name.to_string()))
            .when(!about.is_empty(), |d| d.child(div().id("skill-about").line_clamp(3).child(about.clone())))
            .when(!folder.is_empty(), |d| {
                d.child(
                    div()
                        .id("skill-folder")
                        .min_w_0()
                        .truncate()
                        .text_size(theme::SMALL)
                        .text_color(quiet)
                        .child(folder.clone()),
                )
            })
    }

    /// It is as high while it waits, so nothing jumps.
    fn item(&self, address: &Address, item: Option<&Item>, cx: &App) -> Div {
        let theme = cx.theme();
        let blank = |width: Pixels, height: Pixels| {
            div().w(width).h(height).rounded(theme::SMALL_RADIUS).bg(theme.foreground.opacity(0.08))
        };
        let card = v_flex().h(theme::LINK_CARD).justify_between();
        let Some(item) = item else {
            let bar = |width: f32| h_flex().h(theme::CARD_LINE).child(blank(px(width), theme::NEAR));
            return card
                .child(v_flex().child(bar(300.)).child(bar(190.)))
                .child(bar(150.))
                .child(bar(240.))
                .child(blank(px(64.), theme::LINK_STATE).rounded_full());
        };
        let face = div()
            .flex_none()
            .size(theme::CARD_LINE)
            .rounded_full()
            .overflow_hidden()
            .bg(theme.foreground.opacity(0.12));
        let face = match self.faces.get(&item.author).cloned().flatten() {
            Some(picture) => face.child(img(picture).size_full().rounded_full()),
            None => {
                let letter =
                    item.author.trim_start_matches("app/").chars().next().map(|c| c.to_uppercase().to_string());
                face.flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.))
                    .text_color(theme.foreground)
                    .children(letter)
            }
        };
        let dot = || div().flex_none().child("·");
        let when = match words::ago(item.at, now()).as_str() {
            "Now" => "just now".into(),
            ago => format!("{ago} ago"),
        };
        let number = |n: u64| words::number(n as usize);
        let changes = item.changes.map(|[added, removed, files]| {
            h_flex()
                .flex_none()
                .gap(theme::TIGHT)
                .child(dot())
                .child(div().text_color(theme::added(theme)).child(format!("+{}", number(added))))
                .child(div().text_color(theme::danger(theme)).child(format!("−{}", number(removed))))
                .child(dot())
                .child(words::count(files as usize, "file"))
        });
        let badge = |name: &'static str, icon: Icon, color: Hsla| {
            let badge = h_flex()
                .flex_none()
                .h(theme::LINK_STATE)
                .px(theme::CLOSE)
                .gap(theme::TIGHT)
                .rounded_full()
                .bg(color.opacity(0.14))
                .text_size(theme::SMALL)
                .text_color(color);
            badge.child(icon.with_size(theme::MARK)).child(name)
        };
        let state = match item.state {
            State::Open if address.pull => {
                badge("Open", Icon::new(assets::IconName::GitPullRequest), theme::added(theme))
            }
            State::Open => badge("Open", Icon::new(assets::IconName::CircleDot), theme::added(theme)),
            State::Draft => badge("Draft", Icon::new(assets::IconName::GitPullRequestDraft), theme.muted_foreground),
            State::Merged => badge("Merged", Icon::new(assets::IconName::GitMerge), theme::merged(theme)),
            State::Closed if address.pull => {
                badge("Closed", Icon::new(assets::IconName::GitPullRequestClosed), theme::danger(theme))
            }
            State::Closed => badge("Closed", Icon::new(IconName::CircleCheck), theme::merged(theme)),
        };
        let line = h_flex()
            .w_full()
            .gap(theme::TIGHT)
            .font_features(theme::numbers())
            .child(face)
            .child(div().min_w_0().truncate().child(item.author.clone()));
        card.text_color(theme.muted_foreground)
            .child(
                div()
                    .text_size(theme::READING)
                    .text_color(theme.foreground)
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(item.title.clone()),
            )
            .child(div().truncate().child(format!("{}/{} #{}", address.owner, address.repo, address.number)))
            .child(
                line.when(!item.author.is_empty(), |d| d.child(dot()))
                    .child(div().flex_none().child(when))
                    .children(changes),
            )
            .child(h_flex().child(state))
    }
}

fn framed(content: Div, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .w(theme::LINK_CARD_WIDTH)
        .p(theme::APART)
        .rounded(theme::CARD_RADIUS)
        .border_1()
        .border_color(theme.foreground.opacity(0.08))
        .bg(theme.popover)
        .shadow_lg()
        .text_size(theme::BODY)
        .line_height(theme::CARD_LINE)
        .text_color(theme.foreground)
        .child(content)
}

/// The `description` of the front matter of a `SKILL.md`, on one line. Empty when there is none.
fn about(text: &str) -> String {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return String::new();
    }
    let mut front = lines.take_while(|line| line.trim() != "---").peekable();
    while let Some(line) = front.next() {
        let Some(value) = line.strip_prefix("description:") else { continue };
        let value = value.trim();
        if value.starts_with(['>', '|']) {
            let folded = std::iter::from_fn(|| front.next_if(|line| line.starts_with([' ', '\t']) || line.is_empty()));
            return folded.map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ");
        }
        return value.trim_matches(['"', '\'']).to_string();
    }
    String::new()
}

fn address(url: &str, icon: Option<Arc<RenderImage>>, cx: &App) -> Div {
    let quiet = cx.theme().muted_foreground;
    let site = h_flex().gap(theme::CLOSE).child(match icon {
        // Many icons are black on nothing, so a dark card gives them a light ground.
        Some(icon) => div()
            .flex_none()
            .size(theme::SITE_ICON)
            .rounded(theme::SMALL_RADIUS)
            .when(cx.theme().is_dark(), |d| d.p(px(1.)).bg(white().opacity(0.9)))
            .child(img(icon).size_full().object_fit(ObjectFit::Contain))
            .into_any_element(),
        None => Icon::new(IconName::Globe).with_size(theme::SITE_ICON).flex_none().text_color(quiet).into_any_element(),
    });
    v_flex()
        .gap(theme::TIGHT)
        .child(site.child(div().min_w_0().truncate().child(shown_path(files::site(url)))))
        .child(div().text_size(theme::SMALL).text_color(quiet).line_clamp(8).child(shown_path(url)))
}

impl Render for LinkCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((leads, link)) = &self.open else { return div().absolute() };
        let card = match leads {
            Leads::Session(session, shared, _) => preview::card(session, shared, window, cx),
            Leads::Web(url) => {
                let looked_up = Address::parse(url).and_then(|at| {
                    self.known.get(&at).filter(|known| known.asked || known.item.is_some()).map(|known| (at, known))
                });
                let content = match looked_up {
                    Some((at, known)) => self.item(&at, known.item.as_ref(), cx),
                    None => address(url, self.icons.get(files::site(url)).cloned().flatten(), cx),
                };
                framed(content, cx)
            }
            Leads::Skill(name, session, _) => framed(self.skill(name, session, cx), cx),
        };
        let card = card
            .id("link-card")
            .role(Role::Link)
            .cursor_pointer()
            // The wheel still moves the text below, and then the card no longer stands at its link.
            .block_mouse_except_scroll()
            .on_scroll(cx.listener(|this, _, _, cx| this.put_away(cx)))
            .on_hover(cx.listener(|this, over: &bool, _, cx| this.point(*over, cx)))
            .on_click(cx.listener(|this, _, _, cx| {
                let open = this.open.clone();
                this.put_away(cx);
                if let Some((leads, _)) = open {
                    leads.go(cx);
                }
            }))
            .test_support();
        let fits = link.bottom() + theme::LINK_CARD + theme::APART * 3. < window.viewport_size().height;
        let (corner, y) = if fits {
            (Anchor::TopLeft, link.bottom() + theme::TIGHT)
        } else {
            (Anchor::BottomLeft, link.top() - theme::TIGHT)
        };
        let place = anchored().anchor(corner).position(point(link.left(), y)).snap_to_window_with_margin(theme::CLOSE);
        div().absolute().child(deferred(place.child(card)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn the_start_of_a_link_is_found_in_its_source() {
        let of =
            |source: &str, at: &str| start(source, source.find(at).unwrap()).map(|start| source[start..].to_string());
        assert!(of("See [the old note](https://a.example) now", "old").unwrap().starts_with("the old"));
        assert!(of("See https://a.example/b now", "example").unwrap().starts_with("https"));
        assert!(of("| [1](https://a.example) | <https://b.example> |", "b.ex").unwrap().starts_with("https://b"));
        assert_eq!(of("https://a.example", "a.ex").unwrap(), "https://a.example");
        assert_eq!(start("ä", 1), None);
        assert!(of("見て\u{3000}https://a.example", "a.ex").unwrap().starts_with("https"));
    }

    #[test]
    fn only_a_footnote_of_the_same_text_is_one() {
        let body = "See[^1] and[^a]\n\n[^1]: Here";
        for (url, is) in
            [("#fn-1", true), ("#fnref-1-2", true), ("#fn-", false), ("#terminal/7", false), ("#local_a", false)]
        {
            assert_eq!(is_footnote(url, body), is, "{url}");
        }
        assert!(!is_footnote("#fn-1", "[See](#fn-1)"));
    }

    #[gpui_kit::test]
    fn only_a_rest_on_a_link_opens_its_card_and_only_github_is_asked(cx: &mut TestAppContext) {
        // The icon of this site counts as asked for: a test asks nobody.
        let icons = HashMap::from([("github.com".to_string(), None)]);
        let card = cx.update(|cx| cx.new(|_| LinkCard { icons, ..LinkCard::default() }));
        let on = |url: &'static str| Some((Leads::Web(url.into()), Bounds::default()));
        let pass = |on: Option<_>, ms: u64, cx: &mut TestAppContext| {
            card.update(cx, |card, cx| card.rest(on, cx));
            cx.executor().advance_clock(Duration::from_millis(ms));
            cx.run_until_parked();
            card.read_with(cx, |card, _| (card.open.is_some(), card.known.len()))
        };
        // Never as long as the wait, or the test would start the real `gh`.
        for _ in 0..3 {
            assert_eq!(pass(on("https://github.com/acme/shop/pull/297"), 300, cx), (false, 0));
        }
        assert_eq!(pass(None, 900, cx), (false, 0), "the pointer has left");
        assert_eq!(pass(on("https://github.com@evil.example/acme/shop/pull/297"), 500, cx), (true, 0));
        assert_eq!(pass(on("https://github.com/acme/shop/pull/297/files"), 500, cx), (true, 0));
        assert_eq!(pass(None, 400, cx), (false, 0));
    }

    #[gpui_kit::test]
    fn the_pointer_can_go_onto_a_card_and_click_it(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let icons = HashMap::from([("a.example".to_string(), None)]);
        let (card, cx) = cx.add_window_view(|_, _| LinkCard { icons, ..LinkCard::default() });
        let on = || {
            Some((
                Leads::Web("https://a.example/b".into()),
                Bounds::new(point(px(40.), px(40.)), size(px(0.), px(20.))),
            ))
        };
        let wait = |ms: u64, cx: &mut VisualTestContext| {
            cx.executor().advance_clock(Duration::from_millis(ms));
            cx.run_until_parked();
            card.read_with(cx, |card, _| card.open.is_some())
        };
        let rest = |on: Option<_>, cx: &mut VisualTestContext| card.update(cx, |card, cx| card.rest(on, cx));
        // The card begins below the link, at its left edge.
        let (on_card, away) = (point(px(100.), px(80.)), point(px(5.), px(5.)));

        rest(on(), cx);
        assert!(wait(500, cx));
        rest(None, cx);
        assert!(wait(200, cx), "on the way to the card");
        cx.simulate_mouse_move(on_card, None, Modifiers::default());
        rest(None, cx);
        assert!(wait(900, cx), "the pointer is on it, also when the link says so later");
        cx.simulate_mouse_move(away, None, Modifiers::default());
        assert!(wait(200, cx));
        rest(on(), cx);
        assert!(wait(900, cx), "back on the same link");
        rest(None, cx);
        assert!(!wait(400, cx), "the pointer is somewhere else");

        rest(on(), cx);
        assert!(wait(500, cx));
        cx.simulate_mouse_move(on_card, None, Modifiers::default());
        cx.simulate_click(on_card, Modifiers::default());
        assert!(!wait(0, cx));
        assert_eq!(cx.opened_url().as_deref(), Some("https://a.example/b"));
    }

    #[test]
    fn the_description_is_read_from_the_front_matter() {
        assert_eq!(about("---\nname: tidy\ndescription: \"Sorts the shelves.\"\n---\n# Tidy"), "Sorts the shelves.");
        assert_eq!(
            about("---\nname: tidy\ndescription: >-\n  Sorts\n  the shelves.\n\nlicense: x\n---\n"),
            "Sorts the shelves."
        );
        assert_eq!(about("# Tidy\ndescription: not in front matter"), "");
        assert_eq!(about("---\nname: tidy\n---\ndescription: after"), "");
    }

    #[gpui_kit::test]
    fn the_card_of_a_skill_has_its_name_its_description_and_its_folder(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let card = cx.update(|cx| cx.new(|_| LinkCard::default()));
        let leads = || Some((Leads::Skill("tidy".into(), "a".into(), WeakEntity::new_invalid()), Bounds::default()));
        let file = std::path::Path::new("shelves").join("tidy").join("SKILL.md");
        let say =
            |words: &str| Ok(Some((file.to_string_lossy().into(), format!("---\ndescription: {words}\n---\nBody"))));
        let key = |session: &str| (session.to_string(), "tidy".to_string());
        card.update(cx, |card, cx| {
            card.hear_skill(key("a"), say("Sorts the shelves."), cx);
            card.rest(leads(), cx);
        });
        cx.executor().advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
        card.read_with(cx, |card, cx| {
            assert!(card.open.is_some());
            let (folder, about) = card.skills[&key("a")].clone().unwrap();
            assert_eq!((about.as_str(), folder.ends_with("tidy")), ("Sorts the shelves.", true));
            assert!(!card.skills.contains_key(&key("b")), "a skill of the same name in another project");
            let _ = card.skill("tidy", "a", cx);
        });
        // Read again at the next rest: a changed file shows its new words.
        card.update(cx, |card, cx| card.hear_skill(key("a"), say("Sorts the drawers."), cx));
        card.read_with(cx, |card, _| assert_eq!(card.skills[&key("a")].as_ref().unwrap().1, "Sorts the drawers."));
    }

    #[gpui_kit::test]
    fn a_known_card_stays_when_asking_again_fails(cx: &mut TestAppContext) {
        // The picture counts as asked for: a test asks nobody.
        let faces = HashMap::from([("ana".to_string(), None)]);
        let card = cx.update(|cx| cx.new(|_| LinkCard { faces, ..LinkCard::default() }));
        let address = Address::parse("https://github.com/acme/shop/pull/297").unwrap();
        let item = Item { title: "Cart".into(), author: "ana".into(), at: 0, state: State::Open, changes: None };
        for answer in [Ok(item.clone()), Err(Refused::This)] {
            card.update(cx, |card, cx| card.hear(address.clone(), answer, cx));
            card.read_with(cx, |card, _| assert!(card.known[&address].item.as_ref() == Some(&item)));
        }
    }
}
