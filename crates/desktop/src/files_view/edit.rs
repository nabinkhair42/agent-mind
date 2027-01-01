//! The open file while the person changes it. Only their click or key writes, never an agent's text. What they typed
//! stays until the window ends, also when they look at another file, tab or session.

use super::FilesView;
use super::read::{Body, Shown};
use crate::theme;
use crate::ui::parts::{self, Tone, asking};
use crate::ui::secret;
use crate::ui::{StopEditing, popup};
use agentmind_desktop::app::{App as Backend, Edit, Saved, Stamp};
use agentmind_desktop::files::Root;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::diff::{DiffFile, DiffSide};
use gpui_kit::component::input::{Editor, EditorState, GutterStyle, InputEvent, RopeExt as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, Sizable as _, Size, h_flex, v_flex};
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

actions!(files_edit, [EditFile, SaveFile]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("e", EditFile, Some("ChangedLines")),
        // `new` does not know "secondary", which only `load` turns into Cmd or Ctrl.
        KeyBinding::new(if cfg!(target_os = "macos") { "cmd-s" } else { "ctrl-s" }, SaveFile, Some("FileEditor")),
    ]);
}

/// The rows of the reading view are this many times the size of its font, and so are the editor's.
const ROWS: f32 = 1.6;
/// What the reading view leaves between its numbers and its gutter's edge, and between that edge and the text.
const EDGE: Pixels = px(8.);
/// The kit's editor in its smallest size: so much before the numbers, and nothing above the first line.
const PAD: Pixels = px(4.);

pub struct Editing {
    pub at: Root,
    session: String,
    backend: Arc<Backend>,
    pub path: String,
    pub editor: Entity<EditorState>,
    /// The file as it was opened or last saved. What differs from it is the person's own.
    base: String,
    stamp: Stamp,
    /// The values of a file with keys are in it, so it is shown only while they are uncovered.
    pub covered: bool,
    pub changed: bool,
    /// The agent's version, after it changed the file under the person's own changes.
    pub theirs: Option<Edit>,
    pub saving: bool,
    pub failed: Option<SharedString>,
    _typed: Subscription,
}

/// Every file that is being changed in this window.
#[derive(Default)]
struct Edits(Vec<Entity<Editing>>);

impl Global for Edits {}

pub fn find(at: &Root, path: &str, cx: &App) -> Option<Entity<Editing>> {
    let edits = cx.try_global::<Edits>()?;
    edits.0.iter().find(|editing| editing.read(cx).is(at, path)).cloned()
}

/// Those with changes that are not saved.
pub fn unsaved(cx: &App) -> Vec<Entity<Editing>> {
    let Some(edits) = cx.try_global::<Edits>() else { return Vec::new() };
    edits.0.iter().filter(|editing| editing.read(cx).changed).cloned().collect()
}

/// Where `path` is after `from` became `to`. None when it is neither that nor below it.
pub(super) fn after(path: &str, from: &str, to: &str) -> Option<String> {
    let rest = path.strip_prefix(from).filter(|rest| rest.is_empty() || rest.starts_with('/'))?;
    Some(format!("{to}{rest}"))
}

/// After the person renamed or moved `from` to `to` in the folder `at`: what they typed into it, or into a file below
/// it, follows.
pub fn renamed(at: &Root, from: &str, to: &str, cx: &mut App) {
    let Some(edits) = cx.try_global::<Edits>() else { return };
    for editing in edits.0.clone() {
        editing.update(cx, |editing, cx| {
            if editing.at == *at
                && let Some(now) = after(&editing.path, from, to)
            {
                editing.path = now;
                cx.notify();
            }
        });
    }
}

/// What is being changed at this path or below it, each with its path. A file that goes to the trash takes them along.
pub fn under(at: &Root, path: &str, cx: &App) -> Vec<(Entity<Editing>, String)> {
    let Some(edits) = cx.try_global::<Edits>() else { return Vec::new() };
    let within = format!("{path}/");
    let below = |one: &Editing| one.at == *at && (one.path == path || one.path.starts_with(&within));
    edits.0.iter().filter(|one| below(one.read(cx))).map(|one| (one.clone(), one.read(cx).path.clone())).collect()
}

