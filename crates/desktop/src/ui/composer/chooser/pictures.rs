//! A picture stands above the text, and any other file is a chip in the sentence, like one from the project.

use super::{Chooser, Target, looks, token};
use crate::theme;
use crate::ui::OpenSkill;
use crate::ui::parts;
use crate::ui::picture::Shot;
use agentmind_desktop::app::App as Backend;
use agentmind_desktop::app::MAX_BYTES;
use agentmind_desktop::drafts::Named;
use agentmind_desktop::mention;
use agentmind_desktop::pictures::{self, MOST, Paste, Sent, taken, with, with_pastes};
use agentmind_desktop::task::too_long;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputContent, InputEvent};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How long the box says why something was not added.
const SAID: Duration = Duration::from_secs(6);
/// The longest side of a small one in memory. It fills its place also when it is not square.
const SMALL: u32 = 240;

/// A pasted text with more letters than this stands above the words, as in Codex.
const LONG: usize = 5000;

pub enum Source {
    Path(PathBuf),
    Bytes(Vec<u8>),
    /// A long one that was pasted.
    Text(String),
}

#[derive(Default)]
pub(super) struct Pictures {
    held: Vec<Held>,
    pastes: Vec<Paste>,
    /// The words that stood in the box when the last one was pasted, and its copy. Undo takes it away from there.
    pasted: Option<(SharedString, String)>,
    /// The box of each session that something is being copied for, and None for a new task.
    adding: Vec<Option<String>>,
    /// Those of an earlier message that stands in the box.
    pub(super) coming: Option<Task<()>>,
    /// So many times the text tells a change that nobody typed.
    pub(super) untyped: usize,
    note: Option<SharedString>,
    quiet: Option<Task<()>>,
}

struct Held {
    path: String,
    image: Option<Arc<RenderImage>>,
}

enum Added {
    Picture(Held),
    /// As the agent names it.
    File(String),
    Paste(Paste),
    /// A pasted text that cannot be a file, and why. It fits into the box.
    Words(String, String),
}

impl Chooser {
    /// Returns the words for the field, and their length.
    pub fn show(&mut self, text: &str, cx: &mut Context<Self>) -> (InputContent, usize) {
        let (words, paths) = taken(text);
        let (words, pastes) = pictures::pastes(&self.shared.backend.placed(&words));
        (self.walk, self.pictures.coming) = (None, None);
        (self.pictures.pastes, self.pictures.pasted) = (pastes, None);
        let mut before = std::mem::take(&mut self.pictures.held);
        let known = |path: String| {
            before
                .iter()
                .position(|held| held.path == path)
                .map(|ix| before.swap_remove(ix))
                .unwrap_or(Held { path, image: None })
        };
        self.pictures.held = paths.into_iter().map(known).collect();
        before.into_iter().filter_map(|held| held.image).for_each(|image| cx.drop_image(image, None));
        self.pictures.note = None;
        self.load(cx);
        // The field gets the words only now, and tells no change then.
        let this = cx.entity();
        cx.defer(move |cx| this.update(cx, |this, cx| this.looks = looks::color(&this.text, cx)));
        (self.content(words.clone()), words.len())
    }

    pub fn whole(&self, cx: &App) -> String {
        with(&with_pastes(&self.text.read(cx).value(), &self.pictures.pastes), &self.paths())
    }

    fn paths(&self) -> Vec<String> {
        self.pictures.held.iter().map(|held| held.path.clone()).collect()
    }

    #[cfg(test)]
    pub fn has_pictures(&self) -> bool {
        !self.pictures.held.is_empty()
    }

    /// What is still being copied would be missing.
    pub fn adding(&self) -> bool {
        self.pictures.coming.is_some() || self.pictures.adding.contains(&self.session())
    }

    /// Why something was not added, or that the text is too long to be sent.
    pub fn note(&self, cx: &App) -> Option<SharedString> {
        self.pictures.note.clone().or_else(|| too_long(&self.whole(cx)).map(SharedString::from))
    }

