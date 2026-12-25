#!/bin/sh
# Installs Rolica on Linux and macOS: fetches the build for this computer, compares it with
# its checksum, puts it in place and opens the setup. No administrator rights needed.
#   curl -fsSL https://raw.githubusercontent.com/kaika-labs/rolica/main/install.sh | sh
#   wget -qO- https://raw.githubusercontent.com/kaika-labs/rolica/main/install.sh | sh
set -eu
from="${ROLICA_FROM:-https://github.com/kaika-labs/rolica/releases/latest/download}"
# Vietnamese unless this computer clearly speaks something else.
lang="${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}"
case "$lang" in
    vi* | "" | C | C.* | POSIX) say() { echo "$1"; } ;;
    *) say() { echo "$2"; } ;;
esac
stop() { say "$1" "$2" >&2; exit 1; }

case "$(uname -s)" in
    # One build without needs of its own runs on every distribution, old or new, glibc or musl.
    Linux) sys=unknown-linux-musl ;;
    Darwin) sys=apple-darwin ;;
    *) stop "Tập lệnh này dành cho Linux và macOS. Trên Windows hãy dùng install.ps1." \
            "This script is for Linux and macOS. On Windows please use install.ps1." ;;
esac
case "$(uname -m)" in
    x86_64 | amd64) cpu=x86_64 ;;
    arm64 | aarch64) cpu=aarch64 ;;
    *) stop "Chưa có bản Rolica cho bộ xử lý $(uname -m); cần máy 64-bit." \
            "There is no Rolica for the processor $(uname -m) yet; it needs a 64-bit computer." ;;
esac
# A terminal under Rosetta says Intel on a Mac that is not.
if [ "$sys" = apple-darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then cpu=aarch64; fi
file="rolica-$cpu-$sys.tar.gz"

dir="$(mktemp -d)"
trap 'rm -rf "$dir"' EXIT
has() { command -v "$1" >/dev/null 2>&1; }
get() {
    case "$from" in
        file://*) cp "${from#file://}/$1" "$dir/$1" ;;
        https://*)
            if has curl; then curl -fL --proto '=https' --progress-bar -o "$dir/$1" "$from/$1"
            elif has wget; then wget -q -O "$dir/$1" "$from/$1"
            else stop "Cần có curl hoặc wget để tải Rolica." "Rolica needs curl or wget to be fetched."; fi ;;
        *) false ;;
    esac || stop "Không tải được $from/$1" "Could not fetch $from/$1"
}
say "Đang tải Rolica cho $(uname -s) $cpu" "Fetching Rolica for $(uname -s) $cpu"
get "$file"
get SHA256SUMS
want="$(awk -v f="$file" '$2 == f || $2 == "*" f { print $1 }' "$dir/SHA256SUMS")"
if has sha256sum; then have="$(sha256sum "$dir/$file")"; else have="$(shasum -a 256 "$dir/$file")"; fi
if [ -z "$want" ] || [ "$want" != "${have%% *}" ]; then
    stop "Tệp tải về không khớp mã kiểm tra, nên không cài." "The file does not match its checksum, so it was not installed."
fi
gzip -dc "$dir/$file" | (cd "$dir" && tar xf - rolica)

"$dir/rolica" install
# The rest happens in the window: which assistants to use, signing in.
"$HOME/.local/bin/rolica" up || say "Gõ $HOME/.local/bin/rolica setup để cài tiếp ngay tại đây." \
    "Type $HOME/.local/bin/rolica setup to go on right here."
