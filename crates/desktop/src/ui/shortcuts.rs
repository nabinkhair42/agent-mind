use super::{
    FindFile, NewTask, NextSession, NextTab, OpenSettings, PreviousSession, PreviousTab, Search, SendNow, ShowChanges,
    ShowFiles, ToggleChanges, ToggleSidebar, ToggleTerminal, WidenPanel, menu, terminal,
};
use agentmind_desktop::layout::Shortcuts;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::*;

const MAC: bool = cfg!(target_os = "macos");

pub struct Feature {
    pub name: &'static str,
    /// Its name is what the file of the person's choices knows a feature by.
    pub action: &'static dyn Action,
    /// "secondary" is Cmd on a Mac and Ctrl elsewhere.
    keys: &'static str,
    /// They do the same until the person chooses. The lists show only `keys`.
    also: &'static [&'static str],
    context: Option<&'static str>,
}

const fn feature(name: &'static str, action: &'static dyn Action, keys: &'static str) -> Feature {
    Feature { name, action, keys, also: &[], context: Some("Shell") }
}

pub const FEATURES: [(&str, &[Feature]); 4] = [
    (
        "App",
        &[
            feature("New task", &NewTask, "secondary-n"),
            feature("Search", &Search, "secondary-k"),
            feature("Find a file", &FindFile, "secondary-p"),
            feature("Board", &menu::ShowBoard, ""),
            feature("Settings", &OpenSettings, "secondary-,"),
            feature("Show or hide the sidebar", &ToggleSidebar, "secondary-b"),
        ],
    ),
    (
        "Sessions and tabs",
        &[
            feature("Previous session", &PreviousSession, "ctrl-pageup"),
            feature("Next session", &NextSession, "ctrl-pagedown"),
            feature("Previous tab", &PreviousTab, "ctrl-shift-tab"),
            feature("Next tab", &NextTab, "ctrl-tab"),
            Feature { name: "Close the tab", action: &menu::Close, keys: "secondary-w", also: &[], context: None },
        ],
    ),
    (
        "Prompt box",
        &[Feature {
            name: SEND_NOW,
            action: &SendNow,
            keys: "secondary-enter",
            // Claude Code and Grok Build have Ctrl+Enter on a Mac too.
            also: &["secondary-shift-enter", "ctrl-enter"],
            // The box has some of these keys itself, so they are for it as well.
            context: Some("Prompt || Prompt > Input"),
        }],
    ),
    (
        "Right panel",
        &[
            feature("Show or hide the right panel", &ToggleChanges, "secondary-shift-b"),
            feature("Maximize or restore the right panel", &WidenPanel, "secondary-shift-m"),
            feature("Changes", &ShowChanges, "secondary-shift-d"),
            feature("Files", &ShowFiles, "secondary-shift-f"),
            feature("Show or hide the terminal", &ToggleTerminal, "secondary-j"),
        ],
    ),
];

const SEND_NOW: &str = "Send now";

/// As the lists call it. Where Enter sends into the running turn, the key of Send now is the one for the queue.
pub fn title(feature: &Feature, cx: &App) -> &'static str {
    let turned = cx.try_global::<EnterJoins>().is_some_and(|joins| joins.0);
    if turned && feature.name == SEND_NOW { "Put into the queue" } else { feature.name }
}

/// `Layout::enter_joins`, for the lists, which know no window.
pub struct EnterJoins(pub bool);

impl Global for EnterJoins {}

fn all() -> impl Iterator<Item = &'static Feature> {
    FEATURES.into_iter().flat_map(|(_, features)| features)
}

struct Kept {
    changed: Shortcuts,
    /// The keys of the kit, which can only be bound once.
    kit: Vec<KeyBinding>,
}

impl Global for Kept {}

/// Once, after everything that is bound only once.
pub fn start(changed: Shortcuts, cx: &mut App) {
    let kit = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(Kept { changed, kit });
    bind(cx);
}

/// Binds every key anew, because of two that fit the later one wins.
fn bind(cx: &mut App) {
    let kept = cx.global::<Kept>();
    let (kit, features) = (kept.kit.clone(), bindings(&kept.changed, cx));
    cx.clear_key_bindings();
    cx.bind_keys(kit);
    super::bind_others(cx);
    cx.bind_keys(features);
    menu::bind_keys(cx);
    terminal::bind_keys(cx);
    menu::again(cx);
}

