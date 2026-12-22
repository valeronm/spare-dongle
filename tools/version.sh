#!/bin/sh
set -eu

version=$(sed -nE 's/^version = "([0-9]+\.[0-9]+\.[0-9]+)"$/\1/p' "$(dirname "$0")/../Cargo.toml" | head -n1)
if [ -z "$version" ]; then
	echo "read no version from Cargo.toml" >&2
	exit 1
fi
echo "$version"