pub fn forget(editing: &Entity<Editing>, cx: &mut App) {
    cx.default_global::<Edits>().0.retain(|one| one != editing);
}

/// Reads the true text of the file and opens it in the kit's editor, `top` as its first line in sight. Not for a file
/// that is being changed already.
pub fn begin(
    (at, session, backend): (Root, String, Arc<Backend>),
    path: String,
    language: SharedString,
    (top, wrap, covered): (usize, bool, bool),
    window: &mut Window,
    cx: &mut App,
) -> Task<Result<Entity<Editing>, String>> {
    window.spawn(cx, async move |cx| {
        let (asked, id, of) = (backend.clone(), session.clone(), path.clone());
        let edit = cx.background_spawn(async move { asked.edit_file(&id, &of) }).await?;
        cx.update(|window, cx| {
            if let Some(editing) = find(&at, &path, cx) {
                return editing;
            }
            let size = cx.theme().mono_font_size;
            let editor = cx.new(|cx| {
                let mut editor = EditorState::new(window, cx).language(language).soft_wrap(wrap).folding(false);
                editor.set_value(edit.text.clone(), window, cx);
                editor.set_scroll_y_f64(-(top.saturating_sub(1) as f64) * f64::from(f32::from(size * ROWS)), cx);
                editor
            });
            let editing = cx.new(|cx: &mut Context<Editing>| {
                let _typed = cx.subscribe(&editor, |this: &mut Editing, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.changed = differs(&this.editor, &this.base, cx);
                        cx.notify();
                    }
                });
                Editing {
                    at: at.clone(),
                    session: session.clone(),
                    backend: backend.clone(),
                    path: path.clone(),
                    editor,
                    base: edit.text,
                    stamp: edit.stamp,
                    covered,
                    changed: false,
                    theirs: None,
                    saving: false,
                    failed: None,
                    _typed,
                }
            });
            cx.default_global::<Edits>().0.push(editing.clone());
            editing
        })
        .map_err(|_| String::from("The window is gone."))
    })
}

impl Editing {
    pub fn is(&self, at: &Root, path: &str) -> bool {
        self.at == *at && self.path == path
    }

