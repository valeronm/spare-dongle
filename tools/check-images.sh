#!/usr/bin/env bash
# Usage: check-images.sh <images.tar.xz>. Fails unless the completeness test ran, because cargo
# passes a filter that matches no test.
set -euo pipefail

stream=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
log=$(mktemp)
trap 'rm -f "$log"' EXIT
status=0
SPARE_DONGLE_IMAGES=$stream cargo test --locked -p spare-dongle-host \
  images::tests::the_embedded_images_are_complete -- --ignored --exact > "$log" 2>&1 || status=$?
cat "$log"
[ "$status" -eq 0 ] || exit "$status"
grep -q '^test result: ok. 1 passed' "$log" || { echo "the completeness test did not run" >&2; exit 1; }