/// What the person chose goes before a default with the same keys, which a new version can bring.
fn bindings(changed: &Shortcuts, cx: &App) -> Vec<KeyBinding> {
    // The file may have been edited by hand.
    let usable = |binding: &KeyBinding| reserved(binding.keystrokes()[0].inner()).is_none();
    let mut bound = Vec::new();
    let mut usual = Vec::new();
    for feature in all() {
        match changed.0.get(feature.action.name()) {
            Some(None) => {}
            Some(Some(keys)) if let Some(own) = load(feature, keys, false, cx).filter(usable) => bound.push(own),
            // Of several the last one is shown.
            _ => usual
                .extend(feature.also.iter().chain([&feature.keys]).filter_map(|keys| load(feature, keys, true, cx))),
        }
    }
    usual.retain(|usual| bound.iter().all(|own| own.keystrokes() != usual.keystrokes()));
    bound.extend(usual);
    bound
}

/// `equivalents` puts the keys of a default where they are on this keyboard. What the person pressed is there already.
fn load(feature: &Feature, keys: &str, equivalents: bool, cx: &App) -> Option<KeyBinding> {
    let context = feature.context.map(|c| KeyBindingContextPredicate::parse(c).expect("a valid context").into());
    let binding = KeyBinding::load(keys, feature.action.boxed_clone(), context, equivalents, None, cx).ok()?;
    (binding.keystrokes().len() == 1).then_some(binding)
}

fn usual(feature: &Feature, cx: &App) -> Option<Keystroke> {
    Some(load(feature, feature.keys, true, cx)?.keystrokes()[0].inner().clone())
}

pub fn is_changed(feature: &Feature, cx: &App) -> bool {
    cx.global::<Kept>().changed.0.contains_key(feature.action.name())
}

pub fn any_changed(cx: &App) -> bool {
    !cx.global::<Kept>().changed.0.is_empty()
}

pub fn choose(feature: &Feature, keys: Option<&Keystroke>, cx: &mut App) -> Result<(), String> {
    if let Some(why) = keys.and_then(|keys| refused(feature, keys, cx)) {
        return Err(why);
    }
    let usual = usual(feature, cx);
    let same = match (keys, &usual) {
        (Some(keys), Some(usual)) => (keys.modifiers, &keys.key) == (usual.modifiers, &usual.key),
        (None, None) => true,
        _ => false,
    };
    let keys = keys.map(|keys| keys.unparse(cx.platform_info().os));
    let (name, changed) = (feature.action.name(), &mut cx.global_mut::<Kept>().changed.0);
    if same {
        changed.remove(name);
    } else {
        changed.insert(name.into(), keys);
    }
    bind(cx);
    Ok(())
}

pub fn reset(feature: &Feature, cx: &mut App) -> Result<(), String> {
    let usual = usual(feature, cx);
    choose(feature, usual.as_ref(), cx)
}

pub fn reset_all(cx: &mut App) {
    cx.global_mut::<Kept>().changed = Shortcuts::default();
    bind(cx);
}

pub fn save(cx: &App) {
    let save = cx.global::<Kept>().changed.save();
    cx.background_spawn(async move { save() }).detach();
}

fn reserved(keys: &Keystroke) -> Option<String> {
    let Modifiers { control, alt, shift, platform, function } = keys.modifiers;
    let key = keys.key.as_str();
    let main = if MAC { platform } else { control };
    let only_main = main && !alt && !shift && control != platform;
    let system = match key {
        "tab" => alt || platform || !control,
        "space" => platform || alt,
        "escape" => true,
        "enter" => !control && !alt && !platform,
        "f4" => alt,
        "q" if MAC && platform => true,
        "q" | "c" | "v" | "x" | "a" | "z" => only_main,
        "h" | "m" => MAC && only_main,
        _ => false,
    };
    if system || function || !MAC && platform {
        return Some(format!("{} belongs to the system.", Kbd::format(keys)));
    }
    if MAC && control && !alt && !shift && !platform && matches!(key, "c" | "d" | "z") {
        return Some(format!("{} belongs to the terminal.", Kbd::format(keys)));
    }
    let on_top = key.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok());
    // Alt types a sign on many keyboards, and the right one of a PC counts as Ctrl and Alt.
    let types = keys.key_char.as_ref().is_some_and(|typed| *typed != keys.key) && (alt || !control && !platform);
    if !on_top && (types || !control && !alt && !platform) {
        return Some(format!("{} is for typing. Hold {} too.", Kbd::format(keys), if MAC { "⌘ or ⌃" } else { "Ctrl" }));
    }
    None
}

/// What a text box offers only in an editor of code. Only the editor of an open file has them, and elsewhere the keys
/// reach the window.
const FREE: [&str; 3] = ["input::Search", "input::Replace", "input::ToggleCodeActions"];

