//! A question of an agent in words, which the Agent Client Protocol calls an elicitation: a form of a few fields
//! (<https://agentclientprotocol.com/protocol/v1/elicitation>).

use agentmind::live::{AskedQuestion, Choice, Permission, Said, Told};
use agentmind::steps::Kind;
use serde_json::{Map, Value, json};

/// None for a form that holds more than texts and choices. The agent hears that nobody can answer it, and asks in its words.
pub fn form(id: String, params: &Value) -> Option<Permission> {
    let schema = &params["requestedSchema"];
    let needed = |name: &str| schema["required"].as_array().is_some_and(|all| all.iter().any(|one| one == name));
    let fields = schema["properties"].as_object().filter(|_| params["mode"] == "form")?;
    let asks: Vec<AskedQuestion> =
        fields.iter().map(|(name, field)| question(name, field, !needed(name))).collect::<Option<_>>()?;
    let message = params["message"].as_str().unwrap_or_default();
    let shown = asks.iter().flat_map(|one| {
        [one.text.clone()].into_iter().chain(one.choices.iter().map(|choice| format!("- {}", choice.name)))
    });
    let text = [message.to_string()].into_iter().chain(shown).collect::<Vec<_>>().join("\n");
    // Mostly the message is the question, and the only field has just a name.
    let mut asks = asks;
    if let [one] = &mut asks[..] {
        one.text = if message.trim().is_empty() { std::mem::take(&mut one.text) } else { message.into() };
    }
    (!asks.is_empty()).then(|| Permission {
        id,
        open: false,
        lasting: None,
        question: true,
        kind: Kind::Used,
        about: message.into(),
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

/// What the agent gets. None when the answers do not fit the form.
pub fn filled(asked: &Permission, params: &Value, said: &[Said]) -> Option<Value> {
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

        let one = |field: Value| json!({ "mode": "form", "message": "Which one?", "requestedSchema": { "properties": { "a": field } } });
        assert_eq!(form("q".into(), &one(json!({ "type": "string" }))).unwrap().asks[0].text, "Which one?");
        assert!(form("q".into(), &one(json!({ "type": "integer" }))).is_none());
        assert!(form("q".into(), &json!({ "mode": "url", "url": "https://shop.test" })).is_none());
    }
}
