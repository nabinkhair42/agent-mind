use super::moving::{Lift, Lifted};
use super::{Entry, change, refused, save};
use crate::changes_view::note;
use crate::theme;
use crate::ui::popup::At;
use crate::ui::{Down, MoveEarlier, MoveLater, Open, Shared, StopEditing, Up, panel, parts};
use agentmind_desktop::app::{App as Backend, Reply, Wish, Wishes};
use agentmind_desktop::drafts::{Mentioned, WISH, whole};
use agentmind_desktop::graph::Session;
use agentmind_desktop::words::sending;
use agentmind_desktop::{mention, pictures, wishes};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::menu::ShowContextMenu;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, Sizable as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;
use std::sync::Arc;

/// Its words on the New task page.
#[derive(Clone)]
pub struct OpenWish {
    pub id: String,
    pub project: String,
}

/// In the field.
pub(super) enum Writes {
    New,
    /// The wish as it was, and its words as the field showed them.
    Old(Wish, String),
}

pub struct Column {
    pub(super) shared: Shared,
    pub(super) focus: FocusHandle,
    pub(super) session: Arc<Session>,
    pub(super) selected: Option<String>,
    pub(super) writes: Option<Writes>,
    saving: bool,
    text: Entity<TextareaState>,
    pub(super) menu: Entity<At>,
    pub(super) scroll: ScrollHandle,
    /// Where each card stands on the screen with the space below it, and how many of them are the session's own.
    pub(super) places: Vec<Bounds<Pixels>>,
    pub(super) own: usize,
    pub(super) lift: Option<Lift>,
    /// What a screen reader hears after a move.
    pub(super) said: SharedString,
    _watch: [Subscription; 3],
}

impl EventEmitter<OpenWish> for Column {}

