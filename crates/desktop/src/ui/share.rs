//! "What do you share with Ben's PC?": once by itself for a new device, and from its menu in Settings > Devices (issue
//! 138, ADR 0055).

use super::Shared as Ui;
use super::parts::{Toast, Tone, asking};
use crate::theme;
use agentmind_desktop::share::{self, Project, SEARCH_FROM, kept_there, matching, ordered, verb};
use agentmind_engine::Shared;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use std::collections::BTreeSet;
use std::rc::Rc;

/// After it closed, whatever was answered.
pub type Then = Rc<dyn Fn(&mut Window, &mut App)>;

struct Choice {
    everything: bool,
    chosen: BTreeSet<String>,
}

impl Choice {
    fn shared(&self) -> Shared {
        if self.everything { Shared::Everything } else { Shared::Projects(self.chosen.clone()) }
    }
}

/// `first` is the question that comes by itself for a new device: it comes only while its person has not chosen, and its
/// no shares nothing. Otherwise it opens with the present choice, and its no changes nothing.
pub fn choose(shared: &Ui, (id, name): (String, String), first: bool, window: &mut Window, cx: &mut App, then: Then) {
    let backend = shared.backend.clone();
    let sessions = shared.sessions.borrow().clone();
    let asked = id.clone();
    let read = cx.background_spawn(async move {
        let before = backend.sharing(&asked)?;
        let projects = backend.own_projects()?;
        Ok::<_, String>((before, ordered(projects, &sessions)))
    });
    let backend = shared.backend.clone();
    window
        .spawn(cx, async move |cx| {
            let read = read.await;
            let _ = cx.update(|window, cx| match read {
                // Chosen meanwhile, in Settings or in another window.
                Ok((Some(_), _)) if first => then(window, cx),
                Ok((before, projects)) => ask(backend, (id, name), first, (before, projects), window, cx, then),
                Err(why) if first => {
                    eprintln!("agentmind: what a device gets could not be read: {why}");
                    then(window, cx);
                }
                Err(why) => {
                    Toast::new("share", Tone::Bad, "Shared projects cannot be read").about(why).show(window, cx)
                }
            });
        })
        .detach();
}

fn ask(
    backend: std::sync::Arc<agentmind_desktop::app::App>,
    (id, name): (String, String),
    first: bool,
    (before, projects): (Option<Shared>, Vec<Project>),
    window: &mut Window,
    cx: &mut App,
    then: Then,
) {
    let choice = cx.new(|_| Choice {
        everything: before == Some(Shared::Everything),
        chosen: before.as_ref().and_then(Shared::projects).cloned().unwrap_or_default(),
    });
    let search = (projects.len() >= SEARCH_FROM)
        .then(|| cx.new(|cx| InputState::new(window, cx).placeholder("Search projects")));
    if let Some(search) = &search {
        window.observe(search, cx, |_, window, _| window.refresh()).detach();
    }
    let about = share::about(first, before.as_ref());
    let shares_some = before.as_ref().is_some_and(|now| now.projects().is_none_or(|ids| !ids.is_empty()));
    let (shown, device) = (choice.clone(), name.clone());
    let body = move |cx: &App| body(&shown, &projects, search.as_ref(), before.as_ref(), &device, cx);
    let question = asking(format!("What do you share with {name}?"), about, "Share").body(body);
    let shown = choice.clone();
    let question = question.verb_by(move |cx| {
        let (words, can) = verb(&shown.read(cx).shared());
        (words.into(), can)
    });
    let write = {
        let (backend, id) = (backend.clone(), id.clone());
        move |shared: Shared, cx: &mut App| {
            let (backend, id) = (backend.clone(), id.clone());
            cx.background_spawn(async move { backend.share(&id, &shared) })
        }
    };
    let question = if first {
        // Escape too: whoever closes it has shared nothing, and is not asked again for this device.
        let write = write.clone();
        question.by_itself().or("Share nothing", move |_, cx| write(Shared::nothing(), cx).detach())
    } else if shares_some {
        let (write, again) = (write.clone(), then.clone());
        question.or("Cancel", |_, _| {}).also("Share nothing", move |window, cx| {
            let done = write(Shared::nothing(), cx);
            let again = again.clone();
            window
                .spawn(cx, async move |cx| {
                    let done = done.await;
                    let _ = cx.update(|window, cx| {
                        if let Err(why) = done {
                            Toast::new("share", Tone::Bad, "Nothing was changed").about(why).show(window, cx);
                        }
                        again(window, cx);
                    });
                })
                .detach();
        })
    } else {
        question.or("Cancel", |_, _| {})
    };
    let question = question.then(move |window, cx| then(window, cx));
    question.open(window, cx, move |_, cx| {
        let shared = choice.read(cx).shared();
        write(shared, cx)
    });
}

