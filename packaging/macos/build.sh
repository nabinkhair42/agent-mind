#!/bin/sh
# Makes AgentMind.app, a disk image and the package for updates in <target folder>/macos. Signs ad hoc, for this computer only.
set -eu
cd "$(dirname "$0")/../.."
target=${CARGO_TARGET_DIR:-target}
out=$target/macos
app=$out/dmg/AgentMind.app

sh packaging/licenses.sh
# Without the name of the person who builds it.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"
cargo build --release --locked -p agentmind-desktop -p agentmind-cli
version=$(cargo pkgid -p agentmind-desktop)
version=${version##*[#@]}

rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/claude-mod"
cp "$target/release/agentmind-desktop" "$target/release/agentmind" "$app/Contents/MacOS/"
cp -R crates/messaging/claude-mod/.claude-plugin crates/messaging/claude-mod/hooks crates/messaging/claude-mod/skills "$app/Contents/Resources/claude-mod/"
cp packaging/icon/agentmind.icns LICENSE "$target/THIRD-PARTY-LICENSES.html" crates/desktop/fonts/*-OFL.txt \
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

# What a running AgentMind downloads. Without COPYFILE_DISABLE, a Mac adds files of its own beside each one.
COPYFILE_DISABLE=1 tar -czf "$out/AgentMind-$version-macos-$(uname -m | sed s/arm64/aarch64/).tar.gz" --uid 0 --gid 0 --numeric-owner -C "$out/dmg" AgentMind.app

ln -s /Applications "$out/dmg/Applications"
dmg=$out/AgentMind-$version-$(uname -m).dmg
# The icon of the opened image: a file with this name, and the mark "has its own icon" on the volume, which only a
# writable image can take.
hdiutil create -quiet -volname AgentMind -srcfolder "$out/dmg" -format UDRW "$out/writable.dmg"
mkdir "$out/volume"
hdiutil attach -quiet -nobrowse -mountpoint "$out/volume" "$out/writable.dmg"
cp packaging/icon/agentmind.icns "$out/volume/.VolumeIcon.icns"
# The opened image: the places of the two icons, and the picture behind them. packaging/README.md says how they are made.
cp packaging/macos/image/DS_Store "$out/volume/.DS_Store"
cp packaging/macos/image/background.tiff "$out/volume/.background.tiff"
xattr -wx com.apple.FinderInfo 0000000000000000040000000000000000000000000000000000000000000000 "$out/volume"
hdiutil detach -quiet "$out/volume"
hdiutil convert -quiet "$out/writable.dmg" -format UDZO -o "$dmg"
rm "$out/writable.dmg"
rmdir "$out/volume"
hdiutil verify -quiet "$dmg"
# The icon of the image file itself. It is kept beside the file's contents, so a download loses it.
osascript -l JavaScript - "$PWD/packaging/icon/agentmind.icns" "$dmg" <<'JS'
ObjC.import("AppKit");
function run([icon, file]) {
  const path = $(file).stringByStandardizingPath;
  if (!$.NSWorkspace.sharedWorkspace.setIconForFileOptions($.NSImage.alloc.initWithContentsOfFile(icon), path, 0)) throw new Error("the image file got no icon");
}
JS
echo "$dmg"
