//! The menus of models and of modes, which New task and the prompt box of a session share.

use super::picker::{self, Looks};
use super::popup::{Item, Opener, Opens, Row, Take};
use super::{icons, parts};
use crate::theme;
use agentmind_desktop::app::{Mode, Model, unchecked};
use agentmind_desktop::task::{self, Picked};
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

pub type Pick = Rc<dyn Fn(Picked, &mut App)>;
pub type PickMode = Rc<dyn Fn(Option<Mode>, &mut App)>;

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
    let last = (!more.is_empty()).then(|| {
        Row::Item(Item { name: "More models".into(), now, beside: more, find: Some("Find a model"), ..Item::default() })
    });
    main.into_iter().map(row).chain(last).collect()
}

/// The first row of an agent that can choose its model itself.
pub fn usual(name: &'static str, now: &Picked, pick: Pick) -> Row {
    let take = move |_: &mut Window, cx: &mut App| pick(Picked::default(), cx);
    Row::Item(Item { name: name.into(), now: now.model.is_none(), take: Some(Rc::new(take)), ..Item::default() })
}

/// `free` is the line of a first row that leaves it to the agent. `risk` is what the question before the mode without
/// checks says, and `note` why there are so few.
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
            let verb = asks.trim_end_matches('?').to_string();
            parts::asking_to_lose(asks, risk.clone(), verb).open(window, cx, move |_, cx| {
                pick(picked.clone(), cx);
                Task::ready(Ok(()))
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
    let first = free.map(|decides| row(None, &decides, ""));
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

/// "Opus 5.5 · High".
pub fn label(model: impl Into<SharedString>, effort: Option<String>, cx: &App) -> Div {
    let quiet = cx.theme().muted_foreground;
    h_flex()
        .min_w_0()
        .child(div().min_w_0().truncate().child(model.into()))
        .children(effort.map(|effort| div().flex_none().text_color(quiet).child(format!(" · {effort}"))))
        .child(Icon::new(IconName::ChevronDown).with_size(px(12.)).text_color(quiet).flex_none().ml(theme::TIGHT))
}

pub struct Shown<'a> {
    /// None for the agent's own.
    pub id: Option<&'a str>,
    pub name: String,
    /// Why it is not the one that was chosen.
    pub note: Option<String>,
    pub narrow: bool,
    pub disabled: bool,
    /// Where the keyboard goes when the menu closes, when not to the button.
    pub back: Option<FocusHandle>,
}

pub fn mode_button<T: 'static>(
    opener: &Entity<Opener>,
    owner: &Entity<T>,
    rows: fn(&Entity<T>, &mut App) -> Vec<Row>,
    shown: Shown,
    cx: &App,
) -> Div {
    let Shown { id, name, note, narrow, disabled, back } = shown;
    let tells = narrow || note.is_some();
    let said = [Some(format!("Mode: {name}")), note].into_iter().flatten().collect::<Vec<_>>().join(". ");
    let words = label(if narrow { String::new() } else { name }, None, cx);
    let looks = Looks { small: true, open: opener.read(cx).is_open(), disabled, ..Looks::default() };
    // Red without checks, also when it was turned on on another device.
    let red = id.is_some_and(unchecked).then(|| theme::danger(cx.theme()));
    let (icon, words) = match red {
        Some(red) => (icons::mode(id).text_color(red), words.text_color(red)),
        None => (icons::mode(id), words),
    };
    let button = picker::button("Mode", icon, words, looks, cx).when(tells, |b| b.tooltip(said.clone()));
    let opens = Opens::new("mode", "Mode", owner, rows, button.accessibility_label(said))
        .opener(opener)
        .back(back)
        .anchor(Anchor::BottomRight)
        .aside();
    div().flex_none().max_w(theme::BRANCH).child(opens)
}