    fn tell(&mut self, why: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.pictures.note = Some(why.into());
        self.pictures.quiet = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAID).await;
            let _ = this.update(cx, |this, cx| {
                this.pictures.note = None;
                this.changed(cx);
            });
        }));
        self.changed(cx);
    }

    /// The page of the box saves the draft and draws itself anew, as after typing.
    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        self.pictures.untyped += 1;
        self.text.update(cx, |_, cx| cx.emit(InputEvent::Change));
        cx.notify();
    }

    pub(super) fn hold(&mut self, copies: Vec<String>, cx: &mut Context<Self>) {
        self.pictures.held.extend(copies.into_iter().map(|path| Held { path, image: None }));
        self.load(cx);
    }

    pub(super) fn came(&mut self, gone: bool, cx: &mut Context<Self>) {
        if gone { self.tell("A picture is no longer here", cx) } else { self.changed(cx) }
    }

    /// A copy that is gone leaves the box.
    fn load(&mut self, cx: &mut Context<Self>) {
        if self.pictures.held.iter().all(|held| held.image.is_some()) && self.pictures.pastes.is_empty() {
            return;
        }
        let (backend, text) = (self.shared.backend.clone(), with("", &self.paths()));
        let pastes = self.pictures.pastes.clone();
        cx.spawn(async move |this, cx| {
            let read = async move {
                let copies = backend.copies(&text).into_iter();
                let read: Vec<_> =
                    copies.map(|(path, copy)| (path, copy.map(|copy| pictures::read(&copy, SMALL)))).collect();
                let lost = pastes.into_iter().filter(|paste| backend.pasted(&paste.path, 0).is_err());
                (read, lost.collect::<Vec<_>>())
            };
            let (read, lost) = cx.background_spawn(read).await;
            let _ = this.update(cx, |this, cx| {
                let mut gone = false;
                for (path, copy) in read {
                    let Some(ix) = this.pictures.held.iter().position(|held| held.path == path) else { continue };
                    match copy {
                        Some(image) => this.pictures.held[ix].image = image,
                        None => {
                            this.pictures.held.remove(ix);
                            gone = true;
                        }
                    }
                }
                let before = this.pictures.pastes.len();
                this.pictures.pastes.retain(|paste| !lost.contains(paste));
                if this.pictures.pastes.len() < before {
                    return this.tell("A pasted text is no longer here", cx);
                }
                this.came(gone, cx);
            });
        })
        .detach();
    }

    pub fn away(&self) -> bool {
        match &self.target {
            Some(Target::Session { computer, .. }) => computer.is_some(),
            Some(Target::Task { computer, .. }) => computer != agentmind_desktop::app::HERE,
            None => false,
        }
    }

    /// The draft that the text is for. None for a new task, which has a box of its own.
    fn session(&self) -> Option<String> {
        if let Some(Target::Session { id, .. }) = &self.target { self.wish.clone().or(Some(id.clone())) } else { None }
    }

    pub(super) fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = chosen.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => this.add(paths.into_iter().map(Source::Path).collect(), window, cx),
                Ok(Err(_)) => this.tell("The file dialog did not open", cx),
                _ => {}
            });
        })
        .detach();
    }

    /// Copies pictures, and names other files where they are. For another computer it copies those too.
    pub fn add(&mut self, sources: Vec<Source>, window: &mut Window, cx: &mut Context<Self>) {
        match sources.len() {
            0 => return,
            // Before anything is copied.
            count if count > MOST => return self.tell(format!("{MOST} files at once at most"), cx),
            _ => {}
        }
        let folder = match &self.target {
            Some(Target::Session { folder, .. }) => folder.clone(),
            Some(Target::Task { folder, .. }) => Some(folder.clone()),
            None => None,
        };
        let (backend, to) = (self.shared.backend.clone(), self.session());
        let away = self
            .target
            .as_ref()
            .filter(|_| self.away())
            .map(|(Target::Session { id: at, .. } | Target::Task { computer: at, .. })| at.clone());
        self.pictures.adding.push(to.clone());
        cx.spawn_in(window, async move |this, cx| {
            let copied = async move {
                if let Some(Err(why)) = away.as_ref().map(|at| backend.takes_files(at)) {
                    let words = sources.into_iter().map(|source| match source {
                        Source::Text(words) => as_words(words, why.clone()),
                        _ => Err(why.clone()),
                    });
                    return words.collect();
                }
                sources
                    .into_iter()
                    .map(|source| add(&backend, source, folder.as_deref().map(Path::new), away.is_some()))
                    .collect::<Vec<_>>()
            };
            let added = cx.background_spawn(copied).await;
            let _ = this.update_in(cx, |this, window, cx| this.added(added, to, window, cx));
        })
        .detach();
    }

    fn added(
        &mut self,
        added: Vec<Result<Added, String>>,
        to: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ix) = self.pictures.adding.iter().position(|of| *of == to) {
            self.pictures.adding.remove(ix);
        }
        let mut held = Vec::new();
        let (mut files, mut pastes, mut words) = (Vec::new(), Vec::new(), Vec::new());
        let mut why = None;
        for one in added {
            match one {
                Ok(Added::Picture(picture)) => held.push(picture),
                Ok(Added::File(path)) => files.push(path),
                Ok(Added::Paste(paste)) => pastes.push(paste),
                Ok(Added::Words(text, says)) => {
                    words.push(text);
                    why = Some(says);
                }
                Err(says) => why = Some(says),
            }
        }
        let names: Vec<String> = files.iter().map(|path| mention::mention(path)).collect();
        self.shared.drafts().named.extend(names.iter().cloned().zip(files.into_iter().map(Named::File)));
        if let Some(to) = to.filter(|to| self.session().as_ref() != Some(to)) {
            // Another session or wish is in the box now, so they wait in the box of theirs.
            let paths: Vec<String> = held.into_iter().map(|held| held.path).collect();
            self.shared
                .drafts()
                .add_later(&to, &with(&with_pastes(&[names, words].concat().join(" "), &pastes), &paths));
            return self.shared.save_drafts(cx);
        }
        let room = MOST.saturating_sub(self.pictures.held.len());
        if held.len() > room {
            held.truncate(room);
            why = Some(format!("{MOST} pictures at most"));
        }
        self.pictures.held.extend(held);
        if let Some(paste) = pastes.last() {
            self.pictures.pasted = Some((self.text.read(cx).value(), paste.path.clone()));
        }
        self.pictures.pastes.extend(pastes);
        for text in words {
            self.put(text, window, cx);
        }
        if !names.is_empty() {
            self.name_files(names, window, cx);
        }
        match why {
            Some(why) => self.tell(why, cx),
            None => self.changed(cx),
        }
    }

    fn name_files(&self, names: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let tokens: Vec<_> = names.iter().map(|name| token(name, self.shared.drafts().named.get(name))).collect();
        let text = self.text.clone();
        window.defer(cx, move |window, cx| {
            text.update(cx, |text, cx| {
                for token in tokens {
                    // Behind what is marked, so that no word is lost.
                    let end = text.selected_range().end;
                    text.set_selected_range(end..end, cx);
                    if text.value()[..end].ends_with(|c: char| !c.is_whitespace()) {
                        text.replace(" ", window, cx);
                    }
                    if text.replace_range_with_token(text.selected_range(), token, window, cx).is_ok() {
                        text.replace(" ", window, cx);
                    }
                }
                text.focus(window, cx);
            });
        });
    }

    /// As a shorter text is pasted.
    fn put(&self, words: String, window: &mut Window, cx: &mut Context<Self>) {
        if !looks::paste(&self.text, &ClipboardItem::new_string(words.clone()), window, cx) {
            self.text.update(cx, |text, cx| text.replace(words, window, cx));
        }
    }

    /// Back into the sentence, while the message keeps within the limit.
    fn as_text(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, at) = (self.shared.backend.clone(), path.clone());
        cx.spawn_in(window, async move |this, cx| {
            let read = cx.background_spawn(async move { backend.pasted(&at, MAX_BYTES + 1) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Another text can be in the box by now.
                let Some(ix) = this.pictures.pastes.iter().position(|paste| paste.path == path) else { return };
                match read {
                    Ok(words) if words.len() + this.text.read(cx).value().len() <= MAX_BYTES => {
                        this.pictures.pastes.remove(ix);
                        this.put(words, window, cx);
                        this.text.clone().update(cx, |text, cx| text.focus(window, cx));
                        this.changed(cx);
                    }
                    Ok(_) => this.tell("This text is too long for the box", cx),
                    Err(why) => this.tell(why, cx),
                }
            });
        })
        .detach();
    }

    /// True when the last change was a long paste, which the field knows nothing of.
    pub(super) fn undo_paste(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((words, path)) = &self.pictures.pasted else { return false };
        let ix = self.pictures.pastes.iter().position(|paste| paste.path == *path);
        let Some(ix) = ix.filter(|_| self.text.read(cx).value() == *words) else { return false };
        self.pictures.pastes.remove(ix);
        self.changed(cx);
        true
    }

    fn take_paste_out(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix < self.pictures.pastes.len() {
            self.pictures.pastes.remove(ix);
        }
        self.text.clone().update(cx, |text, cx| text.focus(window, cx));
        self.changed(cx);
    }

    pub(crate) fn take_out(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix < self.pictures.held.len()
            && let Some(image) = self.pictures.held.remove(ix).image
        {
            cx.drop_image(image, None);
        }
        self.text.clone().update(cx, |text, cx| text.focus(window, cx));
        self.changed(cx);
    }
}

