#!/bin/sh
# POSIX sh, because it runs piped from curl on a machine with nothing else set up.
# The tool is unsigned, and curl, unlike a browser, sets no quarantine flag for macOS to refuse.
set -eu

name="spare-dongle"
repo="valeronm/$name"
# RELEASES_URL lets a test serve a release from this machine.
releases="${RELEASES_URL:-https://github.com/$repo/releases}"
prefix="${PREFIX:-$HOME/.local/bin}"

# NO_COLOR: no-color.org.
color_wanted() { [ -t "$1" ] && [ -z "${NO_COLOR-}" ] && [ "${TERM-}" != dumb ]; }
esc=$(printf '\033')
if color_wanted 1; then
  bold="${esc}[1m" green="${esc}[32m" yellow="${esc}[33m" reset="${esc}[0m"
else
  bold='' green='' yellow='' reset=''
fi
if color_wanted 2; then red="${esc}[31m" red_reset="${esc}[0m"; else red='' red_reset=''; fi

die() {
  printf '%serror:%s %s\n' "$red" "$red_reset" "$1" >&2
  exit 1
}
label=10
step() { printf "  %s%s%s %-${label}s %s\\n" "$1" "$2" "$reset" "$3" "$4"; }
done_step() { step "$green" "✓" "$1" "$2"; }
todo_step() { step "$yellow" "!" "$1" "$2"; }
# Full paths, so the command pastes into any shell.
command_line() { printf "  %$((label + 3))s%s%s%s\\n" "" "$bold" "$1" "$reset"; }
home() {
  case "$1" in
    "$HOME"/*) printf '~%s' "${1#"$HOME"}" ;;
    *) printf '%s' "$1" ;;
  esac
}

case "$#:${1-}" in
  0:) app=false ;;
  1:app) app=true name="spare-dongle-app" ;;
  *) die "unknown: $*; give the word app to install the app, or nothing to install the terminal tool" ;;
esac

command -v curl >/dev/null 2>&1 || die "curl is required"

# Linux ships coreutils' sha256sum and often no shasum, macOS the reverse.
if command -v sha256sum >/dev/null 2>&1; then
  verify_checksum() { sha256sum -c "$1"; }
elif command -v shasum >/dev/null 2>&1; then
  verify_checksum() { shasum -a 256 -c "$1"; }
else
  die "sha256sum or shasum is required"
fi

case "$app $(uname -sm)" in
  "true Darwin"*) die "the app runs on Linux and Windows only" ;;
  *" Linux x86_64") platform="x86_64-linux" ;;
  *" Darwin arm64") platform="aarch64-macos" ;;
  *) die "no release for $(uname -sm)" ;;
esac

missing_libraries() {
  if command -v apt >/dev/null 2>&1; then
    packages="apt install libgtk-4-1 libadwaita-1-0"
  elif command -v dnf >/dev/null 2>&1; then
    packages="dnf install gtk4 libadwaita"
  elif command -v pacman >/dev/null 2>&1; then
    packages="pacman -S gtk4 libadwaita"
  else
    die "the app needs libgtk-4.so.1 and libadwaita-1.so.0; install GTK 4 and libadwaita, then run this again"
  fi
  die "the app needs GTK 4 and libadwaita; install them with this command, then run this again:
  sudo $packages"
}

if "$app"; then
  case "$prefix" in
    /*) ;;
    *) prefix="$(pwd)/$prefix" ;;
  esac
  # GLib does not load a menu entry whose program has % in its path, escaped or not.
  case "$prefix" in
    *%*) die "the app can't be installed into a folder with % in its name: $prefix; set PREFIX to another folder, then run this again" ;;
  esac
fi

# A user's PATH often lacks the folders ldconfig is in.
if "$app" && libraries=$(PATH="$PATH:/usr/sbin:/sbin" && ldconfig -p 2>/dev/null); then
  for library in libgtk-4.so.1 libadwaita-1.so.0; do
    grep -q "$library (.*x86-64" <<EOF || missing_libraries
$libraries
EOF
  done
fi

# The API is rate-limited without a token; the latest-release redirect is not.
tag=$(curl -fsSIL -o /dev/null -w '%{url_effective}' "$releases/latest" | sed 's#.*/##')
case "$tag" in
  v[0-9]*) ;;
  *) die "could not resolve the latest release" ;;
