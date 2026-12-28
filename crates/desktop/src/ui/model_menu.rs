//! What the menus of a model and of a mode hold: the models, and beside each one how hard it can think. New task and the
//! prompt box of a session share them.

use super::picker::{self, Looks};
use super::popup::{Item, Opener, Opens, Row, Take};
use super::{icons, parts};
use crate::theme;
use agentmind_desktop::app::{Mode, Model, unchecked};
use agentmind_desktop::task::{self, Picked};
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

pub type Pick = Rc<dyn Fn(Picked, &mut App)>;
pub type PickMode = Rc<dyn Fn(Option<Mode>, &mut App)>;

/// The models with their strengths. The first ones stand here, and the rest behind a last row.
pub fn models(all: &[Model], now: &Picked, pick: Pick) -> Vec<Row> {
    let row = |model: &Model| {
        let same = now.model.as_ref().is_some_and(|now| now.id == model.id);
        let take = |effort: Option<String>| {
            let (pick, picked) = (pick.clone(), Picked { model: Some(model.clone()), effort });
            Some(Rc::new(move |_: &mut Window, cx: &mut App| pick(picked.clone(), cx)) as Take)
        };
        let strength = |effort: String| {
            Row::Item(Item {
                name: words::effort(&effort).into(),
                note: (model.effort.as_ref() == Some(&effort)).then(|| "Default".into()),
                now: same && now.effort.as_ref() == Some(&effort),
                take: take(Some(effort)),
                ..Item::default()
            })
        };
        let beside = task::strengths(model).into_iter().map(strength).collect();
        Row::Item(Item {
            name: words::model(&model.name).to_string().into(),
            now: same,
            take: take(model.effort.clone()),
            beside,
            ..Item::default()
        })
    };
    let (main, more) = task::main_models(all);
    let more: Vec<Row> = more.into_iter().map(row).collect();
    let now = more.iter().any(|row| row.item().is_some_and(|item| item.now));
    let last = (!more.is_empty())
        .then(|| Row::Item(Item { name: "More models".into(), now, beside: more, ..Item::default() }));
    main.into_iter().map(row).chain(last).collect()
}

/// The modes with what each allows, and last the one without checks, which asks before it is turned on. `free` is the line of
/// a first row that leaves it to the agent, where that is possible. `risk` is what the question says, and `note` why there are
/// so few.
pub fn modes(
    all: &[Mode],
    now: Option<&str>,
    free: Option<String>,
    risk: &str,
    note: &str,
    pick: PickMode,
) -> Vec<Row> {
    let row = |mode: Option<&Mode>, name: &str, about: &str| {
        let pick = pick.clone();
        let picked = mode.cloned();
        let id = mode.map(|mode| mode.id.as_str());
        let (asks, risk) = (
            mode.filter(|mode| mode.is_unchecked() && id != now).map(|mode| format!("Turn on {}?", mode.name)),
            risk.to_string(),
        );
        let loses = mode.is_some_and(Mode::is_unchecked);
        let take = move |window: &mut Window, cx: &mut App| {
            let Some(asks) = asks.clone() else { return pick(picked.clone(), cx) };
            let pick = pick.clone();
            let picked = picked.clone();
            let risk = risk.clone();
            window.open_alert_dialog(cx, move |alert, _, cx| {
                let (pick, picked) = (pick.clone(), picked.clone());
                parts::asking_to_lose(alert, asks.clone(), risk.clone(), "Turn on", cx).on_ok(move |_, _, cx| {
                    pick(picked.clone(), cx);
                    true
                })
            });
        };
        let about = Some(about.to_string().into()).filter(|about: &SharedString| !about.is_empty());
        Row::Item(Item {
            name: name.to_string().into(),
            icon: Some(Box::new(icons::mode(id))),
            about,
            now: id == now,
            loses,
            take: Some(Rc::new(take)),
            ..Item::default()
        })
    };
    let first = free.map(|about| row(None, "Default", &about));
    let (last, usual): (Vec<&Mode>, Vec<&Mode>) = all.iter().partition(|mode| mode.is_unchecked());
    let of = |mode: &&Mode| row(Some(mode), &mode.name, &mode.about);
    let mut rows: Vec<Row> = first.into_iter().chain(usual.iter().map(of)).collect();
    for last in [
        last.iter().map(of).collect(),
        (!note.is_empty()).then(|| Row::Line(note.to_string().into())).into_iter().collect::<Vec<_>>(),
    ] {
        if !rows.is_empty() && !last.is_empty() {
            rows.push(Row::Rule);
        }
        rows.extend(last);
    }
    rows
}

/// The words of the button: "Opus 5.5 · High". The strength is quieter.
pub fn label(model: impl Into<SharedString>, effort: Option<String>, cx: &App) -> Div {
    let quiet = cx.theme().muted_foreground;
    h_flex()
        .min_w_0()
        .child(div().min_w_0().truncate().child(model.into()))
        .children(effort.map(|effort| div().flex_none().text_color(quiet).child(format!(" · {effort}"))))
        .child(Icon::new(IconName::ChevronDown).with_size(px(12.)).text_color(quiet).flex_none().ml(theme::TIGHT))
}

/// What the button of a mode shows.
pub struct Shown<'a> {
    /// None for the agent's own.
    pub id: Option<&'a str>,
    pub name: String,
    /// Only its icon is left.
    pub narrow: bool,
    pub disabled: bool,
}

/// The button of a mode, which stands before the send button.
pub fn mode_button<T: 'static>(
    opener: &Entity<Opener>,
    owner: &Entity<T>,
    rows: fn(&Entity<T>, &mut App) -> Vec<Row>,
    shown: Shown,
    cx: &App,
) -> Div {
    let Shown { id, name, narrow, disabled } = shown;
    let said = format!("Mode: {name}");
    let words = label(if narrow { String::new() } else { name }, None, cx);
    let looks = Looks { small: true, open: opener.read(cx).is_open(), disabled, ..Looks::default() };
    // Red without checks, also when it was turned on on another device.
    let red = id.is_some_and(unchecked).then(|| theme::danger(cx.theme()));
    let (icon, words) = match red {
        Some(red) => (icons::mode(id).text_color(red), words.text_color(red)),
        None => (icons::mode(id), words),
    };
    let button = picker::button("Mode", icon, words, looks, cx).when(narrow, |b| b.tooltip(said.clone()));
    let opens = Opens::new("mode", "Mode", owner, rows, button.accessibility_label(said))
        .opener(opener)
        .anchor(Anchor::BottomRight)
        .aside();
    div().flex_none().max_w(theme::BRANCH).child(opens)
}
