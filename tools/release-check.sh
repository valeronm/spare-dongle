#!/usr/bin/env bash
# Usage: release-check.sh <dir> [<tag>]. Checks that the versions, the changelog and <tag> agree, and
# writes the release's notes.md and the last published firmware, published/*.uf2, into <dir>. Prints
# version, published, published_commit and what firmware-versions.sh prints, as name=value lines.
# Needs the history with its tags, and gh.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
out=$1
tag=${2:-}
version=$("$root/tools/version.sh")
firmware=$(cat "$root/FIRMWARE_VERSION")

fail() {
	echo "${GITHUB_ACTIONS:+::error::}$1" >&2
	exit 1
}

if [ -n "$tag" ] && [ "$tag" != "v$version" ]; then
	fail "tag $tag does not match Cargo.toml version $version"
fi

# A tag has no published release when its release run failed.
releases=$(gh release list --exclude-drafts --limit 1000 --json tagName --jq '.[].tagName')
previous=''
for candidate in $(git -C "$root" tag --list 'v*' --merged HEAD --no-contains HEAD --sort=-v:refname); do
	if grep -qxF "$candidate" <<< "$releases"; then
		previous=$candidate
		break
	fi
done
[ -n "$previous" ] || fail "found no published release before this commit"
# Up to 0.18.0 the firmware had the release's version.
published=$(git -C "$root" show "$previous:FIRMWARE_VERSION" 2>/dev/null) || published=${previous#v}
published_commit=$(git -C "$root" rev-parse "v$published^{commit}")

if [ "$firmware" != "$published" ] && [ "$firmware" != "$version" ]; then
	fail "FIRMWARE_VERSION is $firmware: set it to $version if the firmware changed since $published, or to $published if not"
fi

mkdir -p "$out/published"
awk -v v="$version" '/^## \[/ { p = index($0, "[" v "]") } p && !/^## \[/' "$root/CHANGELOG.md" > "$out/notes.md"
grep -q '[^[:space:]]' "$out/notes.md" || fail "CHANGELOG.md has no notes for $version"
line="Carries firmware $firmware."
[ "$(grep -m1 '[^[:space:]]' "$out/notes.md")" = "$line" ] ||
	fail "CHANGELOG.md's notes for $version have to start with the line: $line"

gh release download "v$published" --dir "$out/published" --pattern "spare-dongle*-$published-*.uf2" --clobber
if [ "$published" = 0.18.0 ]; then
	for file in "$out/published/spare-dongle-$published"-*.uf2; do
		mv "$file" "$out/published/spare-dongle-firmware-${file##*/spare-dongle-}"
	done
fi

echo "version=$version"
echo "published=$published"
echo "published_commit=$published_commit"
"$root/tools/firmware-versions.sh"
