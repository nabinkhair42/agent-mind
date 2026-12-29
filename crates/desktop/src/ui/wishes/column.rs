use super::moving::{Lift, Lifted};
use super::{Entry, refused, save};
use crate::theme;
use crate::ui::picker::{Choice, Chosen, Picker};
use crate::ui::popup::At;
use crate::ui::{Down, MoveEarlier, MoveLater, Open, Right, Shared, StopEditing, Up, panel, parts};
use agentmind_desktop::app::{HERE, Wish};
use agentmind_desktop::task::NO_PROJECT;
use agentmind_desktop::{wishes, words};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::menu::ShowContextMenu;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

/// The key of a wish that is being written among the drafts. No session has it.
const NEW: &str = "new-wish";

/// Its words on the New task page.
pub struct OpenWish(pub Wish);

/// The keyboard goes to the cards beside.
pub struct Leave;

pub struct Column {
    pub(super) shared: Shared,
    pub(super) focus: FocusHandle,
    /// That of the board. None for all.
    pub(super) project: Option<String>,
    pub(super) selected: Option<String>,
    adding: bool,
    saving: bool,
    text: Entity<TextareaState>,
    to: Entity<Picker>,
    pub(super) menu: Entity<At>,
    pub(super) scroll: ScrollHandle,
    /// Where each card stands on the screen with the space below it.
    pub(super) places: Vec<Bounds<Pixels>>,
    pub(super) lift: Option<Lift>,
    /// What a screen reader hears after a move.
    pub(super) said: SharedString,
    _watch: [Subscription; 3],
}

impl EventEmitter<OpenWish> for Column {}
impl EventEmitter<Leave> for Column {}

impl Column {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 8).placeholder("What comes later?").submit_on_enter(true)
        });
        let to = cx.new(|cx| Picker::new("Project", Some("Find a project"), Vec::new(), None, window, cx));
        let watch = [
            cx.observe(&shared.wishes, |_, _, cx| cx.notify()),
            cx.subscribe_in(&text, window, |this, text, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.shared.drafts().write(NEW, text.read(cx).value().to_string());
                    this.shared.save_drafts(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { shift: false, .. } => this.save(window, cx),
                _ => {}
            }),
            // Later, because the menu takes the keyboard first when it closes.
            cx.subscribe_in(&to, window, |_, _, _: &Chosen, window, cx| {
                cx.defer_in(window, |this, window, cx| this.text.update(cx, |text, cx| text.focus(window, cx)))
            }),
        ];
        Self {
            shared,
            focus: cx.focus_handle().tab_stop(true),
            project: None,
            selected: None,
            adding: false,
            saving: false,
            text,
            to,
            menu: cx.new(|_| At::default()),
            scroll: ScrollHandle::new(),
            places: Vec::new(),
            lift: None,
            said: SharedString::default(),
            _watch: watch,
        }
    }

    pub fn turn_to(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        if self.project != project {
            (self.project, self.lift) = (project, None);
            self.scroll.set_offset(Point::default());
            cx.notify();
        }
    }

    /// Whether the board has this column now.
    pub fn is_there(&self, cx: &App) -> bool {
        self.adding || !self.listed(cx).is_empty()
    }

    pub(super) fn listed(&self, cx: &App) -> Vec<Rc<Entry>> {
        self.shared.wishes.read(cx).of(self.project.as_deref())
    }

    pub(super) fn place_of(&self, id: &str, cx: &App) -> Option<usize> {
        self.listed(cx).iter().position(|entry| entry.wish.id == id)
    }

    pub(super) fn projects(&self, cx: &App) -> Vec<String> {
        let all = self.shared.wishes.read(cx).of(None);
        wishes::projects(&self.shared.sessions.borrow(), &all.iter().map(|entry| &entry.wish).collect::<Vec<_>>())
    }

    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let at = self.selected.as_ref().and_then(|id| self.place_of(id, cx)).unwrap_or(0);
        self.select(at, cx);
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(entry) = self.listed(cx).get(ix) {
            self.selected = Some(entry.wish.id.clone());
            self.scroll.scroll_to_item(ix);
            cx.notify();
        }
    }

    fn along(&mut self, step: isize, cx: &mut Context<Self>) {
        let at = self.selected.as_ref().and_then(|id| self.place_of(id, cx));
        if let Some(to) = at.map_or(Some(0), |at| at.checked_add_signed(step)) {
            self.select(to, cx);
        }
    }

    pub fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.adding {
            self.adding = true;
            let draft = self.shared.drafts().text(NEW).to_string();
            self.text.update(cx, |text, cx| text.set_value(draft, window, cx));
            let all = self.projects(cx);
            let last = self.shared.last.borrow().folders.get(HERE).map(|(project, _)| project.clone());
            let chosen = last.filter(|last| all.contains(last)).or(all.first().cloned());
            let row = |name: &String| Choice::new(name, words::project(name).to_string(), IconName::Folder);
            self.to.update(cx, |to, cx| to.offer(all.iter().map(row).collect(), chosen, cx));
        }
        self.text.update(cx, |text, cx| text.focus(window, cx));
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.text.read(cx).value().to_string();
        if self.saving || words.trim().is_empty() {
            return;
        }
        self.saving = true;
        cx.notify();
        let chosen = self.project.clone().or_else(|| self.to.read(cx).chosen(cx).cloned());
        let (shared, project) = (self.shared.clone(), chosen.unwrap_or(NO_PROJECT.into()));
        cx.spawn_in(window, async move |this, cx| {
            let added = save(&shared, project, words, Vec::new(), cx).await;
            if added.is_ok() {
                shared.drafts().write(NEW, String::new());
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                cx.notify();
                match added {
                    Ok(id) => {
                        this.shared.save_drafts(cx);
                        this.selected = Some(id);
                        this.close(window, cx);
                    }
                    Err(why) => refused("The wish was not saved", &why, window, cx),
                }
            });
        })
        .detach();
    }

    /// What was typed stays among the drafts, for the next time.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = false;
        cx.notify();
        if !self.is_there(cx) {
            cx.emit(Leave);
        } else if self.text.focus_handle(cx).is_focused(window) {
            self.enter(window, cx);
        }
    }

    fn field(&self, cx: &mut Context<Self>) -> Div {
        let empty = self.text.read(cx).value().trim().is_empty();
        let text = Textarea::new(&self.text)
            .appearance(false)
            .with_size(Size::XSmall)
            .text_size(theme::BODY)
            .aria_label("Add a wish")
            .disabled(self.saving);
        let to = self
            .project
            .is_none()
            .then(|| Picker::draw(&self.to, "Project", Icon::new(IconName::Folder), None, self.saving, cx));
        let cancel = parts::small(parts::normal("cancel-wish", "Cancel"))
            .disabled(self.saving)
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)));
        let add = parts::small(parts::main("save-wish", "Add"))
            .loading(self.saving)
            .disabled(empty)
            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        div()
            .flex_none()
            .pb(theme::NEAR)
            .key_context("Editing")
            .on_action(cx.listener(|this, _: &StopEditing, window, cx| this.close(window, cx)))
            .child(
                panel::tray(cx)
                    .child(panel::surface(cx).p(theme::CLOSE).child(text))
                    .children(to.map(|to| h_flex().pt(theme::TIGHT).child(to)))
                    .child(h_flex().pt(theme::TIGHT).gap(theme::TIGHT).justify_end().child(cancel).child(add)),
            )
    }
}

