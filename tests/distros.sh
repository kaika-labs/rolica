#!/bin/sh
# Whole missions with scripted agents on many Linux distributions, in containers.
#   tests/distros.sh TARGET [IMAGE...]
# Build first: cargo zigbuild --target TARGET --bin rolica --test everywhere
set -u
target="$1"
shift
top="$(cd "$(dirname "$0")/.." && pwd)"
built="${CARGO_TARGET_DIR:-$top/target}/$target/debug"
test="$(find "$built" -name 'everywhere-*' -type f -perm -u+x | head -1)"
[ -n "$test" ] || { echo "build it first" >&2; exit 2; }
[ $# -gt 0 ] || set -- \
    alpine:3.20 alpine:latest \
    debian:12 debian:13 ubuntu:20.04 ubuntu:22.04 ubuntu:24.04 \
    fedora:latest rockylinux:8 rockylinux:9 almalinux:10 amazonlinux:2023 \
    opensuse/leap:15.6 opensuse/tumbleweed archlinux:latest \
    ghcr.io/void-linux/void-glibc-full:latest linuxmintd/mint22-amd64
# Rolica's own way to install Git, then the tests as somebody without rights.
inside='
    set -e
    command -v git >/dev/null || {
        if command -v apt-get >/dev/null; then apt-get update -qq; fi
        if command -v pacman >/dev/null; then pacman -Sy >/dev/null; fi
        if command -v xbps-install >/dev/null; then xbps-install -Syu xbps >/dev/null || true; fi
        export ROLICA_HOME=/tmp/setup
        "$ROLICA" setup install git && "$ROLICA" stop
    } >/tmp/git.log 2>&1 || { cat /tmp/git.log; exit 1; }
    git --version
    chmod -R a+rwX "$WORK" "$WORK/../e2e"
    if command -v setpriv >/dev/null && setpriv --reuid 1234 --regid 1234 --clear-groups true 2>/dev/null; then
        HOME=/tmp exec setpriv --reuid 1234 --regid 1234 --clear-groups "$TEST" --skip a_silent_wait
    fi
    exec "$TEST" --skip a_silent_wait
'
mkdir -p "$built/../e2e"
bad=""
for image in "$@"; do
    echo "== $image"
    # Images move and vanish; that says nothing about Rolica.
    docker pull -q "$image" >/dev/null || { echo "::warning::$image is not to be had"; continue; }
    log="$(docker run --rm --init -v "$top:$top" -v "$built/..:$built/.." -w "$top" -e ROLICA="$built/rolica" -e TEST="$test" -e WORK="$built" \
        "$image" sh -c "$inside" 2>&1)" && echo "$log" | grep -E "^git version|^test result" || {
        bad="$bad $image"
        echo "$log" | grep -E "panicked|^test .*FAILED" -A3 | cut -c1-600
        echo "$log" | tail -12 | cut -c1-2000
    }
done
[ -z "$bad" ] || { echo "failed on:$bad" >&2; exit 1; }
