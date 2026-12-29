//! A question of an agent in words, which the Agent Client Protocol calls an elicitation: a form of a few fields
//! (<https://agentclientprotocol.com/protocol/v1/elicitation>). Cursor, Grok Build and Kiro have
//! requests of their own for it.

use agentmind::live::{AskedQuestion, Choice, Permission, Said, Told};
use agentmind::steps::Kind;
use serde_json::{Map, Value, json};

/// None for a form that holds more than texts and choices. The agent hears that nobody can answer it, and asks in its
/// words.
pub fn form(id: String, params: &Value) -> Option<Permission> {
    if params["questions"].is_array() {
        return choices(id, params);
    }
    if params["question"].is_string() {
        return kiro(id, params);
    }
    let schema = &params["requestedSchema"];
    let needed = |name: &str| schema["required"].as_array().is_some_and(|all| all.iter().any(|one| one == name));
    let fields = schema["properties"].as_object().filter(|_| params["mode"] == "form")?;
    let asks: Vec<AskedQuestion> =
        fields.iter().map(|(name, field)| question(name, field, !needed(name))).collect::<Option<_>>()?;
    let message = params["message"].as_str().unwrap_or_default();
    let mut asked = whole(id, message, asks)?;
    // Mostly the message is the question, and the only field has just a name.
    if let ([one], false) = (&mut asked.asks[..], message.trim().is_empty()) {
        one.text = message.into();
    }
    Some(asked)
}

/// `cursor/ask_question`, which has nothing but choices. Grok Build asks so as well.
fn choices(id: String, params: &Value) -> Option<Permission> {
    let choice = |one: &Value| {
        Some(Choice { value: one["id"].as_str()?.into(), name: one["label"].as_str()?.into(), about: String::new() })
    };
    let ask = |one: &Value| {
        Some(AskedQuestion {
            key: one["id"].as_str()?.into(),
            text: one["prompt"].as_str()?.into(),
            many: one["allowMultiple"] == true,
            own: false,
            optional: false,
            choices: one["options"].as_array()?.iter().map(choice).collect::<Option<_>>()?,
        })
    };
    let asks = params["questions"].as_array()?.iter().map(ask).collect::<Option<_>>()?;
    whole(id, params["title"].as_str().unwrap_or_default(), asks)
}

/// `_kiro/userInput`, whose answer is a text. The choices below a choice are left out.
fn kiro(id: String, params: &Value) -> Option<Permission> {
    let text = |from: &Value, name: &str| from[name].as_str().map(String::from);
    let choice = |one: &Value| {
        let title = text(one, "title")?;
        Some(Choice { value: title.clone(), name: title, about: text(one, "description").unwrap_or_default() })
    };
    let choices = params["options"].as_array().into_iter().flatten().map(choice).collect::<Option<_>>()?;
    let text = text(params, "question")?;
    whole(id, "", vec![AskedQuestion { text, choices, own: true, ..AskedQuestion::default() }])
}

fn whole(id: String, about: &str, asks: Vec<AskedQuestion>) -> Option<Permission> {
    let shown = asks.iter().flat_map(|one| {
        [one.text.clone()].into_iter().chain(one.choices.iter().map(|choice| format!("- {}", choice.name)))
    });
    let about_it = Some(about.to_string()).filter(|about| !about.is_empty());
    let text = about_it.into_iter().chain(shown).collect::<Vec<_>>().join("\n");
    (!asks.is_empty()).then(|| Permission {
        id,
        open: false,
        lasting: None,
        question: true,
        kind: Kind::Used,
        about: about.into(),
        text,
        asks,
        reads: Vec::new(),
    })
}

fn question(name: &str, field: &Value, optional: bool) -> Option<AskedQuestion> {
    let words = |from: &Value, name: &str| from[name].as_str().map(String::from);
    // Either plain values, or each with a title.
    let choices = |from: &Value, titled: &str| -> Vec<Choice> {
        let plain = from["enum"].as_array().into_iter().flatten().map(|one| (one.as_str(), one.as_str()));
        let named =
            from[titled].as_array().into_iter().flatten().map(|one| (one["const"].as_str(), one["title"].as_str()));
        let choice = |(value, name): (Option<&str>, Option<&str>)| {
            Some(Choice { value: value?.into(), name: name.or(value)?.into(), about: String::new() })
        };
        plain.chain(named).filter_map(choice).collect()
    };
    let (many, choices) = match field["type"].as_str()? {
        "string" => (false, choices(field, "oneOf")),
        "array" => (true, choices(&field["items"], "anyOf")),
        "boolean" => {
            let choice =
                |value: &str, name: &str| Choice { value: value.into(), name: name.into(), about: String::new() };
            (false, vec![choice("true", "Yes"), choice("false", "No")])
        }
        _ => return None,
    };
    if many && choices.is_empty() {
        return None;
    }
    let text =
        [words(field, "description"), words(field, "title")].into_iter().flatten().find(|text| !text.trim().is_empty());
    Some(AskedQuestion {
        key: name.into(),
        text: text.unwrap_or(name.into()),
        many,
        own: choices.is_empty(),
        optional,
        choices,
    })
}