fn body(
    choice: &Entity<Choice>,
    projects: &[Project],
    search: Option<&Entity<InputState>>,
    before: Option<&Shared>,
    device: &str,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (quiet, line) = (theme.muted_foreground, theme.foreground.opacity(0.1));
    let now = choice.read(cx);
    let option = |id: &'static str, on: bool, title: String, note: &'static str, everything: bool| {
        let choice = choice.clone();
        // The kit's radio has its own size of text.
        let words = v_flex()
            .text_size(theme::BODY)
            .child(title.clone())
            .child(div().text_size(theme::SMALL).text_color(quiet).child(note));
        let radio =
            Radio::new(id).accessibility_label(title).checked(on).child(words).on_click(move |_, window, cx| {
                choice.update(cx, |choice, _| choice.everything = everything);
                window.refresh();
            });
        div()
            .p(theme::NEAR)
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(if on { theme.ring } else { line })
            .child(radio)
    };
    let typed = search.map(|search| search.read(cx).value().to_string()).unwrap_or_default();
    let rows = matching(projects, &typed).into_iter().map(|project| {
        let (choice, id) = (choice.clone(), project.id.clone());
        let checked = !now.everything && now.chosen.contains(&project.id);
        let check = Checkbox::new(ElementId::Name(format!("share-{}", project.id).into()))
            .checked(checked)
            .accessibility_label(project.shown.clone())
            .on_click(move |on, window, cx| {
                choice.update(cx, |choice, _| {
                    choice.everything = false;
                    if *on {
                        choice.chosen.insert(id.clone())
                    } else {
                        choice.chosen.remove(&id)
                    };
                });
                window.refresh();
            });
        // A long name gives way, the count never.
        let name = div().flex_1().min_w_0().truncate().child(project.shown.clone());
        let count = share::sessions(project).map(|count| {
            div().flex_none().text_size(theme::SMALL).text_color(quiet).font_features(theme::numbers()).child(count)
        });
        h_flex().min_h(theme::NAV_ROW).gap(theme::NEAR).child(check).child(name).children(count).into_any_element()
    });
    let mut rows: Vec<AnyElement> = rows.collect();
    if rows.is_empty() {
        let none = match projects.is_empty() {
            true => "No session here belongs to a project yet.",
            false => "No project has that name.",
        };
        rows.push(div().min_h(theme::NAV_ROW).flex().items_center().text_color(quiet).child(none).into_any_element());
    }
    let field = search.map(|search| Input::new(search).aria_label("Search projects").into_any_element());
    let list = v_flex()
        .px(theme::NEAR)
        .py(theme::CLOSE)
        .gap(theme::TIGHT)
        .rounded(theme::RADIUS)
        .bg(theme.muted)
        .children(field)
        .children(rows);
    let kept = kept_there(before, &now.shared(), projects, device)
        .map(|kept| div().text_size(theme::SMALL).text_color(quiet).child(kept));
    let everything = format!("Everything on {}", share::this_computer());
    v_flex()
        .gap(theme::CLOSE)
        .text_size(theme::BODY)
        .child(option(
            "share-only",
            !now.everything,
            "Only these projects".into(),
            "Everything works there as on your own computer",
            false,
        ))
        .child(list)
        .child(option("share-all", now.everything, everything, "For your own second computer", true))
        .child(div().pt(theme::CLOSE).text_size(theme::SMALL).text_color(quiet).child(share::trust()))
        .children(kept)
        .into_any_element()
}
