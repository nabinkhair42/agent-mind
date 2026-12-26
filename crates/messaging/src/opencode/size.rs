//! How many tokens the context window of a session holds, by the model that answered last.

use super::{held, of_folder, server};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

/// The size for a folder, a provider and its model. The list of models is long, and a size there stays while the server runs.
static KNOWN: Mutex<BTreeMap<[String; 3], i64>> = Mutex::new(BTreeMap::new());

/// Each session with its size. Those that the server does not tell are left out.
pub fn sizes(state: &Path, sessions: &[(String, String)]) -> Vec<(String, i64)> {
    let Some(server) = server(state) else { return Vec::new() };
    let size = |session: &str, folder: &str| {
        let last = server.get(&format!("/api/session/{session}/message?limit=1&order=desc&type=assistant")).ok()?;
        let used = &last["data"][0]["model"];
        let key = [folder, used["providerID"].as_str()?, used["id"].as_str()?].map(String::from);
        if !held(&KNOWN).contains_key(&key) {
            let listed = server.get(&of_folder("model", folder)).ok()?;
            let sizes = listed["data"].as_array().into_iter().flatten().filter_map(|row: &Value| {
                let size = row["limit"]["context"].as_i64().filter(|size| *size > 0)?;
                Some(([folder, row["providerID"].as_str()?, row["id"].as_str()?].map(String::from), size))
            });
            held(&KNOWN).extend(sizes);
        }
        held(&KNOWN).get(&key).copied()
    };
    sessions.iter().filter_map(|(session, folder)| Some((session.clone(), size(session, folder)?))).collect()
}
