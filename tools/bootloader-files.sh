#!/bin/sh
# Usage: bootloader-files.sh <dir>. Downloads the files bootloader.sha256 pins into <dir>,
# except those already there and intact, and exits non-zero unless each matches its SHA-256.
set -eu

# Linux ships coreutils' sha256sum and often no shasum, macOS the reverse.
if command -v sha256sum >/dev/null 2>&1; then
  check() { sha256sum --check --strict --quiet; }
else
  check() { shasum -a 256 --check --strict --quiet; }
fi

pin="$(dirname "$0")/bootloader.sha256"
out=$1
tag=$(sed -n 's/^tag //p' "$pin")
[ -n "$tag" ] || { echo "$pin names no tag" >&2; exit 1; }
mkdir -p "$out"
grep -v '^tag ' "$pin" | while read -r sum file; do
  echo "$sum  $file" | (cd "$out" && check) >/dev/null 2>&1 ||
    gh release download "$tag" --repo valeronm/Adafruit_nRF52_Bootloader --dir "$out" \
      --pattern "$file" --clobber
done
grep -v '^tag ' "$pin" | (cd "$out" && check)
