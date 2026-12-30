# Videos and sounds play with the player of each system

A person opens a video or a sound file in Files and wants to see or hear it there. The owner wanted no codecs, no big library and nothing under the GPL in the package.

- **Each system plays with what it brings:** AVFoundation on macOS, the Media Engine of Media Foundation on Windows, and GStreamer on Linux (`crates/desktop/src/player/`). So which files play differs from system to system, and the package holds no codec.
- **Two of them are looked for only when a file is opened.** GStreamer is not on every Linux, and Windows N comes without Media Foundation. AgentMind starts without them, and one line then says what to install.
- **On a Mac the window draws the frames of the system as they are.** It takes only full-range 4:2:0 frames and reads their colors as BT.601, so the system is asked for just that. The renderers for Windows and Linux draw no such frames (`gpui` 0.3.0). There each frame is copied into a picture, with a longest side of 1600 pixels.
- **The player lives as long as the element that shows it.** No other page has to stop it, and with it go the file, the sound and the frames.
- **On Windows and Linux it has a thread of its own,** because opening, jumping and closing can wait. AVPlayer wants the window's thread, and does its slow work elsewhere by itself.
- **A text with the name of a video does not play.** It can be a list of addresses, which the player of a system would ask the internet for. A link plays only when the file behind it has such a name too.
- **Nothing is sent between devices.** A video is too large for the connection of a team.

## Considered options

- **Bring FFmpeg or a player such as mpv:** rejected. It makes the package much larger, and its license depends on how it was built.
- **Decoders written in Rust:** rejected. They cover sound well, but not the usual videos.
- **A web view with its own player:** rejected. It is one more large part, and on Linux it needs GStreamer as well.
- **Link to GStreamer when AgentMind is built:** rejected. The app would then not start on a Linux without it.
- **Only a button that opens the usual app:** kept for what cannot play.

## Consequences

- A Linux without the usual plugins of GStreamer plays little or nothing, and says so.
- On Windows and Linux a video costs more work than on a Mac, because each frame is copied.
- The check for texts looks only at the start of a file. One that was made to deceive, such as a list of addresses behind an ID3 tag, can get past it.