impl Render for Column {
    // shortcut: every card is drawn, use a list as the other columns do when somebody keeps hundreds of wishes.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let all = self.listed(cx);
        self.places.resize(all.len(), Bounds::default());
        if self.lift.as_ref().is_some_and(|lift| !cx.has_active_drag() || self.place_of(&lift.id, cx).is_none()) {
            self.lift = None;
        }
        let cards: Vec<_> = all
            .iter()
            .enumerate()
            .map(|(ix, entry)| self.card(ix, all.len(), entry, window, cx).into_any_element())
            .collect();
        let field = self.adding.then(|| self.field(cx));
        let theme = cx.theme();
        let header = h_flex()
            .flex_none()
            .h(theme::COLUMN_HEADER)
            .pt(theme::TIGHT)
            .pl(theme::TIGHT)
            .gap(theme::CLOSE)
            .text_size(theme::BODY)
            .child(div().font_weight(FontWeight::MEDIUM).child("Wishes"))
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .font_features(theme::numbers())
                    .child(words::number(all.len())),
            )
            .child(div().flex_1())
            .child(
                parts::icon("add-wish", IconName::Plus, "Add a wish")
                    .size(theme::SMALL_BUTTON)
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
            );
        let list = v_flex()
            .id("wish-cards")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(cards)
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<Lifted>, _, cx| this.drag(event.event.position.y, cx)),
            )
            .capture_any_mouse_up(cx.listener(|this, _, window, cx| this.drop_lifted(window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, window, cx| this.drop_lifted(window, cx)));
        let list = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(list)
            .child(parts::fades(&self.scroll, theme.background, px(0.)))
            .child(Scrollbar::vertical(&self.scroll));
        v_flex()
            .id("wishes")
            .role(Role::List)
            .aria_label(format!("Wishes, {}", all.len()))
            .size_full()
            .track_focus(&self.focus)
            // Only then, because Enter also presses the buttons in the column.
            .when(self.focus.is_focused(window), |d| d.key_context("Cards Wishes"))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.along(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.along(1, cx)))
            .on_action(cx.listener(|_, _: &Right, _, cx| cx.emit(Leave)))
            .on_action(cx.listener(|_, _: &crate::ui::Left, _, _| {}))
            .on_action(cx.listener(|this, _: &MoveEarlier, window, cx| this.step(false, window, cx)))
            .on_action(cx.listener(|this, _: &MoveLater, window, cx| this.step(true, window, cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| {
                let list = this.shared.wishes.read(cx);
                let wish = this.selected.as_ref().filter(|id| list.starts.as_ref() != Some(id));
                if let Some(wish) = wish.and_then(|id| list.get(id)).cloned() {
                    cx.emit(OpenWish(wish));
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
            .child(header)
            .children(field)
            .child(list)
    }
}