/// One of our copies, by the path that a text has.
pub fn shot(backend: &Arc<Backend>, path: &String, name: SharedString) -> Shot {
    let (backend, text) = (backend.clone(), with("", std::slice::from_ref(path)));
    Shot::new(name, false, move || {
        Ok(backend.copies(&text).pop().and_then(|(_, copy)| copy).map_or(Sent::Gone, Sent::File))
    })
}

fn as_words(words: String, why: String) -> Result<Added, String> {
    if too_long(&words).is_none() { Ok(Added::Words(words, why)) } else { Err(why) }
}

/// Runs in the background.
fn add(backend: &Backend, source: Source, folder: Option<&Path>, away: bool) -> Result<Added, String> {
    let source = match source {
        Source::Text(words) => return backend.keep_paste(&words).map(Added::Paste).or_else(|why| as_words(words, why)),
        other => other,
    };
    let copy = match &source {
        Source::Bytes(bytes) => keep(backend, || Ok(&bytes[..]))?,
        // Opening anything else could wait for ever.
        Source::Path(path) if path.is_file() => {
            keep(backend, || File::open(path).map_err(|_| "This file cannot be opened".to_string()))?
        }
        Source::Path(_) | Source::Text(_) => None,
    };
    match (copy, source) {
        (Some(path), _) => Ok(Added::Picture(Held { image: pictures::read(Path::new(&path), SMALL), path })),
        (None, Source::Bytes(_)) => Err("Only PNG, JPEG, GIF and WebP pictures".into()),
        (None, Source::Path(path)) if away && path.is_dir() => Err("Only files, not folders".into()),
        // The copy goes along, and the text names it.
        (None, Source::Path(path)) if away && path.is_file() => {
            let copy = backend.keep_file(&path)?;
            mention::place(Path::new(&copy), None)
                .map(Added::File)
                .ok_or("The name of your home folder cannot be sent".into())
        }
        (None, Source::Path(path)) if path.is_file() || path.is_dir() => {
            mention::place(&path, folder).map(Added::File).ok_or("No agent can read the name of this file".into())
        }
        (None, Source::Path(_) | Source::Text(_)) => Err("This file cannot be opened".into()),
    }
}

