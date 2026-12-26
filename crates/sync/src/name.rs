//! The name of this computer, and how names of others are shown.

use super::{MAX_NAME, Res};
use agentmind::store::Store;
use std::sync::OnceLock;
use std::time::Duration;

/// The name teammates see for this computer. `first` is `first_name()`, asked before the graph is held.
pub fn name(store: &Store, first: &str) -> Res<String> {
    Ok(clean_name(&store.my_name()?.unwrap_or_else(|| first.into())))
}

pub fn set_name(store: &Store, name: &str) -> Res<()> {
    let name = visible(name);
    if name.is_empty() {
        return Err("Write a name that can be seen, so that your team can tell the devices apart.".into());
    }
    Ok(store.set_my_name(&name)?)
}

/// The name until the person picks one. The first call asks a program, for two seconds at most.
pub fn first_name() -> &'static str {
    static FIRST: OnceLock<String> = OnceLock::new();
    FIRST.get_or_init(find_name)
}

/// The account alone would name all computers of one person the same.
fn find_name() -> String {
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    let computer = if cfg!(target_os = "macos") {
        let said = agentmind::ingest::output(
            std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]),
            Duration::from_secs(2),
        );
        // Already names the person, as in "Ana's MacBook Pro".
        match said.map(|said| String::from_utf8_lossy(&said.stdout).trim().to_string()) {
            Ok(name) if !name.is_empty() => return name,
            _ => String::new(),
        }
    } else {
        std::env::var("COMPUTERNAME")
            .or_else(|_| std::fs::read_to_string("/proc/sys/kernel/hostname"))
            .unwrap_or_default()
    };
    [user.trim(), computer.trim()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" on ")
}

pub(super) fn clean_name(name: &str) -> String {
    Some(visible(name)).filter(|name| !name.is_empty()).unwrap_or("Unnamed computer".into())
}

/// A name without what nobody can see, and nothing when that is all there is.
pub(super) fn visible(name: &str) -> String {
    let hidden = |c: char| {
        matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'
            | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
    };
    let name: String = name.chars().filter(|c| !c.is_control() && !hidden(*c)).take(MAX_NAME).collect();
    // These two join letters in some languages, and are nothing alone.
    let joiner = |c: char| c.is_whitespace() || matches!(c, '\u{200c}' | '\u{200d}');
    name.trim_matches(joiner).into()
}
