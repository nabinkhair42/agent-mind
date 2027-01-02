use super::moving::{Lift, Lifted};
use super::{Entry, change, refused, save};
use crate::changes_view::note;
use crate::theme;
use crate::ui::composer::chooser::{Before, Chooser, Target, add_button, boxed, pictures_row, with_before, with_list};
use crate::ui::composer::{problem, writing};
use crate::ui::popup::At;
use crate::ui::{Down, MoveEarlier, MoveLater, Open, OpenSkill, Shared, StopEditing, Up, panel, parts};
use agentmind_desktop::app::{App as Backend, Reply, Wish, Wishes};
use agentmind_desktop::drafts::{Mentioned, WISH, whole};
use agentmind_desktop::graph::Session;
use agentmind_desktop::wishes;
use agentmind_desktop::words::sending;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::menu::ShowContextMenu;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, h_flex, v_flex};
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
    /// The wish as it was, and all that the box held of it at first.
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
    chooser: Entity<Chooser>,
    pub(super) menu: Entity<At>,
    pub(super) scroll: ScrollHandle,
    /// Where each card stands on the screen with the space below it, and how many of them are the session's own.
    pub(super) places: Vec<Bounds<Pixels>>,
    pub(super) own: usize,
    pub(super) lift: Option<Lift>,
    /// What a screen reader hears after a move.
    pub(super) said: SharedString,
    _watch: [Subscription; 4],
}

impl EventEmitter<OpenWish> for Column {}
impl EventEmitter<OpenSkill> for Column {}

