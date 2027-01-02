use agentmind_engine::Network;
use iroh::address_lookup::{
    AddressLookup, AddressLookupBuilder, AddressLookupBuilderError, EndpointData, EndpointInfo, MemoryLookup,
};
use iroh::endpoint::{PortmapperConfig, presets};
use iroh::{Endpoint, EndpointId, RelayMode};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

const CLAUDE: &str = r#"#!/bin/sh
[ ! -e "$FAKE/hang" ] || exec sleep 60
case "$1" in
--version) echo '2.1.352 (Claude Code)' ;;
plugin) echo '[{"id":"agentmind@agentmind","enabled":true}]' ;;
agents) cat "$FAKE/claude-agents" ;;
esac
"#;

/// It answers each message at once, and writes that down. A task runs in its app server, which ends after one turn. A
/// count of what it wrote down keeps the times apart: two messages of one second at the same time count as one.
const CODEX: &str = r#"#!/bin/sh
write_down() {
  text=$(printf %s "$2" | sed 's/["\\]/\\&/g' | awk '{ printf "%s%s", (NR > 1 ? "\\n" : ""), $0 }')
  printf . >> "$FAKE/codex-times"
  at=$(date -u +%Y-%m-%dT%H:%M:%S).$(printf %09d $(wc -c < "$FAKE/codex-times"))Z
  for file in "$FAKE"/*codex/sessions/2026/01/02/rollout-*"$1.jsonl"; do
    {
      printf '{"type":"event_msg","timestamp":"%s","payload":{"type":"task_started"}}\n' "$at"
      printf '{"type":"response_item","timestamp":"%s","payload":{"type":"message","role":"user","content":[{"text":"%s"}]}}\n' "$at" "$text"
      [ -z "$3" ] || {
        printf '{"type":"response_item","timestamp":"%s","payload":{"type":"reasoning","summary":[{"type":"summary_text","text":"**Counting apples**\\n\\nI look."}]}}\n' "$at"
        sleep 2
        printf '{"type":"response_item","timestamp":"%s","payload":{"type":"message","role":"assistant","content":[{"text":"Three apples."}]}}\n' "$at"
      }
      printf '{"type":"event_msg","timestamp":"%s","payload":{"type":"task_complete"}}\n' "$at"
    } >> "$file"
  done
}
case " $* " in *" fork "*)
  cat > "$FAKE/codex-asked"
  echo '{"type":"item.completed","item":{"type":"agent_message","text":"It is about password=zebrafish1"}}'
  exit ;;
esac
[ "$1" != --version ] || { echo 'codex-cli 0.178.0'; exit; }
[ ! -e "$FAKE/refuse" ] || { echo "made-up reason" >&2; exit 1; }
case "$1" in
login) ;;
app-server)
  [ "$2" != proxy ] || exit 1
  thread=44444444-4444-4444-4444-444444444444
  tell() { printf '{"method":"%s","params":{"threadId":"%s",%s}}\n' "$1" "$thread" "$2"; }
  item() { tell "item/$1" "\"item\":{\"type\":\"$2\",\"id\":\"$2\",$3}"; }
  while read -r line; do
    id=$(printf %s "$line" | sed 's/^{"id":\([0-9]*\).*/\1/')
    answer='{}'
    case "$line" in
    *'"method":"initialized"'*) continue ;;
    *'"method":"thread/'*)
      case "$line" in *'"method":"thread/resume"'*)
        thread=$(printf %s "$line" | sed 's/.*"threadId":"\([^"]*\)".*/\1/') slowly=yes ;;
      esac
      answer="{\"thread\":{\"id\":\"$thread\"}}" ;;
    *'"method":"turn/start"'*)
      answer='{"turn":{"id":"turn-1"}}'
      text=$(printf %s "$line" | sed 's/.*"type":"text","text":"//; s/"}\].*//; s/\\n/\
/g; s/\\"/"/g')
      printf %s "$text" > "$FAKE/codex-task"
      pwd > "$FAKE/codex-in" ;;
    esac
    printf '{"id":%s,"result":%s}\n' "$id" "$answer"
    case "$line" in *'"method":"turn/start"'*)
      item started reasoning '"summary":["**Counting apples**\n\nI look."]'
      item completed reasoning '"summary":["**Counting apples**\n\nI look."]'
      # The file has it only when it is whole.
      [ -z "$slowly" ] || write_down "$thread" "$text" slowly
      item completed agentMessage '"text":"Three apples."'
      tell turn/completed '"turn":{"id":"turn-1","status":"completed"}'
      exit ;;
    esac
  done ;;
*) printf '%s|' "$@" >> "$FAKE/codex-got"; write_down "$3" "${4#--message=}" ;;
esac
"#;

pub fn install(root: &Path, bin: &Path) {
    // The stand-in shell keeps a missing program from leading to a real agent.
    // It tells its PATH as a login shell does, and is a plain shell in a terminal.
    let shell = format!(
        "#!/bin/sh\ncase \"$1\" in ''|-l) exec /bin/sh \"$@\";; esac\nprintf '\\n%s' '{}:/usr/bin:/bin'\n",
        bin.display()
    );
    let opencode = "#!/bin/sh\n[ \"$1\" = --version ] && echo 2.6.4\n";
    for (name, script) in [("claude", CLAUDE), ("codex", CODEX), ("opencode", opencode), ("shell", &shell)] {
        fs::write(bin.join(name), script).unwrap();
        fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    // SAFETY: this is the only test in this program and no thread is running yet.
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        std::env::set_var("FAKE", root);
        for var in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "AGENTMIND_HOME",
            "CLAUDE_CONFIG_DIR",
            "CODEX_HOME",
            "COPILOT_HOME",
            "KIRO_HOME",
            "GROK_HOME",
            "CLINE_SESSION_DATA_DIR",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
        ] {
            std::env::set_var(var, root.join("home"));
        }
        std::env::remove_var("CODEX_INSTALL_DIR");
        std::env::set_var("SHELL", bin.join("shell"));
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    }
}

/// Stands in for the internet: computers find each other here, and connect only inside this one.
#[derive(Clone, Default, Debug)]
struct Lookup(MemoryLookup);

#[derive(Debug)]
struct Entry(MemoryLookup, EndpointId);

impl AddressLookupBuilder for Lookup {
    fn into_address_lookup(self, endpoint: &Endpoint) -> Result<impl AddressLookup, AddressLookupBuilderError> {
        Ok(Entry(self.0, endpoint.id()))
    }
}

impl AddressLookup for Entry {
    fn publish(&self, data: &EndpointData) {
        self.0.set_endpoint_info(EndpointInfo::from_parts(self.1, data.clone()));
    }
}

pub fn local() -> Network {
    let lookup = Lookup::default();
    Arc::new(move |port| {
        let builder = Endpoint::builder(presets::Minimal)
            .portmapper_config(PortmapperConfig::Disabled)
            .address_lookup(lookup.0.clone())
            .address_lookup(lookup.clone())
            .clear_ip_transports()
            .bind_addr(("127.0.0.1", port))
            .unwrap();
        (builder, RelayMode::Disabled)
    })
}
