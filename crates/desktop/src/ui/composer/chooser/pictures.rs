//! A picture stands above the text, and any other file is a chip in the sentence, like one from the project.

use super::{Chooser, Target, looks, token};
use crate::theme;
use crate::ui::parts;
use crate::ui::picture::Shot;
use agentmind_desktop::app::App as Backend;
use agentmind_desktop::drafts::Named;
use agentmind_desktop::mention;
use agentmind_desktop::pictures::{self, MOST, Sent, taken, with};
use agentmind_desktop::task::too_long;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputContent, InputEvent};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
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

pub enum Source {
    Path(PathBuf),
    Bytes(Vec<u8>),
}

#[derive(Default)]
pub(super) struct Pictures {
    held: Vec<Held>,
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
}

impl Chooser {
    /// Returns the words for the field, and their length.
    pub fn show(&mut self, text: &str, cx: &mut Context<Self>) -> (InputContent, usize) {
        let (words, paths) = taken(text);
        (self.walk, self.pictures.coming) = (None, None);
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
        with(&self.text.read(cx).value(), &self.paths())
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
        if self.pictures.held.iter().all(|held| held.image.is_some()) {
            return;
        }
        let (backend, text) = (self.shared.backend.clone(), with("", &self.paths()));
        cx.spawn(async move |this, cx| {
            let read = async move {
                backend
                    .copies(&text)
                    .into_iter()
                    .map(|(path, copy)| (path, copy.map(|copy| pictures::read(&copy, SMALL))))
                    .collect::<Vec<_>>()
            };
            let read = cx.background_spawn(read).await;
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
                    return vec![Err(why)];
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
        let mut files = Vec::new();
        let mut why = None;
        for one in added {
            match one {
                Ok(Added::Picture(picture)) => held.push(picture),
                Ok(Added::File(path)) => files.push(path),
                Err(says) => why = Some(says),
            }
        }
        let names: Vec<String> = files.iter().map(|path| mention::mention(path)).collect();
        self.shared.drafts().named.extend(names.iter().cloned().zip(files.into_iter().map(Named::File)));
        if let Some(to) = to.filter(|to| self.session().as_ref() != Some(to)) {
            // Another session or wish is in the box now, so they wait in the box of theirs.
            let paths: Vec<String> = held.into_iter().map(|held| held.path).collect();
            self.shared.drafts().add_later(&to, &with(&names.join(" "), &paths));
            return self.shared.save_drafts(cx);
        }
        let room = MOST.saturating_sub(self.pictures.held.len());
        if held.len() > room {
            held.truncate(room);
            why = Some(format!("{MOST} pictures at most"));
        }
        self.pictures.held.extend(held);
        self.name_files(names, window, cx);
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

/// Runs in the background.
fn add(backend: &Backend, source: Source, folder: Option<&Path>, away: bool) -> Result<Added, String> {
    let copy = match &source {
        Source::Bytes(bytes) => keep(backend, || Ok(&bytes[..]))?,
        // Opening anything else could wait for ever.
        Source::Path(path) if path.is_file() => {
            keep(backend, || File::open(path).map_err(|_| "This file cannot be opened".to_string()))?
        }
        Source::Path(_) => None,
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
        (None, Source::Path(_)) => Err("This file cannot be opened".into()),
    }
}

fn keep<R: Read>(backend: &Backend, open: impl Fn() -> Result<R, String>) -> Result<Option<String>, String> {
    match pictures::for_agents(open()?).map_err(|why| why.trim_end_matches('.').to_string())? {
        Some(photo) => backend.keep_picture(&photo[..]),
        None => backend.keep_picture(open()?),
    }
}

/// Nothing for text: a program that copies text can put a picture of it beside it.
pub fn pasted(item: &ClipboardItem) -> Vec<Source> {
    let entries = || item.entries().iter();
    let files: Vec<Source> = entries()
        .filter_map(|entry| if let ClipboardEntry::ExternalPaths(files) = entry { Some(files) } else { None })
        .flat_map(|files| files.paths())
        .cloned()
        .map(Source::Path)
        .collect();
    if !files.is_empty()
        || entries().any(|entry| matches!(entry, ClipboardEntry::String(text) if !text.text.is_empty()))
    {
        return files;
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

pub fn row(chooser: &Entity<Chooser>, open: bool, window: &Window, cx: &App) -> Option<Div> {
    let held = &chooser.read(cx).pictures.held;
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
    (count > 0).then(|| {
        h_flex()
            .flex_wrap()
            .gap(theme::CLOSE)
            .px(theme::ROW_SIDE)
            .pt(theme::TIGHT)
            .pb(theme::CLOSE)
            .children(held.iter().enumerate().map(tile))
    })
}

#[cfg(test)]
mod tests;
