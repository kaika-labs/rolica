#!/bin/sh
# Pack a build the way the release does, install it into a home of its own, start it, run the installer once more,
# update it while it runs, and take it off again.
#   tests/install.sh path/to/rolica[.exe]
set -eu
exe="$1"
top="$(cd "$(dirname "$0")/.." && pwd)"
dir="$(mktemp -d)"
trap 'rm -rf "$dir" 2>/dev/null || true' EXIT
mkdir "$dir/pkg" "$dir/home"
cp "$exe" "$dir/pkg/"
cd "$dir/pkg"
"./$(basename "$exe")" --version | sed 's/rolica //' | tr -d '\r' >VERSION
case "$exe" in
    *.exe)
        7z a -tzip rolica-x86_64-pc-windows-msvc.zip rolica.exe >/dev/null
        rm rolica.exe
        sha256sum rolica-* >SHA256SUMS
        python -m http.server 8917 --bind 127.0.0.1 >/dev/null 2>&1 &
        server=$!
        trap 'kill $server; rm -rf "$dir" 2>/dev/null || true' EXIT
        sleep 2
        export ROLICA_FROM=http://127.0.0.1:8917
        again() { powershell -NoProfile -ExecutionPolicy Bypass -File "$top/install.ps1"; }
        again
        rolica="$LOCALAPPDATA/Programs/Rolica/rolica.exe"
        ;;
    *)
        cpu="$(uname -m | sed 's/arm64/aarch64/')"
        sys="$([ "$(uname -s)" = Darwin ] && echo apple-darwin || echo unknown-linux-musl)"
        tar czf "rolica-$cpu-$sys.tar.gz" rolica
        rm rolica
        { command -v shasum >/dev/null && shasum -a 256 rolica-* || sha256sum rolica-*; } >SHA256SUMS
        # Nothing of whoever runs this is used: neither their settings nor their password store.
        unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME DBUS_SESSION_BUS_ADDRESS ROLICA_HOME
        mkdir -m 700 "$dir/run"
        export HOME="$dir/home" XDG_RUNTIME_DIR="$dir/run" DISPLAY= WAYLAND_DISPLAY= ROLICA_PORT=8918
        export ROLICA_FROM="file://$dir/pkg"
        again() { sh "$top/install.sh"; }
        again
        rolica="$HOME/.local/bin/rolica"
        # What the list of applications shows holds none of the marks that Rolica puts around its texts.
        entry="$HOME/.local/share/applications/rolica.desktop"
        if [ "$sys" != apple-darwin ]; then
            grep -q '^Comment=.' "$entry"
            ! LC_ALL=C tr -d '\n' <"$entry" | LC_ALL=C grep -q '[[:cntrl:]]' || { echo "strange signs in $entry"; exit 1; }
        fi
        ;;
esac
"$rolica" status | grep -q "Rolica .* http"
"$rolica" setup status
"$rolica" rules set "always be kind"
again | grep -Eq "is the newest version|la ban moi nhat|là bản mới nhất" || { echo "the second run does not say that it is the newest"; exit 1; }
"$rolica" update | grep -Eq "is the newest version|là bản mới nhất" || { echo "update does not say that it is the newest"; exit 1; }
# While it runs, its program is replaced and it starts again; the data is there, and a copy of it as well.
"$rolica" update --again
"$rolica" status | grep -q "Rolica .* http"
"$rolica" rules show | grep -q "always be kind" || { echo "the update lost the data"; exit 1; }
"$rolica" restore --list | grep -q rolica || "$rolica" restore --list | grep -q Rolica || { echo "the update kept no copy"; exit 1; }
case "$exe" in
    *.exe) ;;
    # On macOS settings and data share a folder, and only the settings belong in the copy.
    *) [ -z "$(find "$HOME" -path '*/backups/*/config/*' \( -name '*.token' -o -name tools -o -name backups -o -name 'rolica.db*' -o -name 'vault*' \))" ] || { echo "too much in the copy"; exit 1; } ;;
esac
"$rolica" uninstall --dry-run
[ -e "$rolica" ] || { echo "a dry run removed the program"; exit 1; }
"$rolica" uninstall --keep-data --yes
[ ! -e "$rolica" ] || { echo "the program is still there"; exit 1; }
again
"$rolica" rules show | grep -q "always be kind" || { echo "the data did not wait"; exit 1; }
"$rolica" uninstall --delete-data --yes
[ ! -e "$rolica" ] || { echo "the program is still there"; exit 1; }
echo "the installer works"
