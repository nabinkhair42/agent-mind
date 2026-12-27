//! What Claude Code asks the person, as the mod passes it on, and the decision that the mod gives back. Both are read from
//! the same question, once where a page shows it and once beside the mod: `docs/agents.md` has the forms.

use agentmind::live::{Answer, AskedQuestion, Choice, Permission, permission};
use serde_json::{Value, json};

/// The mode in which Claude Code changes files without asking.
const EDITS: &str = "acceptEdits";
/// Its words for that are "allow all edits during this session", but these commands are part of it.
const ALL_EDITS: &str =
    "Accept edits: changes to every file in the folders of the session, also with mkdir, touch, mv, cp, rm and sed";

/// The question, with what can be answered from here. A mod from before AgentMind 0.5.4 only takes a plain yes or no.
pub(super) fn wants(id: &str, asked: &Value) -> Permission {
    let wants = permission(id, asked["name"].as_str().unwrap_or_default(), &asked["input"]);
    let mut wants =
        Permission { lasting: lasting(asked).map(|lasting| lasting.shown), asks: questions(asked), ..wants };
    // One from before that tells no suggestions.
    if !asked["suggestions"].is_array() && wants.question {
        wants.close();
    }
    wants
}

/// What Claude Code gets for an answer. None for one that it did not offer.
pub(super) fn decision(asked: &Value, answer: &Answer) -> Option<Value> {
    Some(match answer {
        Answer::Allow => json!({ "behavior": "allow" }),
        Answer::AllowSession => json!({ "behavior": "allow", "updatedPermissions": lasting(asked)?.updates }),
        Answer::Deny => json!({ "behavior": "deny", "message": "The user denied this." }),
        Answer::Says(all) => {
            let wants = Permission { asks: questions(asked), ..wants("", asked) };
            let told = wants.told(all)?;
            // Claude Code runs both tools only with an input that comes back.
            let mut input = asked["input"].clone();
            if asked["name"] == PLAN {
                return Some(match told[0].picked.first() {
                    Some(mode) => json!({
                        "behavior": "allow", "updatedInput": input,
                        "updatedPermissions": [{ "type": "setMode", "mode": mode, "destination": "session" }]
                    }),
                    None => json!({ "behavior": "deny", "message": format!("{KEEP_PLANNING}\n{}", told[0].words) }),
                });
            }
            for one in told {
                let said: Vec<&str> =
                    one.picked.into_iter().chain(Some(one.words).filter(|words| !words.is_empty())).collect();
                input["answers"][&one.question.key] = said.join(", ").into();
            }
            json!({ "behavior": "allow", "updatedInput": input })
        }
    })
}

/// The questions of `AskUserQuestion`, each with own words as in Claude Code itself, or the plan of `ExitPlanMode`.
fn questions(asked: &Value) -> Vec<AskedQuestion> {
    let (name, input) = (&asked["name"], &asked["input"]);
    if name == PLAN {
        if input["plan"].as_str().is_none_or(|plan| plan.trim().is_empty()) {
            return Vec::new();
        }
        // The desktop app ignores the mode that comes with a yes, so nobody could say in which one it would go on.
        let ways: &[[&str; 3]] = if asked["desktop"] == true { &[] } else { &WAYS };
        let choice = |[mode, name, about]: &[&str; 3]| choice(mode, name, about);
        return vec![AskedQuestion {
            choices: ways.iter().map(choice).collect(),
            own: true,
            ..AskedQuestion::default()
        }];
    }
    if name != "AskUserQuestion" {
        return Vec::new();
    }
    let question = |one: &Value| {
        let text = one["question"].as_str()?;
        let label = |option: &Value| {
            let label = option["label"].as_str()?;
            Some(choice(label, label, option["description"].as_str().unwrap_or_default()))
        };
        Some(AskedQuestion {
            key: text.into(),
            text: text.into(),
            choices: one["options"].as_array()?.iter().map(label).collect::<Option<_>>()?,
            many: one["multiSelect"] == true,
            own: true,
            optional: false,
        })
    };
    let all: Option<Vec<AskedQuestion>> =
        input["questions"].as_array().and_then(|all| all.iter().map(question).collect());
    all.unwrap_or_default()
}

fn choice(value: &str, name: &str, about: &str) -> Choice {
    Choice { value: value.into(), name: name.into(), about: about.into() }
}

const PLAN: &str = "ExitPlanMode";
/// The modes in which Claude Code itself offers to go on with a plan, without those that check nothing or that not every
/// account has.
const WAYS: [[&str; 3]; 2] = [
    [EDITS, "Go on in Accept edits", "Edits files without asking"],
    ["default", "Go on in Manual", "Asks before each change"],
];
const KEEP_PLANNING: &str = "The user wants to keep planning, and says what to change:";

struct Lasting {
    updates: Vec<Value>,
    shown: String,
}

/// The rules that Claude Code itself suggests, or else its mode for edits. Always for this session: with any other
/// destination it would write them into a settings file.
fn lasting(asked: &Value) -> Option<Lasting> {
    let all = asked["suggestions"].as_array()?;
    let mut rules: Vec<Value> =
        all.iter().filter(|one| one["type"] == "addRules" && one["behavior"] == "allow").cloned().collect();
    if rules.is_empty() {
        // The Claude desktop app ignores a mode that a hook sets.
        let edits = |one: &&Value| one["type"] == "setMode" && one["mode"] == EDITS && asked["desktop"] != true;
        return all.iter().any(|one| edits(&one)).then(|| Lasting {
            updates: vec![json!({ "type": "setMode", "mode": EDITS, "destination": "session" })],
            shown: ALL_EDITS.into(),
        });
    }
    rules.iter_mut().for_each(|one| one["destination"] = "session".into());
    let shown = rules.iter().flat_map(|one| one["rules"].as_array().into_iter().flatten()).map(shown);
    Some(Lasting { shown: shown.collect::<Option<Vec<_>>>()?.join("\n"), updates: rules })
}

