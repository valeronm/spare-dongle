#!/bin/sh
set -eu

sed -n 's/^rust = { version = "\([^"]*\)".*/\1/p' "${1:-$(dirname "$0")/../mise.toml}"
