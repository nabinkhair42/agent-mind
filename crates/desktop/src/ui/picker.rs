use super::parts;
use super::popup::{INSET, Item, Opener, Opens, Row, fits, floating, menu_row};
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, IndexPath, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Clone)]
pub struct Choice {
    pub id: String,
    pub name: SharedString,
    pub note: Option<SharedString>,
    pub icon: Icon,
    pub disabled: bool,
}

impl Choice {
    pub fn new(id: impl Into<String>, name: impl Into<SharedString>, icon: impl Into<Icon>) -> Self {
        Self { id: id.into(), name: name.into(), note: None, icon: icon.into(), disabled: false }
    }
}

struct Choices {
    all: Vec<Choice>,
    found: Vec<usize>,
    query: String,
    chosen: Option<String>,
    lit: Option<IndexPath>,
    /// The id of a row that stays, whatever is typed.
    stays: Option<&'static str>,
}

impl Choices {
    fn find(&mut self) {
        let fit = |ix: &usize| {
            let choice = &self.all[*ix];
            self.stays == Some(choice.id.as_str())
                || fits(&self.query, &format!("{} {}", choice.name, choice.note.as_deref().unwrap_or_default()))
        };
        self.found = (0..self.all.len()).filter(fit).collect();
    }

    fn at(&self, at: IndexPath) -> Option<&Choice> {
        self.all.get(*self.found.get(at.row)?)
    }

    fn place(&self) -> Option<IndexPath> {
        self.found.iter().position(|ix| Some(&self.all[*ix].id) == self.chosen.as_ref()).map(IndexPath::new)
    }
}

impl ListDelegate for Choices {
    type Item = ListItem;

    fn perform_search(&mut self, query: &str, window: &mut Window, cx: &mut Context<ListState<Self>>) -> Task<()> {
        self.query = query.to_string();
        self.find();
        // Enter takes what was found, not the row that is always there. Later: the list lights its first row now.
        let found = self.found.iter().position(|ix| self.stays != Some(self.all[*ix].id.as_str())).filter(|at| *at > 0);
        if let Some(at) = found.filter(|_| !query.is_empty()) {
            cx.defer_in(window, move |list, window, cx| list.set_selected_index(Some(IndexPath::new(at)), window, cx));
        }
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.found.len()
    }

    fn is_item_disabled(&self, at: IndexPath, _: &App) -> bool {
        self.at(at).is_none_or(|choice| choice.disabled)
    }

    fn render_item(&mut self, at: IndexPath, _: &mut Window, cx: &mut Context<ListState<Self>>) -> Option<ListItem> {
        let (choice, theme) = (self.at(at)?, cx.theme());
        let quiet = theme.muted_foreground;
        let tick = (self.chosen.as_ref() == Some(&choice.id)).then(|| Icon::new(IconName::Check).xsmall().flex_none());
        let content = h_flex()
            .w_full()
            .min_w_0()
            .gap(theme::PALETTE_ICON_GAP)
            .text_size(theme::BODY)
            .when(choice.disabled, |d| d.text_color(quiet))
            .child(choice.icon.clone().with_size(theme::ICON).flex_none())
            .child(div().min_w_0().truncate().child(choice.name.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::SMALL)
                    .text_color(quiet)
                    .children(choice.note.clone()),
            )
            .children(tick);
        Some(menu_row(ListItem::new(at)).disabled(choice.disabled).selected(self.lit == Some(at)).child(content))
    }

    fn item_accessibility_label(&self, at: IndexPath, _: &App) -> Option<SharedString> {
        let choice = self.at(at)?;
        let chosen = if self.chosen.as_ref() == Some(&choice.id) { ", chosen" } else { "" };
        Some(
            format!(
                "{}{}{chosen}",
                choice.name,
                choice.note.as_ref().map(|note| format!(", {note}")).unwrap_or_default()
            )
            .into(),
        )
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<ListState<Self>>) -> impl IntoElement {
        let words = if self.all.is_empty() { "Nothing to choose" } else { "No matches" };
        div().p(theme::CLOSE).text_size(theme::BODY).text_color(cx.theme().muted_foreground).child(words)
    }

