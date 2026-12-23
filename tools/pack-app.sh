#!/usr/bin/env bash
# Usage: pack-app.sh <program> <dir>. Writes the app's release archive into <dir>.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
program=$1
out=$2
id=io.github.valeronm.SpareDongle
name=spare-dongle-app-$("$root/tools/version.sh")-x86_64-linux

tmp=$(mktemp -d)
trap 'rm -rf "${tmp:?}"' EXIT
mkdir "$tmp/$name"
install -m 0755 "$program" "$tmp/$name/spare-dongle-app"
install -m 0644 "$root/LICENSE" "$root/app/data/$id.desktop" "$root/app/data/$id.svg" "$tmp/$name"
tar czf "$out/$name.tar.gz" -C "$tmp" "$name"
