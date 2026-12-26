//! The files and pictures that an agent names in its text, on this computer or on another one of the same person. Which of
//! them open, `agentmind_engine::files` says, and nothing is fetched from the internet.

use super::picture::{Shot, fit, with_menu};
use super::popup::{Item, Row};
use super::secret;
use crate::theme;
use agentmind_desktop::app::{App as Backend, shown_path};
use agentmind_desktop::files::{self, Kind, Named, Root};
use agentmind_desktop::pictures::{self, Sent};
use gpui_kit::component::text::{InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast::Node};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// So many pictures stay in memory, and more only while they are on the screen.
const KEPT: usize = 6;
/// The room of one, `theme::MEASURE` by `theme::PICTURE`, on a sharp screen. The large view reads it anew.
const ROOM: [u32; 2] = [1400, 720];
/// What is on the screen was drawn within this time of anything new.
const DRAWN: Duration = Duration::from_secs(1);
/// The longest side in memory of a small one, which fills `theme::SENT` on a sharp screen also when it is not square.
const SMALL: u32 = 320;

/// So many small ones, in the same way.
const SMALL_KEPT: usize = 60;
/// A picture that could not be shown is tried again after this time, when it is looked at. The agent may have been writing
/// it, or the other device was away.
const AGAIN: Duration = Duration::from_secs(10);

/// Someone wants to see what became of a file that the session changed, and the line that was named.
pub struct ShowChanged(pub String, pub Option<u32>);

/// Someone wants to read any other file, at a line. Where it does not open, its page says why.
pub struct ShowFile {
    pub path: String,
    pub line: Option<u32>,
}

/// A picture was read, so its text has another height: the text of an agent, or this message of a person.
pub struct PictureRead(pub Option<i64>);

/// What the texts of the open session can name.
#[derive(Default)]
pub struct Files {
    /// None for a session whose folder is not known.
    at: Option<Root>,
    /// The file that the text itself is, or nothing.
    from: String,
    /// What the session changed, as the graph names it.
    changed: Vec<String>,
    /// What the pointer was on: its path below the folder when it is there, or why nobody can know.
    there: HashMap<String, Result<Option<String>, String>>,
    /// None while it is read, and when it cannot be shown.
    pictures: HashMap<String, Option<Picture>>,
    /// When one could not be shown.
    failed: HashMap<String, Instant>,
    /// The teammate's computer that the session is on.
    computer: Option<String>,
    /// The small pictures of the person's messages.
    sent: HashMap<i64, Small>,
    /// A teammate's computer is asked for those of one message at a time.
    asking: bool,
}

struct Picture {
    size: Size<Pixels>,
    /// None when others took its place.
    image: Option<Arc<RenderImage>>,
    drawn: Instant,
}

#[derive(Default)]
struct Small {
    /// None until they were read, and when others took their place. In it None for one that cannot be shown.
    pictures: Option<Vec<Option<Arc<RenderImage>>>>,
    /// They were here once, so their places stay.
    known: bool,
    reading: bool,
    asked: Option<Instant>,
    /// They were near the screen.
    near: Option<Instant>,
}

impl Small {
    fn whole(&self) -> bool {
        self.pictures.as_ref().is_some_and(|all| !all.is_empty() && all.iter().all(Option::is_some))
    }
}

impl EventEmitter<ShowChanged> for Files {}
impl EventEmitter<ShowFile> for Files {}
impl EventEmitter<PictureRead> for Files {}

impl Files {
    /// `computer` is the name of the teammate's computer that the session is on.
    pub fn open(&mut self, at: Option<Root>, computer: Option<String>, cx: &mut Context<Self>) {
        let sent = std::mem::take(&mut self.sent).into_values().filter_map(|small| small.pictures).flatten().flatten();
        for picture in self.pictures.drain().filter_map(|(_, picture)| picture?.image).chain(sent) {
            cx.drop_image(picture, None);
        }
        *self = Self { at, computer, ..Self::default() };
    }

    /// The text is a file itself, which names others beside it.
    pub fn within(&mut self, at: Option<Root>, from: String, cx: &mut Context<Self>) {
        self.open(at, None, cx);
        self.from = from;
    }

