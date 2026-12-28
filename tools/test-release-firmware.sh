#!/usr/bin/env bash
# Usage: test-release-firmware.sh. Runs release-check.sh and release-firmware.sh in repositories of
# its own, where scripts stand in for the firmware build and for gh.
set -euo pipefail

tools=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d)
trap 'rm -rf "${root:?}"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@localhost
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@localhost

mkdir "$root/bin"
cat > "$root/bin/gh" <<'EOS'
#!/usr/bin/env bash
set -euo pipefail
case "$1 $2" in
"release list") [ ! -e "$RELEASES/unreachable" ] && ls "$RELEASES" ;;
"release download")
	[ "$4 $6 $8" = "--dir --pattern --clobber" ]
	# shellcheck disable=SC2086
	(cd "$RELEASES/$3" && cp $7 "$5")
	;;
*) exit 1 ;;
esac
EOS
chmod +x "$root/bin/gh"
export PATH="$root/bin:$PATH"

current=''
fail() {
	printf 'FAILED: %s: %s\n' "$current" "$1" >&2
	sed 's/^/  | /' "$place/out" >&2
	exit 1
}

# Usage: commit <version> <firmware version> <firmware source>. The firmware version is - for a
# release from before FIRMWARE_VERSION.
commit() {
	printf '[workspace.package]\nversion = "%s"\n' "$1" > Cargo.toml
	if [ "$2" = - ]; then rm -f FIRMWARE_VERSION; else echo "$2" > FIRMWARE_VERSION; fi
	echo "$3" > source
	printf '# Changelog\n\n## [%s] - 2026-01-01\n\nCarries firmware %s.\n\n### Fixed\n\n- A fix.\n\n## [0.0.1] - 2025-01-01\n\nCarries firmware 0.0.1.\n' \
		"$1" "${2/#-/$1}" > CHANGELOG.md
	git add -A
	git commit -qm "$1"
}
# Usage: publish <version> <firmware file prefix>. Releases HEAD, with firmware built from it.
publish() {
	git tag "v$1"
	mkdir -p "$RELEASES/v$1"
	for name in one two; do
		BOARD=$name STAMP_VERSION='' STAMP_COMMIT='' tools/build-firmware.sh ncs "$place/built"
		cp "$place/built/zephyr/zephyr.uf2" "$RELEASES/v$1/$2-$name.uf2"
	done
}

# Starts a case in a repository whose release 0.18.0 has the old file names.
begin() {
	current=$1
	place=$(mktemp -d "$root/case.XXXXXX")
	: > "$place/out"
	export RELEASES=$place/releases
	mkdir -p "$RELEASES" "$place/repo/tools"
	cd "$place/repo"
	cp "$tools"/{version,firmware-versions,rust-version,release-check,release-firmware}.sh tools/
	printf 'rust = { version = "1" }\nNCS_VERSION = "v1"\nRELEASE_BOARDS = "one/soc two"\n' > mise.toml
	cat > tools/build-firmware.sh <<'EOS'
#!/usr/bin/env bash
set -euo pipefail
mkdir -p "$2/zephyr" "$2/build_commit"
version=${STAMP_VERSION:-$(cat FIRMWARE_VERSION 2>/dev/null || tools/version.sh)}
commit=${STAMP_COMMIT:-$(git rev-parse HEAD)}
echo "IMGIDENT ${BOARD%%/*} $version $commit $(cat source)" |
	tee "$2/zephyr/zephyr.bin" > "$2/zephyr/zephyr.uf2"
printf '#define BUILD_COMMIT_KNOWN true\n#define BUILD_COMMIT_DIRTY false\n' > "$2/build_commit/build_commit.h"
EOS
	chmod +x tools/build-firmware.sh
	git init -q
	commit 0.18.0 - old
	publish 0.18.0 spare-dongle-0.18.0
	printf '%s\n' "$current"
}

