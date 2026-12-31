#!/bin/sh
# Writes THIRD-PARTY-LICENSES.html into <target folder>, for the packages. Needs cargo-about: cargo install cargo-about --locked --features cli
set -eu
cd "$(dirname "$0")/.."
page=${CARGO_TARGET_DIR:-target}/THIRD-PARTY-LICENSES.html
mkdir -p "$(dirname "$page")"
list=$(mktemp)
trap 'rm -f "$list"' EXIT

cargo fetch --locked --quiet
# --offline: reads the crates on this computer and asks no outside service.
cargo about generate --locked --offline --workspace --fail -c packaging/about.toml -o "$page" packaging/about.hbs

# cargo-about misses the licenses of things inside a crate, and those of our fonts and icons.
ls crates/desktop/fonts/*-OFL.txt crates/desktop/icons/agents/LICENSE crates/desktop/icons/apps/LICENSE > "$list"
for target in $(sed -n '/^targets/,/^]/s/^ *"\(.*\)",$/\1/p' packaging/about.toml); do
    cargo tree --locked --offline --workspace --target "$target" -e normal --prefix none -f '{p}'
done | awk 'NF { sub(/^v/, "", $2); print $1 "-" $2 }' | sort -u | while read -r crate; do
    for folder in "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/"$crate"; do
        [ ! -d "$folder" ] || find "$folder" -maxdepth 4 -type f \( -iname 'NOTICE*' -o -iname '*THIRD*PARTY*' \
            -o -name LICENSE-LUCIDE -o -name LICENSE-other-bits -o -name LICENSE-BoringSSL -o -name LICENSE-WHATWG \
            -o -name FTL.TXT -o -name COPYING.LIB \) ! -name '*.rs'
    done
done >> "$list"

{
    echo '<h2>Fonts, icons, and other work inside these projects</h2>'
    while read -r file; do
        name=${file#*/registry/src/*/}
        printf '<h3>%s</h3>\n<pre class="license-text">' "${name#crates/desktop/}"
        sed 's/&/\&amp;/g; s/</\&lt;/g' "$file"
        echo '</pre>'
    done < "$list"
    echo '</main></body></html>'
} >> "$page"

for needed in Geist Paper-Mono LobeHub konpa Lucide FreeType; do
    grep -q "$needed" "$page" || { echo "licenses.sh: $needed is missing from $page" >&2; exit 1; }
done
