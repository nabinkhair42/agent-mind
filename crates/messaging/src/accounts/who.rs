//! Whose login an agent works with, in the words of its own program. No login file is opened, no model answers, and nothing
//! that holds a token is asked for. `docs/switching.md` has the source of each answer.

use super::{Own, Who, status};
use crate::agents::{Cut, QUICK, ask, client, run, talk};
use crate::{Agent, Homes, Res, acp, opencode};
use agentmind::secrets::clean;
use agentmind::store::clip;
use serde_json::{Value, json};

/// None when nobody is signed in. A login by a key belongs to nobody, and some programs do not say whose one is.
/// Only when the person looks: asking often can end a login.
pub fn who(homes: &Homes, agent: Agent, own: Own) -> Res<Option<Who>> {
    match agent {
        Agent::Claude | Agent::Codex => with_folder(agent, own),
        Agent::OpenCode => Ok(connected(&opencode::integrations(&homes.opencode)?)),
        Agent::Cursor | Agent::Grok => {
            // Grok Build would look for a new version of itself first.
            let args: &[&str] = if agent == Agent::Grok { &["--no-auto-update", "whoami"] } else { &["status"] };
            let said = asked(agent, &[args, &["--format", "json"]].concat())?;
            // Version 1 of Grok Build does not know the command.
            let said = serde_json::from_str(&said.out).unwrap_or_default();
            account(&said).ok_or_else(|| silent(agent))
        }
        Agent::Kiro => {
            let said = asked(agent, &["whoami"])?;
            Ok(said.ok.then(|| written(&said.out)))
        }
        // It only says whether, not who.
        Agent::Antigravity => Ok(asked(agent, &["login", "--status"])?.ok.then(Who::default)),
        Agent::Copilot => github(),
        Agent::Cline => Err(silent(agent)),
    }
}

fn silent(agent: Agent) -> crate::Error {
    format!("{} does not say who is signed in.", acp::name(agent).unwrap_or("This agent")).into()
}

fn asked(agent: Agent, args: &[&str]) -> Res<crate::agents::Output> {
    let program = acp::place(agent).ok_or_else(|| silent(agent))?;
    run(&program, args, Some(&std::env::temp_dir()), QUICK)
}

fn with_folder(agent: Agent, own: Own) -> Res<Option<Who>> {
    let said = status(agent, own)?;
    if !said.ok {
        return Ok(None);
    }
    let answer = if agent == Agent::Codex {
        let [begin, begun] = client();
        let asks = [begin, begun, json!({ "id": 1, "method": "account/read", "params": { "refreshToken": false } })];
        let row = ask((agent, own), &["app-server"], &asks, QUICK, |row| row["id"] == 1 && row["method"].is_null());
        row.map(|mut row| row["result"]["account"].take()).unwrap_or_default()
    } else {
        serde_json::from_str::<Value>(&said.out).unwrap_or_default()
    };
    let email = address(answer["email"].as_str());
    let name = if agent == Agent::Claude { crate::claude::person(own, &email) } else { String::new() };
    Ok(Some(Who { name, email }))
}

fn address(text: Option<&str>) -> String {
    text.map(str::trim).filter(|email| email.contains('@') && email.len() < 255).unwrap_or_default().into()
}

/// A name that a person or a program gave, on one line.
fn plain(name: &str) -> String {
    clip(&clean(&name.split_whitespace().collect::<Vec<_>>().join(" ")), 120)
}

/// What Cursor and version 2 of Grok Build answer in the same form. None when it is another one.
fn account(said: &Value) -> Option<Option<Who>> {
    let person = &said["userInfo"];
    let name = [&person["firstName"], &person["lastName"]].map(|part| part.as_str().unwrap_or_default()).join(" ");
    let who = Who { name: plain(&name), email: address(person["email"].as_str()) };
    said["isAuthenticated"].as_bool().map(|signed_in| signed_in.then_some(who))
}

