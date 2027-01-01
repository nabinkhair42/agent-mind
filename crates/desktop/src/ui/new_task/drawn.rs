//! The header and the right panel are those of a session, see `SessionView::for_task`.

use super::super::agent_menu::AgentMenu;
use super::super::composer::chooser::{Before, Target, add_button, boxed, page, pictures_row, with_before, with_list};
use super::super::composer::{field, known, quiet_line, refused, send_button, shelf, small_button, tipped, writing};
use super::super::picker::Picker;
use super::super::session_menu::{self, What};
use super::super::{icons, parts, secret};
use super::{DRAFT, NewTask, Stage};
use crate::theme;
use agentmind_desktop::app::{Blocked, HERE};
use agentmind_desktop::task::{self, ALONE};
use agentmind_desktop::wishes;
use agentmind_desktop::words::{self, Notice};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;

const NEW: &str = "A new folder of its own in AgentMind, below your documents.";
const WHAT: &str = "A copy of the project with a branch of its own. What you did not commit comes along when it begins at the branch you are on.";

impl NewTask {
    fn origin(&self, task::Source { session, at }: &task::Source, cx: &mut Context<Self>) -> Div {
        let quiet = cx.theme().muted_foreground;
        let title = secret::line("from", &session.title, cx);
        h_flex()
            .h(theme::CHIP + theme::TIGHT * 2.)
            .pl(theme::NEAR)
            .pr(theme::TIGHT)
            .gap(theme::CLOSE)
            .text_size(theme::BODY)
            .child(session_menu::face(What::Fork, &session.id, &self.shared).1.with_size(theme::SMALL_ICON).flex_none())
            .child(div().flex_none().text_color(quiet).child(if at.is_some() { "Branch of" } else { "Fork of" }))
            .child(div().flex_1().min_w_0().child(title))
            .child(
                parts::icon("no-fork", IconName::Close, "Start a new task instead")
                    .disabled(self.stage != Stage::Writing)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.go_on_from(None, window, cx);
                        this.focus(window, cx);
                        cx.notify();
                    })),
            )
    }
}

impl Render for NewTask {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let from = self.from.now.clone().map(|from| self.origin(&from, cx));
        let agent = self.with(cx);
        let account = self.agent.read(cx).account();
        let target =
            |computer: String, folder: String| Target::Task { agent, account: account.clone(), computer, folder };
        let target = match &self.from.now {
            Some(task::Source { session, .. }) => {
                session.folder.as_ref().map(|folder| target(HERE.into(), folder.to_string_lossy().to_string()))
            }
            None => self
                .computer
                .read(cx)
                .chosen(cx)
                .cloned()
                .zip(self.folder(cx))
                .map(|(computer, folder)| target(computer, folder.path.clone())),
        };
        let copies = self.forks();
        self.chooser.update(cx, |chooser, cx| {
            chooser.copies = copies;
            chooser.aim(target, window, cx)
        });
        let theme = cx.theme();
        let empty = match &self.folders {
            None => "Looking for projects",
            Some(Ok(folders)) if folders.is_empty() => "No project yet",
            Some(Ok(_)) => "Choose a project",
            // The line below says why there is none to choose.
            Some(Err(_)) => "Project",
        };
        let alone = self.folder(cx).is_some_and(|f| f.path == ALONE);
        let path = self.folder(cx).map(|f| if alone { NEW.into() } else { SharedString::from(f.path.clone()) });
        let busy = self.stage != Stage::Writing;
        let menus = h_flex()
            .flex_wrap()
            .p(theme::TIGHT)
            .gap(theme::TIGHT)
            // With one device there is nothing to choose.
            .when(self.computers.len() > 1, |d| {
                let here = self.computer.read(cx).chosen(cx).is_none_or(|id| id == HERE);
                d.child(Picker::draw(&self.computer, "", icons::computer(here), None, busy, cx))
            })
            .child(Picker::draw(
                &self.project,
                empty,
                if alone { Icon::new(assets::IconName::FolderX) } else { Icon::new(IconName::Folder) },
                path,
                busy,
                cx,
            ))
            // Last in the row, so nothing moves when git has answered.
            .when(self.has_branches(), |d| {
                let apart = self.starts_at(cx);
                let icon = if apart.is_some() {
                    Icon::new(assets::IconName::FolderGit2)
                } else {
                    Icon::new(IconName::FolderOpen)
                };
                d.child(Picker::draw(&self.place, "", icon, apart.map(|_| WHAT.into()), busy, cx)).when(
                    apart.is_some(),
                    |d| {
                        d.child(Picker::draw(
                            &self.start,
                            "Branch",
                            Icon::new(assets::IconName::GitBranch),
                            None,
                            busy,
                            cx,
                        ))
                    },
                )
            });

