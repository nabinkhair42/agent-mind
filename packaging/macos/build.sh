#!/bin/sh
# Makes AgentMind.app and a disk image in <target folder>/macos. Signs ad hoc, for this computer only.
set -eu
cd "$(dirname "$0")/../.."
target=${CARGO_TARGET_DIR:-target}
out=$target/macos
app=$out/dmg/AgentMind.app

cargo build --release --locked -p agentmind-desktop -p agentmind-cli
version=$(cargo pkgid -p agentmind-desktop)
version=${version##*[#@]}

rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/claude-mod"
cp "$target/release/agentmind-desktop" "$target/release/agentmind" "$app/Contents/MacOS/"
cp -R crates/messaging/claude-mod/.claude-plugin crates/messaging/claude-mod/hooks "$app/Contents/Resources/claude-mod/"
cp packaging/icon/agentmind.icns LICENSE packaging/THIRD-PARTY-LICENSES.html crates/desktop/fonts/*-OFL.txt \
    "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$app/Contents/Resources/"

plist=$app/Contents/Info.plist
cp packaging/macos/Info.plist "$plist"
minimum=$(otool -l "$app/Contents/MacOS/agentmind-desktop" | awk '$1 == "minos" { print $2; exit }')
plutil -replace CFBundleShortVersionString -string "$version" "$plist"
plutil -replace CFBundleVersion -string "$version" "$plist"
plutil -replace LSMinimumSystemVersion -string "$minimum" "$plist"

# Inside first, then the app around it. Notarization needs the hardened runtime, so use it from the start.
# packaging/README.md says what changes for a release.
codesign --force --sign - --options runtime --identifier local.agentmind.command "$app/Contents/MacOS/agentmind"
codesign --force --sign - --options runtime "$app"
codesign --verify --strict --deep "$app"

ln -s /Applications "$out/dmg/Applications"
dmg=$out/AgentMind-$version-$(uname -m).dmg
hdiutil create -quiet -volname AgentMind -srcfolder "$out/dmg" -format UDZO "$dmg"
hdiutil verify -quiet "$dmg"
echo "$dmg"