impl Column {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 8).placeholder("What comes later?").submit_on_enter(true)
        });
        let chooser = cx.new(|cx| Chooser::new(shared.clone(), &text, window, cx));
        let watch = [
            cx.subscribe(&chooser, |_, _, open: &OpenSkill, cx| cx.emit(open.clone())),
            cx.observe(&shared.wishes, |this, _, cx| this.follow(cx)),
            cx.subscribe_in(&text, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    // None while an earlier message stands there unchanged.
                    let typed = this.chooser.update(cx, |chooser, cx| chooser.typed(cx));
                    if let Some(text) = typed.filter(|_| matches!(this.writes, Some(Writes::New))) {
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
            chooser,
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
        let target = Some(Target::session(&session));
        self.session = session;
        let key = Some(self.key());
        self.chooser.update(cx, |chooser, cx| {
            chooser.wish = key;
            chooser.aim(target, window, cx);
        });
        self.recall(window, cx);
        cx.notify();
    }

    /// The same one for the whole chat.
    fn draft(&self) -> String {
        self.session.earlier.last().unwrap_or(&self.session.id).clone() + WISH
    }

    /// Where a picture that is copied goes when the person has gone on meanwhile: an old one has its own, so that the
    /// picture never lands in another wish.
    fn key(&self) -> String {
        match &self.writes {
            Some(Writes::Old(wish, _)) => format!("{}#{}", self.draft(), wish.id),
            _ => self.draft(),
        }
    }

    fn writes(&mut self, writes: Option<Writes>, cx: &mut Context<Self>) {
        self.writes = writes;
        let key = Some(self.key());
        self.chooser.update(cx, |chooser, _| chooser.wish = key);
    }

    /// Another page can have changed the draft.
    fn recall(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.shared.drafts().text(&self.draft()).to_string();
        if matches!(self.writes, Some(Writes::New)) && draft != self.chooser.read(cx).whole(cx) {
            self.fill(&draft, window, cx);
        }
    }

    /// With the cursor at its end. Its pictures stand above the words.
    fn fill(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (words, end) = self.chooser.update(cx, |chooser, cx| chooser.show(text, cx));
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
        let text = self.chooser.read(cx).whole(cx);
        let changed = text != *was;
        self.let_go();
        self.writes(changed.then_some(Writes::New), cx);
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
        all.extend(list.of_project(self.session.own_project()));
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
            self.writes(Some(Writes::New), cx);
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
            let sentence = self.shared.drafts().sentence(&wish.text);
            self.writes(Some(Writes::Old(wish, String::new())), cx);
            self.fill(&sentence, window, cx);
            if let Some(Writes::Old(_, was)) = &mut self.writes {
                *was = self.chooser.read(cx).whole(cx);
            }
            // Its files have no chips after a restart, as a pasted text has none.
            self.chooser.update(cx, |chooser, cx| chooser.recognize(window, cx));
        }
        self.text.update(cx, |text, cx| text.focus(window, cx));
        cx.notify();
    }

    /// A wish can be only a picture. What is still being copied would be missing.
    fn ready(&self, cx: &App) -> bool {
        let chooser = self.chooser.read(cx);
        !self.saving && !chooser.adding() && !chooser.whole(cx).trim().is_empty()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let (words, named) = (self.chooser.read(cx).whole(cx), self.chooser.read(cx).named(cx));
        let (shared, session, draft) = (self.shared.clone(), self.session.id.clone(), self.draft());
        let old = match &self.writes {
            Some(Writes::New) => None,
            Some(Writes::Old(_, was)) if words == *was => return self.close(window, cx),
            Some(Writes::Old(wish, _)) => Some(wish.clone()),
            None => return,
        };
        self.saving = true;
        self.chooser.update(cx, |chooser, cx| chooser.settle(cx));
        cx.notify();
        let new = old.is_none();
        cx.spawn_in(window, async move |this, cx| {
            let saved = match old {
                None => save(&shared, session, words, named, cx).await.inspect(|_| {
                    shared.drafts().write(&draft, String::new());
                }),
                Some(wish) => change(&shared, move |backend| reword(backend, &wish, &words, &named), cx).await,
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
                            this.fill("", window, cx);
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
        self.writes(None, cx);
        cx.notify();
        if self.text.focus_handle(cx).is_focused(window) {
            self.focus.focus(window, cx);
        }
    }

    pub(super) fn field(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (open, ready) = (!self.saving, self.ready(cx));
        let (label, verb) = match &self.writes {
            Some(Writes::Old(..)) => ("Edit the wish", "Save"),
            _ => ("Add a wish", "Add"),
        };
        let text = writing(&self.text, &self.chooser, open).aria_label(label).disabled(self.saving);
        let surface = boxed(&self.chooser, open, panel::surface(cx).p(theme::CLOSE), cx)
            .children(pictures_row(&self.chooser, open, window, cx))
            .child(text);
        // Up brings back what the person wrote in the session, as in the prompt box, but not while a wish is edited.
        let before =
            matches!(self.writes, Some(Writes::New)).then(|| (Before::In(self.session.id.clone()), self.draft()));
        let surface = with_before(&self.chooser, before, surface);
        let note = self.chooser.read(cx).note(cx).map(|why| problem(why.to_string(), cx));
        let cancel = parts::small(parts::normal("cancel-wish", "Cancel"))
            .disabled(self.saving)
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)));
        let done = parts::small(parts::main("save-wish", verb))
            .loading(self.saving || self.chooser.read(cx).adding())
            .disabled(!ready)
            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        let buttons = h_flex()
            .pt(theme::TIGHT)
            .gap(theme::TIGHT)
            .child(add_button(&self.chooser, open, cx))
            .child(div().flex_1())
            .child(cancel)
            .child(done);
        div()
            .w_full()
            .key_context("Editing")
            .on_action(cx.listener(|this, _: &StopEditing, window, cx| this.close(window, cx)))
            .child(with_list(&self.chooser, panel::tray(cx).child(surface).children(note).child(buttons)))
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
                    .disabled(sending(&self.session).is_err())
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
fn reword(backend: &Backend, wish: &Wish, words: &str, named: &[Mentioned]) -> Reply<(String, Wishes)> {
    let text = whole(words, named, |id| backend.mention(id, true))?;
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
            let field = writes_new.then(|| {
                div().flex_none().px(theme::NEAR).pb(theme::NEAR).child(self.field(window, cx)).into_any_element()
            });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::composer::chooser::Source;
    use agentmind_desktop::graph::State;
    use agentmind_desktop::pictures::{noted, taken};
    use gpui_kit::component::Root;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn a_wish_takes_pictures_and_files_as_the_prompt_box_does(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("agentmind-wish-box-{}", std::process::id()));
        let shop = root.join("shop");
        std::fs::create_dir_all(&shop).unwrap();
        std::fs::write(shop.join("plan.pdf"), "made up").unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        let shared = Shared::made_up(root.join("data"), cx);
        cx.update(gpui_kit::init);
        let of = |id: &str| {
            let (id, project, folder) = (id.into(), "shop".into(), Some(shop.clone()));
            Arc::new(Session { id, project, folder, state: State::Ready, ..Session::default() })
        };
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let column = cx.new(|cx| Column::new(shared.clone(), window, cx));
            made = Some(column.clone());
            Root::new(column, window, cx)
        });
        let column = made.unwrap();
        let run = |cx: &mut VisualTestContext, does: &dyn Fn(&mut Column, &mut Window, &mut Context<Column>)| {
            column.update_in(cx, |column, window, cx| does(column, window, cx));
            cx.run_until_parked();
        };
        let add = |sources: Vec<Source>, column: &mut Column, window: &mut Window, cx: &mut Context<Column>| {
            column.chooser.update(cx, |chooser, cx| chooser.add(sources, window, cx));
        };
        let picture = || Source::Bytes(png.clone());
        let wishes = |cx: &mut VisualTestContext| {
            column.read_with(cx, |column, cx| {
                column
                    .listed(cx)
                    .iter()
                    .map(|entry| (entry.wish.id.clone(), entry.wish.text.clone()))
                    .collect::<Vec<_>>()
            })
        };
        let draft = format!("session:a{WISH}");

        // The draft keeps its picture and its file, also on the way to another session and back.
        run(cx, &|column, window, cx| {
            column.show(of("session:a"), window, cx);
            column.add(window, cx);
            add(vec![picture(), Source::Path(shop.join("plan.pdf"))], column, window, cx);
            assert!(!column.ready(cx), "it waits while the picture is copied");
        });
        assert_eq!(noted(shared.drafts().text(&draft)), "[Picture]\n@plan.pdf");
        run(cx, &|column, window, cx| column.show(of("session:b"), window, cx));
        run(cx, &|column, window, cx| {
            column.show(of("session:a"), window, cx);
            assert!(column.chooser.read(cx).has_pictures() && column.ready(cx));
            column.save(window, cx);
        });
        let saved = wishes(cx);
        let [(first, text)] = &saved[..] else { panic!("one wish") };
        assert_eq!(noted(text), "[Picture]\n@plan.pdf");
        assert!(shared.drafts().text(&draft).is_empty());

        // A picture that comes after the person went to another session waits in this wish, not in the prompt box.
        run(cx, &|column, window, cx| {
            add(vec![picture()], column, window, cx);
            column.show(of("session:b"), window, cx);
        });
        let drafts = shared.drafts();
        assert_eq!((noted(drafts.text(&draft)), drafts.text("session:a")), ("[Picture]".into(), ""));
        drop(drafts);

        // Only a picture.
        run(cx, &|column, window, cx| {
            column.show(of("session:a"), window, cx);
            column.save(window, cx);
        });
        let all = wishes(cx);
        assert_eq!(all.iter().map(|(_, text)| noted(text)).collect::<Vec<_>>(), ["[Picture]\n@plan.pdf", "[Picture]"]);

        // A picture that is still copied for a new one stays there when the person begins to edit an old one.
        let before = wishes(cx)[0].1.clone();
        run(cx, &|column, window, cx| {
            column.add(window, cx);
            add(vec![picture()], column, window, cx);
            column.edit(first, window, cx);
        });
        run(cx, &|column, window, cx| column.save(window, cx));
        assert_eq!((wishes(cx)[0].1.clone(), noted(shared.drafts().text(&draft))), (before, "[Picture]".into()));

        // Editing shows its picture. Kept with new words, then taken out.
        run(cx, &|column, window, cx| {
            column.edit(first, window, cx);
            assert!(column.chooser.read(cx).has_pictures());
            column.text.update(cx, |text, cx| text.set_value("@plan.pdf soon", window, cx));
            column.save(window, cx);
        });
        let kept = wishes(cx)[0].1.clone();
        assert_eq!((noted(&kept), taken(&kept).1.len()), ("[Picture]\n@plan.pdf soon".into(), 1));
        run(cx, &|column, window, cx| {
            column.edit(first, window, cx);
            column.chooser.update(cx, |chooser, cx| chooser.take_out(0, window, cx));
            column.save(window, cx);
        });
        assert_eq!(wishes(cx)[0].1, "@plan.pdf soon");
        let _ = std::fs::remove_dir_all(root);
    }

    #[gpui_kit::test]
    fn up_brings_back_what_was_written_before_in_a_new_wish(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("agentmind-wish-up-{}", std::process::id()));
        let shared = Shared::made_up(root.clone(), cx);
        cx.update(gpui_kit::init);
        let draft = format!("session:a{WISH}");
        shared.drafts().write(&draft, "Round in cents".into());
        shared.drafts().set_aside(&draft, String::new(), 5);
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let column = cx.new(|cx| Column::new(shared.clone(), window, cx));
            made = Some(column.clone());
            Root::new(column, window, cx)
        });
        let column = made.unwrap();
        column.update_in(cx, |column, window, cx| {
            let session = Session { id: "session:a".into(), state: State::Ready, ..Session::default() };
            column.show(Arc::new(session), window, cx);
            column.add(window, cx);
            column.text.update(cx, |text, cx| text.focus(window, cx));
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("up");
        cx.run_until_parked();
        assert_eq!(column.read_with(cx, |column, cx| column.chooser.read(cx).whole(cx)), "Round in cents");
        assert_eq!(shared.drafts().text(&draft), "", "an earlier one is no draft");
        let _ = std::fs::remove_dir_all(root);
    }
}
