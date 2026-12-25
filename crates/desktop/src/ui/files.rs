//! The files and pictures that an agent names in its text. Only what lies below the session's folder is ever read or
//! opened, on this computer or on another one of the same person, and nothing is fetched from the internet.

use super::secret;
use crate::theme;
use agentmind_desktop::app::{App as Backend, shown_path};
use agentmind_desktop::files::{self, Kind, LONGEST, Named, Root};
use agentmind_desktop::pictures::{self, Sent};
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::text::{InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast::Node};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// So many pictures stay in memory, and more only while they are on the screen.
const KEPT: usize = 12;
/// What is on the screen was drawn within this time of anything new.
const DRAWN: Duration = Duration::from_secs(1);
/// The longest side in memory of a small one, which fills `theme::SENT` on a sharp screen also when it is not square.
const SMALL: u32 = 320;

/// A teammate's computer that did not give its pictures is asked again after this time.
const AGAIN: Duration = Duration::from_secs(10);

/// Someone wants to see what became of a file that the session changed.
pub struct ShowChanged(pub String);

/// Someone wants to read any other file below the session's folder, at a line.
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
    /// None while it is read, and for good when it cannot be shown.
    pictures: HashMap<String, Option<Picture>>,
    /// The teammate's computer that the session is on.
    computer: Option<String>,
    /// The small pictures of the person's messages that were on the screen. None while they are read, and None for one that
    /// cannot be shown.
    // shortcut: they stay until another session opens, about 0.3 MB each, let go of old ones if a session ever has thousands.
    sent: HashMap<i64, Option<Vec<Option<Arc<RenderImage>>>>>,
    /// A teammate's computer is asked for those of one message at a time.
    asking: bool,
    /// When it did not give those of a message.
    missed: HashMap<i64, Instant>,
    /// Reads one to show it larger.
    larger: Option<Task<()>>,
}

struct Picture {
    size: Size<Pixels>,
    /// None when others took its place.
    image: Option<Arc<RenderImage>>,
    drawn: Instant,
}

impl EventEmitter<ShowChanged> for Files {}
impl EventEmitter<ShowFile> for Files {}
impl EventEmitter<PictureRead> for Files {}

