#!/usr/bin/env bash
# Only the channel, the run and the run's tests may reach the run's transport calls.
set -euo pipefail
cd "$(dirname "$0")/.."
extra=$(grep -rlF 'hidpp_transport.h' src tests |
	grep -vxF -e src/hidchan.c -e src/hidpp.c -e tests/test_hidpp.c || true)
if [ -n "$extra" ]; then
	printf 'mentions hidpp_transport.h outside the channel:\n%s\n' "$extra" >&2
	exit 1
fi
