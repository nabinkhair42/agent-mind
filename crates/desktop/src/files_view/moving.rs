//! What goes into another folder of the tree, by dragging or with Cut, Copy and Paste, and only by the person's own hand
//! (ADR 0053).

use super::FilesView;
use super::edit;
use super::list::Rows;
use super::menu::{Of, folder_at, name_of};
use crate::theme;
use crate::ui::files;
use crate::ui::parts::{Toast, Tone};
use agentmind_desktop::files::{Root, kind};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::list::ListState;
use gpui_kit::component::scroll::ScrollbarHandle as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::*;
use std::time::Duration;

/// A closed folder opens after the pointer stood on it for so long with something in its hand.
const OPENS: Duration = Duration::from_millis(500);

/// A row in the person's hand, and how far the pointer stood in it.
#[derive(Clone)]
pub(super) struct Dragged {
    pub(super) path: String,
    pub(super) folder: bool,
    pub(super) at: Point<Pixels>,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let name = name_of(&self.path);
        let icon = if self.folder { Icon::new(Lucide::Folder) } else { files::icon(kind(&name)) };
        let held = h_flex()
            .h(theme::FILE_ROW)
            .gap(theme::CLOSE)
            .px(theme::CLOSE)
            .rounded(theme::SURFACE_RADIUS)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_size(theme::BODY)
            .text_color(theme.popover_foreground)
            .child(icon.with_size(theme::SMALL_ICON).flex_none().text_color(theme.muted_foreground))
            .child(name);
        // Beside the pointer, which would hide the name.
        div().pl(self.at.x + theme::NEAR).pt(self.at.y).child(held)
    }
}

/// What Cut or Copy took, for Paste in the folder of the same session.
pub(super) struct Taken {
    path: String,
    cut: bool,
    /// What the clipboard of the system got with it. Once it holds something else, the keys for Paste mean that.
    text: Option<String>,
}

/// The folder that something lies in, empty for the top one.
pub(super) fn parent(path: &str) -> &str {
    folder_at(Of::File, path)
}

pub(super) fn join(within: &str, name: &str) -> String {
    if within.is_empty() { name.into() } else { format!("{within}/{name}") }
}

/// Not where it lies already, and no folder into itself.
fn goes(from: &str, into: &str) -> bool {
    parent(from) != into && edit::after(into, from, "").is_none()
}

/// The ring of the folder that would take what is dropped.
pub(super) fn ring(cx: &App) -> Div {
    div().absolute().inset_0().rounded(theme::SURFACE_RADIUS - theme::TIGHT).border_1().border_color(cx.theme().ring)
}

impl Rows {
    /// The folder that what is dragged would go into, empty for the top one.
    fn under(&self, at: Point<Pixels>, list: &ListState<Self>) -> Option<&str> {
        let (area, offset) = (list.scroll_handle().viewport_bounds(), list.scroll_handle().offset());
        // The files that fit what was typed stand there without their folders.
        if self.filtered() || !area.contains(&at) {
            return None;
        }
        let row = ((at.y - area.top() - offset.y - theme::ROW_SIDE) / theme::FILE_ROW).max(0.) as usize;
        let node = self.rows.get(row).and_then(|ix| self.tree.nodes.get(*ix));
        Some(node.map_or("", |node| folder_at(Of::from(node), &node.path)))
    }
}

