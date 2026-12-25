#!/bin/sh
# Pack a build the way the release does, install it into a home of its own, and start it.
#   tests/install.sh path/to/rolica[.exe]
set -eu
exe="$1"
top="$(cd "$(dirname "$0")/.." && pwd)"
dir="$(mktemp -d)"
trap 'rm -rf "$dir" 2>/dev/null || true' EXIT
mkdir "$dir/pkg" "$dir/home"
cp "$exe" "$dir/pkg/"
cd "$dir/pkg"
case "$exe" in
    *.exe)
        7z a -tzip rolica-x86_64-pc-windows-msvc.zip rolica.exe >/dev/null
        rm rolica.exe
        sha256sum rolica-* >SHA256SUMS
        python -m http.server 8917 --bind 127.0.0.1 >/dev/null 2>&1 &
        server=$!
        trap 'kill $server; rm -rf "$dir" 2>/dev/null || true' EXIT
        sleep 2
        ROLICA_FROM=http://127.0.0.1:8917 powershell -NoProfile -ExecutionPolicy Bypass -File "$top/install.ps1"
        rolica="$LOCALAPPDATA/Programs/Rolica/rolica.exe"
        ;;
    *)
        cpu="$(uname -m | sed 's/arm64/aarch64/')"
        sys="$([ "$(uname -s)" = Darwin ] && echo apple-darwin || echo unknown-linux-musl)"
        tar czf "rolica-$cpu-$sys.tar.gz" rolica
        rm rolica
        { command -v shasum >/dev/null && shasum -a 256 rolica-* || sha256sum rolica-*; } >SHA256SUMS
        export HOME="$dir/home" DISPLAY= WAYLAND_DISPLAY=
        ROLICA_FROM="file://$dir/pkg" sh "$top/install.sh"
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
"$rolica" stop
echo "the installer works"