impl Files {
    /// `computer` is the name of the teammate's computer that the session is on.
    pub fn open(&mut self, at: Option<Root>, computer: Option<String>, cx: &mut Context<Self>) {
        let sent = std::mem::take(&mut self.sent).into_values().flatten().flatten().flatten();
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

    /// What a click does, in words.
    fn says(&self, path: &str) -> String {
        match self.there.get(path) {
            _ if self.changes_of(path).is_some() => "Show its changes".into(),
            Some(Ok(Some(_))) => "Show the file".into(),
            Some(Ok(None)) => "Not in the folder of this session".into(),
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
            return cx.emit(ShowChanged(path));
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
                    (Some(path), _) => cx.emit(ShowChanged(path)),
                    (None, Ok(Some(path))) => cx.emit(ShowFile { path, line }),
                    _ => cx.notify(),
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
        cx.spawn(async move |this, cx| {
            let of = at.clone();
            let image = cx.background_spawn(async move { of.picture(&from, &named.path) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(image) = image.filter(|_| this.at == Some(at)) else { return };
                let size = image.size(0).map(|side| px(side.0 as f32));
                this.pictures.insert(url, Some(Picture { size, image: Some(image), drawn: asked }));
                this.forget(asked, cx);
                cx.emit(PictureRead(None));
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets go of the picture that was not drawn for the longest time, when there are too many.
    fn forget(&mut self, now: Instant, cx: &mut Context<Self>) {
        let mut held: Vec<&mut Picture> = self.pictures.values_mut().flatten().filter(|picture| picture.image.is_some()).collect();
        if held.len() > KEPT
            && let Some(oldest) = held.iter_mut().min_by_key(|picture| picture.drawn).filter(|oldest| oldest.drawn + DRAWN < now)
            && let Some(image) = oldest.image.take()
        {
            cx.drop_image(image, None);
        }
    }

    /// Reads the pictures of a person's message that will soon be on the screen.
    pub fn prepare_sent(&mut self, message: i64, backend: &Arc<Backend>, cx: &mut Context<Self>) {
        let (backend, there) = (backend.clone(), self.computer.is_some());
        if there && (self.asking || self.sent.contains_key(&message) || self.missed.get(&message).is_some_and(|at| at.elapsed() < AGAIN)) {
            return;
        }
        self.asking = there;
        self.prepare_these(message, move || backend.pictures(message).map_or(if there { None } else { Some(Vec::new()) }, |found| Some(found.unwrap_or_default())), cx);
    }

    /// The same for one that no agent has written down yet, by the copies that its text names.
    pub fn prepare_pending(&mut self, key: i64, text: String, backend: &Arc<Backend>, cx: &mut Context<Self>) {
        let backend = backend.clone();
        self.prepare_these(key, move || Some(backend.copies(&text).into_iter().map(|(_, copy)| copy.map_or(Sent::Gone, Sent::File)).collect()), cx);
    }

    /// Without an answer from `find` it is as if nobody had asked.
    fn prepare_these(&mut self, message: i64, find: impl FnOnce() -> Option<Vec<Sent>> + Send + 'static, cx: &mut Context<Self>) {
        if self.sent.contains_key(&message) {
            return;
        }
        self.sent.insert(message, None);
        cx.spawn(async move |this, cx| {
            let read = async move { find().map(|found| found.iter().map(|picture| load(picture, SMALL)).collect::<Vec<_>>()) };
            let read = cx.background_spawn(read).await;
            let _ = this.update(cx, |this, cx| {
                // Another session may be here.
                let Some(waits) = this.sent.get_mut(&message) else { return };
                if message >= 0 {
                    this.asking = false;
                }
                if read.is_some() {
                    *waits = read;
                    cx.emit(PictureRead(Some(message)));
                } else {
                    this.sent.remove(&message);
                    this.missed.insert(message, Instant::now());
                }
                cx.notify();
            });
        })
        .detach();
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
        if known.is_none() || matches!(known, Some(Some((_, _, true)))) {
            self.read(url, cx);
        }
        known.flatten().map(|(size, image, _)| (size, image))
    }
}

fn load(picture: &Sent, longest: u32) -> Option<Arc<RenderImage>> {
    match picture {
        Sent::Bytes(bytes) => pictures::decode(bytes, longest),
        Sent::File(path) => pictures::read(path, longest),
        Sent::Gone => None,
    }
}

/// The `count` pictures that a person sent with a message. Each has its place from the start, so nothing jumps. Those on
/// another computer are words until it gave them.
pub fn sent_pictures(files: &Entity<Files>, backend: &Arc<Backend>, message: i64, count: usize, cx: &App) -> Div {
    let row = h_flex().max_w(relative(0.82)).flex_wrap().justify_end().gap(theme::CLOSE);
    let read = files.read(cx).sent.get(&message).and_then(Option::as_ref);
    if let Some(computer) = files.read(cx).computer.as_ref().filter(|_| message >= 0 && read.is_none()) {
        let what = if count == 1 { "Picture".into() } else { format!("{count} pictures") };
        let words = format!("{what} on {}", shown_path(computer));
        return row.child(chip("sent", Icon::new(assets::IconName::Image), cx).max_w_full().font_family(cx.theme().font_family.clone()).child(div().min_w_0().truncate().child(words)));
    }
    row.children((0..count).map(|ix| {
        let label = if count == 1 { "Picture".into() } else { format!("Picture {} of {count}", ix + 1) };
        let tile = v_flex().id(("sent", ix)).role(Role::Image).aria_label(label.clone()).test_support().flex_none().size(theme::SENT).rounded(theme::SURFACE_RADIUS).overflow_hidden();
        let tile = tile.bg(cx.theme().muted).items_center().justify_center().gap(theme::TIGHT);
        match read.map(|read| read.get(ix).cloned().flatten()) {
            None => tile,
            Some(Some(image)) => {
                let (files, backend) = (files.clone(), backend.clone());
                let open = move |_: &ClickEvent, window: &mut Window, cx: &mut App| enlarge_sent(&files, &backend, (message, ix), label.clone().into(), window, cx);
                // It can be read again once the agent has written it down.
                tile.when(message >= 0, |d| d.cursor_pointer().on_click(open)).child(img(image).size_full().object_fit(ObjectFit::Cover).rounded(theme::SURFACE_RADIUS))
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

/// Reads it again, because only a small one is kept.
fn enlarge_sent(files: &Entity<Files>, backend: &Arc<Backend>, (message, ix): (i64, usize), name: SharedString, window: &mut Window, cx: &mut App) {
    let backend = backend.clone();
    let read = cx.background_spawn(async move { load(backend.pictures(message).ok()??.get(ix)?, LONGEST) });
    let task = window.spawn(cx, async move |cx| {
        if let Some(image) = read.await {
            let _ = cx.update(|window, cx| enlarge(image, name, window, cx));
        }
    });
    files.update(cx, |files, _| files.larger = Some(task));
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
    let (hovered, asked) = (path.clone(), path.clone());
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
        let chip = chip.when(!url.is_empty(), |d| d.tooltip(tip(shown_path(&url), move |_| if web { "Not loaded. Open it in the browser".into() } else { String::new() })));
        chip.when(web, |d| d.cursor_pointer().on_click(move |_, _, cx| cx.open_url(&url)))
    }

    fn show(&self, files: &Entity<Files>, cx: &mut App) -> AnyElement {
        let Some((size, image)) = files.update(cx, |files, cx| files.picture(&self.url, cx)) else {
            return div().flex().child(self.chip(cx)).into_any_element();
        };
        let fits = fit(size, Size { width: theme::MEASURE, height: theme::PICTURE });
        let name = SharedString::from(self.name());
        let place = div().id(ElementId::Name(self.url.clone().into())).role(Role::Image).aria_label(name.clone()).rounded(theme::SURFACE_RADIUS).test_support();
        // It keeps its shape where the text is narrower.
        let place = place.w_full().max_w(fits.width).aspect_ratio(size.width / size.height);
        let Some(image) = image else { return place.bg(cx.theme().muted).into_any_element() };
        let larger = image.clone();
        let place = place.cursor_pointer().on_click(move |_, window, cx| enlarge(larger.clone(), name.clone(), window, cx));
        place.child(img(image).size_full().rounded(theme::SURFACE_RADIUS)).into_any_element()
    }
}

/// As large as it is, or as the room allows.
fn fit(size: Size<Pixels>, room: Size<Pixels>) -> Size<Pixels> {
    let part = (room.width / size.width).min(room.height / size.height).min(1.);
    size.map(|side| side * part)
}

pub fn enlarge(image: Arc<RenderImage>, name: SharedString, window: &mut Window, cx: &mut App) {
    let size = image.size(0).map(|side| px(side.0 as f32));
    window.open_dialog(cx, move |dialog, window, _| {
        let around = theme::HEADER * 2.;
        let fits = fit(size, window.viewport_size().map(|side| (side - around).max(px(1.))));
        let shown = div().id("larger").role(Role::Image).aria_label(name.clone()).w(fits.width).h(fits.height).child(img(image.clone()).size_full().rounded(theme::SURFACE_RADIUS));
        dialog.entrance(DialogEntrance::Fade).w(fits.width).p_0().border_0().rounded(theme::SURFACE_RADIUS).centered().close_button(false).child(shown.on_click(|_, window, cx| window.close_dialog(cx)))
    });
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
    use std::path::PathBuf;

    #[gpui_kit::test]
    fn only_pictures_below_the_folder_are_shown(cx: &mut TestAppContext) {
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
        for url in ["../out.png", "https://a.example/in.png", "file:///in.png", "data:image/png;base64,AA==", "none.png"] {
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
                assert_eq!(files.sent.len(), if computer.is_some() { 1 } else { 2 }, "one at a time from there");
            });
            cx.run_until_parked();
            files.update(cx, |files, cx| {
                files.prepare_sent(7, &backend, cx);
                (files.sent.contains_key(&7), files.asking)
            })
        };
        // The graph has no such message. Here that is the end, and there it can come later.
        assert_eq!([ask(None), ask(Some("Ana's Mac"))], [(true, false), (false, false)]);
        drop(backend);
        std::fs::remove_dir_all(data).unwrap();
    }
}