    fn set_selected_index(&mut self, at: Option<IndexPath>, _: &mut Window, cx: &mut Context<ListState<Self>>) {
        self.lit = at;
        cx.notify();
    }
}

pub struct Chosen;

pub struct Picker {
    name: &'static str,
    /// What the field in the list says. Without it there is no field.
    search: Option<&'static str>,
    /// It stands at the top of a page: its list opens below it, and it looks like the buttons there.
    top: bool,
    list: Entity<ListState<Choices>>,
    button: FocusHandle,
    /// Gets the keyboard from the closed list, in place of the button.
    back: Option<FocusHandle>,
    open: bool,
    /// Of the menu, when there is no field.
    opener: Entity<Opener>,
    _watch: Subscription,
}

impl EventEmitter<Chosen> for Picker {}

impl Picker {
    pub fn new(
        name: &'static str,
        search: Option<&'static str>,
        all: Vec<Choice>,
        chosen: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut choices = Choices { all, found: Vec::new(), query: String::new(), chosen, lit: None, stays: None };
        choices.find();
        let list = cx.new(|cx| ListState::new(choices, window, cx).searchable(search.is_some()));
        let watch = cx.subscribe_in(&list, window, |this, list, event: &ListEvent, window, cx| match event {
            ListEvent::Confirm(at) => {
                let Some(choice) =
                    list.read(cx).delegate().at(*at).filter(|choice| !choice.disabled).map(|choice| choice.id.clone())
                else {
                    return;
                };
                list.update(cx, |list, _| list.delegate_mut().chosen = Some(choice));
                this.show(false, window, cx);
                cx.emit(Chosen);
            }
            ListEvent::Cancel => this.show(false, window, cx),
            ListEvent::Select(_) => {}
        });
        Self {
            name,
            search,
            top: false,
            list,
            button: cx.focus_handle(),
            back: None,
            open: false,
            opener: cx.new(Opener::new),
            _watch: watch,
        }
    }

    pub fn keeps(self, id: &'static str, cx: &mut Context<Self>) -> Self {
        self.list.update(cx, |list, _| list.delegate_mut().stays = Some(id));
        self
    }

    pub fn back(self, to: FocusHandle) -> Self {
        Self { back: Some(to), ..self }
    }

    pub fn at_top(self) -> Self {
        Self { top: true, ..self }
    }

