//! Files, sessions and skills in the text, as chips.

use super::Chooser;
use crate::theme;
use crate::ui::command;
use crate::ui::composer::outside;
use crate::ui::icons;
use crate::ui::parts::Tone;
use crate::ui::preview::on_rest;
use agentmind_desktop::app::clip;
use agentmind_desktop::drafts::Named;
use agentmind_desktop::graph::Session;
use agentmind_desktop::pictures::shown;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{InlineToken, InputToken, Textarea};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::*;
use std::sync::Arc;

/// So many letters of what is sent about a session stand beside the pointer. More would not fit into the window.
const SHOWN: usize = 1200;

enum Beside {
    Session(Arc<Session>),
    Words(SharedString),
}

/// Shows the chosen files and sessions as chips in the sentence. For the field they are one letter each, with the words that
/// the agent reads as their text.
pub fn with_chips(text: Textarea, chooser: &Entity<Chooser>) -> Textarea {
    let chooser = chooser.clone();
    text.token(move |token, _, cx| {
        let name = token.token().id().clone();
        let chooser = chooser.read(cx);
        let (shared, drafts) = (&chooser.shared, chooser.shared.drafts());
        let (icon, beside) = match drafts.named.get(name.as_ref()) {
            Some(Named::File(path)) => {
                (command::icon_of(path), Beside::Words(shown(path).unwrap_or(path).to_string().into()))
            }
            Some(Named::Session { id, .. }) => {
                let session = shared.sessions.borrow().iter().find(|session| session.is(id)).cloned();
                let icon = icons::agent(session.as_ref().and_then(|session| session.agent));
                // The task goes on with this one, so the pointer shows what its agent gets.
                match chooser.told(&drafts, id, &None) {
                    Some(all) => (icon, Beside::Words(format!("Your text ends with:\n{}", clip(&all, SHOWN)).into())),
                    None => (icon, session.map_or(Beside::Words(name.clone()), Beside::Session)),
                }
            }
            None if name.starts_with(['/', '$']) => {
                let listed = chooser.commands.iter().flatten().flatten().find(|command| command.name == name[1..]);
                let about = listed.map(|command| command.about.clone()).filter(|about| !about.is_empty());
                (Icon::new(Lucide::SquareSlash), Beside::Words(about.map_or(name.clone(), Into::into)))
            }
            None => (Icon::new(Lucide::File), Beside::Words(name.clone())),
        };
        let blue = Tone::You.color(cx.theme());
        let words = theme::on_tint(blue, cx.theme());
        let chip = InputToken::new(token)
            .icon(icon.text_color(words))
            .h(theme::FILE_CHIP)
            .border_0()
            .rounded(theme::ROW_RADIUS)
            .text_size(theme::BODY)
            .text_color(words);
        let chip = if token.is_selected() { chip } else { chip.bg(theme::tint(blue)) };
        let chip = div().id("named").h(token.line_height()).flex().items_center().child(chip);
        match beside {
            Beside::Session(session) => on_rest(chip, session, shared.clone(), true),
            Beside::Words(whole) => outside(chip, whole),
        }
    })
}

pub(super) fn token(name: &str, what: Option<&Named>) -> InlineToken {
    let label = match what {
        Some(Named::File(path)) => shown(path).or(path.trim_end_matches('/').rsplit('/').next()).unwrap_or(path),
        _ => name.trim_start_matches(['@', '/', '$']).trim_matches('"'),
    };
    InlineToken::new(name.to_string(), name.to_string()).with_label(label.to_string())
}
