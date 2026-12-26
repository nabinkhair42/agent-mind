//! What stands in for the agents and for the internet.

use agentmind_engine::Network;
use iroh::address_lookup::{
    AddressLookup, AddressLookupBuilder, AddressLookupBuilderError, EndpointData, EndpointInfo, MemoryLookup,
};
use iroh::endpoint::{PortmapperConfig, presets};
use iroh::{Endpoint, EndpointId, RelayMode};
use std::sync::Arc;

pub const CLAUDE: &str = r#"#!/bin/sh
[ ! -e "$FAKE/hang" ] || exec sleep 60
case "$1" in
--version) echo '2.1.352 (Claude Code)' ;;
plugin) echo '[{"id":"agentmind@agentmind","enabled":true}]' ;;
agents) cat "$FAKE/claude-agents" ;;
esac
"#;

/// It answers each message at once, and writes that down. The size of what it got keeps the times apart.
pub const CODEX: &str = r#"#!/bin/sh
write_down() {
  text=$(printf %s "$2" | sed 's/["\\]/\\&/g' | awk '{ printf "%s%s", (NR > 1 ? "\\n" : ""), $0 }')
  at=$(date -u +%Y-%m-%dT%H:%M:%S).$(printf %09d $(wc -c < "$FAKE/codex-got"))Z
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
exec)
  id=44444444-4444-4444-4444-444444444444
  cat > "$FAKE/codex-task"
  pwd > "$FAKE/codex-in"
  [ "$2" != resume ] || id=$4
  echo "{\"type\":\"thread.started\",\"thread_id\":\"$id\"}"
  [ "$2" != resume ] || write_down "$id" "$(cat "$FAKE/codex-task")" slowly ;;
*) printf '%s|' "$@" >> "$FAKE/codex-got"; write_down "$3" "${4#--message=}" ;;
esac
"#;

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
