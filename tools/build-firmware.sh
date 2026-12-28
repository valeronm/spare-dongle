#!/usr/bin/env bash
# usage: build-firmware.sh <ncs-workspace> <build-dir>, with BOARD set in the environment.
# STAMP_VERSION and STAMP_COMMIT, set together, build as the release they give. Such a build needs a
# folder of its own, since later builds there keep the stamp.
set -euo pipefail

app=$(cd "$(dirname "$0")/.." && pwd)
case $2 in /*) build=$2 ;; *) build=$PWD/$2 ;; esac
# west finds Zephyr and the NCS modules from the workspace it runs in.
cd "$1"
# Each directory under patches is named for the workspace repository its patches apply to. Each
# patch names its fix; one that applies in neither direction stops the build.
for dir in "$app"/patches/*/; do
	repo=$(basename "$dir")
	for patch in "$dir"*.patch; do
		[ -e "$patch" ] || continue
		git -C "$repo" apply --reverse --check "$patch" 2>/dev/null ||
			git -C "$repo" apply "$patch"
	done
done
stamp=()
if [ -n "${STAMP_VERSION:-}" ]; then
	stamp=(-- "-DSTAMP_VERSION=$STAMP_VERSION" "-DSTAMP_COMMIT=$STAMP_COMMIT")
fi
west build --no-sysbuild -d "$build" "$app" ${stamp[@]+"${stamp[@]}"}
