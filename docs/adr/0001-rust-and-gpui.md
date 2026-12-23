# Everything is written in Rust, with a native window

AgentMind has to feel instant while it shows many live sessions and long diffs, so the whole app is in Rust and the window is drawn with GPUI and GPUI Kit. Another language is used only where a platform allows nothing else, such as the Claude Code mod.

## Considered options

- **TypeScript with Tauri or Electron**: rejected by the project owner for speed and reliability.
- **egui, Dioxus or Leptos**: rejected because the project owner wanted the framework with the most momentum for this kind of app.

## Consequences

Web components and web designers' tools cannot be reused. Phone apps would need separate work, because GPUI does not officially support iPhone or Android.