/// "Logged in with Builder ID", and mostly "Email: ana@shop.test" below.
fn written(said: &str) -> Who {
    let line = |begins: &str| said.lines().find_map(|line| line.trim().strip_prefix(begins));
    // Behind the name can stand the address of an organization.
    let way = line("Logged in with ").and_then(|way| way.split(" (").next()).unwrap_or_default();
    Who { name: plain(way), email: address(line("Email:")) }
}

/// OpenCode has a login for each provider of models. It says what each is called, which is an address with a few of them.
fn connected(integrations: &[Value]) -> Option<Who> {
    let one = |row: &Value| {
        let name = row["name"].as_str()?;
        let first = row["connections"].get(0)?;
        // It names a login after its provider when nobody else does.
        let own = first["label"].as_str().or(first["name"].as_str());
        let own = own.filter(|own| *own != "default" && !own.starts_with(name));
        Some(own.map_or(name.into(), |own| format!("{name} ({own})")))
    };
    let all: Vec<String> = integrations.iter().filter_map(one).collect();
    (!all.is_empty()).then(|| Who { name: plain(&all.join(", ")), email: String::new() })
}

/// Copilot in the terminal says it to programs that use its public SDK, not over the Agent Client Protocol.
fn github() -> Res<Option<Who>> {
    let args = ["--headless", "--no-auto-update", "--stdio"];
    let row = |id: u8, method: &str| json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": {} });
    let asks = [row(0, "connect"), row(1, "auth.getStatus")];
    let mut said = talk((Agent::Copilot, None), &args, &asks, QUICK, Cut::Counted, |row| row["id"] == 1)?;
    signed_in(&said["result"].take()).ok_or_else(|| silent(Agent::Copilot))
}

fn signed_in(said: &Value) -> Option<Option<Who>> {
    let name = plain(said["login"].as_str().unwrap_or_default());
    said["isAuthenticated"].as_bool().map(|signed_in| signed_in.then_some(Who { name, email: String::new() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(name: &str, email: &str) -> Option<Who> {
        Some(Who { name: name.into(), email: email.into() })
    }

    #[test]
    fn each_program_says_it_in_its_own_form() {
        let ana = json!({ "email": "ana@shop.test", "userId": 7, "firstName": "Ana", "lastName": "Lee" });
        let said = json!({ "status": "authenticated", "isAuthenticated": true, "userInfo": ana });
        assert_eq!(account(&said), Some(is("Ana Lee", "ana@shop.test")));
        assert_eq!(account(&json!({ "isAuthenticated": true, "message": "Logged in" })), Some(is("", "")));
        assert_eq!(account(&json!({ "status": "unauthenticated", "isAuthenticated": false })), Some(None));
        assert_eq!(account(&Value::Null), None, "another version does not say it");

        let kiro = "Logged in with Builder ID\nEmail: ana@shop.test\n\nProfile:\nana\n";
        assert_eq!(Some(written(kiro)), is("Builder ID", "ana@shop.test"));
        let shop = "Logged in with IAM Identity Center (https://shop.test/start)\n";
        assert_eq!(Some(written(shop)), is("IAM Identity Center", ""));

        assert_eq!(signed_in(&json!({ "isAuthenticated": true, "login": "ana-lee" })), Some(is("ana-lee", "")));
        assert_eq!(signed_in(&json!({ "isAuthenticated": false })), Some(None));
    }

    #[test]
    fn opencode_names_the_providers_that_it_is_signed_in_to() {
        let row = |name: &str, connections: Value| json!({ "id": "x", "name": name, "connections": connections });
        let label = |label: &str| json!([{ "type": "credential", "id": "cred_1", "label": label, "method": "key" }]);
        let all = [
            row("OpenCode", label("OpenCode 2")),
            row("OpenAI", json!([])),
            row("Google AI", label("ana@shop.test")),
            row("Mistral", label("default")),
            row("Anthropic", json!([{ "type": "env", "name": "ANTHROPIC_API_KEY" }])),
        ];
        let said = "OpenCode, Google AI (ana@shop.test), Mistral, Anthropic (ANTHROPIC_API_KEY)";
        assert_eq!(connected(&all), is(said, ""));
        assert_eq!(connected(&all[1..2]), None);
    }
}
