#!/bin/sh
# Makes the Windows installer and the package for updates on a Mac, without Microsoft's build tools. Needs NSIS (makensis).
# The window library compiles its shaders with Microsoft's fxc.exe. A patched copy lets Windows do that when the app starts.
# Usage: on-mac.sh <folder of llvm-mingw, from github.com/mstorsjo/llvm-mingw>
set -eu
mingw=$(cd "$1/bin" && pwd)
cd "$(dirname "$0")/../.."
target=${CARGO_TARGET_DIR:-$PWD/target}
out=$target/windows
triple=x86_64-pc-windows-gnullvm
app=$out/AgentMind
renderer=gpui_renderer_d3d11-0.3.0

sh packaging/licenses.sh
cargo fetch --locked --target "$triple"
rm -rf "$out"
mkdir -p "$out/bin" "$app"
cp -R "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/"$renderer" "$out/"
chmod -R u+w "$out/$renderer"
patch -s -p1 -d "$out/$renderer" < packaging/windows/shaders-at-start.patch

# Only this one tool on the PATH: the folder's clang would hide the one of the Mac.
printf '#!/bin/sh\nexec "%s/x86_64-w64-mingw32-windres" "$@"\n' "$mingw" > "$out/bin/x86_64-w64-mingw32-windres"
chmod +x "$out/bin/x86_64-w64-mingw32-windres"
export PATH="$out/bin:$PATH"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER="$mingw/x86_64-w64-mingw32-clang"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS="-C target-feature=+crt-static --remap-path-prefix=$HOME=~" # Without the name of who builds it.
export CC_x86_64_pc_windows_gnullvm="$mingw/x86_64-w64-mingw32-clang"
export CXX_x86_64_pc_windows_gnullvm="$mingw/x86_64-w64-mingw32-clang++"
export AR_x86_64_pc_windows_gnullvm="$mingw/llvm-ar"
export CFLAGS_x86_64_pc_windows_gnullvm="-ffile-prefix-map=$HOME=~" # The same for code in C, whose checks name their file.
# The patch changes one entry of Cargo.lock, which goes back afterwards.
cp Cargo.lock "$out/Cargo.lock"
trap 'cp "$out/Cargo.lock" Cargo.lock' EXIT
cargo build --release --target "$triple" -p agentmind-desktop -p agentmind-cli \
    --config "patch.crates-io.gpui_renderer_d3d11.path=\"$out/$renderer\""

cp "$target/$triple/release/agentmind-desktop.exe" "$target/$triple/release/agentmind.exe" "$app/"
mkdir "$app/claude-mod"
cp -R crates/messaging/claude-mod/.claude-plugin crates/messaging/claude-mod/hooks crates/messaging/claude-mod/skills "$app/claude-mod/"
cp LICENSE "$target/THIRD-PARTY-LICENSES.html" crates/desktop/fonts/*-OFL.txt "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$app/"
version=$(cargo pkgid -p agentmind-desktop)
version=${version##*[#@]}
(cd "$out" && COPYFILE_DISABLE=1 tar -czf "AgentMind-$version-windows-x86_64.tar.gz" --uid 0 --gid 0 --numeric-owner AgentMind)
installer=$out/AgentMind-$version-x64-setup.exe
# Without a UTF-8 locale makensis crashes.
LC_ALL=en_US.UTF-8 makensis -V2 -WX "-DVERSION=$version" "-DAPP=$app" "-DOUT=$installer" packaging/windows/agentmind.nsi
echo "$installer"
