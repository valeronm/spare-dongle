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
  bold="${esc}[1m" dim="${esc}[2m" green="${esc}[32m" yellow="${esc}[33m" magenta="${esc}[35m"
  reset="${esc}[0m"
else
  bold='' dim='' green='' yellow='' magenta='' reset=''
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
skip_step() { printf "  %s– %-${label}s %s%s\\n" "$dim" "$1" "$2" "$reset"; }
under() { printf "  %$((label + 3))s%s%s%s\\n" "" "$1" "$2" "$reset"; }
detail() { under "$dim" "$1"; }
# Full paths, so the command pastes into any shell.
command_line() { under "$bold" "$1"; }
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

# Reads a board number from 1 to $1 into $choice, or a for all where $2 offers it; fails on Enter.
read_choice() {
  while :; do
    printf '  %sBoard [1-%s]%s, Enter for none:%s ' "$bold" "$1" "${2:+, a for all}" "$reset" \
      >/dev/tty
    read -r choice </dev/tty || choice=
    case "$choice" in
      '') return 1 ;;
      a | A) if [ -n "${2-}" ]; then choice=a && return 0; fi ;;
      *[!0-9]*) ;;
      *) if [ "$choice" -ge 1 ] && [ "$choice" -le "$1" ]; then return 0; fi ;;
    esac
  done
}

# shellcheck disable=SC2086 # split into fields on purpose, with globbing off
split_board() { set -f && set -- $1 && set +f && serial=$1 board=${2-} running=${3-}; }
boards=$("$tool" boards) || boards=
count=$(printf '%s' "$boards" | awk 'END { print NR }')
board_line() { printf '%s\n' "$boards" | awk -v n="$1" 'NR == n'; }

if [ "$count" -eq 0 ]; then
  todo_step firmware "none saved; once \`$name boards\` lists the dongle or board, run this"
  detail "installer again, or download its .uf2 from"
  detail "$releases/tag/$tag"
  exit 0
fi

picked=1
if [ "$count" -gt 1 ]; then
  picked=
  if ! can_ask; then
    todo_step firmware "none saved; with several boards plugged in, run this installer in a"
    detail "terminal to pick one"
    exit 0
  fi
  printf '\n  %sWhich board gets the firmware?%s\n' "$bold" "$reset" >/dev/tty
  wb=0 wr=0 current=''
  while IFS= read -r line; do
    split_board "$line"
    [ "${#board}" -le "$wb" ] || wb=${#board}
    [ "${#running}" -le "$wr" ] || wr=${#running}
    [ "$running" != "$version" ] || current=1
  done <<EOF
$boards
EOF
  n=0
  while IFS= read -r line; do
    n=$((n + 1)) && split_board "$line"
    mark=''
    if [ -n "$current" ]; then
      if [ "$running" = "$version" ]; then mark="up to date"; fi
      mark=$(printf '%-12s' "$mark")
    fi
    printf "    %s%d%s  %-${wb}s  %-${wr}s  %s%s%s%s%s%s\n" "$bold" "$n" "$reset" "$board" \
      "$running" "$green" "$mark" "$reset" "$magenta" "$serial" "$reset"
  done >/dev/tty <<EOF
$boards
EOF
  if read_choice "$count" all; then
    case "$choice" in
      a) picked=$(awk -v n="$count" 'BEGIN { for (i = 1; i <= n; i++) print i }') ;;
      *) picked=$choice ;;
    esac
  fi
  printf '\n' >/dev/tty
fi
if [ -z "$picked" ]; then
  skip_step firmware skipped
  exit 0
fi

# A board in its bootloader lists each board that bootloader comes on, and its owner knows which
# one it is.
which_board() {
  case "$board" in *,*) ;; *) return 0 ;; esac
  if ! can_ask; then
    todo_step firmware "none saved for $serial; run this installer in a terminal to say which"
    detail "board it is: $(printf '%s' "$board" | sed 's/,/ or /g')"
    return 1
  fi
  # shellcheck disable=SC2086 # split into names on purpose, with globbing off
  set -f && IFS=, && set -- $board && unset IFS && set +f
  printf '\n  %sWhich board is %s%s%s%s?%s\n' "$bold" "$magenta" "$serial" "$reset" "$bold" \
    "$reset" >/dev/tty
  i=0
  for b in "$@"; do
    i=$((i + 1)) && printf '    %s%d%s  %s\n' "$bold" "$i" "$reset" "$b"
  done >/dev/tty
  if ! read_choice "$#"; then
    skip_step firmware "$serial skipped"
    return 1
  fi
  eval "board=\${$choice}"
}

targets=''
for n in $picked; do
  split_board "$(board_line "$n")"
  which_board || continue
  targets="$targets$serial $board
"
done

saved=" "
while read -r serial board; do
  [ -n "$serial" ] || continue
  case "$saved" in *" $board "*) continue ;; esac
  firmware="$name-$version-$board.uf2"
  fetch_verified "$firmware"
  keep "$tmp/$firmware" "$firmware"
  done_step firmware "$version for $board"
  detail "$(home "$share/$firmware")"
  saved="$saved$board "
done <<EOF
$targets
EOF

while read -r serial board; do
  [ -n "$serial" ] || continue
  firmware="$name-$version-$board.uf2"
  if can_ask; then
    printf '\n'
    if "$tool" --serial "$serial" flash "$share/$firmware" </dev/tty; then
      continue
    fi
    printf '\n'
  fi
  todo_step flash "$board $serial not flashed; to flash it, run:"
  command_line "\"$tool\" --serial $serial flash \"$share/$firmware\""
done <<EOF
$targets
EOF
