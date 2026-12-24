# Packaging AgentMind

These scripts turn the finished programs into something a person can install and open with a double click. Each package holds the window, the `agentmind` command, the Claude Code mod and all license texts.

| System | Make it | Result |
|---|---|---|
| macOS | `packaging/macos/build.sh` | disk image with `AgentMind.app` |
| Linux | `packaging/linux/build.sh` | `.deb` for Debian and Ubuntu |
| Windows | `packaging/windows/build.ps1` | installer |

Results go to the folder `macos`, `linux` or `windows` inside `target`, or inside `CARGO_TARGET_DIR` when that is set. Each script must run on its own system. The Linux script needs `dpkg-dev`, for `dpkg-shlibdeps`; the Windows script needs PowerShell 7.4 and Inno Setup.

Before a release, and whenever `Cargo.lock` changes, run `packaging/licenses.sh`. It needs one tool: `cargo install cargo-about --locked --features cli`. It stops when a dependency brings a license that is not in `about.toml`.

## Where the command is

The Claude Code mod and MCP settings store the full path of `agentmind`, so it must stay the same after an update.

| System | Command | Mod |
|---|---|---|
| macOS | `/Applications/AgentMind.app/Contents/MacOS/agentmind` | `/Applications/AgentMind.app/Contents/Resources/claude-mod` |
| Linux | `/usr/bin/agentmind` | `/usr/share/agentmind/claude-mod` |
| Windows | `%LOCALAPPDATA%\Programs\AgentMind\agentmind.exe` | `%LOCALAPPDATA%\Programs\AgentMind\claude-mod` |

On macOS the path is right only after the app is moved to Applications. Do not store the path of an app that still runs from the disk image or from Downloads.

## Why these formats

