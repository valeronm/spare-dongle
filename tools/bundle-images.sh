#!/usr/bin/env bash
# Usage: bundle-images.sh <out.tar.xz> <dir> (GNU tar). Packs every .uf2 in <dir> into one xz
# stream for the tool to carry, named bare as the tool looks them up.
set -euo pipefail

out=$1
dir=$2
files=$(cd "$dir" && find . -maxdepth 1 -name '*.uf2' -printf '%f\n' | LC_ALL=C sort)
[ -n "$files" ] || { echo "no .uf2 in $dir" >&2; exit 1; }
# Fixed order, times and owners make the stream the same for the same files.
# shellcheck disable=SC2086
tar --create --file=- --directory="$dir" --sort=name --mtime=@0 --owner=0 --group=0 \
  --numeric-owner --mode=0644 $files | xz -9e -T1 > "$out"