impl Column {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 8).placeholder("What comes later?").submit_on_enter(true)
        });
        let watch = [
            cx.observe(&shared.wishes, |this, _, cx| this.follow(cx)),
            cx.subscribe_in(&text, window, |this, text, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if matches!(this.writes, Some(Writes::New)) {
                        let text = text.read(cx).value().to_string();
                        this.shared.drafts().write(&this.draft(), text);
                        this.shared.save_drafts(cx);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { shift: false, .. } => this.save(window, cx),
                _ => {}
            }),
            cx.on_release(|this, _| this.let_go()),
        ];
        Self {
            shared,
            focus: cx.focus_handle().tab_stop(true),
            session: Arc::default(),
            selected: None,
            writes: None,
            saving: false,
            text,
            menu: cx.new(|_| At::default()),
            scroll: ScrollHandle::new(),
            places: Vec::new(),
            own: 0,
            lift: None,
            said: SharedString::default(),
            _watch: watch,
        }
    }

    pub fn show(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        self.session = session;
        self.recall(window, cx);
        cx.notify();
    }

    /// The same one for the whole chat.
    fn draft(&self) -> String {
        self.session.earlier.last().unwrap_or(&self.session.id).clone() + WISH
    }

    /// Another page can have changed the draft.
    fn recall(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.shared.drafts().text(&self.draft()).to_string();
        if matches!(self.writes, Some(Writes::New)) && draft != *self.text.read(cx).value() {
            self.fill(draft, window, cx);
        }
    }

    /// With the cursor at its end.
    fn fill(&self, words: String, window: &mut Window, cx: &mut Context<Self>) {
        let end = words.len();
        self.text.update(cx, |text, cx| {
            text.set_value(words, window, cx);
            text.set_selected_range(end..end, cx);
        });
    }

    /// The one that is edited can go away meanwhile. New words stay in the field, as those of another wish.
    fn follow(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(Writes::Old(wish, was)) = &self.writes else { return };
        if self.saving || self.shared.wishes.read(cx).get(&wish.id).is_some() {
            return;
        }
        let text = self.text.read(cx).value().to_string();
        let changed = text != *was;
        self.let_go();
        self.writes = changed.then_some(Writes::New);
        if changed {
            self.shared.drafts().give_back(&self.draft(), &text);
            self.shared.save_drafts(cx);
        }
    }

    /// The session gets no wish that is still being edited.
    fn let_go(&self) {
        if let Some(Writes::Old(wish, _)) = &self.writes {
            self.shared.backend.hold_wish(&wish.id, false);
        }
    }

    pub(super) fn listed(&self, cx: &App) -> Vec<Rc<Entry>> {
        self.shared.wishes.read(cx).of(&self.session)
    }

    /// Its own ones, and below them those of its project.
    fn rows(&self, cx: &App) -> Vec<Rc<Entry>> {
        let list = self.shared.wishes.read(cx);
        let mut all = list.of(&self.session);
        all.extend(list.of_project(&self.session.project));
        all
    }

    pub(super) fn place_of(&self, id: &str, cx: &App) -> Option<usize> {
        self.rows(cx).iter().position(|entry| entry.wish.id == id)
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(entry) = self.rows(cx).get(ix) {
            self.selected = Some(entry.wish.id.clone());
            // The line above those of the project is a row too.
            self.scroll.scroll_to_item(ix + usize::from(ix >= self.own));
            cx.notify();
        }
    }

    fn along(&mut self, step: isize, cx: &mut Context<Self>) {
        let at = self.selected.as_ref().and_then(|id| self.place_of(id, cx));
        if let Some(to) = at.map_or(Some(0), |at| at.checked_add_signed(step)) {
            self.select(to, cx);
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.writes, Some(Writes::New)) {
            self.let_go();
            self.writes = Some(Writes::New);
            self.recall(window, cx);
            // The new one comes after the last.
            self.scroll.scroll_to_bottom();
        }
        self.text.update(cx, |text, cx| text.focus(window, cx));
        cx.notify();
    }

    pub(super) fn edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.shared.wishes.read(cx);
        let Some(wish) = list.get(id).filter(|wish| list.starts.as_ref() != Some(&wish.id)).cloned() else { return };
        self.selected = Some(id.into());
        if !matches!(&self.writes, Some(Writes::Old(now, _)) if now.id == id) {
            self.let_go();
            self.shared.backend.hold_wish(id, true);
            // Its pictures and what stands below it for other sessions stay as they are.
            let words = pictures::taken(mention::sentence(&wish.text)).0;
            self.writes = Some(Writes::Old(wish, words.clone()));
            self.fill(words, window, cx);
        }
        self.text.update(cx, |text, cx| text.focus(window, cx));
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.text.read(cx).value().to_string();
        let (shared, session, draft) = (self.shared.clone(), self.session.id.clone(), self.draft());
        let old = match &self.writes {
            Some(Writes::New) if !words.trim().is_empty() => None,
            Some(Writes::Old(_, was)) if words == *was => return self.close(window, cx),
            Some(Writes::Old(wish, _)) if !words.trim().is_empty() || !pictures::taken(&wish.text).1.is_empty() => {
                Some(wish.clone())
            }
            _ => return,
        };
        if std::mem::replace(&mut self.saving, true) {
            return;
        }
        cx.notify();
        let new = old.is_none();
        cx.spawn_in(window, async move |this, cx| {
            let saved = match old {
                None => save(&shared, session, words, Vec::new(), cx).await.inspect(|_| {
                    shared.drafts().write(&draft, String::new());
                }),
                Some(wish) => change(&shared, move |backend| reword(backend, &wish, &words), cx).await,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                cx.notify();
                match saved {
                    Ok(id) => {
                        this.shared.save_drafts(cx);
                        this.selected = Some(id.clone());
                        if !new {
                            this.close(window, cx);
                        } else if matches!(this.writes, Some(Writes::New)) && this.draft() == draft {
                            this.fill(String::new(), window, cx);
                            this.text.update(cx, |text, cx| text.focus(window, cx));
                            if let Some(ix) = this.place_of(&id, cx) {
                                this.scroll.scroll_to_item(ix);
                            }
                        }
                    }
                    Err(why) => refused("The wish was not saved", &why, window, cx),
                }
            });
        })
        .detach();
    }

    /// What was typed for a new one stays among the drafts, for the next time.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.let_go();
        self.writes = None;
        cx.notify();
        if self.text.focus_handle(cx).is_focused(window) {
            self.focus.focus(window, cx);
        }
    }

    pub(super) fn field(&self, cx: &mut Context<Self>) -> Div {
        let empty = self.text.read(cx).value().trim().is_empty();
        let (label, verb) = match &self.writes {
            Some(Writes::Old(..)) => ("Edit the wish", "Save"),
            _ => ("Add a wish", "Add"),
        };
        let text = Textarea::new(&self.text)
            .appearance(false)
            .with_size(Size::XSmall)
            .text_size(theme::BODY)
            .aria_label(label)
            .disabled(self.saving);
        let cancel = parts::small(parts::normal("cancel-wish", "Cancel"))
            .disabled(self.saving)
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)));
        let done = parts::small(parts::main("save-wish", verb))
            .loading(self.saving)
            .disabled(empty)
            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        div()
            .w_full()
            .key_context("Editing")
            .on_action(cx.listener(|this, _: &StopEditing, window, cx| this.close(window, cx)))
            .child(
                panel::tray(cx)
                    .child(panel::surface(cx).p(theme::CLOSE).child(text))
                    .child(h_flex().pt(theme::TIGHT).gap(theme::TIGHT).justify_end().child(cancel).child(done)),
            )
    }

    /// One change of the list that needs no toast, because the row shows it.
    pub(super) fn ask(
        &self,
        ask: impl FnOnce(&Backend) -> Reply<Wishes> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shared.change_wishes(ask, window, cx);
    }

    fn pause(&self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let chat: Vec<_> = std::iter::once(&self.session.id).chain(&self.session.earlier).cloned().collect();
        self.ask(move |backend| backend.pause_wishes(&chat, on), window, cx);
    }

    fn header(&self, paused: bool, says: Option<String>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let quiet = cx.theme().muted_foreground;
        let (icon, name) = if paused {
            (assets::IconName::Play, "Let the list go on")
        } else {
            (assets::IconName::Pause, "Pause the list")
        };
        let pause = parts::icon("pause-wishes", icon, name)
            .size(theme::SMALL_BUTTON)
            .on_click(cx.listener(move |this, _, window, cx| this.pause(!paused, window, cx)));
        let says = says.map(|says| div().id("wishes-next").role(Role::Status).child(says));
        h_flex()
            .flex_none()
            .min_h(theme::COLUMN_HEADER)
            .py(theme::TIGHT)
            .pl(theme::APART)
            .pr(theme::NEAR)
            .gap(theme::TIGHT)
            .text_size(theme::SMALL)
            .text_color(quiet)
            .child(div().flex_1().min_w_0().children(says))
            .child(pause)
            .child(
                parts::icon("add-wish", IconName::Plus, "Add a wish")
                    .size(theme::SMALL_BUTTON)
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
            )
    }

    fn empty(&self, cx: &mut Context<Self>) -> Div {
        if let Err(why) = sending(&self.session) {
            return note(Some("No wishes here"), why, cx);
        }
        let add = parts::normal("add-wish", "Add a wish")
            .icon(IconName::Plus)
            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)));
        note(None, "What the session does next, once it is done.", cx).child(add.mt(theme::CLOSE))
    }
}