fn keep<R: Read>(backend: &Backend, open: impl Fn() -> Result<R, String>) -> Result<Option<String>, String> {
    match pictures::for_agents(open()?).map_err(|why| why.trim_end_matches('.').to_string())? {
        Some(photo) => backend.keep_picture(&photo[..]),
        None => backend.keep_picture(open()?),
    }
}

/// Nothing for a text that the field takes itself: a program that copies text can put a picture of it beside it. `open`
/// says whether files are taken, and `long` the same for a text that stands above the words.
pub fn pasted(item: &ClipboardItem, open: bool, long: bool) -> Vec<Source> {
    let entries = || item.entries().iter();
    let files: Vec<Source> = entries()
        .filter_map(|entry| if let ClipboardEntry::ExternalPaths(files) = entry { Some(files) } else { None })
        .flat_map(|files| files.paths())
        .cloned()
        .map(Source::Path)
        .collect();
    if !files.is_empty() {
        return if open { files } else { Vec::new() };
    }
    if let Some(text) = item.text().filter(|text| !text.is_empty()) {
        return if long && text.chars().nth(LONG).is_some() { vec![Source::Text(text)] } else { Vec::new() };
    }
    if !open {
        return Vec::new();
    }
    entries()
        .filter_map(|entry| {
            if let ClipboardEntry::Image(image) = entry { Some(Source::Bytes(image.bytes.clone())) } else { None }
        })
        .collect()
}