# Usage: release [<tag>]. What the release run does up to the files it ships, left in $place/ship.
release() {
	(
		tools/release-check.sh "$place/release" "$@" > "$place/outputs" || exit 1
		published=$(sed -n 's/^published=//p' "$place/outputs")
		published_commit=$(sed -n 's/^published_commit=//p' "$place/outputs")
		BOARDS=$(sed -n 's/^boards=//p' "$place/outputs") \
			tools/release-firmware.sh ncs "$place/release/published" "$published" "$published_commit" "$place/ship"
	) > "$place/out" 2>&1
}
ships() { release "$@" || fail "the release failed"; }
refuses() { ! release "$@" || fail "the release did not fail"; }
says() { grep -qF -- "$1" "$place/out" || fail "does not say: $1"; }
# Usage: shipped <firmware version> <release whose files they are> <their prefix there>.
shipped() {
	for name in one two; do
		cmp "$place/ship/spare-dongle-firmware-$1-$name.uf2" "$RELEASES/$2/$3-$name.uf2" ||
			fail "another file for $name"
	done
	[ "$(find "$place/ship" -type f | wc -l)" -eq 2 ] || fail "other files too"
}
# Usage: shipped_new <firmware version> <source>.
shipped_new() {
	for name in one two; do
		[ "$(cat "$place/ship/spare-dongle-firmware-$1-$name.uf2")" = \
			"IMGIDENT $name $1 $(git rev-parse HEAD) $2" ] || fail "not a new build for $name"
	done
}

begin "unchanged firmware ships the published files, under the new name"
commit 0.19.0 0.18.0 old
ships
shipped 0.18.0 v0.18.0 spare-dongle-0.18.0
grep -qx 'Carries firmware 0.18.0.' "$place/release/notes.md" || fail "wrong notes"
! grep -q '0\.0\.1' "$place/release/notes.md" || fail "notes of another release"
git tag v0.19.0
rm -r "$place/release" "$place/ship"
ships v0.19.0
shipped 0.18.0 v0.18.0 spare-dongle-0.18.0

begin "unchanged firmware ships again after a release that shipped it again"
commit 0.19.0 0.18.0 old
git tag v0.19.0
mkdir "$RELEASES/v0.19.0"
commit 0.20.0 0.18.0 old
ships
shipped 0.18.0 v0.18.0 spare-dongle-0.18.0

begin "changed firmware with its version raised is built"
commit 0.19.0 0.19.0 new
ships
shipped_new 0.19.0 new
publish 0.19.0 spare-dongle-firmware-0.19.0
commit 0.20.0 0.19.0 new
ships
shipped 0.19.0 v0.19.0 spare-dongle-firmware-0.19.0

begin "changed firmware without a raised version is refused"
commit 0.19.0 0.18.0 new
refuses
says "set FIRMWARE_VERSION to 0.19.0"

begin "a change since a release that is not published after its tag counts"
commit 0.19.0 0.19.0 new
git tag v0.19.0
commit 0.19.1 0.19.0 new
refuses
says "FIRMWARE_VERSION is 0.19.0"
commit 0.19.1 0.19.1 new
ships
shipped_new 0.19.1 new

begin "a raised version of unchanged firmware is refused"
commit 0.19.0 0.19.0 old
refuses
says "set FIRMWARE_VERSION back to 0.18.0"

begin "a firmware version of no release is refused"
for version in 0.17.0 0.18.1 0.20.0; do
	commit 0.19.0 "$version" new
	refuses
	says "FIRMWARE_VERSION is $version"
	says "0.19.0"
	says "0.18.0"
done

begin "a board the published release lacks needs a raised version"
sed -i.old 's/one\/soc two/one\/soc two three/' mise.toml
commit 0.19.0 0.18.0 old
refuses
says "three"
commit 0.19.0 0.19.0 old
ships
[ -f "$place/ship/spare-dongle-firmware-0.19.0-three.uf2" ] || fail "no file for three"

begin "notes that state another firmware, or none, are refused"
commit 0.19.0 0.18.0 old
for line in 'Carries firmware 0.19.0.' ''; do
	sed -i.old "5s/.*/$line/" CHANGELOG.md
	refuses
	says "Carries firmware 0.18.0."
done

begin "a tag of another version and a version without notes are refused"
commit 0.19.0 0.18.0 old
refuses v0.20.0
says "v0.20.0"
sed -i.old 's/0\.19\.0/0.19.1/' CHANGELOG.md
refuses
says "no notes for 0.19.0"

begin "a release list that can't be read stops the release"
commit 0.19.0 0.18.0 old
touch "$RELEASES/unreachable"
refuses
[ ! -d "$place/release" ] || fail "went on without it"

echo "all passed"
