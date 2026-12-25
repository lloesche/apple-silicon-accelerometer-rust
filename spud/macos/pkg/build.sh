#!/bin/bash
# Builds the installer from the built programs.
#
#   build.sh FOLDER_OF_THE_PROGRAMS VERSION     makes FOLDER/spud-VERSION.pkg
#
# For other people's Macs it has to be signed, and checked by Apple:
#
#   SIGN_PROGRAM="Developer ID Application: ..."   signs the programs
#   SIGN_PKG="Developer ID Installer: ..."         signs the installer
#   NOTARY=PROFILE    sends it to Apple, with the login stored under this name
#                     by `xcrun notarytool store-credentials PROFILE`
#
# Without them the installer is for trying out on this Mac.
set -euo pipefail

built="$1" version="$2"
here="$(cd "$(dirname "$0")" && pwd)"
pkg="$built/spud-$version.pkg"

fail() {
	echo "$*" >&2
	exit 1
}

if [ -n "${SIGN_PROGRAM:-}${SIGN_PKG:-}${NOTARY:-}" ]; then
	[ -n "${SIGN_PROGRAM:-}" ] && [ -n "${SIGN_PKG:-}" ] ||
		fail "a signed installer takes both SIGN_PROGRAM and SIGN_PKG"
fi

# macOS clears the temporary folder by itself.
work="$(mktemp -d "${TMPDIR:-/tmp}/spud-pkg.XXXXXX")"
home="$work/spud" scripts="$work/scripts" resources="$work/resources"
app="$home/spud (SPU Daemon).app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$scripts" "$resources"

cp "$here/Info.plist" "$app/Contents"
for key in CFBundleShortVersionString CFBundleVersion; do
	plutil -replace "$key" -string "$version" "$app/Contents/Info.plist"
done
cp "$here/icon.icns" "$app/Contents/Resources"
cp "$built/spud" "$app/Contents/MacOS"
cp "$built/spud-top" "$here/spud-uninstall" "$here/scripts/lib.sh" "$home"
(cd "$here/../../.." && python3 spud/macos/pkg/licenses.py) >"$home/THIRD-PARTY-LICENSES.txt"
# The scripts try spud before and after it is installed. Theirs is a bare one:
# the app's is only valid inside the app.
cp "$built/spud" "$here"/scripts/{lib.sh,preinstall,postinstall} "$here/../service.plist" "$scripts"
chmod 755 "$home" "$app" "$app/Contents" "$app/Contents"/{MacOS,Resources} "$app/Contents/MacOS/spud" \
	"$home"/{spud-top,spud-uninstall} "$scripts"/{spud,preinstall,postinstall}
chmod 644 "$home/lib.sh" "$home/THIRD-PARTY-LICENSES.txt" "$app/Contents/Info.plist" "$app/Contents/Resources/icon.icns"

# sign IDENTIFIER PATH: with "-", for this Mac only, unless told as whom.
sign() {
	local how=(--sign -)
	[ -z "${SIGN_PROGRAM:-}" ] || how=(--options runtime --timestamp --sign "$SIGN_PROGRAM")
	codesign --force --identifier "$1" "${how[@]}" "$2"
	codesign --verify --strict "$2"
}
sign local.spud "$app"
sign local.spud "$scripts/spud"
sign local.spud-top "$home/spud-top"

cp "$here"/resources/*.html "$here/../../../LICENSE" "$resources"
sed "s/VERSION/$version/" "$here/distribution.xml" >"$work/distribution.xml"

# Otherwise the installer puts the app where it finds another copy of it, and
# keeps a newer one.
pkgbuild --quiet --analyze --root "$home" "$work/components.plist"
for key in BundleIsRelocatable BundleIsVersionChecked; do
	plutil -replace "0.$key" -bool false "$work/components.plist"
done

pkgbuild --quiet --root "$home" --component-plist "$work/components.plist" --scripts "$scripts" --ownership recommended \
	--identifier local.spud.pkg --version "$version" --install-location "/Library/Application Support/spud" \
	"$work/component.pkg"
signed=()
[ -z "${SIGN_PKG:-}" ] || signed=(--sign "$SIGN_PKG" --timestamp)
productbuild --quiet --distribution "$work/distribution.xml" --resources "$resources" \
	--package-path "$work" ${signed[@]+"${signed[@]}"} "$work/spud.pkg"

if [ -n "${NOTARY:-}" ]; then
	xcrun notarytool submit "$work/spud.pkg" --keychain-profile "$NOTARY" --wait |
		tee "$work/notary.log"
	grep -q 'status: Accepted' "$work/notary.log" || fail "Apple did not accept it"
	xcrun stapler staple "$work/spud.pkg"
fi
# Copied next to it first, then in place at once.
cp "$work/spud.pkg" "$pkg.new"
mv -f "$pkg.new" "$pkg"

echo "Built $pkg"
if [ -z "${SIGN_PKG:-}" ]; then
	echo "It is not signed: macOS will warn about it, and refuse it if downloaded."
elif [ -z "${NOTARY:-}" ]; then
	echo "Apple has not checked it: macOS will refuse it if downloaded."
fi