/// What holds files over the page and what holds them over the box, which hides the page from the pointer.
const PAGE: &str = "takes-files";

pub fn page(chooser: &Entity<Chooser>, open: bool, page: Div) -> Div {
    if open { dropped(chooser, page.group(PAGE)) } else { page }
}

pub fn boxed(chooser: &Entity<Chooser>, open: bool, field: Div, cx: &App) -> Div {
    if !open {
        return field;
    }
    let ring = parts::outline(cx);
    let lit = move |style: StyleRefinement| style.shadow(vec![ring.clone()]);
    dropped(chooser, field)
        .drag_over::<ExternalPaths>({
            let lit = lit.clone();
            move |style, _, _, _| lit(style)
        })
        .group_drag_over::<ExternalPaths>(PAGE, lit)
}

fn dropped(chooser: &Entity<Chooser>, place: Div) -> Div {
    let chooser = chooser.clone();
    // To the window library nothing is under the pointer after a key, until the mouse moves. A drag from another app is no
    // such move, so a file would fall on nothing when the person wrote something before.
    let place = place.on_drag_move(|_: &DragMoveEvent<ExternalPaths>, window, cx| {
        if window.last_input_was_keyboard() {
            window.defer(cx, |window, cx| {
                let (position, pressed_button) = (window.mouse_position(), Some(MouseButton::Left));
                let moved = MouseMoveEvent { position, pressed_button, ..MouseMoveEvent::default() };
                window.dispatch_event(PlatformInput::MouseMove(moved), cx);
            });
        }
    });
    place.on_drop(move |files: &ExternalPaths, window, cx| {
        let files = files.paths().iter().cloned().map(Source::Path).collect();
        chooser.update(cx, |chooser, cx| chooser.add(files, window, cx));
    })
}

/// A long text that somebody pasted: its first words, and a click opens it in the right panel.
pub fn paste_tile(paste: &Paste, cx: &App, open: impl Fn(&OpenSkill, &mut App) + 'static) -> AnyElement {
    let theme = cx.theme();
    let name = if paste.first.is_empty() { "Pasted text".into() } else { SharedString::from(&paste.first) };
    let opens = OpenSkill { name: name.to_string(), task: None, paste: Some(paste.path.clone()) };
    let words = v_flex()
        .min_w_0()
        .child(div().truncate().text_size(theme::SMALL).text_color(theme.foreground).child(name.clone()))
        .child(div().text_size(theme::SMALL).text_color(theme.muted_foreground).child("Pasted text"));
    let tile = h_flex()
        .id("pasted")
        .role(Role::Button)
        .aria_label(format!("Pasted text: {name}"))
        .test_support()
        .cursor_pointer()
        .h(theme::HELD)
        .w(theme::HELD * 4.)
        .max_w_full()
        .px(theme::NEAR)
        .gap(theme::CLOSE)
        .rounded(theme::SURFACE_RADIUS)
        .bg(theme::idle(theme))
        .child(
            Icon::new(assets::IconName::FileText).with_size(theme::ICON).flex_none().text_color(theme.muted_foreground),
        )
        .child(words);
    parts::reached(tile, cx).on_click(move |_, _, cx| open(&opens, cx)).into_any_element()
}

/// The answer that a question on the side is about, in one row of plain words. `out` takes it out.
pub fn quote_row(id: impl Into<ElementId>, answer: &str, out: Option<Button>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let words = agentmind_desktop::aside::line(answer);
    h_flex()
        .id(id)
        .test_support()
        .role(Role::Group)
        .aria_label(format!("About the answer: {words}"))
        .w_full()
        .min_w_0()
        .pl(theme::CLOSE)
        .pr(theme::TIGHT)
        .py(theme::TIGHT)
        .gap(theme::CLOSE)
        .rounded(theme::SURFACE_RADIUS)
        .bg(theme::idle(theme))
        .text_size(theme::SMALL)
        .text_color(theme.muted_foreground)
        .child(Icon::new(assets::IconName::Reply).with_size(theme::SMALL_ICON).flex_none())
        .child(div().flex_1().min_w_0().truncate().child(format!("\u{201c}{words}\u{201d}")))
        .children(out.map(|out| out.flex_none()))
        .into_any_element()
}