    /// Writes the person's text. `mine` writes it over the agent's version, which they have seen in the line above.
    /// Done when it was written.
    pub fn save(&mut self, mine: bool, cx: &mut Context<Self>) -> Task<bool> {
        if self.saving {
            return Task::ready(false);
        }
        let stamp = match (&self.theirs, mine) {
            (Some(theirs), true) => theirs.stamp,
            _ => self.stamp,
        };
        let text = self.editor.read(cx).value().to_string();
        (self.saving, self.failed) = (true, None);
        cx.notify();
        let (backend, session, path) = (self.backend.clone(), self.session.clone(), self.path.clone());
        cx.spawn(async move |this, cx| {
            let wrote = text.clone();
            let saved = cx
                .background_spawn(async move {
                    match backend.save_file(&session, &path, &wrote, stamp)? {
                        Saved::Done(stamp) => Ok(Ok(stamp)),
                        // What the agent wrote meanwhile, for "Show its version".
                        Saved::Changed => backend.edit_file(&session, &path).map(Err),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                this.saving = false;
                let done = matches!(saved, Ok(Ok(_)));
                match saved {
                    Ok(Ok(stamp)) => {
                        (this.base, this.stamp, this.theirs) = (text, stamp, None);
                        this.changed = differs(&this.editor, &this.base, cx);
                    }
                    Ok(Err(theirs)) => this.theirs = Some(theirs),
                    Err(why) => this.failed = Some(why.into()),
                }
                cx.notify();
                done
            })
            .unwrap_or(false)
        })
    }

    /// After the file changed on the disk. Without own changes the editor shows the new text, and else the line above
    /// offers the agent's version.
    pub fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let (backend, session, path) = (self.backend.clone(), self.session.clone(), self.path.clone());
        cx.spawn_in(window, async move |this, cx| {
            let asked = async move { backend.edit_file(&session, &path) };
            let Ok(edit) = cx.background_spawn(asked).await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.saving || edit.stamp == this.stamp {
                    return;
                }
                if this.changed {
                    this.theirs = Some(edit);
                } else {
                    this.take(edit, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "Show its version": the agent's text comes into the editor, and Undo brings back the person's own.
    pub fn show_theirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(theirs) = self.theirs.take() {
            self.editor.update(cx, |editor, cx| editor.replace_all(theirs.text.clone(), window, cx));
            (self.base, self.stamp) = (theirs.text, theirs.stamp);
            self.changed = false;
            cx.notify();
        }
    }

    /// Keeps the place in the file, which the kit would move to the top.
    fn take(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            let (place, cursor) = (editor.scroll_y_f64(), editor.cursor_position());
            editor.set_value(edit.text.clone(), window, cx);
            editor.set_scroll_y_f64(place, cx);
            editor.set_cursor_position(cursor, window, cx);
        });
        (self.base, self.stamp, self.changed) = (edit.text, edit.stamp, false);
    }
}

/// One card over the end of a file, in the look of the app's floating parts. Its words and buttons share a line where
/// the panel has room. It stays until the person chooses.
fn card(id: &'static str, words: SharedString, buttons: Vec<Button>, cx: &App) -> AnyElement {
    let inside = h_flex()
        .id(id)
        .test_support()
        .role(Role::Status)
        .flex_wrap()
        .gap(theme::CLOSE)
        .px(theme::CLOSE)
        .py(theme::TIGHT)
        .text_size(theme::SMALL)
        .child(div().flex_1().min_w_0().child(words))
        .child(h_flex().flex_none().gap(theme::TIGHT).children(buttons));
    popup::floating(inside, cx).w_full().into_any_element()
}

/// How far the editor moves to the right so that its numbers and text stand where the reading view has them: that one
/// starts its rows with an EDGE, gives the numbers 0.7 of the size per digit and a rem, an EDGE of which is padding
/// after them, and has another EDGE before the text. The kit's editor reserves three digits at least and right-aligns
/// them.
fn shift(lines: usize, window: &Window, cx: &App) -> Pixels {
    let (size, rem) = (cx.theme().mono_font_size, window.rem_size());
    let digits = lines.max(1).ilog10() as usize + 1;
    let text = window.text_system();
    let id = text.resolve_font(&font(cx.theme().mono_font_family.clone()));
    let widest = "0123456789".chars().map(|digit| text.layout_width(id, size, digit)).fold(px(0.), Pixels::max);
    size * 0.7 * digits as f32 + rem - PAD - widest * digits.clamp(3, 7) as f32
}

/// After each key, so the length comes first: a file can have a megabyte.
fn differs(editor: &Entity<EditorState>, base: &str, cx: &App) -> bool {
    let text = editor.read(cx).text();
    text.len() != base.len() || text != base
}

/// Asks before changes are left: with Escape, when the window closes, and before quitting. `done` runs after they were
/// saved or the person let them go, and without any after the caller's update: it often updates the caller again.
pub fn ask(
    editing: Vec<Entity<Editing>>,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(&mut Window, &mut App) + 'static,
) {
    if editing.is_empty() {
        return window.defer(cx, done);
    }
    let names: Vec<String> = editing.iter().map(|one| one.read(cx).path.clone()).collect();
    let title = match &names[..] {
        [one] => format!("Save the changes to {}?", one.rsplit('/').next().unwrap_or(one)),
        _ => format!("Save the changes to {} files?", names.len()),
    };
    let about = if names.len() > 1 { names.join(", ") } else { "Else what you typed is lost.".into() };
    let (done, lost, lose) = (Rc::new(done), editing.clone(), Rc::new(editing));
    let (after, lost_done) = (done.clone(), done.clone());
    asking(title, about, "Save")
        .also("Don't Save", move |window, cx| {
            lost.iter().for_each(|one| forget(one, cx));
            lost_done(window, cx);
        })
        .open(window, cx, move |window, cx| {
            let saved = save_all(lose.to_vec(), cx);
            let after = after.clone();
            window.spawn(cx, async move |cx| {
                if !saved.await {
                    return Err(
                        "The agent changed a file meanwhile, or it could not be written. Its line says why.".into()
                    );
                }
                let _ = cx.update(|window, cx| window.defer(cx, move |window, cx| after(window, cx)));
                Ok(())
            })
        });
}

/// Saves them all. True when each was written. One that the agent changed meanwhile stays, with its line.
pub fn save_all(editing: Vec<Entity<Editing>>, cx: &mut App) -> Task<bool> {
    let saves: Vec<_> = editing.iter().map(|one| one.update(cx, |one, cx| one.save(false, cx))).collect();
    cx.spawn(async move |cx| {
        let mut all = true;
        for (save, one) in saves.into_iter().zip(editing) {
            if save.await {
                cx.update(|cx| forget(&one, cx));
            } else {
                all = false;
            }
        }
        all
    })
}

/// Before the window closes. The system asks this on each try, so the question is answered later and the window closed
/// then.
pub fn guard_window(window: &mut Window, cx: &mut App) {
    window.on_window_should_close(cx, |window, cx| {
        let unsaved = unsaved(cx);
        if unsaved.is_empty() {
            cx.set_global(Edits::default());
            return true;
        }
        ask(unsaved, window, cx, |window, cx| {
            cx.set_global(Edits::default());
            window.remove_window();
        });
        false
    });
}

/// Before quitting, from the menu, its keys or the tray.
pub fn quit(cx: &mut App) {
    let unsaved = unsaved(cx);
    let Some(window) = cx.windows().first().copied().filter(|_| !unsaved.is_empty()) else { return cx.quit() };
    let _ = window.update(cx, |_, window, cx| ask(unsaved, window, cx, |_, cx| cx.quit()));
}

/// What was typed and not saved when AgentMind ended without asking: from the Dock, with the system, or for a newer
/// version. Only in its own folder and readable by the person alone, and never of a file with keys or covered values.
const LEFT: &str = "unsaved-files.json";

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Left {
    pub folder: PathBuf,
    pub path: String,
    pub text: String,
}

/// The texts that wait to be brought back, read once at the start, and the folder they are kept in.
#[derive(Default)]
struct Waiting(Vec<Left>, Option<PathBuf>);

impl Global for Waiting {}

/// At the end of AgentMind, which cannot wait for a question there. Only of this device: the text of another one would
/// have to be written here.
pub fn keep(data: &Path, cx: &App) {
    let left: Vec<Left> = unsaved(cx)
        .iter()
        .map(|one| one.read(cx))
        .filter(|one| !one.covered && !one.at.can_uncover(&one.path))
        .filter_map(|one| {
            let text = one.editor.read(cx).value().to_string();
            if secret::any(&agentmind_desktop::app::hide(&text)) {
                return None;
            }
            Some(Left { folder: one.at.folder()?.to_path_buf(), path: one.path.clone(), text })
        })
        .chain(cx.try_global::<Waiting>().map(|waiting| waiting.0.clone()).unwrap_or_default())
        .collect();
    write_left(data, &left);
}

fn write_left(data: &Path, left: &[Left]) {
    let file = data.join(LEFT);
    if left.is_empty() {
        let _ = std::fs::remove_file(file);
        return;
    }
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let written = serde_json::to_vec(left).map_err(std::io::Error::other).and_then(|bytes| {
        use std::io::Write as _;
        open.open(&file)?.write_all(&bytes)
    });
    if let Err(e) = written {
        eprintln!("agentmind: could not keep the unsaved text of files: {e}");
    }
}

/// Once, at the start.
pub fn read_left(data: PathBuf, cx: &mut App) {
    cx.spawn(async move |cx| {
        let file = data.join(LEFT);
        let read = cx.background_spawn(async move {
            std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice::<Vec<Left>>(&bytes).ok())
        });
        let left = read.await.unwrap_or_default();
        cx.update(|cx| cx.set_global(Waiting(left, Some(data))));
    })
    .detach();
}

fn waiting(at: &Root, path: &str, cx: &App) -> Option<Left> {
    let folder = at.folder()?;
    let waiting = cx.try_global::<Waiting>()?;
    waiting.0.iter().find(|left| left.folder == folder && left.path == path).cloned()
}

/// Taken back or let go: it is no longer kept.
fn done_with(left: &Left, cx: &mut App) {
    let waiting = cx.default_global::<Waiting>();
    waiting.0.retain(|one| one != left);
    if let Some(data) = waiting.1.clone() {
        let rest = waiting.0.clone();
        cx.background_spawn(async move { write_left(&data, &rest) }).detach();
    }
}

#[cfg(test)]
pub(super) mod tests;

impl FilesView {
    /// The file that is wanted may be changed already, here or in another tab or session.
    pub(super) fn follow_edit(&mut self, cx: &mut Context<Self>) {
        let found = match (&self.at, &self.wanted) {
            (Some(at), Some((path, _))) => find(at, path, cx),
            _ => None,
        };
        if found.as_ref() == self.editing.as_ref().map(|(editing, _)| editing) {
            return;
        }
        self.cover_edit(cx);
        self.refused = None;
        self.editing = found.map(|editing| {
            let seen = cx.observe(&editing, |_, _, cx| cx.notify());
            (editing, seen)
        });
        cx.notify();
    }

