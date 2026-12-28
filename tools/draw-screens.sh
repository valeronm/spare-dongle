#!/usr/bin/env bash
# A display server of its own keeps the app's windows off the user's screen.
set -euo pipefail

if ! command -v gtk4-broadwayd >/dev/null; then
	echo "gtk4-broadwayd is missing; on Ubuntu it is in libgtk-4-bin" >&2
	exit 1
fi

# The server and the app find each other through XDG_RUNTIME_DIR, where a directory of this run's
# own leaves display :0 free.
runtime=$(mktemp -d)
server=
stop() {
	if [ -n "$server" ]; then
		kill "$server" 2>/dev/null || true
		wait "$server" 2>/dev/null || true
	fi
	rm -rf "$runtime"
}
trap stop EXIT

XDG_RUNTIME_DIR=$runtime gtk4-broadwayd --unixsocket="$runtime/http" :0 >"$runtime/log" 2>&1 &
server=$!
for _ in $(seq 50); do
	if [ -S "$runtime/http" ] || ! kill -0 "$server" 2>/dev/null; then
		break
	fi
	sleep 0.1
done
if [ ! -S "$runtime/http" ]; then
	echo "gtk4-broadwayd did not start:" >&2
	cat "$runtime/log" >&2
	exit 1
fi

env -u DISPLAY -u WAYLAND_DISPLAY XDG_RUNTIME_DIR="$runtime" GDK_BACKEND=broadway \
	BROADWAY_DISPLAY=:0 GSK_RENDERER=cairo \
	cargo run -p spare-dongle-app --example screens -- "$@"
