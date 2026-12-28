//! The files and pictures that an agent names in its text, on this computer or on another one of the same person. Which of
//! them open, `agentmind_engine::files` says, and nothing is fetched from the internet.

mod in_chat;
mod in_text;

use super::parts;
use super::picture::{Shot, with_menu};
use super::popup::{Item, Row};
use crate::theme;
use agentmind_desktop::app::{App as Backend, shown_path};
use agentmind_desktop::files::{self, Kind, Root};
use agentmind_desktop::pictures::{self, Sent};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
pub use in_chat::{Place, Spot, Which};
pub use in_text::{InFile, InPicture, in_line};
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

/// Whose small pictures these are.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Whose {
    /// A message of a person. Below zero it is one that no agent has written down yet.
    Message(i64),
    /// A step: the session or sub-agent, and the agent's id of the step.
    Step(Arc<(String, String)>),
}

impl Whose {
    fn read(&self, backend: &Backend) -> Result<Option<Vec<Sent>>, String> {
        match self {
            Self::Message(message) => backend.pictures(*message),
            Self::Step(step) => backend.step_pictures(&step.0, &step.1).map(Some),
        }
    }

    fn pending(&self) -> bool {
        matches!(self, Self::Message(..0))
    }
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
    /// The small pictures of the person's messages, and those that came back from steps.
    small: HashMap<Whose, Small>,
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
        let sent = std::mem::take(&mut self.small).into_values().filter_map(|small| small.pictures).flatten().flatten();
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

    /// Where a text or a picture of a conversation stands.
    pub fn spot(&self, backend: &Arc<Backend>, session: String, message: i64) -> Spot {
        Spot { backend: backend.clone(), at: self.at.clone(), session, message }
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
        let found = self
            .at
            .as_ref()
            .and_then(Root::folder)
            .zip(self.there.get(path).and_then(|there| there.as_ref().ok()?.as_ref()));
        // The parts anew, because Windows has its own separator.
        found.map_or(path.into(), |(folder, inner)| {
            folder.join(inner).components().collect::<std::path::PathBuf>().to_string_lossy().into_owned()
        })
    }

