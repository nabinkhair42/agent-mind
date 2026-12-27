//! What Claude Code asks the person, as the mod passes it on, and the decision that the mod gives back. Both are read from
//! the same question, once where a page shows it and once beside the mod: `docs/agents.md` has the forms.

use agentmind::live::{Answer, Permission, permission};
use serde_json::{Value, json};

/// The mode in which Claude Code changes files without asking.
const EDITS: &str = "acceptEdits";
/// Its words for that are "allow all edits during this session", but these commands are part of it.
const ALL_EDITS: &str =
    "Accept edits: changes to every file in the folders of the session, also with mkdir, touch, mv, cp, rm and sed";

/// The question, with what can be answered from here. A mod from before AgentMind 0.5.3 only takes a plain yes or no.
pub(super) fn wants(id: &str, asked: &Value) -> Permission {
    let wants = permission(id, asked["name"].as_str().unwrap_or_default(), &asked["input"]);
    Permission { lasting: lasting(asked).map(|lasting| lasting.shown), ..wants }
}

/// What Claude Code gets for an answer. None for one that it did not offer.
pub(super) fn decision(asked: &Value, answer: &Answer) -> Option<Value> {
    Some(match answer {
        Answer::Allow => json!({ "behavior": "allow" }),
        Answer::AllowSession => json!({ "behavior": "allow", "updatedPermissions": lasting(asked)?.updates }),
        Answer::Deny => json!({ "behavior": "deny", "message": "The user denied this." }),
    })
}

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
}