/// Gives the id back, as adding one does.
fn reword(backend: &Backend, wish: &Wish, words: &str) -> Reply<(String, Wishes)> {
    let named = mention::quoted(&wish.text).into_iter().filter(|(_, name)| words.contains(name));
    let named: Vec<_> = named.map(|(id, name)| Mentioned { name: name.into(), id: id.into(), about: None }).collect();
    let text = pictures::with(words.trim(), &pictures::taken(mention::sentence(&wish.text)).1);
    let text = whole(&text, &named, |id| backend.mention(id, true))?;
    Ok((wish.id.clone(), backend.keep_wish(&wish.id, &wish.session, &wish.project, &text)?))
}

impl Focusable for Column {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.writes.is_some() { self.text.focus_handle(cx) } else { self.focus.clone() }
    }
}

impl Render for Column {
    // shortcut: every card is drawn, use a list as the board does when somebody keeps hundreds of wishes.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let all = self.rows(cx);
        self.own = self.listed(cx).len();
        self.places.resize(all.len(), Bounds::default());
        if self.lift.as_ref().is_some_and(|lift| !cx.has_active_drag() || self.place_of(&lift.id, cx).is_none()) {
            self.lift = None;
        }
        let paused = self.shared.wishes.read(cx).is_paused(&self.session);
        let own: Vec<_> = all[..self.own].iter().map(|entry| &entry.wish).collect();
        let says = wishes::next(&self.session, &own, paused);
        let next = own.iter().find(|wish| wish.may_run()).filter(|_| !paused).map(|wish| wish.id.clone());
        let mut cards: Vec<_> = all
            .iter()
            .enumerate()
            .map(|(ix, entry)| self.card(ix, entry, next.as_ref() == Some(&entry.wish.id), window, cx))
            .collect();
        if all.len() > self.own {
            let line = h_flex()
                .h(theme::COLUMN_HEADER)
                .flex_none()
                .px(theme::TIGHT)
                .text_size(theme::SMALL)
                .text_color(cx.theme().muted_foreground)
                .child("From the project");
            cards.insert(self.own, line.into_any_element());
        }
        let writes_new = matches!(self.writes, Some(Writes::New));
        // The field grows a frame after its words came, and would cover the last wish.
        let typed = self.text.focus_handle(cx).is_focused(window) && !self.text.read(cx).value().is_empty();
        let at_end = -self.scroll.offset().y >= self.scroll.max_offset().y - px(1.);
        if writes_new && typed && at_end && self.lift.is_none() {
            self.scroll.scroll_to_bottom();
        }
        let body = if all.is_empty() && !writes_new {
            vec![self.empty(cx).into_any_element()]
        } else {
            let field = writes_new
                .then(|| div().flex_none().px(theme::NEAR).pb(theme::NEAR).child(self.field(cx)).into_any_element());
            let list = v_flex()
                .id("wish-cards")
                .w_full()
                .min_h_0()
                .px(theme::NEAR)
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .children(cards)
                .on_drag_move(
                    cx.listener(|this, event: &DragMoveEvent<Lifted>, _, cx| this.drag(event.event.position.y, cx)),
                )
                .capture_any_mouse_up(cx.listener(|this, _, window, cx| this.drop_lifted(window, cx)))
                .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, window, cx| this.drop_lifted(window, cx)));
            // As high as its wishes, until there is no more room: then it scrolls, and the field stays below it.
            let list = v_flex()
                .relative()
                .flex_initial()
                .min_h_0()
                .child(list)
                .child(parts::fades(&self.scroll, cx.theme().title_bar, px(0.)))
                .child(Scrollbar::vertical(&self.scroll));
            let header = self.header(paused, says, cx).into_any_element();
            [Some(header), Some(list.into_any_element()), field].into_iter().flatten().collect()
        };
        v_flex()
            .id("wishes")
            .role(Role::List)
            .aria_label(format!("Wishes, {}", self.own))
            .size_full()
            .track_focus(&self.focus)
            // Only then, because Enter also presses the buttons in the tab.
            .when(self.focus.is_focused(window), |d| d.key_context("Cards Wishes"))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.along(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.along(1, cx)))
            .on_action(cx.listener(|this, _: &MoveEarlier, window, cx| this.step(false, window, cx)))
            .on_action(cx.listener(|this, _: &MoveLater, window, cx| this.step(true, window, cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| {
                if let Some(id) = this.selected.clone() {
                    this.edit(&id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowContextMenu, window, cx| {
                let Some(id) = this.selected.clone() else { return };
                if let Some(at) = this.place_of(&id, cx).and_then(|ix| this.places.get(ix)).map(Bounds::bottom_left) {
                    this.menu_of(id, at, window, cx);
                }
            }))
            .child(self.menu.clone())
            .child(LiveRegion::new("wish-moved", self.said.clone()).absolute().size_0().overflow_hidden())
            .children(body)
    }
}