    pub fn changed(&mut self, files: &[String]) {
        self.changed = files.to_vec();
    }

    fn changes_of(&self, path: &str) -> Option<&String> {
        // The folder of another computer is not known here, so a whole path is one of its files only once it said so.
        let found = self.there.get(path).and_then(|there| there.as_ref().ok()?.as_deref());
        files::among(&self.changed, self.at.as_ref()?.folder(), found.unwrap_or(path))
    }

    fn opens(&self, path: &str) -> bool {
        self.changes_of(path).is_some() || matches!(self.there.get(path), Some(Ok(Some(_))))
    }

    /// The path from the top of the disk, when the file is known to be there on this device.
    fn whole(&self, path: &str) -> String {
        let found = self.at.as_ref().and_then(Root::folder).zip(self.there.get(path).and_then(|there| there.as_ref().ok()?.as_ref()));
        // The parts anew, because Windows has its own separator.
        found.map_or(path.into(), |(folder, inner)| folder.join(inner).components().collect::<std::path::PathBuf>().to_string_lossy().into_owned())
    }

    /// What a click does, in words.
    fn says(&self, path: &str) -> String {
        match self.there.get(path) {
            _ if self.changes_of(path).is_some() => "Show its changes".into(),
            Some(Ok(Some(_))) => "Show the file".into(),
            Some(Ok(None)) => "It is not there, or can hold keys".into(),
            Some(Err(why)) => why.clone(),
            None => String::new(),
        }
    }

