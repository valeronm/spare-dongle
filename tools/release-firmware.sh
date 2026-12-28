#!/usr/bin/env bash
# Usage: release-firmware.sh <ncs-workspace> <published-dir> <published-version> <published-commit>
# <out>, with BOARDS set in the environment. Writes the firmware a release ships into <out>: the
# published files when the firmware builds to them again, else a build of this commit. Fails when
# the firmware changed and FIRMWARE_VERSION is <published-version>, or did not change and it differs.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
ncs=$1
published_dir=$2
published=$3
published_commit=$4
out=$5
firmware=$(cat "$root/FIRMWARE_VERSION")

fail() {
	echo "${GITHUB_ACTIONS:+::error::}$1" >&2
	exit 1
}

changed=''
for board in $BOARDS; do
	name=${board%%/*}
	build=build/published/$name
	BOARD=$board STAMP_VERSION=$published STAMP_COMMIT=$published_commit \
		"$root/tools/build-firmware.sh" "$ncs" "$build"
	if ! cmp "$build/zephyr/zephyr.uf2" "$published_dir/spare-dongle-firmware-$published-$name.uf2"; then
		changed=$name
		break
	fi
done

mkdir -p "$out"
if [ "$firmware" = "$published" ]; then
	[ -z "$changed" ] ||
		fail "the firmware for $changed changed since $published, in its source or in what builds it: set FIRMWARE_VERSION to $("$root/tools/version.sh"), in the changelog too"
	for board in $BOARDS; do
		cp "$published_dir/spare-dongle-firmware-$published-${board%%/*}.uf2" "$out"
	done
	exit
fi
[ -n "$changed" ] ||
	fail "the firmware did not change since $published: set FIRMWARE_VERSION back to $published, in the changelog too"

for board in $BOARDS; do
	name=${board%%/*}
	build=build/$name
	BOARD=$board "$root/tools/build-firmware.sh" "$ncs" "$build"
	# A release's firmware has to carry a clean commit, and git in the container can refuse a checkout
	# another user owns.
	grep -qx '#define BUILD_COMMIT_KNOWN true' "$build/build_commit/build_commit.h"
	grep -qx '#define BUILD_COMMIT_DIRTY false' "$build/build_commit/build_commit.h"
	# The linker drops the identity record unless kept.
	grep -q IMGIDENT "$build/zephyr/zephyr.bin"
	cp "$build/zephyr/zephyr.uf2" "$out/spare-dongle-firmware-$firmware-$name.uf2"
done
