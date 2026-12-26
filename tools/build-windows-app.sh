#!/usr/bin/env bash
# Usage: build-windows-app.sh [<cargo build option>...]
# The Windows app's build script downloads the Windows App SDK, and a failed download fails the
# build.
set -euo pipefail
cd "$(dirname "$0")/.."
# The app has to run without the Visual C++ redistributable.
export RUSTFLAGS="-C target-feature=+crt-static"
for attempt in 1 2 3; do
	if cargo build --locked -p spare-dongle-app-windows --release "$@"; then
		exit 0
	fi
	echo "attempt $attempt failed" >&2
done
exit 1
