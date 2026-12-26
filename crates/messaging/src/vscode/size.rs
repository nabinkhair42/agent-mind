//! How many tokens the context window of a session holds, by the model that answered last.

use super::{Host, LIMIT, ask};
use crate::Res;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Instant;

/// Each session, of those with their folders, with its size. Those that no editor tells are left out.
pub fn sizes(user_data: &Path, sessions: Vec<(String, String)>) -> Vec<(String, i64)> {
    let look = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let models = host.offers().ok()?;
        let mut size = |session: &str| {
            let chat = host.chat(session)?;
            let state =
                host.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } })).ok()?["snapshot"]["state"]
                    .take();
            let turn =
                if state["activeTurn"].is_null() { state["turns"].as_array()?.last()? } else { &state["activeTurn"] };
            let asked = &turn["message"]["model"];
            of(models.iter().find(|model| model["id"] == asked["id"])?, asked)
        };
        Some(sessions.iter().filter_map(|(session, _)| Some((session.clone(), size(session)?))).collect::<Vec<_>>())
    };
    ask(user_data, Instant::now() + LIMIT, look).flatten().collect()
}

/// As VS Code counts it: some models have a larger window for more credit, and a person chooses how much of it to use.
fn of(model: &Value, asked: &Value) -> Option<i64> {
    let whole = model["maxContextWindow"].as_i64().filter(|size| *size > 0)?;
    let input = asked["config"]["contextSize"]
        .as_i64()
        .or(model["configSchema"]["properties"]["contextSize"]["default"].as_i64());
    Some(
        input.map_or(whole, |input| {
            whole.min(input.saturating_add(model["maxOutputTokens"].as_i64().unwrap_or_default()))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_as_large_as_the_person_lets_it_be() {
        let model = json!({ "maxContextWindow": 1_000_000, "maxOutputTokens": 64_000, "configSchema": { "properties": { "contextSize": { "enum": [136_000, 936_000], "default": 136_000 } } } });
        let sizes = [
            json!({}),
            json!({ "config": { "contextSize": 936_000 } }),
            json!({ "config": { "contextSize": i64::MAX } }),
        ]
        .map(|asked| of(&model, &asked));
        assert_eq!(sizes, [Some(200_000), Some(1_000_000), Some(1_000_000)]);
        assert_eq!(
            [of(&json!({ "maxContextWindow": 90 }), &Value::Null), of(&json!({}), &Value::Null)],
            [Some(90), None]
        );
    }
}