/// What an agent hears when nobody can answer it.
pub fn declined(params: &Value) -> Value {
    if params["questions"].is_array() {
        json!({"outcome": {"outcome": "cancelled"}})
    } else if params["question"].is_string() {
        json!({"action": "dismissed"})
    } else {
        json!({"action": "cancel"})
    }
}

/// None when the answers do not fit the form.
pub fn filled(asked: &Permission, params: &Value, said: &[Said]) -> Option<Value> {
    if params["questions"].is_array() {
        let answer = |told: Told| json!({"questionId": told.question.key, "selectedOptionIds": told.picked});
        let answers: Vec<_> = asked.told(said)?.into_iter().map(answer).collect();
        return Some(json!({"outcome": {"outcome": "answered", "answers": answers}}));
    }
    if params["question"].is_string() {
        let Told { picked, words, .. } = asked.told(said)?.pop()?;
        return Some(json!({"action": "answered", "answer": picked.first().copied().unwrap_or(words)}));
    }
    let mut content = Map::new();
    for Told { question, picked, words } in asked.told(said)? {
        let value = match picked.first() {
            _ if question.many => json!(picked),
            Some(picked) if params["requestedSchema"]["properties"][&question.key]["type"] == "boolean" => {
                json!(*picked == "true")
            }
            Some(picked) => json!(picked),
            None if words.is_empty() => continue,
            None => json!(words),
        };
        content.insert(question.key.clone(), value);
    }
    Some(json!({"action": "accept", "content": content}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_of_texts_and_choices_is_answered_in_its_own_values() {
        let params = json!({ "mode": "form", "message": "How do I go on?", "requestedSchema": { "type": "object", "required": ["way", "parts"], "properties": {
            "way": { "type": "string", "oneOf": [{ "const": "fast", "title": "The fast way" }, { "const": "safe", "title": "The safe way" }] },
            "parts": { "type": "array", "title": "Which parts?", "items": { "type": "string", "enum": ["cart", "coupons"] } },
            "tests": { "type": "boolean", "description": "Run the tests?" },
            "note": { "type": "string" },
        } } });
        let asked = form("q".into(), &params).unwrap();
        let shown: Vec<_> = asked
            .asks
            .iter()
            .map(|one| (one.text.as_str(), one.choices.len(), one.many, one.own, one.optional))
            .collect();
        assert_eq!(
            shown,
            [
                ("way", 2, false, false, false),
                ("Which parts?", 2, true, false, false),
                ("Run the tests?", 2, false, false, true),
                ("note", 0, false, true, true)
            ]
        );
        let said = |picks: &[usize], words: &str| Said { picks: picks.into(), words: words.into() };
        assert_eq!(
            filled(&asked, &params, &[said(&[1], ""), said(&[0, 1], ""), said(&[1], ""), said(&[], "")]).unwrap(),
            json!({ "action": "accept", "content": { "way": "safe", "parts": ["cart", "coupons"], "tests": false } })
        );
        assert_eq!(filled(&asked, &params, &[said(&[], "other"), said(&[0], ""), said(&[], ""), said(&[], "")]), None);

        let params = json!({ "title": "T", "questions": [{ "id": "q", "prompt": "Which color?", "options": [{ "id": "r", "label": "Red" }, { "id": "b", "label": "Blue" }], "allowMultiple": false }] });
        let asked = form("q".into(), &params).unwrap();
        assert_eq!((asked.about.as_str(), asked.asks[0].text.as_str()), ("T", "Which color?"));
        assert_eq!(
            filled(&asked, &params, &[said(&[1], "")]).unwrap(),
            json!({ "outcome": { "outcome": "answered", "answers": [{ "questionId": "q", "selectedOptionIds": ["b"] }] } })
        );
        let params = json!({ "question": "Which color?", "options": [{ "title": "Red", "recommended": true }, { "title": "Blue", "description": "Cold" }] });
        let asked = form("q".into(), &params).unwrap();
        let answered = |said: Said| filled(&asked, &params, &[said]).unwrap();
        assert_eq!(answered(said(&[1], "")), json!({ "action": "answered", "answer": "Blue" }));
        assert_eq!(answered(said(&[], "Green")), json!({ "action": "answered", "answer": "Green" }));

        let one = |field: Value| json!({ "mode": "form", "message": "Which one?", "requestedSchema": { "properties": { "a": field } } });
        assert_eq!(form("q".into(), &one(json!({ "type": "string" }))).unwrap().asks[0].text, "Which one?");
        assert!(form("q".into(), &one(json!({ "type": "integer" }))).is_none());
        assert!(form("q".into(), &json!({ "mode": "url", "url": "https://shop.test" })).is_none());
    }
}
