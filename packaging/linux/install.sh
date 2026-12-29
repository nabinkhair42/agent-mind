#!/bin/sh
# Puts AgentMind into ~/.local, without root. Another folder: ./install.sh <folder>. To remove it: ./install.sh --remove [<folder>]
set -eu
remove=
[ "${1:-}" != --remove ] || { remove=1; shift; }
mkdir -p "${1:-$HOME/.local}"
to=$(cd "${1:-$HOME/.local}" && pwd)
apps=${XDG_DATA_HOME:-$HOME/.local/share}/applications
cd "$(dirname "$0")"

if [ -n "$remove" ]; then
    rm -rf "$to/share/agentmind" "$to/share/doc/agentmind"
    rm -f "$to/bin/agentmind" "$to/bin/agentmind-desktop" "$apps/agentmind.desktop" "$to"/share/icons/hicolor/*/apps/agentmind.*
    echo "AgentMind is removed. Your data in ~/.agentmind stays."
    exit
fi

mkdir -p "$to/bin" "$to/share" "$apps"
# A program that runs cannot be written over, but it can be replaced.
for program in agentmind agentmind-desktop; do
    cp "bin/$program" "$to/bin/$program.new"
    mv -f "$to/bin/$program.new" "$to/bin/$program"
done
rm -rf "$to/share/agentmind"
cp -R share/agentmind share/doc share/icons "$to/share/"
# With the full path, because a desktop often does not look into ~/.local/bin.
sed "s|^Exec=.*|Exec=\"$to/bin/agentmind-desktop\"|; s|^Icon=.*|Icon=$to/share/icons/hicolor/512x512/apps/agentmind.png|" \
    share/applications/agentmind.desktop > "$apps/agentmind.desktop"

missing=$(ldd "$to/bin/agentmind-desktop" 2> /dev/null | sed -n 's/^[[:space:]]*\([^ ]*\) => not found.*/\1/p')
# Loaded while running, so ldd cannot see it.
if known=$(PATH=$PATH:/sbin:/usr/sbin ldconfig -p 2> /dev/null) && ! echo "$known" | grep -q 'libvulkan\.so\.1'; then
    missing="${missing:+$missing
}libvulkan.so.1"
fi
[ -z "$missing" ] || printf 'Your system lacks these libraries, which AgentMind needs:\n%s\n' "$missing" >&2
echo "AgentMind is in $to. Open it from your apps, or run $to/bin/agentmind-desktop"
