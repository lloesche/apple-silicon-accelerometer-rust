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
mkdir -p "$home" "$scripts" "$resources"

cp "$built/spud" "$built/spud-top" "$here/spud-uninstall" "$here/scripts/lib.sh" "$home"
for name in spud spud-top; do
	if [ -n "${SIGN_PROGRAM:-}" ]; then
		codesign --force --options runtime --timestamp \
			--identifier "local.$name" --sign "$SIGN_PROGRAM" "$home/$name"
	fi
	codesign --verify --strict "$home/$name"
done
chmod 755 "$home" "$home"/{spud,spud-top,spud-uninstall}
chmod 644 "$home/lib.sh"

# preinstall tries this very program before it is installed.
cp "$home/spud" "$here"/scripts/{lib.sh,preinstall,postinstall} "$here/../service.plist" "$scripts"
chmod 755 "$scripts"/{preinstall,postinstall}

cp "$here"/resources/*.html "$here/../../../LICENSE" "$resources"
sed "s/VERSION/$version/" "$here/distribution.xml" >"$work/distribution.xml"

pkgbuild --quiet --root "$home" --scripts "$scripts" --ownership recommended \
	--identifier local.spud.pkg --version "$version" --install-location "/Library/Application Support/spud" \
	"$work/component.pkg"
sign=()
[ -z "${SIGN_PKG:-}" ] || sign=(--sign "$SIGN_PKG" --timestamp)
productbuild --quiet --distribution "$work/distribution.xml" --resources "$resources" \
	--package-path "$work" ${sign[@]+"${sign[@]}"} "$work/spud.pkg"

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