    /// The pointer came to it.
    fn look(&mut self, path: String, cx: &mut Context<Self>) {
        let (Some(at), from) = (self.at.clone(), self.from.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let (of, asked) = (at.clone(), path.clone());
            let there = cx.background_spawn(async move { of.find(&from, &asked) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.at == Some(at) && this.there.insert(path, there.clone()) != Some(there) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn go(&mut self, path: String, line: Option<u32>, cx: &mut Context<Self>) {
        if let Some(path) = self.changes_of(&path).cloned() {
            return cx.emit(ShowChanged(path, line));
        }
        let (Some(at), from) = (self.at.clone(), self.from.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let (of, asked) = (at.clone(), path.clone());
            let found = cx.background_spawn(async move { of.find(&from, &asked) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.at != Some(at) {
                    return;
                }
                this.there.insert(path.clone(), found.clone());
                match (this.changes_of(&path).cloned(), found) {
                    (Some(path), _) => cx.emit(ShowChanged(path, line)),
                    (None, found) => cx.emit(ShowFile { path: found.ok().flatten().unwrap_or(path), line }),
                }
            });
        })
        .detach();
    }

    /// Reads a picture that will soon be on the screen.
    pub fn prepare(&mut self, url: &str, cx: &mut Context<Self>) {
        if !self.pictures.contains_key(url) {
            self.read(url, cx);
        }
    }

    fn read(&mut self, url: &str, cx: &mut Context<Self>) {
        let named = files::linked(url).filter(|named| named.kind == Kind::Picture);
        let (Some(at), Some(named), from) = (self.at.clone(), named, self.from.clone()) else { return };
        let (url, asked) = (url.to_string(), Instant::now());
        self.pictures.entry(url.clone()).or_default();
        self.failed.remove(&url);
        cx.spawn(async move |this, cx| {
            let of = at.clone();
            let image = cx.background_spawn(async move { pictures::load(&of.picture(&from, &named.path).ok()?, ROOM) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.at != Some(at) {
                    return;
                }
                let Some(image) = image else {
                    this.failed.insert(url, Instant::now());
                    return;
                };
                let size = image.size(0).map(|side| px(side.0 as f32));
                this.pictures.insert(url, Some(Picture { size, image: Some(image), drawn: asked }));
                this.forget(asked, cx);
                cx.emit(PictureRead(None));
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets go of the pictures that were not drawn for the longest time, when there are too many.
    fn forget(&mut self, now: Instant, cx: &mut Context<Self>) {
        let mut held: Vec<&mut Picture> = self.pictures.values_mut().flatten().filter(|picture| picture.image.is_some()).collect();
        held.sort_by_key(|picture| picture.drawn);
        let many = held.len().saturating_sub(KEPT);
        for picture in held.into_iter().take(many).filter(|picture| picture.drawn + DRAWN < now) {
            picture.image.take().into_iter().for_each(|image| cx.drop_image(image, None));
        }
    }

    /// Reads the pictures of a person's message that will soon be on the screen.
    pub fn prepare_sent(&mut self, message: i64, backend: &Arc<Backend>, cx: &mut Context<Self>) {
        let (backend, there) = (backend.clone(), self.computer.is_some());
        // Without an answer from there its words stay.
        self.prepare_these(message, move || backend.pictures(message).map_or(if there { None } else { Some(Vec::new()) }, |found| Some(found.unwrap_or_default())), cx);
    }

    /// The same for one that no agent has written down yet, by the copies that its text names.
    pub fn prepare_pending(&mut self, key: i64, text: String, backend: &Arc<Backend>, cx: &mut Context<Self>) {
        let backend = backend.clone();
        self.prepare_these(key, move || Some(backend.copies(&text).into_iter().map(|(_, copy)| copy.map_or(Sent::Gone, Sent::File)).collect()), cx);
    }

    /// Nothing from `find` when nobody knows them yet.
    fn prepare_these(&mut self, message: i64, find: impl FnOnce() -> Option<Vec<Sent>> + Send + 'static, cx: &mut Context<Self>) {
        let (now, there) = (Instant::now(), self.computer.is_some() && message >= 0);
        let small = self.sent.entry(message).or_default();
        small.near = Some(now);
        if small.reading || small.whole() || small.asked.is_some_and(|at| at + AGAIN > now) || there && self.asking {
            return;
        }
        (small.reading, small.asked) = (true, Some(now));
        self.asking |= there;
        cx.spawn(async move |this, cx| {
            let read = async move { find().map(|found| found.iter().map(|picture| pictures::load(picture, [SMALL; 2])).collect::<Vec<_>>()) };
            let read = cx.background_spawn(read).await;
            let _ = this.update(cx, |this, cx| {
                // Another session may be here.
                let Some(small) = this.sent.get_mut(&message) else { return };
                small.reading = false;
                if there {
                    this.asking = false;
                }
                if let Some(read) = read {
                    small.known = true;
                    small.pictures.replace(read).into_iter().flatten().flatten().for_each(|old| cx.drop_image(old, None));
                    this.forget_small(now, cx);
                    cx.emit(PictureRead(Some(message)));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets go of the small ones that were near the screen the longest time ago, when there are too many.
    fn forget_small(&mut self, now: Instant, cx: &mut Context<Self>) {
        let count = |small: &Small| small.pictures.iter().flatten().flatten().count();
        let mut held: usize = self.sent.values().map(count).sum();
        while held > SMALL_KEPT {
            // Those that no agent has written down yet are only prepared once.
            let far = self.sent.iter_mut().filter(|(key, small)| **key >= 0 && small.pictures.is_some() && small.near.is_some_and(|near| near + DRAWN < now));
            let Some((_, oldest)) = far.min_by_key(|(_, small)| small.near) else { return };
            held -= count(oldest);
            oldest.asked = None;
            oldest.pictures.take().into_iter().flatten().flatten().for_each(|old| cx.drop_image(old, None));
        }
    }

    /// A picture that an agent wrote into its text.
    fn shot(&self, url: &str, name: SharedString) -> Option<Shot> {
        let (at, named, from) = (self.at.clone()?, files::linked(url)?, self.from.clone());
        Some(Shot::new(name, at.folder().is_some(), move || at.picture(&from, &named.path)))
    }

    /// The size of a picture that can be shown, and itself once it was read.
    fn picture(&mut self, url: &str, cx: &mut Context<Self>) -> Option<(Size<Pixels>, Option<Arc<RenderImage>>)> {
        let known = self.pictures.get_mut(url).map(|picture| {
            picture.as_mut().map(|picture| {
                let away = picture.image.is_none() && picture.drawn + DRAWN < Instant::now();
                picture.drawn = Instant::now();
                (picture.size, picture.image.clone(), away)
            })
        });
        let failed = self.failed.get(url);
        if known.is_none() || failed.is_some_and(|at| at.elapsed() > AGAIN) || failed.is_none() && matches!(known, Some(Some((_, _, true)))) {
            self.read(url, cx);
        }
        known.flatten().map(|(size, image, _)| (size, image))
    }
}

/// One of the pictures that a person sent.
fn shot(backend: &Arc<Backend>, (message, ix): (i64, usize), name: String) -> Shot {
    let backend = backend.clone();
    Shot::new(name, false, move || Ok(backend.pictures(message)?.and_then(|found| found.into_iter().nth(ix)).unwrap_or(Sent::Gone)))
}

/// The `count` pictures that a person sent with a message. Each has its place from the start, so nothing jumps. Those on
/// another computer are words until it gave them.
pub fn sent_pictures(files: &Entity<Files>, backend: &Arc<Backend>, message: i64, count: usize, cx: &App) -> Stateful<Div> {
    // Else the pictures of two messages have the same ids, and one takes the clicks of the other.
    let row = h_flex().id(("pictures", message as u64)).max_w(relative(0.82)).flex_wrap().justify_end().gap(theme::CLOSE);
    let read = files.read(cx).sent.get(&message);
    if let Some(computer) = files.read(cx).computer.as_ref().filter(|_| message >= 0 && !read.is_some_and(|read| read.known)) {
        let what = if count == 1 { "Picture".into() } else { format!("{count} pictures") };
        let words = format!("{what} on {}", shown_path(computer));
        return row.child(chip("sent", Icon::new(assets::IconName::Image), cx).max_w_full().font_family(cx.theme().font_family.clone()).child(div().min_w_0().truncate().child(words)));
    }
    let read = read.and_then(|read| read.pictures.as_ref());
    row.children((0..count).map(|ix| {
        let label = if count == 1 { "Picture".into() } else { format!("Picture {} of {count}", ix + 1) };
        let tile = v_flex().id(("sent", ix)).role(Role::Image).aria_label(label.clone()).test_support().flex_none().size(theme::SENT).rounded(theme::SURFACE_RADIUS).overflow_hidden();
        let tile = tile.bg(cx.theme().muted).items_center().justify_center().gap(theme::TIGHT);
        match read.map(|read| read.get(ix).cloned().flatten()) {
            None => tile,
            Some(Some(image)) => {
                let shot = shot(backend, (message, ix), label);
                let open = shot.clone();
                // It can be read again once the agent has written it down.
                tile.when(message >= 0, |d| shot.menu(d.cursor_pointer().on_click(move |_, window, cx| open.enlarge(window, cx)), None)).child(img(image).size_full().object_fit(ObjectFit::Cover).rounded(theme::SURFACE_RADIUS))
            }
            Some(None) => {
                let quiet = cx.theme().muted_foreground;
                let tile = tile.aria_label(format!("{label}, cannot be shown")).text_size(theme::SMALL).text_color(quiet);
                let why = tip("This picture cannot be shown".into(), |_| "It is no longer there, or is of a kind that AgentMind cannot read".into());
                tile.tooltip(why).child(Icon::new(assets::IconName::Image).with_size(theme::SMALL_ICON)).child("Not shown")
            }
        }
    }))
}

/// The grey behind a file, as high as behind other code in a sentence, which is less than the line.
pub fn chip(id: &'static str, icon: Icon, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    h_flex()
        .id(id)
        .h(theme::APART)
        .max_w(theme::STEP_NAME)
        .line_height(theme::APART)
        .px(theme::TIGHT)
        .gap(theme::TIGHT)
        .rounded(px(5.))
        .bg(theme.sidebar_accent)
        .font_family(theme.mono_font_family.clone())
        .text_size(theme.mono_font_size)
        .text_color(theme.muted_foreground)
        .child(icon.with_size(theme::MARK).flex_none())
}

/// As high as the line, so that a file or a picture moves nothing around it.
pub fn in_line(at: &InlineRenderContext, shown: impl IntoElement) -> Option<InlineElement> {
    Some(InlineElement::new(div().h(at.line_height()).flex().items_center().text_size(at.font_size()).child(shown)))
}

/// The whole path or address, and what a click does.
fn tip(whole: String, says: impl Fn(&App) -> String + 'static) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let whole = SharedString::from(whole);
    move |window, cx| {
        let (whole, says) = (whole.clone(), says(cx));
        let tip = Tooltip::element(move |_, cx| {
            let quiet = cx.theme().muted_foreground;
            v_flex().max_w(theme::DIALOG_WIDTH).child(whole.clone()).when(!says.is_empty(), |d| d.child(div().text_color(quiet).child(says.clone())))
        });
        tip.build(window, cx)
    }
}

/// What names a file: the pointer on it says what a click does, and the click does it.
pub fn leads(files: &Entity<Files>, path: String, line: Option<u32>, on: Stateful<Div>) -> Stateful<Div> {
    let shown = shown_path(&path);
    let whole = line.map_or(shown.clone(), |line| format!("{shown}:{line}"));
    let (look, says, go) = (files.clone(), files.clone(), files.clone());
    let (hovered, asked, copied) = (path.clone(), path.clone(), (files.clone(), path.clone()));
    let on = with_menu(on, "File", None, move || {
        let (files, path) = copied.clone();
        vec![Row::Item(Item::new("Copy path", IconName::Copy, move |_, cx| {
            let whole = files.read(cx).whole(&path);
            cx.write_to_clipboard(ClipboardItem::new_string(whole));
        }))]
    });
    on.on_hover(move |on, _, cx| if *on { look.update(cx, |files, cx| files.look(hovered.clone(), cx)) })
        .tooltip(tip(whole, move |cx| says.read(cx).says(&asked)))
        .on_click(move |_, _, cx| go.update(cx, |files, cx| files.go(path.clone(), line, cx)))
}

pub fn icon(kind: Option<Kind>) -> Icon {
    Icon::new(match kind {
        Some(Kind::Code) => assets::IconName::FileCode,
        Some(Kind::Data) => assets::IconName::FileBraces,
        Some(Kind::Text) => assets::IconName::FileText,
        Some(Kind::Picture) => assets::IconName::Image,
        None => assets::IconName::File,
    })
}

/// `src/cart.rs:42` in a sentence, and a Markdown link to a file.
#[derive(Clone)]
pub struct InFile(pub Entity<Files>);

struct FileNode {
    named: Named,
    /// What a link says in place of the path.
    label: Option<String>,
}

impl MarkdownPlugin for InFile {
    fn name(&self) -> &str {
        "file"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let (named, text) = match node {
            Node::InlineCode(code) => (files::named(&code.value)?, code.value.clone()),
            Node::Link(link) => (files::linked(&link.url)?, node.to_string()),
            _ => return None,
        };
        let same = text.is_empty() || files::named(&text).is_some_and(|said| said.parts().1 == named.parts().1);
        let label = (!same).then(|| text.clone());
        let text = if text.is_empty() { named.path.clone() } else { text };
        Some(MarkdownNode::new("file", FileNode { named, label }).text(text))
    }

    fn render_inline(&self, node: &MarkdownNode, at: &InlineRenderContext, _: &mut Window, cx: &mut App) -> Option<InlineElement> {
        let FileNode { named, label } = node.data()?;
        let (theme, opens) = (cx.theme(), self.0.read(cx).opens(&named.path));
        let shown = shown_path(&named.path);
        let (folder, name) = shown.split_at(shown.len() - named.parts().1.len().min(shown.len()));
        let name = div().min_w_0().truncate().text_color(theme.foreground).child(label.clone().unwrap_or(name.into()));
        // A long folder is cut before the name of the file.
        let folder = (label.is_none() && !folder.is_empty()).then(|| div().min_w_0().flex_shrink(1000.).truncate().child(folder.to_string()));
        let line = named.line.filter(|_| label.is_none()).map(|line| div().flex_none().child(format!(":{line}")));
        let whole = named.line.map_or(shown.clone(), |line| format!("{shown}:{line}"));
        let chip = chip("file", icon(Some(named.kind)), cx)
            // Words are no code.
            .when(label.is_some(), |d| d.font_family(theme.font_family.clone()).text_size(theme::BODY))
            .role(Role::Link)
            .aria_label(whole)
            .child(h_flex().min_w_0().children(folder).child(name).children(line))
            .when(opens, |d| d.cursor_pointer().hover(|d| d.bg(theme.sidebar_accent.blend(theme.list_hover))));
        in_line(at, leads(&self.0, named.path.clone(), named.line, chip).test_support())
    }
}

/// A picture that the agent wrote into its text: alone in a paragraph, where it is shown, or inside a sentence.
#[derive(Clone)]
pub struct InPicture {
    pub files: Entity<Files>,
    pub alone: bool,
}

#[derive(Clone)]
struct PictureNode {
    url: String,
    alt: String,
}

impl PictureNode {
    fn of(node: &Node) -> Option<Self> {
        match node {
            Node::Image(image) => Some(Self { url: image.url.clone(), alt: image.alt.clone() }),
            Node::ImageReference(image) => Some(Self { url: String::new(), alt: image.alt.clone() }),
            Node::Html(html) => {
                let tag = html.value.trim().strip_prefix("<img")?.strip_suffix('>')?;
                let said = |name: &str| {
                    let rest = tag.split_once(&format!(" {name}="))?.1;
                    let quote = rest.chars().next().filter(|c| "\"'".contains(*c))?;
                    Some(rest[1..].split_once(quote)?.0.to_string())
                };
                (!tag.contains('<')).then(|| Self { url: said("src").unwrap_or_default(), alt: said("alt").unwrap_or_default() })
            }
            _ => None,
        }
    }

    fn name(&self) -> String {
        let last = || self.url.split(['?', '#']).next().unwrap_or_default().rsplit(['/', '\\']).next().unwrap_or_default();
        let name = if self.alt.trim().is_empty() { last() } else { &self.alt };
        if name.is_empty() { "Picture".into() } else { shown_path(name) }
    }

    /// In place of a picture that is not shown.
    fn chip(&self, cx: &App) -> Stateful<Div> {
        let (url, web) = (self.url.clone(), super::links::is_web(&self.url));
        let chip = chip("picture", Icon::new(assets::IconName::Image), cx).role(Role::Image).aria_label(self.name()).child(div().min_w_0().child(secret::line("alt", &self.name(), cx)));
        let chip = chip.when(!url.is_empty(), |d| d.tooltip(tip(shown_path(&url), move |_| if web { "Not loaded. Open it in the browser" } else { "Not shown: it is not there, or cannot be read" }.into())));
        chip.when(web, |d| d.cursor_pointer().on_click(move |_, _, cx| cx.open_url(&url)))
    }

    fn show(&self, files: &Entity<Files>, cx: &mut App) -> AnyElement {
        let Some((size, image)) = files.update(cx, |files, cx| files.picture(&self.url, cx)) else {
            return div().flex().child(self.chip(cx)).into_any_element();
        };
        let fits = fit(size, Size { width: theme::MEASURE, height: theme::PICTURE });
        let name = SharedString::from(self.name());
        let place = div().id(ElementId::Name(self.url.clone().into())).role(Role::Image).aria_label(name.clone()).rounded(theme::SURFACE_RADIUS).test_support();
        let Some(image) = image else { return frame(fits, place.bg(cx.theme().muted)) };
        let Some(shot) = files.read(cx).shot(&self.url, name) else { return frame(fits, place) };
        let larger = shot.clone();
        let place = shot.menu(place.cursor_pointer().on_click(move |_, window, cx| larger.enlarge(window, cx)), None);
        frame(fits, place.child(img(image).size_full().rounded(theme::SURFACE_RADIUS)))
    }
}

/// As large as the picture, and in its shape where the text is narrower. In one box alone, the height would be that of the full width.
fn frame(fits: Size<Pixels>, place: impl Styled + IntoElement) -> AnyElement {
    div().w_full().max_w(fits.width).child(place.w_full().aspect_ratio(fits.width / fits.height)).into_any_element()
}

impl MarkdownPlugin for InPicture {
    fn is_block(&self) -> bool {
        self.alone
    }

    fn name(&self) -> &str {
        if self.alone { "picture" } else { "picture-in-line" }
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let found = match node {
            Node::Paragraph(paragraph) if self.alone => {
                let blank = |node: &&Node| matches!(node, Node::Break(_)) || matches!(node, Node::Text(text) if text.value.trim().is_empty());
                paragraph.children.iter().filter(|node| !blank(node)).map(PictureNode::of).collect::<Option<Vec<_>>>()?
            }
            node => vec![PictureNode::of(node)?],
        };
        let source = cx.node_source(node).unwrap_or_default().to_string();
        let label = found.iter().map(PictureNode::name).collect::<Vec<_>>().join(", ");
        (!found.is_empty()).then(|| MarkdownNode::new(self.name().to_string(), found).text(source).accessibility_label(label))
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let found = node.data::<Vec<PictureNode>>().cloned().unwrap_or_default();
        v_flex().w_full().items_start().gap(theme::CLOSE).children(found.iter().map(|picture| picture.show(&self.files, cx)).collect::<Vec<_>>())
    }

    fn render_inline(&self, node: &MarkdownNode, at: &InlineRenderContext, _: &mut Window, cx: &mut App) -> Option<InlineElement> {
        in_line(at, node.data::<Vec<PictureNode>>()?.first()?.chip(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;
    use gpui_kit::component::WindowExt as _;
    use std::path::PathBuf;

    #[gpui_kit::test]
    fn only_pictures_on_the_disk_are_shown(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("agentmind-shown-{}", std::process::id()));
        let folder = root.join("shop");
        std::fs::create_dir_all(&folder).unwrap();
        for at in [root.join("out.png"), folder.join("in.png")] {
            image::RgbaImage::new(40, 20).save(at).unwrap();
        }
        let files = cx.update(|cx| cx.new(|_| Files::default()));
        let mut shown = |folder: Option<PathBuf>, url: &str| {
            files.update(cx, |files, cx| {
                files.open(folder.map(Root::Here), None, cx);
                files.prepare(url, cx);
            });
            cx.run_until_parked();
            files.update(cx, |files, cx| files.picture(url, cx).map(|(size, _)| size))
        };
        assert_eq!(shown(Some(folder.clone()), "in.png"), Some(size(px(40.), px(20.))));
        assert_eq!(shown(None, "in.png"), None, "no folder is known");
        assert!(shown(Some(folder.clone()), "../out.png").is_some());
        for url in ["https://a.example/in.png", "file:///in.png", "data:image/png;base64,AA==", "none.png"] {
            assert_eq!(shown(Some(folder.clone()), url), None, "{url}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    #[gpui_kit::test]
    fn pictures_on_another_computer_are_asked_for_again_later(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-asked-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let backend = Arc::new(Backend::open(agentmind_engine::Folders { data: data.clone(), ..Default::default() }).unwrap());
        let files = cx.update(|cx| cx.new(|_| Files::default()));
        let mut ask = |computer: Option<&str>| {
            files.update(cx, |files, cx| {
                files.open(None, computer.map(Into::into), cx);
                files.prepare_sent(7, &backend, cx);
                files.prepare_sent(8, &backend, cx);
                assert_eq!(files.sent.values().filter(|small| small.reading).count(), if computer.is_some() { 1 } else { 2 }, "one at a time from there");
            });
            cx.run_until_parked();
            files.update(cx, |files, cx| {
                files.prepare_sent(7, &backend, cx);
                (files.sent[&7].pictures.is_some(), files.asking)
            })
        };
        // The graph has no such message. Here that is known, and there it can come later.
        assert_eq!([ask(None), ask(Some("Ana's Mac"))], [(true, false), (false, false)]);
        drop(backend);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[gpui_kit::test]
    fn a_picture_that_comes_later_is_shown_when_it_is_looked_at_again(cx: &mut TestAppContext) {
        let folder = std::env::temp_dir().join(format!("agentmind-later-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (file, long_ago) = (folder.join("late.png"), Instant::now().checked_sub(AGAIN * 2).unwrap());
        // Half of it, as while the agent writes it.
        std::fs::write(&file, b"\x89PNG\r\n\x1a\n").unwrap();
        let files = cx.update(|cx| cx.new(|_| Files::default()));
        files.update(cx, |files, cx| files.open(Some(Root::Here(folder.clone())), None, cx));
        let mut look = |ago: bool| {
            files.update(cx, |files, cx| {
                if ago {
                    files.failed.values_mut().for_each(|at| *at = long_ago);
                    files.sent.values_mut().for_each(|small| small.asked = Some(long_ago));
                }
                files.picture("late.png", cx);
                let file = file.clone();
                files.prepare_these(7, move || Some(vec![Sent::File(file)]), cx);
            });
            cx.run_until_parked();
            files.update(cx, |files, cx| (files.picture("late.png", cx).is_some(), files.sent[&7].whole()))
        };
        assert_eq!(look(false), (false, false));
        image::RgbaImage::new(40, 20).save(&file).unwrap();
        assert_eq!([look(false), look(true)], [(false, false), (true, true)], "not at every drawing");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[gpui_kit::test]
    fn a_picture_opens_also_beside_another_message_with_one(cx: &mut TestAppContext) {
        struct Page(Entity<Files>, Arc<Backend>);
        impl Render for Page {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                v_flex().w(px(400.)).items_start().children([7, 8].map(|message| sent_pictures(&self.0, &self.1, message, 1, cx)))
            }
        }
        let data = std::env::temp_dir().join(format!("agentmind-beside-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let backend = Arc::new(Backend::open(agentmind_engine::Folders { data: data.clone(), ..Default::default() }).unwrap());
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        let files = cx.update(|cx| cx.new(|_| Files::default()));
        for message in [7, 8] {
            let png = png.clone();
            files.update(cx, |files, cx| files.prepare_these(message, move || Some(vec![Sent::Bytes(png)]), cx));
        }
        cx.run_until_parked();
        let (_, cx) = cx.add_window_view(|window, cx| {
            let page = cx.new(|_| Page(files, backend));
            gpui_kit::component::Root::new(page, window, cx)
        });
        // The lower one: the upper one must not take the end of its click.
        cx.simulate_click(Point { x: px(10.), y: px(110.) }, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1, "the graph has no such message, and that is said");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[gpui_kit::test]
    fn a_picture_leaves_no_empty_place_below_it(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        for (wide, height) in [(700., 300.), (400., 240.)] {
            cx.draw(Point::default(), size(px(wide), px(900.)), |_, _| {
                v_flex().w_full().child(v_flex().w_full().items_start().child(frame(size(px(500.), px(300.)), div()))).child(div().debug_selector(|| "below".into()).h(px(10.)))
            });
            assert_eq!(cx.debug_bounds("below").unwrap().top(), px(height), "{wide}");
        }
    }

    #[gpui_kit::test]
    fn small_pictures_far_from_the_screen_leave_and_come_back(cx: &mut TestAppContext) {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        let files = cx.update(|cx| cx.new(|_| Files::default()));
        let look = |message: i64, cx: &mut TestAppContext| {
            let png = png.clone();
            files.update(cx, |files, cx| {
                files.sent.values_mut().for_each(|small| small.near = small.near.and_then(|near| near.checked_sub(DRAWN * 2)));
                files.prepare_these(message, move || Some(vec![Sent::Bytes(png)]), cx);
            });
            cx.run_until_parked();
            files.read_with(cx, |files, _| (files.sent[&0].known, files.sent[&0].whole(), files.sent.values().filter(|small| small.whole()).count()))
        };
        let last = SMALL_KEPT as i64;
        let seen: Vec<_> = (0..=last).map(|message| look(message, cx)).collect();
        assert_eq!([seen[SMALL_KEPT - 1], seen[SMALL_KEPT]], [(true, true, SMALL_KEPT), (true, false, SMALL_KEPT)]);
        assert_eq!(look(0, cx), (true, true, SMALL_KEPT));
    }
}
