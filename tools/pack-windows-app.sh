#!/usr/bin/env bash
# Usage: pack-windows-app.sh <release-dir> <out>. Writes the Windows app's release archive into
# <out>, from the folder Cargo built the app in.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
release=$1
out=$(cd "$2" && pwd)
name=spare-dongle-app-$("$root/tools/version.sh")-x86_64-windows

fail() {
	echo "$1" >&2
	exit 1
}

for file in spare-dongle-app-windows.exe Microsoft.ui.xaml.dll; do
	[ -f "$release/$file" ] || fail "$release has no $file"
done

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
cp "$release/spare-dongle-app-windows.exe" "$folder/SpareDongle.exe"
cp "$root/LICENSE" "$folder"
[ -z "$(find "$folder" -iname screens.exe)" ] || fail "screens.exe is among the runtime's files"

rm -f "$out/$name.zip"
# Git Bash comes without zip, and GitHub's Windows machine has 7z.
if command -v 7z >/dev/null; then
	(cd "$tmp" && 7z a "$out/$name.zip" "$name")
else
	(cd "$tmp" && zip -qr "$out/$name.zip" "$name")
fi
