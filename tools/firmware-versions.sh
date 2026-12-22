#!/bin/sh
set -eu

root="$(dirname "$0")/.."
ncs=$(sed -n 's/^NCS_VERSION = "\(.*\)"$/\1/p' "$root/mise.toml")
rust=$("$root/tools/rust-version.sh")
boards=$(sed -n 's/^RELEASE_BOARDS = "\(.*\)"$/\1/p' "$root/mise.toml")
if [ -z "$ncs" ] || [ -z "$rust" ] || [ -z "$boards" ]; then
	echo "read NCS_VERSION '$ncs', rust '$rust' and RELEASE_BOARDS '$boards' from mise.toml" >&2
	exit 1
fi
echo "ncs=$ncs"
echo "rust=$rust"
echo "boards=$boards"