    /// The values of a file with keys are covered again once it is out of sight, and so the editor that holds them
    /// goes, unless the person changed something.
    pub(super) fn cover_edit(&mut self, cx: &mut Context<Self>) {
        if let Some((editing, _)) = &self.editing
            && editing.read(cx).covered
            && !editing.read(cx).changed
        {
            forget(&editing.clone(), cx);
            self.editing = None;
        }
    }

    /// The editor, where the file is changed and can be seen. One of a file with keys waits for "Show the values".
    pub(super) fn editor(&self, cx: &App) -> Option<&Entity<Editing>> {
        let (editing, _) = self.editing.as_ref()?;
        (!editing.read(cx).covered || self.uncovered).then_some(editing)
    }

    /// Why the file that is shown cannot be changed.
    fn refusal(&self) -> Option<SharedString> {
        let Some(shown) = &self.shown else { return Some("No file is open.".into()) };
        let (covered, seen) = match &shown.body {
            Body::Lines(lines) => (lines.can_uncover || !lines.covers.is_empty() || shown.uncovered, self.uncovered),
            // There is no value yet that could be covered.
            Body::Empty { keys, .. } => (*keys, true),
            Body::Nothing(why) => return Some(why.clone()),
            Body::Picture(_) | Body::Plays(_) => return Some("Only text can be edited.".into()),
        };
        // A file that is too large to show whole can still be small enough to edit: the engine says.
        if covered && self.at.as_ref().and_then(Root::folder).is_none() {
            Some("A file that can hold keys can only be edited on the device that has it.".into())
        } else if covered && !seen {
            Some("Show the values to edit this file.".into())
        } else {
            None
        }
    }