- **Linux: `.deb`.** An [AppImage](https://docs.appimage.org/reference/architecture.html) runs from a temporary folder, so the path of `agentmind` would not last. The `.deb` needs only tools that Debian already has, and it names the system libraries it needs. Other systems, such as Fedora, are not covered yet.
- **Windows: [Inno Setup](https://jrsoftware.org/isinfo.php).** It is one short file, installs without an administrator, and may be used free of charge. [MSIX](https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-behind-the-scenes) installs into a folder named after the full package name, which includes the version, and must be signed. [WiX 7](https://docs.firegiant.com/wix/osmf/) asks for a fee from projects that earn money.

## Check

`packaging/macos/check.sh <disk image>` installs the app in a temporary folder, opens it like Finder does, waits for the window, waits until the app has asked a stand-in agent, quits it the way the Dock does, and checks that a graph was written. It uses empty data folders and stand-in agents, and fails if a real `claude` or `codex` is on Finder's short `PATH`.

When you test by hand, know that `open` passes your terminal's environment to the app, including `PATH`. Finder does not. The script clears it.

Two things only a person can check, because they need the window's close button and the script uses no screen scripting: close the window and see in the Dock that AgentMind still runs, then click it in the Dock and see the window come back.

## Status

On 24 December 2026, on macOS 27.3 (Apple silicon), `build.sh` made the disk image and `check.sh` passed on it: the window showed 1.3 seconds after launch, and Quit ended the app. Nobody has closed and reopened the window of the packaged app yet. The Linux and Windows scripts were read, but have not run on their systems. There is no icon and no real signature.

## Icon

There is no icon yet, so each system shows its default. These files are needed:

| System | File | Sizes in pixels |
|---|---|---|
| macOS 26 and later | an [Icon Composer](https://developer.apple.com/design/human-interface-guidelines/app-icons) file, `.icon`, with separate layers, preferably SVG | 1024 square, corners not rounded |
| Older macOS | `.icns` | 16, 32, 128, 256 and 512, and each at double size (up to 1024) |
| Windows | [`.ico`](https://learn.microsoft.com/en-us/windows/apps/design/iconography/app-icon-construction) with all sizes, transparent background | at least 16, 24, 32, 48 and 256; better also 20, 30, 36, 40, 60, 64, 72, 80 and 96 |
| Linux | [PNG](https://specifications.freedesktop.org/icon-theme/latest/), and SVG if there is one | 48 at least; better also 128, 256 and 512 |

One square drawing of 1024 pixels, or better an SVG in layers, is enough to make them all. Look at the 16 pixel version by itself, because it often needs a simpler drawing.

## Signing a release

Today the Mac app is signed "ad hoc", which means only that it was not changed since it was built. It names no maker. Prices were read on the linked pages on 24 December 2026.

| System | Without it, people see | What is needed | Cost |
|---|---|---|---|
| macOS | A refusal. They must open System Settings, Privacy & Security, and choose [Open Anyway](https://support.apple.com/en-us/102445) | [Apple Developer Program](https://developer.apple.com/programs/whats-included/) | 99 USD a year |
| Windows | A strong SmartScreen warning | [One of the options below](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) | free to about 300 USD a year |
| Linux | Nothing for a downloaded `.deb` | Nothing. An own package repository would need a GPG key, which is free | free |

### macOS

1. Enroll [as a person or as an organization](https://developer.apple.com/support/enrollment/). A person's legal name is shown as the maker. An organization needs a legal entity, a D-U-N-S number and a website.
2. Create a "Developer ID Application" certificate.
3. Choose the final app id in `Info.plist`. Changing it later resets the permissions people gave.
4. In `build.sh`, replace `--sign -` with the name of the certificate and add `--timestamp`. The hardened runtime that Apple asks for is already on.
5. Sign the disk image the same way.
6. Send the disk image to Apple with `xcrun notarytool submit --wait`, then attach the answer with `xcrun stapler staple`. [Only the outermost file](https://developer.apple.com/documentation/xcode/packaging-mac-software-for-distribution) has to be sent. [Apple's rules](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).

### Windows

| Option | Cost | Who can use it |
|---|---|---|
| [SignPath Foundation](https://signpath.org/terms.html) | free | open source projects that already have a release, are built automatically from their repository, and publish a signing policy |
| [Azure Artifact Signing](https://learn.microsoft.com/en-us/azure/artifact-signing/faq) | about 10 USD a month, with a paid Azure account | people in the USA and Canada; organizations there, in the EU and in the UK |
| OV certificate from a certificate company | 150 to 300 USD a year | everywhere; the key must be on a hardware token or in the company's cloud |
| Microsoft Store, as MSIX | free | everywhere, but it needs a second package format |

Except in the Store, new files can still show a warning until enough people have downloaded them. The more expensive EV certificate no longer avoids that. Sign both programs and the installer. Inno Setup does it with its [`SignTool`](https://jrsoftware.org/ishelp/topic_setup_signtool.htm) setting.

SignPath fits this project best once the repository is public and a first release exists.

## Licenses

Nothing found stops AgentMind from being under the MIT License. No dependency is under the GPL alone. This is a technical check, not legal advice.

- **Notices must be shipped.** Nearly every license asks for it. `THIRD-PARTY-LICENSES.html` holds them, and every package includes it, Rust's own notice for its standard library, and the two font licenses.
- **`option-ext` (all systems) is under MPL-2.0.** That is fine beside MIT. Its source must stay available, which the link in the notice file does. Changes to its own files would have to be published.
- **A KDE interface description in `wayland-protocols-plasma` (Linux only) is under LGPL-2.1.** GPUI uses code generated from it for blurred windows. The notice file includes the license text.
- **FreeType, when it is built into the Linux program, asks to be named.** The notice file does that.
- **`self_cell` and `r-efi` offer a choice** of licenses. We use Apache-2.0 or MIT, not the GPL or LGPL.
- **Agent logos are trademarks of their owners.** The notice file says that they did not make or endorse AgentMind.
