#!/bin/sh
# Cài Rolica trên Linux và macOS: tải đúng bản cho máy này, đối chiếu mã kiểm tra,
# đưa vào máy, rồi mở phần cài đặt.
#   curl -fsSL https://raw.githubusercontent.com/kaika-labs/rolica/main/install.sh | sh
set -eu
from="${ROLICA_FROM:-https://github.com/kaika-labs/rolica/releases/latest/download}"
stop() { echo "$1" >&2; exit 1; }

case "$(uname -s)" in
    Linux) sys=unknown-linux-gnu ;;
    Darwin) sys=apple-darwin ;;
    *) stop "Tập lệnh này dành cho Linux và macOS. Trên Windows hãy dùng install.ps1." ;;
esac
case "$(uname -m)" in
    x86_64 | amd64) cpu=x86_64 ;;
    arm64 | aarch64) cpu=aarch64 ;;
    *) stop "Chưa có bản Rolica cho bộ xử lý $(uname -m)." ;;
esac
file="rolica-$cpu-$sys.tar.gz"

dir="$(mktemp -d)"
trap 'rm -rf "$dir"' EXIT
get() { curl -fL --proto '=https,file' --progress-bar -o "$dir/$1" "$from/$1" || stop "Không tải được $from/$1"; }
echo "Đang tải Rolica cho $(uname -s) $cpu"
get "$file"
get SHA256SUMS
want="$(awk -v f="$file" '$2 == f || $2 == "*" f { print $1 }' "$dir/SHA256SUMS")"
if command -v sha256sum >/dev/null; then have="$(sha256sum "$dir/$file")"; else have="$(shasum -a 256 "$dir/$file")"; fi
[ -n "$want" ] && [ "$want" = "${have%% *}" ] || stop "Tệp tải về không khớp mã kiểm tra, nên không cài."
tar xzf "$dir/$file" -C "$dir" rolica

"$dir/rolica" install
# The rest happens in the window: which assistants to use, signing in.
"$HOME/.local/bin/rolica" up || echo "Gõ $HOME/.local/bin/rolica setup để cài tiếp ngay tại đây."
