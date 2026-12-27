#!/bin/sh
# Installs Rolica on Linux and macOS: fetches the build for this computer, compares it with
# its checksum, puts it in place and opens the setup. No administrator rights needed.
#   curl -fsSL https://raw.githubusercontent.com/kaika-labs/rolica/main/install.sh | sh
#   wget -qO- https://raw.githubusercontent.com/kaika-labs/rolica/main/install.sh | sh
# Running it again brings the newest version, and says so if that is here already. To install the same one afresh:
#   curl -fsSL https://raw.githubusercontent.com/kaika-labs/rolica/main/install.sh | sh -s -- --again
set -eu
again=
for a in "$@"; do
    case "$a" in --again) again=1 ;; *) echo "install.sh [--again]" >&2; exit 2 ;; esac
done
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
# One file into $dir. Quiet, because not finding it may be all right.
try() {
    case "$from" in
        file://*) cp "${from#file://}/$1" "$dir/$1" 2>/dev/null ;;
        https://*)
            if has curl; then curl -fSL --proto '=https' ${bar:--s} -o "$dir/$1" "$from/$1"
            elif has wget; then wget -q -O "$dir/$1" "$from/$1"
            else stop "Cần có curl hoặc wget để tải Rolica." "Rolica needs curl or wget to be fetched."; fi ;;
        *) false ;;
    esac && return
    # While only members may see the project, GitHub's own program gets there, if it is here and signed in.
    case "$from" in */kaika-labs/rolica/releases/latest/download) ;; *) return 1 ;; esac
    has gh && gh auth status >/dev/null 2>&1 &&
        gh release download --repo kaika-labs/rolica --pattern "$1" --dir "$dir" --clobber 2>/dev/null
}
bar=
get() {
    try "$1" || stop "Không tải được $from/$1. Nếu dự án chỉ mở cho thành viên: cài chương trình gh của GitHub, đăng nhập bằng gh auth login rồi thử lại." \
        "Could not fetch $from/$1. If only members may see the project: install GitHub's program gh, sign in with gh auth login and try again."
}
prog="$HOME/.local/bin/rolica"
if [ -z "$again" ] && [ -x "$prog" ] && try VERSION 2>/dev/null; then
    new="$(tr -d '[:space:]' <"$dir/VERSION")"
    if [ -n "$new" ] && [ "$("$prog" --version 2>/dev/null || true)" = "rolica $new" ]; then
        say "Rolica $new đã là bản mới nhất." "Rolica $new is the newest version."
        # One that does not start is installed afresh below.
        if "$prog" up; then exit 0; fi
    fi
fi
[ -t 2 ] && bar=--progress-bar
say "Đang tải Rolica cho $(uname -s) $cpu" "Fetching Rolica for $(uname -s) $cpu"
get "$file"
get SHA256SUMS
want="$(awk -v f="$file" '$2 == f || $2 == "*" f { print $1 }' "$dir/SHA256SUMS")"
if has sha256sum; then have="$(sha256sum "$dir/$file")"; else have="$(shasum -a 256 "$dir/$file")"; fi
if [ -z "$want" ] || [ "$want" != "${have%% *}" ]; then
    stop "Tệp tải về không khớp mã kiểm tra, nên không cài." "The file does not match its checksum, so it was not installed."
fi
# The new program does the rest: it keeps a copy of the old one with its data, and goes back to it if anything fails.
gzip -dc "$dir/$file" | (cd "$dir" && tar xf - rolica)

"$dir/rolica" install
# The rest happens in the window: which assistants to use, signing in.
"$prog" up || say "Gõ $prog setup để cài tiếp ngay tại đây." \
    "Type $prog setup to go on right here."