fn refused(feature: &Feature, keys: &Keystroke, cx: &App) -> Option<String> {
    if let Some(why) = reserved(keys) {
        return Some(why);
    }
    let map = cx.key_bindings();
    let others = map.borrow().all_bindings_for_input(std::slice::from_ref(keys)).into_iter();
    let others: Vec<_> = others.filter(|other| !other.action().partial_eq(feature.action)).collect();
    let words = Kbd::format(keys);
    if let Some(taken) = all().find(|one| others.iter().any(|other| other.action().partial_eq(one.action))) {
        return Some(format!("{words} is taken by “{}”.", taken.name));
    }
    // Its first keys are always right, also where a part of the window has them for itself.
    let first = feature.also.iter().chain([&feature.keys]).filter_map(|keys| load(feature, keys, true, cx));
    if first.into_iter().any(|first| keys.should_match(&first.keystrokes()[0])) {
        return None;
    }
    let name = others.iter().map(|other| other.action().name()).find(|name| {
        // A key that belongs to the shell in the terminal can still be one of the window.
        *name != NoAction.name() && !FREE.contains(name)
    })?;
    Some(match name.split_once("::") {
        Some(("agentmind" | "terminal", action)) => format!("{words} is taken by “{}”.", spelled(action)),
        Some(("input", _)) => format!("{words} is used in text boxes."),
        _ => format!("{words} already does something else."),
    })
}