pub fn row(chooser: &Entity<Chooser>, open: bool, window: &Window, cx: &App) -> Option<Div> {
    let held = &chooser.read(cx).pictures.held;
    let pastes = &chooser.read(cx).pictures.pastes;
    let theme = cx.theme();
    let count = held.len();
    let hidden = !window.last_input_was_keyboard();
    let tile = |(ix, held): (usize, &Held)| {
        let (name, group) = (
            if count == 1 { "picture".into() } else { format!("picture {} of {count}", ix + 1) },
            SharedString::from(format!("held-{ix}")),
        );
        let label = SharedString::from(format!("P{}", &name[1..]));
        let shot = shot(&chooser.read(cx).shared.backend, &held.path, label.clone());
        let larger = shot.clone();
        let picture = div()
            .id("picture")
            .role(Role::Button)
            .aria_label(label.clone())
            .test_support()
            .cursor_pointer()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::SURFACE_RADIUS)
            .overflow_hidden()
            .bg(theme::idle(theme));
        let picture = parts::reached(picture, cx).on_click(move |_, window, cx| larger.enlarge(window, cx));
        let picture = shot.menu(picture, None);
        let picture = match &held.image {
            Some(image) => picture
                .child(img(image.clone()).size_full().object_fit(ObjectFit::Cover).rounded(theme::SURFACE_RADIUS)),
            None => picture.child(
                Icon::new(assets::IconName::Image).with_size(theme::SMALL_ICON).text_color(theme.muted_foreground),
            ),
        };
        let out = open.then(|| {
            let chooser = chooser.clone();
            let button = Button::new("take-out")
                .primary()
                .size(theme::CROSS)
                .p_0()
                .rounded(theme::CROSS / 2.)
                .icon(Icon::new(IconName::Close).with_size(theme::MARK))
                .accessibility_label(format!("Remove {name}"));
            let button = button
                .on_click(move |_, window, cx| chooser.update(cx, |chooser, cx| chooser.take_out(ix, window, cx)));
            div()
                .absolute()
                .top(theme::MARKER)
                .right(theme::MARKER)
                .occlude()
                .child(button)
                .when(hidden, |d| d.opacity(0.).group_hover(group.clone(), |d| d.opacity(1.)))
        });
        div().id(("held", ix)).group(group).relative().flex_none().size(theme::HELD).child(picture).children(out)
    };
    let pasted = |(ix, paste): (usize, &Paste)| {
        let group = SharedString::from(format!("pasted-{ix}"));
        let small = |id: &'static str, icon: Icon, label: &'static str| {
            let button = Button::new(id).primary().size(theme::CROSS).p_0().rounded(theme::CROSS / 2.);
            button.icon(icon.with_size(theme::MARK)).tooltip(label).accessibility_label(label)
        };
        let buttons = open.then(|| {
            let (back, out, path) = (chooser.clone(), chooser.clone(), paste.path.clone());
            let back = small("as-text", Icon::new(assets::IconName::PenLine), "Put it into the box as text").on_click(
                move |_, window, cx| back.update(cx, |chooser, cx| chooser.as_text(path.clone(), window, cx)),
            );
            let out = small("take-out", Icon::new(IconName::Close), "Remove the pasted text")
                .on_click(move |_, window, cx| out.update(cx, |chooser, cx| chooser.take_paste_out(ix, window, cx)));
            let both = h_flex().absolute().top(theme::MARKER).right(theme::MARKER).gap(theme::TIGHT).occlude();
            both.child(back).child(out).when(hidden, |d| d.opacity(0.).group_hover(group.clone(), |d| d.opacity(1.)))
        });
        let opens = chooser.clone();
        let tile = paste_tile(paste, cx, move |open, cx| opens.update(cx, |_, cx| cx.emit(open.clone())));
        div().id(("pasted", ix)).group(group).relative().min_w_0().child(tile).children(buttons)
    };
    (count + pastes.len() > 0).then(|| {
        h_flex()
            .flex_wrap()
            .gap(theme::CLOSE)
            .px(theme::ROW_SIDE)
            .pt(theme::TIGHT)
            .pb(theme::CLOSE)
            .children(held.iter().enumerate().map(tile))
            .children(pastes.iter().enumerate().map(pasted))
    })
}

#[cfg(test)]
mod tests;