impl FilesView {
    /// While something is dragged over the tree: the folder under the pointer is marked, and opens after a moment.
    pub(super) fn drag_over(&mut self, from: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.list.0.read(cx);
        let under = list.delegate().under(at, list).filter(|into| goes(from, into) && self.cannot_write.is_none());
        let over = under.map(String::from);
        if over == list.delegate().over {
            return;
        }
        self.over(over.clone(), cx);
        let closed = over.filter(|folder| !self.list.0.read(cx).delegate().is_open(folder));
        self.opens = match closed {
            None => Task::ready(()),
            Some(folder) => cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(OPENS).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if cx.has_active_drag() {
                        this.change_rows(window, cx, |rows, _| rows.open_row(&folder));
                        if this.unread(cx) {
                            this.refresh(window, cx);
                        }
                    }
                });
            }),
        };
    }

    fn over(&mut self, over: Option<String>, cx: &mut Context<Self>) {
        self.list.0.update(cx, |list, cx| {
            list.delegate_mut().over = over;
            cx.notify();
        });
    }

    pub(super) fn dropped(&mut self, from: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.opens = Task::ready(());
        self.over(None, cx);
        let list = self.list.0.read(cx);
        let Some(into) = list.delegate().under(at, list).filter(|into| goes(from, into)) else { return };
        let to = join(into, &name_of(from));
        self.carry(from.into(), to, window, cx);
    }

    /// Moves it, after the person dropped or pasted it. A note says where it went, and can take it back.
    pub(super) fn carry(&mut self, from: String, to: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.at.clone() else { return };
        if let Some(why) = self.refuses_writing() {
            return Toast::new("files", Tone::Bad, "This session cannot be changed").about(why).show(window, cx);
        }
        self.carries((at, self.session.clone()), from, to, true, window, cx);
    }

    /// `place` is the one in which it began, because "Undo" can come while another session is open.
    fn carries(
        &mut self,
        place: (Root, String),
        from: String,
        to: String,
        tells: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (backend, session) = (self.shared.backend.clone(), place.1.clone());
        let (here, there) = (from.clone(), to.clone());
        let moved = cx.background_spawn(async move { backend.move_file(&session, &here, &there) });
        cx.spawn_in(window, async move |this, cx| {
            let moved = moved.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let name = name_of(&from);
                if let Err(why) = moved {
                    let title = format!("{name} stays where it is");
                    return Toast::new("files", Tone::Bad, title).about(why).show(window, cx);
                }
                this.moved(&place, &from, &to, window, cx);
                if !tells {
                    return;
                }
                let into = Some(parent(&to)).filter(|into| !into.is_empty()).unwrap_or("the top folder");
                let title = format!("{name} moved to {into}");
                let view = cx.weak_entity();
                let undo = move |window: &mut Window, cx: &mut App| {
                    let (place, from, to) = (place.clone(), from.clone(), to.clone());
                    let _ = view.update(cx, |this, cx| this.carries(place, to, from, false, window, cx));
                };
                Toast::new("files", Tone::Good, title).act("Undo", undo).show(window, cx);
            });
        })
        .detach();
    }

    pub(super) fn take(&mut self, path: String, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(why) = if cut { self.refuses_writing() } else { self.cannot_copy.clone() } {
            return Toast::new("files", Tone::Bad, "This session cannot be changed").about(why).show(window, cx);
        }
        let text = self.whole(&path).map(|place| place.to_string_lossy().into_owned());
        if let Some(text) = text.clone() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        self.taken = Some(Taken { path, cut, text });
        self.dim_cut(cx);
        // So that the keys for Paste and Escape come here, also after the menu.
        self.list.0.update(cx, |list, cx| list.focus(window, cx));
    }

    fn dim_cut(&mut self, cx: &mut Context<Self>) {
        let cut = self.taken.as_ref().filter(|taken| taken.cut).map(|taken| taken.path.clone());
        self.list.0.update(cx, |list, cx| {
            list.delegate_mut().cut = cut;
            cx.notify();
        });
    }

    /// Escape. False when nothing was cut.
    pub(super) fn let_go(&mut self, cx: &mut Context<Self>) -> bool {
        let cut = self.taken.take_if(|taken| taken.cut).is_some();
        self.dim_cut(cx);
        cut
    }

    /// Why nothing can be pasted now.
    pub(super) fn refuses_paste(&self) -> Option<SharedString> {
        match &self.taken {
            None => Some("Nothing was cut or copied here.".into()),
            Some(taken) if taken.cut => self.refuses_writing(),
            Some(_) => self.cannot_copy.clone(),
        }
    }

    /// Whether the keys for Paste mean what was taken here, and not a text from elsewhere.
    pub(super) fn holds_taken(&self, cx: &App) -> bool {
        let now = || cx.read_from_clipboard().and_then(|item| item.text());
        self.taken.as_ref().is_some_and(|taken| taken.text.is_none() || taken.text == now())
    }

    /// Into the folder of this row, or beside its file.
    pub(super) fn paste(&mut self, of: Of, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Taken { path: from, cut, .. }) = &self.taken else { return };
        let (from, cut) = (from.clone(), *cut);
        // A folder that is pasted on itself goes beside itself.
        let into = if from == path { parent(path) } else { folder_at(of, path) };
        if !cut {
            return self.copy(from, into.into(), window, cx);
        }
        self.let_go(cx);
        if parent(&from) != into {
            let to = join(into, &name_of(&from));
            self.carry(from, to, window, cx);
        }
    }

    pub(super) fn copy(&mut self, from: String, into: String, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, session) = (self.shared.backend.clone(), self.session.clone());
        let (asked, name) = (session.clone(), name_of(&from));
        let folder = self.list.0.read(cx).delegate().tree.nodes.iter().any(|node| node.path == from && node.folder());
        let copied = cx.background_spawn(async move { backend.copy_file(&asked, &from, &into) });
        cx.spawn_in(window, async move |this, cx| {
            let copied = copied.await;
            let _ = this.update_in(cx, |this, window, cx| match copied {
                Ok(_) if this.session != session => {}
                Ok(path) => {
                    if folder {
                        this.keep_made(path.clone());
                    }
                    this.refresh(window, cx);
                    this.point_at(&path, window, cx);
                }
                Err(why) => {
                    Toast::new("files", Tone::Bad, format!("{name} was not copied")).about(why).show(window, cx)
                }
            });
        })
        .detach();
    }

    /// After something moved or has another name: what is typed into it, the open page and the tree follow.
    pub(super) fn moved(
        &mut self,
        (at, session): &(Root, String),
        from: &str,
        to: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        edit::renamed(at, from, to, cx);
        if self.session != *session || self.at.as_ref() != Some(at) {
            return;
        }
        self.list.0.update(cx, |list, _| list.delegate_mut().moved(from, to));
        if let Some(taken) = &mut self.taken
            && let Some(now) = edit::after(&taken.path, from, to)
        {
            taken.path = now;
        }
        self.dim_cut(cx);
        for made in &mut self.made {
            if let Some(now) = edit::after(made, from, to) {
                *made = now;
            }
        }
        // Git names the folder that it left no more when it was the last in it.
        if !parent(from).is_empty() {
            self.keep_made(parent(from).into());
        }
        if let Some((open, _)) = &mut self.wanted
            && let Some(now) = edit::after(open, from, to)
        {
            *open = now.clone();
            let browsing = self.browsing;
            self.open(now, None, window, cx);
            self.browsing = browsing;
        }
        self.refresh(window, cx);
        self.point_at(to, window, cx);
    }
}