/// A rule as Claude Code writes it. None for one that would allow every command.
fn shown(rule: &Value) -> Option<String> {
    let name = rule["toolName"].as_str()?;
    match rule["ruleContent"].as_str() {
        Some(content) if content != "*" => Some(format!("{name}({content})")),
        None if !matches!(name, "Bash" | "PowerShell") => Some(name.into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind::live::Said;

    #[test]
    fn a_yes_for_the_session_never_reaches_a_settings_file_and_says_what_it_allows() {
        let rule = |rule: Value| json!({ "type": "addRules", "rules": [rule], "behavior": "allow", "destination": "localSettings" });
        let edits = json!({ "type": "setMode", "mode": "acceptEdits", "destination": "session" });
        let ask = |suggestions: Value| json!({ "name": "Bash", "input": { "command": "npm run made-up" }, "suggestions": suggestions });
        let npm = ask(json!([rule(json!({ "toolName": "Bash", "ruleContent": "npm run *" })), edits]));
        assert_eq!(wants("q", &npm).lasting.as_deref(), Some("Bash(npm run *)"));
        let given = decision(&npm, &Answer::AllowSession).unwrap();
        let updates = given["updatedPermissions"].as_array().unwrap();
        assert_eq!((updates.len(), &updates[0]["destination"]), (1, &json!("session")), "{given}");
        assert_eq!(decision(&npm, &Answer::Allow).unwrap(), json!({ "behavior": "allow" }));

        let mut file = ask(json!([edits]));
        assert_eq!(wants("q", &file).lasting.as_deref(), Some(ALL_EDITS));
        file["desktop"] = true.into();
        let bypass = json!({ "type": "setMode", "mode": "bypassPermissions", "destination": "session" });
        let denies = json!({ "type": "addRules", "rules": [{ "toolName": "Read" }], "behavior": "deny" });
        // The last one is what a mod from before tells.
        for none in [
            file,
            ask(json!([bypass, denies])),
            ask(json!([rule(json!({ "toolName": "Bash" }))])),
            ask(json!([rule(json!({ "toolName": "Bash", "ruleContent": "*" }))])),
            ask(Value::Null),
        ] {
            assert_eq!((wants("q", &none).lasting, decision(&none, &Answer::AllowSession)), (None, None), "{none}");
        }
    }

    fn said(picks: &[usize], words: &str) -> Said {
        Said { picks: picks.into(), words: words.into() }
    }

    #[test]
    fn a_question_gets_the_labels_and_the_own_words_and_the_rest_of_its_input_back() {
        let ask = |text: &str, many: bool| json!({ "question": text, "header": "x", "multiSelect": many, "options": [{ "label": "Red", "description": "Warm" }, { "label": "Blue" }] });
        let mut asked = json!({ "name": "AskUserQuestion", "input": { "questions": [ask("Which one?", false), ask("Which ones?", true)], "metadata": 1 }, "suggestions": [] });
        let shown = wants("q", &asked);
        assert_eq!((shown.open, shown.question, shown.asks.len(), shown.asks[1].many), (false, true, 2, true));
        assert_eq!((shown.asks[0].choices[0].about.as_str(), shown.plan()), ("Warm", false));
        let given = decision(&asked, &Answer::Says(vec![said(&[1], ""), said(&[0, 1], "and green")])).unwrap();
        assert_eq!(
            given["updatedInput"]["answers"],
            json!({ "Which one?": "Blue", "Which ones?": "Red, Blue, and green" })
        );
        assert_eq!((&given["behavior"], &given["updatedInput"]["metadata"]), (&json!("allow"), &json!(1)));
        for wrong in [
            vec![],
            vec![said(&[0], "")],
            vec![said(&[0], "both"), said(&[0], "")],
            vec![said(&[2], ""), said(&[0], "")],
            vec![said(&[0], ""), said(&[0, 0], "")],
            vec![said(&[0], ""), said(&[], " ")],
        ] {
            assert_eq!(decision(&asked, &Answer::Says(wrong.clone())), None, "{wrong:?}");
        }
        asked.as_object_mut().unwrap().remove("suggestions");
        let older = wants("q", &asked);
        assert_eq!((older.asks.len(), older.reads.len()), (0, 2), "an older mod takes only yes and no");
    }

    #[test]
    fn a_plan_goes_on_in_a_mode_that_is_named_or_is_changed() {
        let mut asked = json!({ "name": "ExitPlanMode", "input": { "plan": "1. Write the table", "planFilePath": "/p.md" }, "suggestions": [] });
        let shown = wants("q", &asked);
        assert_eq!((shown.plan(), shown.open, shown.text.as_str()), (true, false, "1. Write the table"));
        let given = decision(&asked, &Answer::Says(vec![said(&[1], "")])).unwrap();
        assert_eq!(given["updatedInput"], asked["input"]);
        assert_eq!(
            given["updatedPermissions"],
            json!([{ "type": "setMode", "mode": "default", "destination": "session" }])
        );
        let given = decision(&asked, &Answer::Says(vec![said(&[], "Use the old one")])).unwrap();
        assert_eq!(given["behavior"], "deny");
        assert!(given["message"].as_str().unwrap().ends_with("\nUse the old one"));
        asked["desktop"] = true.into();
        assert!(wants("q", &asked).asks[0].choices.is_empty(), "nobody knows the mode there");
        assert!(WAYS.iter().all(|[mode, ..]| !agentmind::modes::unchecked(mode)));
    }
}