esac
version="${tag#v}"
base="$releases/download/$tag"
dir="$name-$version-$platform"
archive="$dir.tar.gz"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL -o "$tmp/SHA256SUMS" "$base/SHA256SUMS"

fetch_verified() {
  awk -v f="$1" '$2 == f' "$tmp/SHA256SUMS" > "$tmp/$1.sha256"
  if [ ! -s "$tmp/$1.sha256" ]; then
    if "$app"; then die "the latest release, $version, does not include the app yet; try again after the next release"; fi
    die "SHA256SUMS of $tag has no line for $1"
  fi
  curl -fsSL -o "$tmp/$1" "$base/$1"
  (cd "$tmp" && verify_checksum "$1.sha256" >/dev/null) || die "$1 does not match SHA256SUMS of $tag"
}

printf '\n%s%s %s%s\n\n' "$bold" "$name" "$version" "$reset"
fetch_verified "$archive"
tar xzf "$tmp/$archive" -C "$tmp"

# The backslashes that Exec's quoting adds are escaped again, as in every string of a desktop entry.
exec_quoted() {
  printf '"%s"' "$(printf '%s' "$1" | sed 's/[\\"`$]/\\&/g; s/\\/\\\\/g')"
}

install_app() {
  id="io.github.valeronm.SpareDongle"
  case "${XDG_DATA_HOME-}" in
    /*) data="$XDG_DATA_HOME" ;;
    *) data="$HOME/.local/share" ;;
  esac
  icons="$data/icons/hicolor"
  mkdir -p "$prefix" "$data/applications" "$icons/scalable/apps"
  program="$prefix/$name"
  entry="$data/applications/$id.desktop"
  icon="$icons/scalable/apps/$id.svg"

  trap 'rm -rf "$tmp"; rm -f "$program.new" "$entry.new" "$icon.new"' EXIT
  install -m 0755 "$tmp/$dir/$name" "$program.new"
  if ! problem=$("$program.new" --version 2>&1 </dev/null); then
    case "$problem" in
      *"cannot open shared object file"*)
        printf '%s\n' "$problem" >&2
        missing_libraries
        ;;
      *"version \`"*"' not found"* | *"undefined symbol"* | *"not defined in file"*)
        die "this system is too old for the app, which needs Ubuntu 24.04 or another system from 2024 or later; update the system, then run this again"
        ;;
    esac
    die "the app could not start on this system${problem:+; it reported:
$problem}"
  fi
  install -m 0644 "$tmp/$dir/$id.svg" "$icon.new"
  EXEC=$(exec_quoted "$program") awk '/^Exec=/ { $0 = "Exec=" ENVIRON["EXEC"] } { print }' \
    "$tmp/$dir/$id.desktop" > "$entry.new"
  mv -f "$program.new" "$program"
  mv -f "$icon.new" "$icon"
  mv -f "$entry.new" "$entry"
  # GTK trusts an icon cache as long as this folder is no newer than it.
  touch "$icons"
  done_step app "$(home "$program")"
  done_step "menu entry" "$(home "$entry")"
  done_step icon "$(home "$icon")"

  if [ -n "${DISPLAY-}${WAYLAND_DISPLAY-}" ]; then
    (nohup "$program" </dev/null >/dev/null 2>&1 &)
    printf '\n%s\n' "SpareDongle is starting; if it was already open, close it and open it again from your applications menu to use this version."
  else
    printf '\n%s\n' "To use SpareDongle, close it first if it is open, then open it from your applications menu."
  fi
}

if "$app"; then
  install_app
  exit
fi

tool="$prefix/$name"
mkdir -p "$prefix"
install -m 0755 "$tmp/$dir/$name" "$tool"
done_step tool "$(home "$tool")"

# Piped from curl, the script's stdin is the script itself.
can_ask() { (: </dev/tty) 2>/dev/null; }

if can_ask; then
  printf '\n'
  "$tool" </dev/tty >/dev/tty
else
  todo_step "$name" "not started; to set up or update a board, run in a terminal:"
  command_line "\"$tool\""
fi
