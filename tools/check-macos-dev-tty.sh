#!/usr/bin/env bash
# The tool turns on crossterm's use-dev-tty for macOS through a dependency nothing imports, and the
# feature reaches the reader ratatui uses only while both name the same crossterm; cargo refuses
# `-i crossterm` when the lockfile holds two.
set -euo pipefail
cd "$(dirname "$0")/../tool"
tree=$(cargo tree --locked --target aarch64-apple-darwin -e features -i crossterm)
if ! grep -qF 'crossterm feature "use-dev-tty"' <<<"$tree"; then
	echo "the macOS build's crossterm does not have use-dev-tty turned on" >&2
	exit 1
fi
