#!/usr/bin/env bash
# Usage: test-get-app.sh
#        test-get-app.sh <program> [<install command>]
# Runs get.sh against a release served from this machine, in a home folder of its own. Without
# arguments shell scripts stand in for the programs, the package managers and ldconfig. With
# <program>, a built app, get.sh installs it on the system as it is; with <install command> too,
# get.sh has to refuse and give that command.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
version=$("$repo/tools/version.sh")
id=io.github.valeronm.SpareDongle
app_archive=spare-dongle-app-$version-x86_64-linux.tar.gz

root=$(mktemp -d)
server=''
cleanup() {
  touch "$root/quit"
  if [ -n "$server" ]; then
    kill "$server" 2>/dev/null || true
    wait "$server" 2>/dev/null || true
  fi
  rm -rf "${root:?}"
}
trap cleanup EXIT

current=''
place=''
out=$root/out
fail() {
  printf 'FAILED: %s: %s\n' "$current" "$1" >&2
  [ ! -f "$out" ] || sed 's/^/  | /' "$out" >&2
  exit 1
}
begin() {
  current=$1
  place=$(mktemp -d "$root/case.XXXXXX")
  out=$place/out
  home="$place/home folder"
  data="$home/.local/share"
  program="$home/.local/bin/spare-dongle-app"
  mkdir "$home"
  extra=()
  printf '%s\n' "$current"
}

files=$root/www/releases/download/v$version
mkdir -p "$files" "$root/www/releases/tag" "$root/tmp"
touch "$root/www/releases/tag/v$version"
cat > "$root/serve.py" <<'EOF'
import functools, http.server, os, sys

folder, version, port_file = sys.argv[1:]

class Handler(http.server.SimpleHTTPRequestHandler):
    def send_head(self):
        if self.path != "/releases/latest":
            return super().send_head()
        self.send_response(302)
        self.send_header("Location", f"/releases/tag/v{version}")
        self.send_header("Content-Length", "0")
        self.end_headers()

server = http.server.HTTPServer(
    ("127.0.0.1", 0), functools.partial(Handler, directory=folder))
with open(port_file + ".part", "w") as f:
    f.write(str(server.server_address[1]))
os.rename(port_file + ".part", port_file)
server.serve_forever()
EOF
python3 "$root/serve.py" "$root/www" "$version" "$root/port" 2>"$root/server.log" &
server=$!

# Usage: wait_for <file> <what>.
wait_for() {
  local tries=100
  until [ -e "$1" ]; do
    tries=$((tries - 1))
    [ "$tries" -gt 0 ] || fail "$2"
    sleep 0.1
  done
}
wait_for "$root/port" "the HTTP server did not start: $(cat "$root/server.log")"
url=http://127.0.0.1:$(cat "$root/port")/releases

release_app() {
  "$repo/tools/pack-app.sh" "$1" "$files"
  (cd "$files" && sha256sum -- *.tar.gz > SHA256SUMS)
}

path=$PATH
# get.sh comes on stdin, as from `curl | sh`. setsid keeps it, and the tool it starts, off this
# terminal. The dead proxy makes it fail, not install a real release, if it ignores RELEASES_URL.
get() {
  local status=0
  env -i PATH="$path" HOME="$home" TMPDIR="$root/tmp" RELEASES_URL="$url" \
    https_proxy=http://127.0.0.1:1 "${extra[@]}" \
    setsid -w sh -s "$@" < "$repo/tools/get.sh" > "$out" 2>&1 || status=$?
  [ -z "$(ls -A "$root/tmp")" ] || fail "left files in the temporary folder"
  return "$status"
}
installs() { get "$@" || fail "get.sh failed"; }
refuses() { ! get "$@" || fail "get.sh did not fail"; }
says() { grep -qF -- "$1" "$out" || fail "does not say: $1"; }
has_only() {
  local found
  found=$(cd "$home" && find . -type f | LC_ALL=C sort)
  [ "$found" = "$1" ] || fail "installed files are: $found"
}
has_app() {
  local entry=$data/applications/$id.desktop
  [ -x "$program" ] || fail "no program at $program"
  cmp "$repo/app/data/$id.svg" "$data/icons/hicolor/scalable/apps/$id.svg" || fail "wrong icon"
  [ "$(grep '^Exec=' "$entry")" = "Exec=$1" ] || fail "wrong $(grep '^Exec=' "$entry")"
  [ "$(grep -v '^Exec=' "$entry")" = "$(grep -v '^Exec=' "$repo/app/data/$id.desktop")" ] ||
    fail "the menu entry changed beyond Exec"
  if command -v desktop-file-validate >/dev/null; then
    desktop-file-validate "$entry" || fail "the menu entry is not valid"
  fi
}
app_files="./.local/bin/spare-dongle-app
./.local/share/applications/$id.desktop
./.local/share/icons/hicolor/scalable/apps/$id.svg"

