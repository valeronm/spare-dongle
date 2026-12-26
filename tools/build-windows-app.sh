#!/usr/bin/env bash
# The Windows app's build script downloads the Windows App SDK, and a failed download fails the
# build.
set -euo pipefail
cd "$(dirname "$0")/.."
for attempt in 1 2 3; do
	if cargo build --locked -p spare-dongle-app-windows --release --features screens; then
		exit 0
	fi
	echo "attempt $attempt failed" >&2
done
exit 1
