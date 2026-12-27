#!/bin/bash
# Update, going back, reinstalling and uninstalling, each scene in a home of its own on Linux.
#   tests/upgrade.sh path/to/rolica [path/to/rolica-1.0.1] [scene...]
# Without the program of 1.0.1, this build plays its part under that number.
set -u
exe="$(realpath "$1")"; shift
old=
if [ -f "${1:-}" ]; then old="$(realpath "$1")"; shift; fi
top="$(cd "$(dirname "$0")/.." && pwd)"
root="$(mktemp -d "${TMPDIR:-/tmp}/rolica-up.XXXXXX")"
root="$(realpath "$root")"
# Only what was started from here: these programs lie in the folder made above.
sweep() {
    for p in /proc/[0-9]*; do
        case "$(readlink "$p/exe" 2>/dev/null)" in "$root"/*) kill -9 "${p#/proc/}" 2>/dev/null ;; esac
    done
}
trap 'sweep; chmod -R u+rwx "$root" 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept: $root" || rm -rf "$root"' EXIT

# ---- the versions -----------------------------------------------------------------
now="$("$exe" --version | sed 's/rolica //')"
next=1.9.0
mkdir -p "$root/bin" "$root/pkg"
strip -o "$root/bin/now" "$exe" 2>/dev/null || cp "$exe" "$root/bin/now"
# The same program under another number of the same length.
as() { NOW="$now" TO="$1" perl -0777 -pe 's/\Q$ENV{NOW}\E/$ENV{TO}/g' "$root/bin/now" >"$2"; chmod +x "$2"; "$2" --version | grep -qx "rolica $1" || { echo "cannot make a version $1"; exit 1; }; }
as "$next" "$root/bin/next"
if [ -n "$old" ]; then cp "$old" "$root/bin/old"; else as 1.0.1 "$root/bin/old"; fi
chmod +x "$root/bin/old"
arch="rolica-$(uname -m)-unknown-linux-musl.tar.gz"
# pack NAME VERSION PROGRAM
pack() {
    mkdir -p "$root/pkg/$1/in"; cp "$3" "$root/pkg/$1/in/rolica"
    tar czf "$root/pkg/$1/$arch" -C "$root/pkg/$1/in" rolica
    (cd "$root/pkg/$1" && rm -r in && sha256sum "$arch" >SHA256SUMS && echo "$2" >VERSION)
}
# A program that knows its place, does $2 first when it is to serve, and is the next version otherwise.
wrap() {
    printf '#!/bin/sh\nexport ROLICA_EXE="$0"\nif [ "$1" = serve ]; then\n%s\nfi\nexec "%s" "$@"\n' "$2" "$root/bin/next" >"$root/bin/$1"
    chmod +x "$root/bin/$1"
}
d='$HOME/.local/share/rolica'
wrap dead 'echo "Error: this build is broken" >&2; exit 1'
wrap migrate "echo RENEWED >>$d/vault.json; echo 'x = [' >>\$HOME/.config/rolica/config.toml; head -c 3000 /dev/urandom >$d/rolica.db; rm -f $d/rolica.db-wal; echo 'Error: bring older records up to date' >&2; exit 1"
wrap filler "cat /dev/zero >$d/filler 2>/dev/null; echo 'Error: No space left on device' >&2; exit 1"
wrap falls "( sleep 1; kill -9 \$\$ ) & "
pack now "$now" "$root/bin/now" & pack next "$next" "$root/bin/next" & pack old 1.0.1 "$root/bin/old" &
pack dead "$next" "$root/bin/dead" & pack migrate "$next" "$root/bin/migrate" & pack falls "$next" "$root/bin/falls" &
wait
cp -r "$root/pkg/next" "$root/pkg/torn"
printf 'x' | dd of="$root/pkg/torn/$arch" bs=1 seek=5000 conv=notrunc 2>/dev/null
mkdir "$root/pkg/none"

# ---- a home -----------------------------------------------------------------------
die() { echo "FAILED: $*"; exit 1; }
# In a subshell for each scene: a computer of its own.
enter() {
    export HOME="$root/$1/home" XDG_RUNTIME_DIR="$root/$1/run" SHELL=/bin/sh PATH="$root/$1/first:/usr/bin:/bin" LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8
    unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS XDG_CONFIG_HOME XDG_DATA_HOME ZDOTDIR ROLICA_HOME ROLICA_EXE ROLICA_DIE_AT CODEX_HOME
    export ROLICA_FROM="file://$root/pkg/next" NO_PROXY=127.0.0.1
    r="$HOME/.local/bin/rolica" data="$HOME/.local/share/rolica" conf="$HOME/.config/rolica"
    # As on macOS, where settings and data are in one folder.
    if [ "$1" = onefolder ]; then mkdir -p "$data" "$HOME/.config"; ln -sfn "$data" "$conf"; fi
    if [ "$1" = portable ]; then export ROLICA_HOME="$HOME/box"; data="$ROLICA_HOME/data" conf="$ROLICA_HOME/config"; fi
    mkdir -p "$HOME" "$XDG_RUNTIME_DIR" "$root/$1/first"; chmod 700 "$XDG_RUNTIME_DIR"
    printf '#!/bin/sh\nexit 1\n' >"$root/$1/first/gh"; 
    # No browser opens while this runs.
    for b in xdg-open gio google-chrome chromium firefox; do printf '#!/bin/sh\nexit 0\n' >"$root/$1/first/$b"; done
    chmod +x "$root/$1/first/"*
}
settings() {
    mkdir -p "$conf" "$HOME/out-fake"
    { printf 'port = 0\nmin_free_mb = 1\nlanguage = "en"\nnotify = false\nkey_in_file = true\nlearn_roles = false\nofficial_only = false\nleader_harnesses = ["fake"]\n'
      for h in claude opencode copilot agy; do printf '[harness.%s]\nenabled = false\n' $h; done
      printf '[harness.codex]\ncommand = "%s"\nlogin_args = ["__fake-agent", "login"]\nlogin_check = ["__fake-agent", "status"]\n' "$root/bin/old"
      printf '[harness.fake]\ncommand = "%s"\nargs = ["__fake-agent", "%s/script.json"]\nmax_access = "write"\nstate_dirs = ["%s"]\n' "$root/bin/old" "$HOME/out-fake" "$HOME/out-fake"
    } >"$conf/config.toml"
    # The first time it is slow, as real work is.
    echo '[{"match":"slowly","times":1,"steps":[{"sleep":60000}]},{"match":"slowly","steps":[{"say":"AWAKE AGAIN"}]},{"match":"","steps":[{"say":"Hello user."}]}]' >"$HOME/out-fake/script.json"
}
# 1.0.1, or another, with things in it: a project, a talk, a rule, a login.
lived() {
    enter "$1"; settings
    "$root/bin/${2:-old}" install >/dev/null || die "1.0.1 does not install"
    git init -q -b main "$HOME/work" && git -C "$HOME/work" -c user.name=T -c user.email=t@example.com commit -q --allow-empty -m one
    "$r" login codex >/dev/null 2>&1 || die "no login"
    "$r" up --no-open >/dev/null || die "1.0.1 does not start"
    "$r" project add "$HOME/work" >/dev/null || die "no project"
    "$r" rules set "always be kind" >/dev/null || die "no rules"
    "$r" chat send "remember the blue door" --project work >/dev/null || die "no talk"
    for _ in $(seq 100); do "$r" chat read --project work 2>/dev/null | grep -q "Hello user" && break; sleep .1; done
    "$r" chat read --project work | grep -q "Hello user" || die "the leader does not answer: $("$r" chat read --project work)"
    facts >"$root/$1/facts"
    grep -q "blue door" "$root/$1/facts" && grep -q kind "$root/$1/facts" || die "nothing to compare: $(cat "$root/$1/facts")"
}
facts() { "$r" project list; "$r" chat read --project work; "$r" rules show; "$r" settings show | grep -a 'max_agents'; grep -o '"id": "[0-9a-f]*"\|"login[^"]*"' "$data/vault.json"; }
health() { curl -s -m 5 "$(grep -o 'http://[^"]*' "$data/daemon.json")/api/health"; }
# running VERSION: this one answers, and is the program that is installed.
running() {
    health | grep -q "\"$1\"" || die "not running as $1: $(health) $(tail -5 "$data/rolica.log")"
    [ "$("$r" --version)" = "rolica $1" ] || die "installed is $("$r" --version)"
}
same() { facts >"$HOME/../facts2"; diff "$HOME/../facts" "$HOME/../facts2" || die "the data is not what it was"; }
clean() { [ ! -e "$data/change.json" ] || die "a journal is left"; [ -z "$(find "$data" "$conf" -name '*.part' -o -name '*.tmp*' -o -name '*.back' -o -name '*.moved')" ] || die "half things are left"; }

# ---- the scenes --------------------------------------------------------------------
# With the terminal's command of the version that has it, from 1.0.1 by the install script.
scene_real() {
    lived real; ROLICA_FROM="file://$root/pkg/now" sh "$top/install.sh" >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    running "$now"; same; clean
    b="$(ls "$data/backups")"; [ "$(echo "$b" | wc -l)" = 1 ] || die "backups: $b"
    [ "$("$data/backups/$b/rolica" --version)" = "rolica 1.0.1" ] && [ -s "$data/backups/$b/rolica.db" ] && [ -s "$data/backups/$b/config/config.toml" ] || die "the backup is not whole"
    [ -z "$(find "$data/backups" -name 'vault*' -o -name tools -o -name '*.token')" ] || die "too much in the backup"
    [ -e "$conf/vault.key" ] && [ ! -e "$data/vault.key" ] || die "the key lies wrong"
    # The same script again: nothing is fetched.
    ROLICA_FROM="file://$root/pkg/now" sh "$top/install.sh" >"$HOME/out" 2>&1; grep -q "is the newest version" "$HOME/out" || die "$(cat "$HOME/out")"
    ROLICA_FROM="file://$root/pkg/now" "$r" update | grep -q "is the newest version" || die "does not say that it is the newest"
    ls "$data/backups" | grep -qx "$b" || die "something was done though it was the newest"
    ROLICA_FROM="file://$root/pkg/now" "$r" update --again >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    running "$now"; same
    "$r" update >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    running "$next"; same; clean
    [ "$(ls "$data/backups" | wc -l)" = 2 ] || die "$(ls "$data/backups") backups"
    # Back by hand, with the program and without.
    "$r" rules set "something else" >/dev/null; "$r" stop >/dev/null
    first="$(ls "$data/backups" | sort -n | head -1)"
    "$r" restore --list | grep -q "$first" || die "not in the list"
    "$r" restore "$first" >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    [ "$(ls "$data/backups" | wc -l)" = 2 ] || die "more than two backups"
    "$r" up --no-open >/dev/null; running "$next"; same
    "$r" stop >/dev/null; "$r" restore "$first" --program >/dev/null || die "restore --program"
    "$r" up --no-open >/dev/null; running "$now"; same
}
# refused PACKAGE WORDS: it ends with an error that says why, and 1.0.1 runs as before.
refused() {
    ROLICA_FROM="file://$root/pkg/$1" sh "$top/install.sh" >"$HOME/out" 2>&1 && die "it says that all is well: $(cat "$HOME/out")"
    grep -q "$2" "$HOME/out" || die "does not say why: $(cat "$HOME/out")"
    running 1.0.1; clean
}
scene_torn() {
    lived torn; pid="$(cat "$data/daemon.json")"; refused torn "does not match its checksum"; same
    [ "$pid" = "$(cat "$data/daemon.json")" ] || die "1.0.1 was disturbed"
    # The same through the program's own command.
    ROLICA_FROM="file://$root/pkg/now" sh "$top/install.sh" >/dev/null 2>&1
    ROLICA_FROM="file://$root/pkg/torn" "$r" update >"$HOME/out" 2>&1 && die "torn was taken"
    grep -q "checksum" "$HOME/out" || die "$(cat "$HOME/out")"; running "$now"; same; [ ! -e "$data/new" ] || die "left behind"
}
scene_dead() { lived dead; refused dead "this build is broken"; same; }
scene_falls() { lived falls; refused falls "could not be used"; same; }
scene_migrate() {
    lived migrate; refused migrate "bring older records up to date"
    # A login that was renewed meanwhile is not replaced by the old one.
    grep -q RENEWED "$data/vault.json" || die "the logins went back"
    grep -v RENEWED "$data/vault.json" >"$HOME/v"; cat "$HOME/v" >"$data/vault.json"; same
}
scene_killed() {
    lived killed; "$r" stop >/dev/null; "$root/bin/now" install >/dev/null 2>&1 || die "install"; running "$now"; same
    from="$now" to="$next"
    for at in stop backup swap start; do
        ROLICA_DIE_AT=$at "$r" update >"$HOME/out" 2>&1 && die "it lives on after $at"
        "$r" up --no-open >"$HOME/out" 2>&1 || die "after $at: $(cat "$HOME/out")"
        v="$("$r" --version | sed 's/rolica //')"; running "$v"; same; clean
        case $at in stop | backup | swap) [ "$v" = "$from" ] || die "$at: $v" ;; *) [ "$v" = "$to" ] || die "$at: $v" ;; esac
    done
    # Going back can be cut short as well.
    "$r" stop >/dev/null; "$r" restore "$(ls "$data/backups" | grep -- "-$now" | sort -n | tail -1)" --program >/dev/null || die restore
    for at in back program; do
        ROLICA_FROM="file://$root/pkg/dead" ROLICA_DIE_AT=$at "$r" update >"$HOME/out" 2>&1 && die "it lives on after $at"
        "$r" up --no-open >"$HOME/out" 2>&1 || "$r" up --no-open >"$HOME/out" 2>&1 || die "after $at: $(cat "$HOME/out")"
        running "$now"; same; clean
    done
}
# At any moment, not only at those that somebody thought of.
scene_shot() {
    lived shot; "$r" stop >/dev/null; "$root/bin/now" install >/dev/null 2>&1; "$r" stop >/dev/null
    cp "$root/bin/next" "$HOME/next"
    for wait in .02 .06 .1 .2 .35 .6 1 1.6; do
        "$HOME/next" install >/dev/null 2>&1 & p=$!; sleep $wait; kill -9 $p 2>/dev/null; wait $p 2>/dev/null
        "$r" up --no-open >"$HOME/out" 2>&1 || die "after $wait s: $(cat "$HOME/out")"
        running "$("$r" --version | sed 's/rolica //')"; same; sleep .2; "$r" stop >/dev/null
        "$r" restore "$(ls "$data/backups" | grep -- "-$now" | sort -n | tail -1)" --program >/dev/null 2>&1; rm -f "$data/changed.json"
    done
}
# A disk of its own, too small.
scene_full() {
    enter full; mkdir -p "$HOME"
    # shellcheck disable=SC2016
    unshare -Urm bash -c 'mount -t tmpfs -o size=300M t "$HOME" && exec "$0" --inside' "$root/full.sh" || die "$(cat "$root/full/out")"
}
scene_full_inside() {
    lived full; before="$(cat "$data/daemon.json")"
    head -c $((($(df --output=avail -B1 "$HOME" | tail -1)) - (60 << 20))) /dev/zero >"$HOME/out-ballast"
    "$root/bin/next" install >"$HOME/../out" 2>&1 && die "it says that all is well"
    grep -q "not enough room" "$HOME/../out" || die "does not say why: $(cat "$HOME/../out")"
    [ "$before" = "$(cat "$data/daemon.json")" ] || die "1.0.1 was disturbed"
    running 1.0.1; same; clean
    # With room at first and none in the middle. When there is some again, the next start goes on.
    rm "$HOME/out-ballast"
    "$root/bin/filler" install >"$HOME/../out" 2>&1 && die "it says that all is well"
    rm "$data/filler"; "$r" up --no-open >"$HOME/../out" 2>&1 || die "$(cat "$HOME/../out")"
    running 1.0.1; same; clean
}
scene_agent() {
    lived agent; "$r" stop >/dev/null; "$root/bin/now" install >/dev/null 2>&1; "$r" up --no-open >/dev/null
    "$r" chat send "do it slowly" --project work >/dev/null
    for _ in $(seq 100); do "$r" update check --known --json | grep -q '"busy": 1' && break; sleep .1; done; sleep .5
    "$r" update >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    grep -q "1 agent at work will pause" "$HOME/out" || die "does not say who has to pause: $(cat "$HOME/out")"
    running "$next"
    for _ in $(seq 150); do "$r" chat read --project work | grep -q "AWAKE AGAIN" && return; sleep .1; done
    die "the agent did not go on: $("$r" chat read --project work)"
}
# Sessions of Claude Code start the server as soon as it is gone, those of 1.0.1 as well.
scene_bridge() {
    lived bridge
    ask() { while sleep .05; do echo '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'; done; }
    ask | "$r" mcp >"$HOME/mcp1" 2>/dev/null & ask | "$r" mcp >"$HOME/mcp2" 2>/dev/null &
    sleep .5
    ROLICA_FROM="file://$root/pkg/now" sh "$top/install.sh" >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    running "$now"; same
    ask | "$r" mcp >"$HOME/mcp3" 2>/dev/null &
    "$r" update >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    running "$next"; same; clean; sleep 1
    for f in 1 2 3; do n="$(wc -l <"$HOME/mcp$f")"; sleep .4; [ "$(wc -l <"$HOME/mcp$f")" -gt "$n" ] || die "bridge $f fell silent"; tail -1 "$HOME/mcp$f" | grep -q '"tools"' || die "bridge $f: $(tail -1 "$HOME/mcp$f")"; done
    ROLICA_FROM="file://$root/pkg/dead" "$r" update --again >"$HOME/out" 2>&1 && die "the dead one was taken"
    running "$next"; same
    "$r" uninstall --yes --keep-data >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    sleep 1.5; [ ! -e "$r" ] && [ ! -e "$data/daemon.json" ] || die "somebody started it again"
    exec 9>"$data/lock"; flock -n 9 || die "a server runs without its program"
    ! pgrep -f "$HOME/.local/bin/rolica serve" >/dev/null || die "a server runs without its program"
}
scene_twice() {
    lived twice; "$root/bin/now" install >/dev/null 2>&1
    "$r" update >"$HOME/a" 2>&1 & a=$!; "$r" update >"$HOME/b" 2>&1 & b=$!
    wait $a; a=$?; wait $b; b=$?
    [ $((a + b)) = 1 ] || [ $((a + b)) = 0 ] || die "$(cat "$HOME/a" "$HOME/b")"
    [ $a = 0 ] || grep -q "being changed right now\|please wait" "$HOME/a" || die "$(cat "$HOME/a")"
    [ $b = 0 ] || grep -q "being changed right now\|please wait" "$HOME/b" || die "$(cat "$HOME/b")"
    running "$next"; same; clean; [ "$(ls "$data/backups" | wc -l)" = 2 ] || die "$(ls "$data/backups")"
    # The button, twice, and what it says afterwards.
    ROLICA_FROM="file://$root/pkg/now" "$r" stop >/dev/null; "$r" up --no-open >/dev/null
    url="$(grep -o 'http://[^"]*' "$data/daemon.json")"; key="authorization: Bearer $(cat "$data/user.token")"
    press() { curl -s -m 60 -H "$key" -H 'content-type: application/json' -d "$2" "$url/api/do/$1"; }
    pid="$(cat "$data/daemon.json")"
    press update.now '{"again":true}' | grep -q '"ok":true' || die "the button does nothing"
    press update.now '{"again":true}' | grep -q "please wait" || die "the second press is not told apart"
    for _ in $(seq 200); do [ -s "$data/daemon.json" ] && [ "$pid" != "$(cat "$data/daemon.json")" ] && [ ! -e "$data/change.json" ] && break; sleep .1; done
    [ "$pid" != "$(cat "$data/daemon.json")" ] || die "the button did not bring a new one"; sleep .3
    running "$next"; same; clean
    # An agent has no say in this.
    ROLICA_RUN=x "$r" update --again 2>&1 | grep -q "only you" || die "an agent may update"
    ROLICA_RUN=x "$r" uninstall --yes --delete-data 2>&1 | grep -q "only you" || die "an agent may uninstall"
}
scene_nowhere() {
    lived nowhere; "$root/bin/next" install >/dev/null 2>&1
    says() { "$r" update >"$HOME/out" 2>&1 && die "it says that all is well: $(cat "$HOME/out")"; grep -q "$1" "$HOME/out" || die "$(cat "$HOME/out")"; ! grep -q "is the newest version" "$HOME/out" || die "$(cat "$HOME/out")"; }
    # Never back to an older one.
    ROLICA_FROM="file://$root/pkg/now" says "which is newer"
    ROLICA_FROM="file://$root/pkg/now" "$r" update --again >/dev/null 2>&1 && die "an older one was taken"
    "$root/bin/now" install 2>&1 | grep -q "newer than this one" || die "an older one took its place"
    ROLICA_FROM="http://127.0.0.1:1/x" says "cannot reach the network"
    # A page that is not there, without GitHub's program, signed out, and signed in.
    mkdir -p "$HOME/www/kaika-labs/rolica/releases/latest/download"
    port=$((20000 + RANDOM % 20000)); (cd "$HOME/www" && exec python3 -m http.server $port --bind 127.0.0.1 >/dev/null 2>&1) & web=$!
    for _ in $(seq 100); do curl -s "http://127.0.0.1:$port/" >/dev/null && break; sleep .1; done
    export ROLICA_FROM="http://127.0.0.1:$port/kaika-labs/rolica/releases/latest/download"
    says "404"; says "gh auth login"
    printf '#!/bin/sh\necho "$*" >>"%s/gh.log"\ncase "$1 $2" in "auth status") ;; "release view") echo v%s ;; "release download") while [ "$1" != --pattern ]; do shift; done; p="$2"; while [ "$1" != --dir ]; do shift; done; cp "%s/$p" "$2/" ;; *) exit 1 ;; esac\n' \
        "$HOME" 1.9.1 "$HOME/later" >"$HOME/../first/gh"
    as 1.9.1 "$root/bin/later"; pack later 1.9.1 "$root/bin/later"; cp -r "$root/pkg/later" "$HOME/later"
    "$r" update >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    running 1.9.1; same; grep -q "release download v1.9.1 --repo kaika-labs/rolica" "$HOME/gh.log" || die "$(cat "$HOME/gh.log")"
    # The script does the same.
    rm "$HOME/later/VERSION"; ROLICA_FROM="file:///nowhere/kaika-labs/rolica/releases/latest/download" sh "$top/install.sh" --again >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    running 1.9.1; same; kill $web
    # The pieces of the setup.
    ROLICA_FROM="file://$root/pkg/later" "$r" setup install app | grep -q "is the newest version" || die "setup install app"
}
# Everything in a home but Rolica's own two folders.
listing() { (cd "$HOME" && find . \( -path ./.config/rolica -o -path ./.local/share/rolica \) -prune -o ! -path './work/.git/*' ! -path './out*' ! -path ./Rolica/Chung -printf '%y %m %p %l ' \( -type f -exec sha256sum {} \; -o -printf '\n' \) | sort); }
# The user's own things, in the places where Rolica writes as well.
belongings() {
    mkdir -p "$HOME/dots" "$HOME/.config/fish" "$HOME/.local/share/applications" "$HOME/.local/bin" "$HOME/Rolica" "$HOME/.claude" "$HOME/.codex"
    printf 'export A=1 # no line end' >"$HOME/.bashrc"; printf 'setopt x\r\n\n' >"$HOME/dots/zshrc"; ln -s dots/zshrc "$HOME/.zshrc"; : >"$HOME/.profile"
    echo mine >"$HOME/Rolica/letter.txt"; echo '{"mine":1}' >"$HOME/.claude/.credentials.json"; echo '{"mine":2}' >"$HOME/.codex/auth.json"
    printf '#!/bin/sh\n' >"$HOME/.local/bin/claude"; ln -s "$HOME/dots/tool" "$HOME/.local/bin/own"
}
scene_keep() {
    enter keep; belongings
    # 1.0.1 did not write down how these were before.
    rm "$HOME/.profile"; echo >>"$HOME/.bashrc"; listing >"$HOME/../before"
    git init -q -b main "$HOME/work"; rm -rf "$HOME/work"; lived keep
    ROLICA_FROM="file://$root/pkg/now" sh "$top/install.sh" >/dev/null 2>&1; same
    "$r" uninstall --dry-run >"$HOME/out" || die "$(cat "$HOME/out")"; grep -q "Nothing was changed" "$HOME/out" && running "$now" || die "a dry run does something"
    echo | "$r" uninstall >"$HOME/out" 2>&1 && die "nobody was asked"
    "$r" uninstall --yes >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    rm -rf "$HOME/work" "$HOME/out"; listing >"$HOME/../after"
    diff "$HOME/../before" "$HOME/../after" || die "something is left, or gone"
    [ -s "$data/rolica.db" ] && [ -s "$data/vault.json" ] && [ -s "$conf/vault.key" ] && [ -d "$data/tools" ] || die "data is gone"
    [ -z "$(find "$XDG_RUNTIME_DIR" -type f)" ] || die "in memory: $(find "$XDG_RUNTIME_DIR" -type f)"
    ROLICA_FROM="file://$root/pkg/now" sh "$top/install.sh" >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    running "$now"; same; "$r" cli list | grep -i codex | grep -qi "sign" && die "signed out"; clean
    # A second time, by the button.
    url="$(grep -o 'http://[^"]*' "$data/daemon.json")"
    curl -s -m 60 -H "authorization: Bearer $(cat "$data/user.token")" -H 'content-type: application/json' -d '{"data":"keep"}' "$url/api/do/uninstall.now" | grep -q '"ok":true' || die "the button does nothing"
    for _ in $(seq 150); do [ ! -e "$r" ] && [ ! -e "$data/change.json" ] && break; sleep .1; done
    [ ! -e "$r" ] && [ -s "$data/rolica.db" ] || die "the button did not take it away"
    # Cut short in the middle: the next start finishes it.
    "$root/bin/now" install >/dev/null 2>&1; "$r" up --no-open >/dev/null
    ROLICA_DIE_AT=remove "$r" uninstall --yes --keep-data >/dev/null 2>&1 && die "it lives on"
    "$r" up --no-open >"$HOME/out" 2>&1 && die "it starts"; [ ! -e "$r" ] && [ ! -e "$data/change.json" ] || die "not finished: $(cat "$HOME/out")"
}
scene_onefolder() {
    lived onefolder; mkdir -p "$data/tools/codex"; echo big >"$data/tools/codex/file"
    refused migrate "bring older records up to date"; grep -q RENEWED "$data/vault.json" || die "the logins went back"
    grep -v RENEWED "$data/vault.json" >"$HOME/v"; cat "$HOME/v" >"$data/vault.json"; same
    ROLICA_FROM="file://$root/pkg/now" sh "$top/install.sh" >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    running "$now"; same
    b="$data/backups/$(ls "$data/backups" | sort -n | tail -1)"
    [ "$(ls "$b/config" | tr '\n' ' ')" = "config.toml context.md roles skills " ] || die "in the backup: $(ls "$b/config")"
    "$r" uninstall --yes --keep-data >/dev/null || die "keep"; [ -s "$data/rolica.db" ] && [ -s "$data/config.toml" ] || die "data is gone"
    "$root/bin/now" install >/dev/null 2>&1; "$r" up --no-open >/dev/null; same
    "$r" uninstall --yes --delete-data >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    [ ! -e "$data" ] && [ ! -L "$conf" ] || die "left: $(ls -A "$data") $(ls -la "$conf")"
}
# Everything in one folder of the user's choice, where they have things of their own.
scene_portable() {
    enter portable
    mkdir -p "$data" "$conf"; echo mine >"$data/my letter"; echo mine >"$conf/my list"
    lived portable now; "$r" uninstall --yes --delete-data >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    [ ! -e "$r" ] && [ "$(cd "$ROLICA_HOME" && find . -type f | sort | tr '\n' ' ')" = "./config/my list ./data/my letter " ] || die "left: $(find "$ROLICA_HOME")"
}
scene_erase() {
    enter erase; belongings; listing >"$HOME/../before"; lived erase now
    w="$HOME/work"; id="$("$r" project list --json | grep -o '"id": "[^"]*"' | head -2 | tail -1 | cut -d'"' -f4)"
    "$r" stop >/dev/null
    # Work of Rolica in the user's project: one branch that was taken, one that was not, and one of the user's own.
    for b in 1-taken 2-open; do git -C "$w" worktree add -q -b "rolica/$b" "$data/worktrees/work-$b"; done
    git -C "$w" branch rolica/mine
    git -C "$data/worktrees/work-2-open" -c user.name=T -c user.email=t@example.com commit -q --allow-empty -m "not taken yet"
    python3 - "$data/rolica.db" <<'PY'
import json, sqlite3, sys
c = sqlite3.connect(sys.argv[1])
p = [json.loads(d) for (d,) in c.execute("SELECT data FROM entity WHERE kind='project'") if json.loads(d).get("name") == "work"][0]
for n, (b, s) in enumerate([("1-taken", "merged"), ("2-open", "in_review")]):
    m = {"id": f"mis_{n}", "project": p["id"], "title": f"Poster {b}", "goal": "g", "status": s, "created": p["created"], "updated": p["created"],
         "parts": [{"project": p["id"], "branch": f"rolica/{b}", "worktree": ""}]}
    c.execute("INSERT INTO entity VALUES('mission',?,?,'',?,?)", (m["id"], p["id"], 10**9 + n, json.dumps(m)))
c.commit()
PY
    # What a tool brought, with a link to it, and a link out of the data that must not be followed.
    mkdir -p "$data/tools/codex/1" "$HOME/precious"; echo keep >"$HOME/precious/me"; echo x >"$data/tools/codex/1/codex"; chmod 500 "$data/tools/codex/1"
    ln -s "$data/tools/codex/1/codex" "$HOME/.local/bin/codex"; ln -s "$HOME/precious" "$data/views/out"; ln -s "$HOME/precious" "$conf/skills/out"
    "$r" up --no-open >/dev/null || die "$(tail -3 "$data/rolica.log")"
    "$r" uninstall --dry-run --delete-data >"$HOME/out"; grep -q "Poster 2-open" "$HOME/out" && grep -q "rolica/2-open" "$HOME/out" || die "$(cat "$HOME/out")"
    curl -s -m 60 -H "authorization: Bearer $(cat "$data/user.token")" -H 'content-type: application/json' -d '{"data":"delete"}' "$(grep -o 'http://[^"]*' "$data/daemon.json")/api/do/uninstall.now" | grep -q error || die "deletes without asking twice"
    "$r" uninstall --yes --delete-data >"$HOME/out" 2>&1 || die "$(cat "$HOME/out")"
    ! grep -q "could not be tidied" "$HOME/out" || die "$(cat "$HOME/out")"
    [ "$(git -C "$w" branch --format='%(refname:short)' | sort | tr '\n' ' ')" = "main rolica/2-open rolica/mine " ] || die "branches: $(git -C "$w" branch)"
    [ "$(git -C "$w" worktree list | wc -l)" = 1 ] || die "$(git -C "$w" worktree list)"
    [ "$(cat "$HOME/precious/me")" = keep ] || die "followed a link"
    [ ! -e "$conf" ] && [ ! -e "$data" ] || die "left: $(ls -A "$conf" "$data")"
    [ -z "$(ls -A "$XDG_RUNTIME_DIR")" ] || die "in memory: $(find "$XDG_RUNTIME_DIR")"
    rm -rf "$HOME/work" "$HOME/precious" "$HOME/out"; listing >"$HOME/../after"
    diff "$HOME/../before" "$HOME/../after" || die "something is left, or gone"
}

if [ "${INSIDE:-}" ]; then "$INSIDE"; exit; fi
all="real torn dead falls migrate killed shot full agent bridge twice nowhere keep onefolder portable erase"
names="${*:-$all}"
declare -A pid
for n in $names; do
    if [ "$n" = full ]; then
        # Inside a namespace of its own, with everything that is defined here.
        { echo '#!/bin/bash'; declare -p root top now next arch; declare -f; echo 'enter full; scene_full_inside'; } >"$root/full.sh"; chmod +x "$root/full.sh"
    fi
    mkdir -p "$root/$n"
    ("scene_$n") >"$root/$n/log" 2>&1 & pid[$n]=$!
done
bad=0
for n in $names; do
    if wait "${pid[$n]}"; then echo "ok      $n"; else bad=1; echo "FAILED  $n"; sed 's/^/        /' "$root/$n/log" | tail -25; fi
done
[ $bad = 0 ] && echo "update, going back and uninstalling work"
exit $bad
