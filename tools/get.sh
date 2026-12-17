#!/bin/sh
# POSIX sh, because it runs piped from curl on a machine with nothing else set up.
# The tool is unsigned, and curl, unlike a browser, sets no quarantine flag for macOS to refuse.
set -eu

name="spare-dongle"
repo="valeronm/$name"
releases="https://github.com/$repo/releases"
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

command -v curl >/dev/null 2>&1 || die "curl is required"

# Linux ships coreutils' sha256sum and often no shasum, macOS the reverse.
if command -v sha256sum >/dev/null 2>&1; then
  verify_checksum() { sha256sum -c "$1"; }
elif command -v shasum >/dev/null 2>&1; then
  verify_checksum() { shasum -a 256 -c "$1"; }
else
  die "sha256sum or shasum is required"
fi

case "$(uname -sm)" in
  "Linux x86_64") platform="x86_64-linux" ;;
  "Darwin arm64") platform="aarch64-macos" ;;
  *) die "no release for $(uname -sm)" ;;
esac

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
  [ -s "$tmp/$1.sha256" ] || die "SHA256SUMS of $tag has no line for $1"
  curl -fsSL -o "$tmp/$1" "$base/$1"
  (cd "$tmp" && verify_checksum "$1.sha256" >/dev/null) || die "$1 does not match SHA256SUMS of $tag"
}

printf '\n%s%s %s%s\n\n' "$bold" "$name" "$version" "$reset"
fetch_verified "$archive"
tar xzf "$tmp/$archive" -C "$tmp"

tool="$prefix/$name"
mkdir -p "$prefix"
install -m 0755 "$tmp/$dir/$name" "$tool"
done_step tool "$(home "$tool")"

share="$HOME/.local/share/$name"
keep() { mkdir -p "$share" && install -m 0644 "$1" "$share/$2"; }

# Piped from curl, the script's stdin is the script itself.
can_ask() { (: </dev/tty) 2>/dev/null; }
ask() {
  can_ask || return 1
  printf '  %s%s%s [y/N] ' "$bold" "$1" "$reset" >/dev/tty
  read -r answer </dev/tty || answer=
  case "$answer" in y | Y | yes) ;; *) return 1 ;; esac
}

rules="70-$name.rules"
if [ -f "$tmp/$dir/$rules" ]; then
  keep "$tmp/$dir/$rules" "$rules"
  if cmp -s "$share/$rules" "/etc/udev/rules.d/$rules"; then
    done_step "udev rule" "already installed"
  elif ask "Install the udev rule that lets $name reach the board without root, using sudo?" &&
    sudo cp "$share/$rules" /etc/udev/rules.d/ &&
    sudo udevadm control --reload &&
    sudo udevadm trigger --subsystem-match=hidraw --subsystem-match=tty; then
    done_step "udev rule" "installed"
  else
    todo_step "udev rule" "not installed; to let $name reach the board without root, run:"
    command_line "sudo cp \"$share/$rules\" /etc/udev/rules.d/"
    command_line "sudo udevadm control --reload"
    command_line "sudo udevadm trigger --subsystem-match=hidraw --subsystem-match=tty"
  fi
fi

if can_ask; then
  printf '\n'
  "$tool" </dev/tty >/dev/tty
else
  todo_step "$name" "not started; to set up or update a board, run in a terminal:"
  command_line "\"$tool\""
fi