    pub fn chosen<'a>(&self, cx: &'a App) -> Option<&'a String> {
        self.list.read(cx).delegate().chosen.as_ref()
    }

    pub fn choose(&mut self, id: &str, cx: &mut Context<Self>) {
        self.list.update(cx, |list, _| list.delegate_mut().chosen = Some(id.into()));
        cx.notify();
    }

    pub fn offer(&mut self, all: Vec<Choice>, chosen: Option<String>, cx: &mut Context<Self>) {
        self.list.update(cx, |list, cx| {
            let choices = list.delegate_mut();
            (choices.all, choices.chosen) = (all, chosen);
            choices.find();
            cx.notify();
        });
        cx.notify();
    }

    fn show(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == open {
            return;
        }
        self.open = open;
        self.list.update(cx, |list, cx| {
            list.set_query("", window, cx);
            let place = list.delegate().place();
            list.set_selected_index(place, window, cx);
            if open {
                list.scroll_to_selected_item(window, cx);
                list.focus(window, cx);
            }
        });
        if !open {
            self.back.as_ref().unwrap_or(&self.button).focus(window, cx);
        }
        cx.notify();
    }

    /// `empty` stands on the button while nothing is chosen, and `whole` is for the pointer.
    pub fn draw(
        this: &Entity<Self>,
        empty: &'static str,
        icon: Icon,
        whole: Option<SharedString>,
        disabled: bool,
        cx: &App,
    ) -> AnyElement {
        let picker = this.read(cx);
        let list = picker.list.clone();
        let search = picker.search;
        let top = picker.top;
        let open = picker.open || picker.opener.read(cx).is_open();
        let choices = list.read(cx).delegate();
        let chosen = choices
            .all
            .iter()
            .find(|choice| Some(&choice.id) == choices.chosen.as_ref())
            .map(|choice| choice.name.clone());
        let bright = chosen.is_some() && !disabled;
        let name = chosen.unwrap_or(empty.into());
        let words = h_flex().min_w_0().gap(px(6.)).child(div().min_w_0().truncate().child(name.clone()));
        let words = words.when(top, |d| {
            d.child(
                Icon::new(IconName::ChevronDown)
                    .with_size(theme::MARK)
                    .flex_none()
                    .text_color(cx.theme().muted_foreground),
            )
        });
        let button = button(picker.name, icon, words, Looks { bright, small: false, open, disabled }, cx)
            .when(top && !open, |b| b.bg(theme::idle(cx.theme())))
            .accessibility_label(format!("{}: {name}", picker.name))
            .when_some(whole.filter(|_| !open), |b, whole| b.tooltip(whole));
        // Else above its button: the box of a new task stands at the end of the window.
        let anchor = if top { Anchor::TopLeft } else { Anchor::BottomLeft };
        let Some(search) = search else {
            return Opens::new((picker.name, 1usize), picker.name, this, rows, button)
                .opener(&picker.opener)
                .back(picker.back.clone())
                .anchor(anchor)
                .aside()
                .into_any_element();
        };
        let (view, button) = (this.clone(), button.track_focus(&picker.button));
        Popover::new((picker.name, 1usize))
            .anchor(anchor)
            .offset(theme::TIGHT)
            .appearance(false)
            .open(open)
            .on_open_change(move |open, window, cx| view.update(cx, |this, cx| this.show(*open, window, cx)))
            .track_focus(&list.focus_handle(cx))
            .trigger(button)
            .content(move |_, window, cx| {
                let high = theme::CHOICES_MENU.min(window.viewport_size().height * theme::CHOICES_SHARE);
                let fades = parts::fades(list.read(cx).scroll_handle(), cx.theme().popover, theme::SURFACE_RADIUS);
                let list = List::new(&list).max_h(high).p(theme::TIGHT).search_placeholder(search);
                floating(div().relative().child(list).child(fades), cx).w(theme::MENU).ml(-INSET)
            })
            .into_any_element()
    }
}

fn rows(this: &Entity<Picker>, cx: &mut App) -> Vec<Row> {
    let choices = this.read(cx).list.read(cx).delegate();
    let row = |choice: &Choice| {
        let (this, id) = (this.clone(), choice.id.clone());
        let take = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.choose(&id, cx);
                cx.emit(Chosen);
            })
        };
        let now = choices.chosen.as_ref() == Some(&choice.id);
        Row::Item(Item {
            note: choice.note.clone(),
            now,
            off: choice.disabled,
            ..Item::new(choice.name.clone(), choice.icon.clone(), take)
        })
    };
    choices.all.iter().map(row).collect()
}

#[derive(Clone, Copy, Default)]
pub struct Looks {
    pub bright: bool,
    pub small: bool,
    pub open: bool,
    pub disabled: bool,
}

pub fn button(
    name: &'static str,
    icon: Icon,
    words: Div,
    Looks { bright, small, open, disabled }: Looks,
    cx: &App,
) -> Button {
    let theme = cx.theme();
    let color = if bright && !disabled { theme.foreground } else { theme.muted_foreground };
    let content =
        h_flex().min_w_0().gap(px(6.)).text_size(if small { theme::SMALL } else { theme::BODY }).text_color(color);
    Button::new(name)
        .ghost()
        .h(theme::CHIP)
        .min_w_0()
        .px(theme::CLOSE)
        .rounded(theme::RADIUS)
        .disabled(disabled)
        .when(open, |b| b.bg(theme.list_hover))
        .child(content.child(icon.with_size(theme::SMALL_ICON).flex_none()).child(words))
}