    /// What a click does, in words.
    fn says(&self, path: &str) -> String {
        match self.there.get(path) {
            _ if self.changes_of(path).is_some() => "Show its changes".into(),
            Some(Ok(Some(_))) => "Show the file".into(),
            Some(Ok(None)) => "It is not there, or does not open here".into(),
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
        let (Some(at), Some(named)) = (self.at.clone(), named) else { return };
        let from = self.from.clone();
        let (url, asked) = (url.to_string(), Instant::now());
        self.pictures.entry(url.clone()).or_default();
        self.failed.remove(&url);
        cx.spawn(async move |this, cx| {
            let of = at.clone();
            let image =
                cx.background_spawn(async move { pictures::load(&of.picture(&from, &named.path).ok()?, ROOM) }).await;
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
        let mut held: Vec<&mut Picture> =
            self.pictures.values_mut().flatten().filter(|picture| picture.image.is_some()).collect();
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
        self.prepare_these(
            Whose::Message(message),
            move || {
                backend
                    .pictures(message)
                    .map_or(if there { None } else { Some(Vec::new()) }, |found| Some(found.unwrap_or_default()))
            },
            cx,
        );
    }

    /// The same for what came back from a step.
    pub fn prepare_step(&mut self, step: &Whose, backend: &Arc<Backend>, cx: &mut Context<Self>) {
        let (step, backend) = (step.clone(), backend.clone());
        self.prepare_these(step.clone(), move || Some(step.read(&backend).ok().flatten().unwrap_or_default()), cx);
    }

    /// The same for one that no agent has written down yet, by the copies that its text names.
    pub fn prepare_pending(&mut self, key: i64, text: String, backend: &Arc<Backend>, cx: &mut Context<Self>) {
        let backend = backend.clone();
        self.prepare_these(
            Whose::Message(key),
            move || {
                Some(backend.copies(&text).into_iter().map(|(_, copy)| copy.map_or(Sent::Gone, Sent::File)).collect())
            },
            cx,
        );
    }

    /// Nothing from `find` when nobody knows them yet.
    fn prepare_these(
        &mut self,
        whose: Whose,
        find: impl FnOnce() -> Option<Vec<Sent>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let (now, there) = (Instant::now(), self.computer.is_some() && !whose.pending());
        let small = self.small.entry(whose.clone()).or_default();
        small.near = Some(now);
        if small.reading || small.whole() || small.asked.is_some_and(|at| at + AGAIN > now) || there && self.asking {
            return;
        }
        (small.reading, small.asked) = (true, Some(now));
        self.asking |= there;
        cx.spawn(async move |this, cx| {
            let read = async move {
                find().map(|found| found.iter().map(|picture| pictures::load(picture, [SMALL; 2])).collect::<Vec<_>>())
            };
            let read = cx.background_spawn(read).await;
            let _ = this.update(cx, |this, cx| {
                // Another session may be here.
                let Some(small) = this.small.get_mut(&whose) else { return };
                small.reading = false;
                if there {
                    this.asking = false;
                }
                if let Some(read) = read {
                    small.known = true;
                    small
                        .pictures
                        .replace(read)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .for_each(|old| cx.drop_image(old, None));
                    this.forget_small(now, cx);
                    // Those of a step have their places from the start.
                    if let Whose::Message(message) = whose {
                        cx.emit(PictureRead(Some(message)));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets go of the small ones that were near the screen the longest time ago, when there are too many.
    fn forget_small(&mut self, now: Instant, cx: &mut Context<Self>) {
        let count = |small: &Small| small.pictures.iter().flatten().flatten().count();
        let mut held: usize = self.small.values().map(count).sum();
        while held > SMALL_KEPT {
            // Those that no agent has written down yet are only prepared once.
            let far = self.small.iter_mut().filter(|(key, small)| {
                !key.pending() && small.pictures.is_some() && small.near.is_some_and(|near| near + DRAWN < now)
            });
            let Some((_, oldest)) = far.min_by_key(|(_, small)| small.near) else { return };
            held -= count(oldest);
            oldest.asked = None;
            oldest.pictures.take().into_iter().flatten().flatten().for_each(|old| cx.drop_image(old, None));
        }
    }

    /// A picture that an agent wrote into its text.
    fn shot(&self, url: &str, name: SharedString) -> Option<Shot> {
        named_shot(self.at.as_ref()?, &self.from, url, name)
    }

    /// The size of a picture that can be shown, and itself once it was read.
    fn picture(&mut self, url: &str, cx: &mut Context<Self>) -> Option<(Size<Pixels>, Option<Arc<RenderImage>>)> {
        let mut away = false;
        let known = self.pictures.get_mut(url).map(|picture| {
            picture.as_mut().map(|picture| {
                away = picture.image.is_none() && picture.drawn + DRAWN < Instant::now();
                picture.drawn = Instant::now();
                (picture.size, picture.image.clone())
            })
        });
        let failed = self.failed.get(url);
        if known.is_none() || failed.is_some_and(|at| at.elapsed() > AGAIN) || failed.is_none() && away {
            self.read(url, cx);
        }
        known.flatten()
    }
}

/// The picture that a text in the file `from` names.
fn named_shot(at: &Root, from: &str, url: &str, name: SharedString) -> Option<Shot> {
    let (at, from, named) = (at.clone(), from.to_string(), files::linked(url)?);
    Some(Shot::new(name, at.folder().is_some(), move || at.picture(&from, &named.path)))
}

/// What the picture at `ix` of so many is called, which have no names.
fn label(ix: usize, count: usize) -> String {
    if count == 1 { "Picture".into() } else { format!("Picture {} of {count}", ix + 1) }
}

/// One of these pictures.
fn shot(backend: &Arc<Backend>, (whose, ix): (&Whose, usize), name: String) -> Shot {
    let (backend, whose) = (backend.clone(), whose.clone());
    Shot::new(name, false, move || {
        Ok(whose.read(&backend)?.and_then(|found| found.into_iter().nth(ix)).unwrap_or(Sent::Gone))
    })
}

/// The `count` pictures that a person sent with a message, or that came back from a step. Each has its place from the start, so nothing jumps. Those on
/// another computer are words until it gave them. `spot` is where they stand.
pub fn small_pictures(files: &Entity<Files>, spot: &Spot, whose: &Whose, count: usize, cx: &App) -> Stateful<Div> {
    // Else the pictures of two messages have the same ids, and one takes the clicks of the other.
    let row = h_flex().id(ElementId::from(format!("pictures-{whose:?}"))).flex_wrap().gap(theme::CLOSE);
    let read = files.read(cx).small.get(whose);
    if let Some(computer) = files
        .read(cx)
        .computer
        .as_ref()
        .filter(|_| matches!(whose, Whose::Message(0..)) && !read.is_some_and(|read| read.known))
    {
        let what = if count == 1 { "Picture".into() } else { format!("{count} pictures") };
        let words = format!("{what} on {}", shown_path(computer));
        return row.child(
            chip("sent", Icon::new(assets::IconName::Image), cx)
                .max_w_full()
                .font_family(cx.theme().font_family.clone())
                .child(div().min_w_0().truncate().child(words)),
        );
    }
    let read = read.and_then(|read| read.pictures.as_ref());
    row.children((0..count).map(|ix| {
        let label = label(ix, count);
        let tile = v_flex()
            .id(("sent", ix))
            .role(Role::Image)
            .aria_label(label.clone())
            .test_support()
            .flex_none()
            .size(theme::SENT)
            .rounded(theme::SURFACE_RADIUS)
            .overflow_hidden();
        let tile = tile.bg(cx.theme().muted).items_center().justify_center().gap(theme::TIGHT);
        match read.map(|read| read.get(ix).cloned().flatten()) {
            None => tile,
            Some(Some(image)) => {
                let shot = shot(&spot.backend, (whose, ix), label).among(spot, Which::Of(whose.clone(), ix));
                let open = shot.clone();
                // It can be read again once the agent has written it down.
                tile.when(!whose.pending(), |d| {
                    let d = parts::reached(d, cx).cursor_pointer();
                    shot.menu(d.on_click(move |_, window, cx| open.enlarge(window, cx)), None)
                })
                .child(img(image).size_full().object_fit(ObjectFit::Cover).rounded(theme::SURFACE_RADIUS))
            }
            Some(None) => {
                let quiet = cx.theme().muted_foreground;
                let tile =
                    tile.aria_label(format!("{label}, cannot be shown")).text_size(theme::SMALL).text_color(quiet);
                let why = tip("This picture cannot be shown".into(), |_| {
                    "It is no longer there, or is of a kind that AgentMind cannot read".into()
                });
                tile.tooltip(why)
                    .child(Icon::new(assets::IconName::Image).with_size(theme::SMALL_ICON))
                    .child("Not shown")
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

/// The whole path or address, and what a click does.
fn tip(whole: String, says: impl Fn(&App) -> String + 'static) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let whole = SharedString::from(whole);
    move |window, cx| {
        let (whole, says) = (whole.clone(), says(cx));
        let tip = Tooltip::element(move |_, cx| {
            let quiet = cx.theme().muted_foreground;
            v_flex()
                .max_w(theme::DIALOG_WIDTH)
                .child(whole.clone())
                .when(!says.is_empty(), |d| d.child(div().text_color(quiet).child(says.clone())))
        });
        tip.build(window, cx)
    }
}

/// What names a file: the pointer on it says what a click does, and the click does it.
pub fn leads(files: &Entity<Files>, path: String, line: Option<u32>, on: Stateful<Div>, cx: &App) -> Stateful<Div> {
    let shown = shown_path(&path);
    let whole = line.map_or(shown.clone(), |line| format!("{shown}:{line}"));
    let look = files.clone();
    let says = files.clone();
    let go = files.clone();
    let hovered = path.clone();
    let asked = path.clone();
    let copied = (files.clone(), path.clone());
    let on = with_menu(parts::reached(on, cx), "File", None, move || {
        let (files, path) = copied.clone();
        vec![Row::Item(Item::new("Copy path", IconName::Copy, move |_, cx| {
            let whole = files.read(cx).whole(&path);
            cx.write_to_clipboard(ClipboardItem::new_string(whole));
        }))]
    });
    on.on_hover(move |on, _, cx| {
        if *on {
            look.update(cx, |files, cx| files.look(hovered.clone(), cx))
        }
    })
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

#[cfg(test)]
mod tests;