fn spelled(action: &str) -> String {
    let letter = |(ix, letter): (usize, char)| match letter {
        letter if ix > 0 && letter.is_uppercase() => format!(" {}", letter.to_lowercase()),
        letter => letter.to_string(),
    };
    action.char_indices().map(letter).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::parts;
    use core::prelude::v1::test;
    use gpui_kit::TestAppContext;

    fn named(name: &str) -> &'static Feature {
        all().find(|feature| feature.name == name).unwrap()
    }

    fn main_key(rest: &'static str) -> Keystroke {
        let key = Keystroke::parse(rest).unwrap();
        let held = Modifiers { platform: MAC, control: !MAC, ..key.modifiers };
        Keystroke { modifiers: held, ..key }
    }

    fn reach(keys: &Keystroke, cx: &App) -> Vec<&'static str> {
        let bound = cx.key_bindings().borrow().all_bindings_for_input(std::slice::from_ref(keys));
        all().filter(|f| bound.iter().any(|b| b.action().partial_eq(f.action))).map(|f| f.name).collect()
    }

    #[gpui_kit::test]
    fn a_shortcut_is_changed_and_never_taken_from_another(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            super::super::bind_keys(Shortcuts::default(), cx);
            for feature in all().filter(|feature| !feature.keys.is_empty()) {
                let keys = usual(feature, cx).unwrap();
                assert_eq!((reserved(&keys), reach(&keys, cx)), (None, vec![feature.name]));
            }
            let (sidebar, terminal) = (named("Show or hide the sidebar"), named("Show or hide the terminal"));
            let (b, y) = (main_key("b"), main_key("y"));
            let other = main_key(if MAC { "y" } else { "shift-y" });

            assert_eq!(choose(sidebar, Some(&other), cx), Ok(()));
            assert_eq!((reach(&other, cx), reach(&b, cx)), (vec![sidebar.name], vec![]));
            let taken = choose(terminal, Some(&other), cx).unwrap_err();
            assert!(taken.ends_with("is taken by “Show or hide the sidebar”."), "{taken}");
            // Its first keys went to another meanwhile, so it cannot simply have them back.
            assert_eq!(choose(terminal, Some(&b), cx), Ok(()));
            assert!(reset(sidebar, cx).is_err());
            assert_eq!((reset(terminal, cx), reset(sidebar, cx)), (Ok(()), Ok(())));
            assert!(!any_changed(cx) && reach(&y, cx).is_empty());

            assert_eq!(choose(sidebar, None, cx), Ok(()));
            assert!(reach(&b, cx).is_empty() && is_changed(sidebar, cx));
            reset_all(cx);
            assert_eq!(reach(&b, cx), [sidebar.name]);

            for (keys, why) in [
                (Keystroke::parse("g").unwrap(), "is for typing"),
                (Keystroke::parse("shift-up").unwrap(), "is for typing"),
                (Keystroke::parse("alt-g->©").unwrap(), "is for typing"),
                (Keystroke::parse("enter").unwrap(), "belongs to the system"),
                (main_key("c"), "belongs to the system"),
                (main_key("q"), "belongs to the system"),
                (main_key(if MAC { "left" } else { "home" }), "is used in text boxes"),
                (main_key("/"), "is taken by “Shortcuts”"),
                (Keystroke::parse("alt-pageup").unwrap(), "is taken by “Previous question”"),
            ] {
                let said = choose(sidebar, Some(&keys), cx).unwrap_err();
                assert!(said.contains(why), "{said}");
            }
            assert_eq!(choose(sidebar, Some(&Keystroke::parse("f6").unwrap()), cx), Ok(()));
            assert_eq!(choose(named("Find a file"), Some(&main_key("f")), cx), Ok(()));
        });
    }

    #[gpui_kit::test]
    fn send_now_has_several_usual_keys_until_the_person_chooses(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            super::super::bind_keys(Shortcuts::default(), cx);
            let (send, sidebar) = (named(SEND_NOW), named("Show or hide the sidebar"));
            let usual = [main_key("enter"), main_key("shift-enter"), Keystroke::parse("ctrl-enter").unwrap()];
            let f6 = Keystroke::parse("f6").unwrap();
            let shown = |cx: &App| parts::keys(send.action, cx).map(|keys| Kbd::format(&keys));
            let sends = |cx: &App| usual.iter().filter(|keys| reach(keys, cx) == [SEND_NOW]).count();
            assert_eq!((sends(cx), shown(cx)), (3, Some(Kbd::format(&main_key("enter")))));
            // Nobody else can have one of them, and it cannot have those of another.
            for keys in &usual {
                let said = choose(sidebar, Some(keys), cx).unwrap_err();
                assert!(said.ends_with("is taken by “Send now”."), "{said}");
            }
            assert!(
                choose(send, Some(&main_key("b")), cx)
                    .unwrap_err()
                    .ends_with("is taken by “Show or hide the sidebar”.")
            );

            assert_eq!(choose(send, Some(&f6), cx), Ok(()));
            assert_eq!((sends(cx), reach(&f6, cx), shown(cx)), (0, vec![SEND_NOW], Some(Kbd::format(&f6))));
            // One of the usual ones alone.
            assert_eq!(choose(send, Some(&usual[1]), cx), Ok(()));
            assert_eq!((sends(cx), reach(&usual[1], cx)), (1, vec![SEND_NOW]));
            assert_eq!((choose(send, None, cx), sends(cx), shown(cx)), (Ok(()), 0, None));
            // Another one has a freed key, and keeps it when the usual ones come back.
            assert_eq!(choose(sidebar, Some(&usual[1]), cx), Ok(()));
            assert_eq!((reset(send, cx), sends(cx), is_changed(send, cx)), (Ok(()), 2, false));
            assert_eq!(reach(&usual[1], cx), [sidebar.name]);

            assert_eq!((title(send, cx), title(sidebar, cx)), ("Send now", sidebar.name));
            cx.set_global(EnterJoins(true));
            assert_eq!(title(send, cx), "Put into the queue", "then Enter sends into the turn");
        });
    }

    #[gpui_kit::test]
    fn damaged_choices_leave_the_first_keys(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let of = |feature: &str| named(feature).action.name().to_string();
            let changed = [
                (of("Search"), Some("no-such-keys".into())),
                (of("Settings"), Some(String::new())),
                (of("Files"), Some("a".into())),
                (of("Changes"), Some(main_key("n").unparse(cx.platform_info().os))),
                ("agentmind::Later".into(), None),
            ];
            super::super::bind_keys(Shortcuts(changed.into()), cx);
            let at = |keys, cx: &App| reach(&main_key(keys), cx);
            assert_eq!(at("k", cx), ["Search"]);
            assert_eq!(at(",", cx), ["Settings"]);
            assert_eq!(at("shift-f", cx), ["Files"]);
            assert_eq!(at("n", cx), ["Changes"]);
        });
    }

    #[gpui_kit::test]
    fn the_shell_in_the_terminal_keeps_its_keys(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            super::super::bind_keys(Shortcuts::default(), cx);
            let places = ["Shell", "Terminal"].map(|place| KeyContext::parse(place).unwrap());
            let does = |keys: &Keystroke, cx: &App| {
                let (bound, _) = cx.key_bindings().borrow().bindings_for_input(std::slice::from_ref(keys), &places);
                bound.first().map(|binding| binding.action().name())
            };
            let out = main_key("j");
            assert_eq!(does(&out, cx), Some(ToggleTerminal.name()), "the way out of it");
            let ctrl = ('a'..='z').chain(['[', ']', '\\', '/']).map(|key| format!("ctrl-{key}"));
            let others =
                ["escape", "tab", "shift-tab", "enter", "up", "pageup", "alt-b", "alt-f", "alt-."].map(String::from);
            for keys in
                ctrl.chain(others).map(|keys| Keystroke::parse(keys.leak()).unwrap()).filter(|keys| *keys != out)
            {
                assert_eq!(does(&keys, cx), None, "{}", Kbd::format(&keys));
            }
        });
    }

    #[test]
    fn an_action_is_spelled_as_words() {
        assert_eq!(spelled("PreviousQuestion"), "Previous question");
    }
}