        let menus = menus.when(self.wish.is_some(), |d| {
            let quiet = theme.muted_foreground;
            let icon = Icon::new(assets::IconName::Lightbulb).with_size(theme::SMALL_ICON).text_color(quiet);
            let plain = parts::icon("no-wish", IconName::Close, "Start a new task instead")
                .size(theme::CHIP)
                .disabled(busy)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.go_on_from(None, window, cx);
                    this.focus(window, cx);
                }));
            d.child(
                h_flex()
                    .flex_none()
                    .pl(theme::CLOSE)
                    .gap(px(6.))
                    .text_size(theme::BODY)
                    .text_color(quiet)
                    .child(icon)
                    .child("Wish")
                    .child(plain),
            )
        });
        let known_words = self.known(cx);
        let label = known_words.as_ref().map_or("Task".to_string(), |words| format!("Task. {words}"));
        let told = self.told.as_ref().map(|told| match told {
            Ok(good) => {
                let line = h_flex()
                    .h(theme::QUEUE_ROW)
                    .px(theme::NEAR)
                    .text_size(theme::SMALL)
                    .text_color(theme.muted_foreground);
                line.child(known(words::brief(good), good.clone())).into_any_element()
            }
            Err(why) => {
                let here = self.at(cx).is_some_and(|computer| computer.id == HERE);
                let folder = self.folder(cx).filter(|_| here).map(|folder| PathBuf::from(&folder.path));
                // Only for a folder of this device: another one takes no yes from here.
                let trust =
                    folder.clone().filter(|_| Blocked::named(why) == Some(Blocked::FolderNotTrusted)).map(|folder| {
                        small_button("trust", "Trust folder", cx)
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.ask_to_trust(folder.clone(), window, cx)),
                            )
                            .into_any_element()
                    });
                let there =
                    self.at(cx).filter(|_| !here).and_then(|at| words::trust_there(why, &at.name, "start it again"));
                refused(there.unwrap_or_else(|| why.clone()), folder, trust, cx).into_any_element()
            }
        });
        let say = |whole: &String| Notice { short: words::brief(whole), whole: whole.clone(), step: None };
        let works = || {
            // In a worktree nobody is in the way.
            let project = &self.folder(cx).filter(|_| !busy && !copies && !self.apart(cx))?.project;
            wishes::working(project, &self.shared.sessions.borrow())
        };
        let fewer = || self.agent.read(cx).fewer().filter(|_| !busy && !copies).as_ref().map(say);
        let said = known_words.as_ref().map(say).or_else(fewer).or_else(works).filter(|_| self.told.is_none());
        let line = h_flex()
            .w_full()
            .gap(theme::TIGHT)
            .child(add_button(&self.chooser, !busy, cx))
            .child(match &from {
                None => div().min_w_0().child(AgentMenu::draw(&self.agent, busy, cx)).into_any_element(),
                Some(_) => {
                    let icon = icons::agent(self.with(cx)).with_size(theme::SMALL_ICON);
                    let name = words::agent(self.with(cx)).unwrap_or_default();
                    h_flex()
                        .flex_none()
                        .px(theme::CLOSE)
                        .gap(px(6.))
                        .text_size(theme::SMALL)
                        .child(icon)
                        .child(name)
                        .into_any_element()
                }
            })
            .children(
                from.is_none()
                    .then(|| AgentMenu::draw_account(&self.agent, busy, cx))
                    .flatten()
                    .map(|account| div().min_w_0().flex_shrink(8.).child(account)),
            )
            .child(div().flex_1())
            .children(from.is_none().then(|| AgentMenu::draw_mode(&self.agent, self.narrow, busy, cx)).flatten())
            .child(tipped(
                "Start the task",
                send_button("Start the task", self.ready(cx), cx)
                    .loading(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.start(window, cx))),
            ));
        let focused = self.text.focus_handle(cx).is_focused(window);
        let field = boxed(&self.chooser, !busy, field(focused && self.ringed, cx), cx)
            .children(pictures_row(&self.chooser, !busy, window, cx))
            .child(writing(&self.text, &self.chooser, !busy).aria_label(label).disabled(busy))
            .child(line);
        let project = match &self.from.now {
            Some(task::Source { session, .. }) => Some(session.own_project().to_string()),
            None => self.folder(cx).map(|folder| folder.project.clone()),
        };
        // A wish has words of its own, which are saved in it.
        let before = project.filter(|_| !busy && self.wish.is_none()).map(|of| (Before::Of(of), DRAFT.into()));
        let field = with_before(&self.chooser, before, field);

        let heading =
            div().id("heading").role(Role::Heading).text_size(theme::HEADING).text_center().child("What needs doing?");
        let mark = icons::agentmind().with_size(theme::LOGO).text_color(theme.foreground);
        // A share of the window and not the middle of what is left, so the question stays while the box grows.
        let above = v_flex()
            .min_h_0()
            .h(window.viewport_size().height * 0.33)
            .pb(theme::APART)
            .justify_end()
            .items_center()
            .child(mark);
        let (view, narrow) = (cx.entity(), self.narrow);
        let task = v_flex().w_full().max_w(theme::MEASURE).on_prepaint(move |bounds, window, cx| {
            parts::keep_clear(None, window, cx);
            let now = bounds.size.width < theme::NARROW_BOX;
            if now != narrow {
                window.on_next_frame(move |_, cx| {
                    view.update(cx, |this, cx| {
                        this.narrow = now;
                        cx.notify();
                    })
                });
            }
        });
        // What it says comes below the box, so nothing moves.
        let task = task
            .child(shelf(cx).child(from.unwrap_or(menus)))
            .child(with_list(&self.chooser, field))
            .children(told)
            .children(said.map(|said| quiet_line(said, Vec::new(), cx)));
        page(&self.chooser, !busy, v_flex()).id("new-task").size_full().child(
            v_flex()
                .flex_1()
                .min_h_0()
                .px(theme::BESIDE)
                .pb(theme::APART)
                .child(above)
                .child(heading.flex_none())
                .child(h_flex().flex_none().w_full().justify_center().pt(theme::BESIDE).child(task)),
        )
    }
}
