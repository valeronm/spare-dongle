#!/usr/bin/env bash
# Usage: pack-windows-app.sh <release-dir> <out>. Writes the Windows app's release archive into
# <out>, from the folder Cargo built the app in. Exits non-zero unless Microsoft's files in it are
# those windows-runtime.sha256 lists. Reads which of Microsoft's packages the build
# unpacked under LOCALAPPDATA, which a run outside Windows has to set.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
release=$1
out=$(cd "$2" && pwd)
licenses=$root/app-windows/data/licenses
runtime=$root/tools/windows-runtime.sha256
name=spare-dongle-app-$("$root/tools/version.sh")-x86_64-windows

fail() {
	echo "$1" >&2
	exit 1
}

for file in spare-dongle-app-windows.exe Microsoft.ui.xaml.dll; do
	[ -f "$release/$file" ] || fail "$release has no $file"
done

packages() {
	(cd "$1" && printf '%s\n' */)
}

# The setup unpacks each of Microsoft's packages into a folder of its name and version, without the
# license, and keeps the folders of earlier versions.
unpacked=$LOCALAPPDATA/windows-reactor-setup/temp/v1
used=$(packages "$unpacked")
[ "$used" = "$(packages "$licenses")" ] ||
	fail "$licenses does not match the packages in $unpacked. Replace the texts, or delete the folders of versions no longer used:
$used"

tmp=$(mktemp -d)
trap 'rm -rf "${tmp:?}"' EXIT
folder=$tmp/$name
mkdir "$folder"
for entry in "$release"/*; do
	case ${entry##*/} in
	build | deps | examples | incremental | *.exe | *.d | *.pdb | *.rlib) ;;
	*) cp -R "$entry" "$folder" ;;
	esac
done

# Windows' sha256sum marks each file with a star.
(cd "$folder" && find . -type f -exec sha256sum {} +) |
	sed 's|^\([0-9a-f]*\) [ *]\./|\1  |' | LC_ALL=C sort -k 2 >"$tmp/runtime"
diff --strip-trailing-cr "$runtime" "$tmp/runtime" ||
	fail "Microsoft's files in $release do not match $runtime. After a deliberate change of their version, replace its lines with those marked >."

cp "$release/spare-dongle-app-windows.exe" "$folder/SpareDongle.exe"
cp "$root/LICENSE" "$folder"
cp -R "$licenses" "$folder"

rm -f "$out/$name.zip"
# Git Bash comes without zip, and GitHub's Windows machine has 7z.
if command -v 7z >/dev/null; then
	(cd "$tmp" && 7z a "$out/$name.zip" "$name")
else
	(cd "$tmp" && zip -qr "$out/$name.zip" "$name")
fi