if [ $# -gt 0 ]; then
  release_app "$1"
  if [ $# -gt 1 ]; then
    begin "the app is refused without its libraries"
    refuses app
    says "sudo $2"
    has_only ""
  else
    begin "the app installs and loads its libraries"
    installs app
    has_app "\"$program\""
    [ "$("$program" --version)" = "spare-dongle-app $version" ] || fail "wrong --version"
  fi
  exit
fi

stub() {
  cat > "$1"
  chmod +x "$1"
}
stub_app() {
  stub "$root/app" <<EOF
#!/bin/sh
if [ "\$*" = --version ]; then
  $1
  exit
fi
echo "\$*" > "$root/started"
while [ -d "$root" ] && [ ! -e "$root/quit" ]; do sleep 0.1; done
[ ! -d "$root" ] || touch "$root/ended"
EOF
  release_app "$root/app"
}
good='echo "spare-dongle-app stub"'

# This machine's package manager has to stay out of get.sh's PATH.
path=$root/bin
mkdir "$path"
for command in awk cat curl env grep gzip install mkdir mktemp mv nohup rm sed setsid sh \
  sha256sum sleep tar touch uname; do
  ln -s "$(command -v "$command")" "$path/$command"
done
libraries() {
  stub "$path/ldconfig" <<EOF
#!/bin/sh
cat <<END
$(for library in "$@"; do printf '\t%s => /usr/lib/x\n' "$library"; done)
END
EOF
}
gtk='libgtk-4.so.1 (libc6,x86-64)'
adwaita='libadwaita-1.so.0 (libc6,x86-64)'
libraries "$gtk" "$adwaita"

tool_dir=spare-dongle-$version-x86_64-linux
mkdir "$root/$tool_dir"
stub "$root/$tool_dir/spare-dongle" <<'EOF'
#!/bin/sh
touch "$HOME/tool-started"
EOF
tar czf "$files/$tool_dir.tar.gz" -C "$root" "$tool_dir"
stub_app "$good"

begin "without a word it installs the tool"
installs
has_only ./.local/bin/spare-dongle
cmp "$root/$tool_dir/spare-dongle" "$home/.local/bin/spare-dongle" || fail "wrong tool"
cat > "$place/expected" <<EOF

spare-dongle $version

  ✓ tool       ~/.local/bin/spare-dongle
  ! spare-dongle not started; to set up or update a board, run in a terminal:
               "$home/.local/bin/spare-dongle"
EOF
cmp "$place/expected" "$out" || fail "the output changed"

begin "an unknown word is an error"
refuses ap
says "unknown: ap;"
refuses app now
has_only ""

begin "the app installs into a home folder with a space"
installs app
has_only "$app_files"
has_app "\"$program\""
cmp "$root/app" "$program" || fail "wrong program"
[ ! -e "$root/started" ] || fail "started the app without a display"

begin "a second run replaces the app, past what a crashed one left"
installs app
for file in "$program" "$data/applications/$id.desktop"; do
  echo old > "$file"
  echo half > "$file.new"
done
installs app
has_only "$app_files"
has_app "\"$program\""
cmp "$root/app" "$program" || fail "the old program stayed"

begin "PREFIX and XDG_DATA_HOME are respected, with reserved characters"
extra=("PREFIX=$place/a\"b\`c\$d\\e" "XDG_DATA_HOME=$place/a&b%c")
program=${extra[0]#PREFIX=}/spare-dongle-app
data=${extra[1]#XDG_DATA_HOME=}
installs app
has_only ""
has_app "\"$place/a\\\\\"b\\\\\`c\\\\\$d\\\\\\\\e/spare-dongle-app\""

begin "a relative PREFIX still gives a full path"
extra=(PREFIX=bin)
program=$home/bin/spare-dongle-app
(cd "$home" && installs app)
has_app "\"$program\""

# Nothing listens on port 1, so a download ahead of the check fails with curl's error instead.
served=$url
url=http://127.0.0.1:1
begin "a folder with % in its path is refused"
mkdir "$home/a%b"
for prefix in "$home/a%b/bin" bin; do
  extra=("PREFIX=$prefix")
  (cd "$home/a%b" && refuses app)
  says "can't be installed into a folder with % in its name: $home/a%b/bin"
  says "set PREFIX to another folder"
done
has_only ""
[ "$(ls -A "$home")" = "a%b" ] || fail "created folders"
[ -z "$(ls -A "$home/a%b")" ] || fail "created folders"
url=$served

begin "a release without the app is named so"
installs app
echo old > "$program"
mv "$files/SHA256SUMS" "$root/sums"
grep -v spare-dongle-app "$root/sums" > "$files/SHA256SUMS"
refuses app
says "the latest release, $version, does not include the app yet"
mv "$root/sums" "$files/SHA256SUMS"
[ "$(cat "$program")" = old ] || fail "replaced the program"
has_only "$app_files"

begin "a wrong checksum leaves the installed app alone"
installs app
echo old > "$program"
printf 'x' >> "$files/$app_archive"
refuses app
says "does not match SHA256SUMS"
[ "$(cat "$program")" = old ] || fail "replaced the program"
has_only "$app_files"

# Usage: does_not_start <the program's output>.
does_not_start() {
  stub_app "$good"
  installs app
  echo old > "$program"
  stub_app "cat >&2 <<'END'
$1
END
exit 126"
  refuses app
  [ "$(cat "$program")" = old ] || fail "replaced the program"
  has_only "$app_files"
}
does_not_say() { ! grep -qF -- "$1" "$out" || fail "says: $1"; }

for problem in \
  "app: /lib/libadwaita-1.so.0: version \`LIBADWAITA_1_5' not found (required by app)" \
  "app: /lib/libc.so.6: version \`GLIBC_2.39' not found (required by app)" \
  "app: symbol lookup error: app: undefined symbol: adw_dialog_new"; do
  begin "a system too old for the app is named so: ${problem#app: }"
  does_not_start "$problem"
  says "this system is too old for the app"
  says "Ubuntu 24.04"
  says "update the system, then run this again"
  does_not_say libadwaita
done

for problem in "app: Permission denied" ""; do
  begin "another failure shows the app's own output: '$problem'"
  does_not_start "$problem"
  says "the app could not start on this system"
  says "$problem"
  does_not_say old
done

begin "without ldconfig the app itself shows a missing library"
stub "$path/ldconfig" <<'EOF'
#!/bin/sh
exit 127
EOF
stub_app "echo 'libgtk-4.so.1: cannot open shared object file' >&2; exit 127"
refuses app
says "libgtk-4.so.1 and libadwaita-1.so.0"
has_only ""
stub_app "$good"
installs app
has_only "$app_files"

url=http://127.0.0.1:1
refuses_libraries() {
  begin "$1"
  refuses app
  says "$2"
  has_only ""
}
libraries "$gtk"
refuses_libraries "without a package manager it gives the libraries" \
  "libgtk-4.so.1 and libadwaita-1.so.0"
libraries "$adwaita" 'libgtk-4.so.1 (libc6)'
stub "$path/pacman" </dev/null
refuses_libraries "with pacman it gives the command" "sudo pacman -S gtk4 libadwaita"
stub "$path/dnf" </dev/null
refuses_libraries "with dnf it gives the command" "sudo dnf install gtk4 libadwaita"
stub "$path/apt" </dev/null
refuses_libraries "with apt it gives the command" "sudo apt install libgtk-4-1 libadwaita-1-0"
libraries "$gtk" "$adwaita"
url=$served

for display in DISPLAY=:0 WAYLAND_DISPLAY=wayland-0; do
  begin "with ${display%%=*} the app starts and outlives the script"
  rm -f "$root/started" "$root/ended" "$root/quit"
  extra=("$display")
  installs app
  wait_for "$root/started" "the app did not start"
  [ ! -e "$root/ended" ] || fail "the script waited for the app"
  [ -z "$(cat "$root/started")" ] || fail "started the app with arguments"
  touch "$root/quit"
  wait_for "$root/ended" "the app did not outlive the script"
done

begin "on macOS the app is refused"
rm "$path/uname"
stub "$path/uname" <<'EOF'
#!/bin/sh
echo Darwin arm64
EOF
refuses app
says "the app runs on Linux and Windows only"
has_only ""

echo "all passed"