    pub(super) fn begin_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editing) = self.editor(cx).cloned() {
            return editing.read(cx).editor.read(cx).focus_handle(cx).focus(window, cx);
        }
        if let Some(why) = self.refusal() {
            self.refused = Some(why);
            return cx.notify();
        }
        let (Some(at), Some(Shown { path, uncovered, body, .. })) = (self.at.clone(), &self.shown) else { return };
        let (language, top, covered) = match body {
            Body::Lines(lines) => {
                let diff = lines.diff.read(cx);
                let top = diff.top_visible_line(DiffSide::Modified).map_or(1, |place| place.line());
                (diff.files()[0].language(), top, *uncovered)
            }
            Body::Empty { keys, .. } => (DiffFile::unchanged(path.clone(), "").language(), 1, *keys),
            _ => return,
        };
        let place = (at, self.session.clone(), self.shared.backend.clone());
        let (path, wrap) = (path.clone(), self.shared.layout.get().wrap);
        // What the person writes into an empty file with keys is covered again once it is out of sight.
        self.uncovered |= covered;
        self.source = true;
        let begun = begin(place, path, language, (top, wrap, covered), window, cx);
        self.beginning = Some(cx.spawn_in(window, async move |this, cx| {
            let begun = begun.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.beginning = None;
                match begun {
                    Ok(_) => {
                        this.follow_edit(cx);
                        if let Some(editing) = this.editor(cx).cloned() {
                            let editor = editing.read(cx).editor.clone();
                            // Undo gives back what the file holds.
                            if let Some(text) = this.bringing.take() {
                                editor.update(cx, |editor, cx| editor.replace_all(text, window, cx));
                            }
                            editor.read(cx).focus_handle(cx).focus(window, cx);
                        }
                    }
                    Err(why) => this.refused = Some(why.into()),
                }
                cx.notify();
            });
        }));
    }

    /// "Edit" in the menu of any file: it opens, and the editor begins once it is read.
    pub fn edit_path(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_next = Some(path.clone());
        self.open(path, None, window, cx);
        self.edit_once_read(window, cx);
    }

    pub(super) fn edit_once_read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = self.shown.as_ref().is_some_and(|shown| Some(&shown.path) == self.edit_next.as_ref());
        let wanted = self.wanted.as_ref().map(|(path, _)| path) == self.edit_next.as_ref();
        if !wanted {
            self.edit_next = None;
        } else if read {
            self.edit_next = None;
            self.begin_edit(window, cx);
        }
    }

    /// Escape. Changes that are not saved are asked about first.
    pub(super) fn stop_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editor(cx).cloned() else { return };
        let asked = unsaved(cx).into_iter().filter(|one| *one == editing).collect();
        let view = cx.weak_entity();
        ask(asked, window, cx, move |window, cx| {
            forget(&editing, cx);
            let _ = view.update(cx, |this, cx| {
                this.follow_edit(cx);
                // That it is empty is no longer so once something was saved.
                if matches!(&this.shown, Some(Shown { body: Body::Empty { .. }, .. }))
                    && !editing.read(cx).base.is_empty()
                {
                    this.put(None, cx);
                }
                // It shows what was written.
                this.read(window, cx);
                this.focus_handle(cx).focus(window, cx);
            });
        });
    }

    pub(super) fn save_edit(&mut self, mine: bool, cx: &mut Context<Self>) {
        if let Some(editing) = self.editor(cx).cloned() {
            editing.update(cx, |editing, cx| editing.save(mine, cx)).detach();
        }
    }

    /// The file changed on the disk while it is being changed here.
    pub(super) fn changed_there(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((editing, _)) = &self.editing
            && editing.read(cx).path == path
        {
            editing.update(cx, |editing, cx| editing.look(window, cx));
        }
    }

    /// The file with what it says about itself floating over its end, so that the text never moves when that comes or
    /// goes: the text kept when AgentMind ended without asking, the agent's version, and a save that failed.
    pub(super) fn under_cards(&self, body: AnyElement, window: &Window, cx: &mut Context<Self>) -> Div {
        let cards: Vec<_> =
            [self.left_card(cx), self.theirs_card(cx), self.failed_card(cx)].into_iter().flatten().collect();
        let file = div().flex_1().min_h_0().relative();
        if cards.is_empty() {
            parts::keep_clear_of_card(None, window, cx);
            return file.child(body);
        }
        let (room, view) = (self.cards.clone(), cx.weak_entity());
        // At most as wide as a toast and a bit, and the toasts stand above it where they would cover it.
        let cards = v_flex().w_full().max_w(px(420.)).gap(theme::TIGHT).children(cards).on_prepaint(
            move |bounds, window, cx| {
                parts::keep_clear_of_card(Some(bounds), window, cx);
                if room.replace(bounds.size.height) != bounds.size.height {
                    window.on_next_frame(move |_, cx| view.update(cx, |_, cx| cx.notify()).unwrap_or(()));
                }
            },
        );
        let placed = h_flex().absolute().bottom(theme::NEAR).left(theme::NEAR).right(theme::NEAR).justify_center();
        // The last rows can be scrolled out from under the cards.
        file.child(div().size_full().pb(self.cards.get() + theme::NEAR * 2.).child(body)).child(placed.child(cards))
    }

    /// A text that was kept when AgentMind ended without asking.
    fn left_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (Some(at), Some((path, _))) = (&self.at, &self.wanted) else { return None };
        let left = waiting(at, path, cx).filter(|_| self.editing.is_none())?;
        let back = left.clone();
        let bring = parts::small(parts::normal("bring-back", "Bring it back")).on_click(cx.listener(
            move |this, _, window, cx| {
                this.bringing = Some(back.text.clone());
                done_with(&back, cx);
                this.begin_edit(window, cx);
            },
        ));
        let go = parts::small(parts::quiet("let-go", "Let it go")).on_click(cx.listener(move |_, _, _, cx| {
            done_with(&left, cx);
            cx.notify();
        }));
        Some(card("left", "Unsaved text from last time".into(), vec![bring, go], cx))
    }

    fn theirs_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let one = self.editor(cx)?.read(cx);
        let saving = one.saving;
        one.theirs.as_ref()?;
        let show = parts::small(parts::quiet("show-theirs", "Show its version")).on_click(cx.listener(
            |this, _, window, cx| {
                if let Some(editing) = this.editor(cx).cloned() {
                    editing.update(cx, |editing, cx| editing.show_theirs(window, cx));
                }
            },
        ));
        let mine = parts::small(parts::quiet("save-mine", "Save mine"))
            .disabled(saving)
            .on_click(cx.listener(|this, _, _, cx| this.save_edit(true, cx)));
        Some(card("theirs", "The agent changed this file".into(), vec![show, mine], cx))
    }

    fn failed_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let why = self.editor(cx)?.read(cx).failed.clone()?;
        Some(card("failed", why, Vec::new(), cx))
    }

    /// Beside the title: Edit, or while it is being changed Save and the way out.
    pub(super) fn edit_buttons(&self, cx: &mut Context<Self>) -> Div {
        let Some(editing) = self.editor(cx) else {
            let why = self.refusal();
            let edit = parts::small(parts::normal("edit", "Edit"))
                .disabled(why.is_some())
                .on_click(cx.listener(|this, _, window, cx| this.begin_edit(window, cx)));
            let says = why.unwrap_or_else(|| "Change this file".into());
            return h_flex().child(parts::keyed(edit, says, &EditFile, cx));
        };
        let editing = editing.read(cx);
        let save = parts::small(parts::normal("save", "Save"))
            .disabled(!editing.changed || editing.saving)
            .loading(editing.saving)
            .on_click(cx.listener(|this, _, _, cx| this.save_edit(false, cx)));
        let leave = parts::untold("stop-editing", IconName::Close, "Stop editing")
            .on_click(cx.listener(|this, _, window, cx| this.stop_edit(window, cx)));
        h_flex().gap(px(2.)).child(parts::keyed(save, "Save", &SaveFile, cx)).child(parts::keyed(
            leave,
            "Stop editing",
            &StopEditing,
            cx,
        ))
    }

    /// Stands after the title while the person has changes that are not saved.
    pub(super) fn unsaved_dot(&self, cx: &App) -> Option<AnyElement> {
        let (editing, _) = self.editing.as_ref()?;
        editing.read(cx).changed.then(|| {
            div()
                .id("unsaved")
                .role(Role::Status)
                .aria_label("Not saved")
                .tooltip(|window, cx| Tooltip::new("Not saved").build(window, cx))
                .child(parts::sign(Tone::You, cx))
                .into_any_element()
        })
    }

    pub(super) fn edit_body(&self, editing: &Entity<Editing>, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let one = editing.read(cx);
        let shift = shift(one.editor.read(cx).text().lines_len(), window, cx);
        let editor = Editor::new(&one.editor)
            .with_size(Size::XSmall)
            .appearance(false)
            .bordered(false)
            .line_height(relative(ROWS))
            .gutter_style(GutterStyle::default().with_gap(EDGE * 2.))
            .h_full()
            .aria_label(SharedString::from(format!("Change {}", one.path)));
        let editor = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(div().absolute().top_0().bottom_0().right_0().left(shift).child(editor));
        v_flex()
            .id("editing")
            .key_context("Editing FileEditor")
            .size_full()
            .bg(cx.theme().title_bar)
            .on_action(cx.listener(|this, _: &StopEditing, window, cx| this.stop_edit(window, cx)))
            .on_action(cx.listener(|this, _: &SaveFile, _, cx| this.save_edit(false, cx)))
            .child(div().flex_1().min_h_0().child(editor))
            .into_any_element()
    }
}
