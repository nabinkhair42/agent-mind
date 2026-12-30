//! `/wish` in the box puts its words on the wish list of the session. The agent never gets them.

use super::Composer;
use crate::ui::wishes::Idea;
use agentmind_desktop::wishes;
use gpui_kit::*;

impl Composer {
    /// `text` is all that stands in the box, and `words` are those behind the command.
    pub(super) fn wish(
        &mut self,
        id: String,
        text: String,
        words: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if words.is_empty() {
            self.shared.drafts().remark(&id, text, "Write the wish after /wish.");
            return cx.notify();
        }
        let Some(session) = self.session.clone() else { return };
        if !wishes::has_list(&session) {
            self.shared.drafts().remark(
                &id,
                text,
                "Its device has an older AgentMind that has no wish list for this one.",
            );
            return cx.notify();
        }
        let named = self.chooser.read(cx).named(cx);
        self.shared.drafts().forgive(&id);
        if self.edited().is_some() {
            // The follow-up keeps its words.
            self.stop_editing(window, cx);
        } else {
            self.shared.drafts().write(&id, String::new());
            self.shared.save_drafts(cx);
            self.fill(window, cx);
        }
        cx.notify();
        let (page, key) = (cx.weak_entity(), id.clone());
        let show = move |window: &mut Window, cx: &mut App| {
            let _ = page.update(cx, |page, cx| {
                if page.id().as_ref() == Some(&key) {
                    page.refill(window, cx);
                    cx.notify();
                }
            });
        };
        self.shared.wish(Idea { session: session.id.clone(), words, named, from: (id, text) }, show, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::Composer;
    use crate::ui::Shared;
    use agentmind_desktop::graph::{Session, State};
    use gpui_kit::component::Root;
    use gpui_kit::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn a_wish_never_goes_to_the_agent(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-say-wish-{}", std::process::id()));
        let shared = Shared::made_up(data.clone(), cx);
        cx.update(gpui_kit::init);
        let (id, project) = ("session:a".into(), "shop".into());
        let session = Session { id, project, state: State::Ready, ..Session::default() };
        let mut made = None;
        // Its toast needs the window's own frame.
        let (_, cx) = cx.add_window_view(|window, cx| {
            let composer = cx.new(|cx| {
                let mut composer = Composer::new(shared, window, cx);
                composer.session = Some(std::sync::Arc::new(session));
                composer
            });
            made = Some(composer.clone());
            Root::new(composer, window, cx)
        });
        let composer = made.unwrap();
        for (typed, left) in [("/wish", "/wish"), ("/wish Dark icons\nfor all", "")] {
            composer.update_in(cx, |composer, window, cx| {
                composer.input.update(cx, |input, cx| input.set_value(typed, window, cx));
                composer.send(false, window, cx);
                assert_eq!(composer.input.read(cx).value().as_ref(), left);
                assert!(composer.shared.drafts().next("session:a").is_none(), "nothing is on its way to the agent");
            });
            cx.run_until_parked();
        }
        composer.read_with(cx, |composer, cx| {
            let all = composer.shared.wishes.read(cx).of(composer.session.as_ref().unwrap());
            let all: Vec<_> = all.iter().map(|entry| (&*entry.wish.session, &*entry.wish.text)).collect();
            assert_eq!(all, [("a", "Dark icons\nfor all")]);
        });
        let _ = std::fs::remove_dir_all(data);
    }
}
