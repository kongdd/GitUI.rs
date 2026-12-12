#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

identity=889212A448F34BC42B2424035BB9485DE4942F52
security find-identity -v -p codesigning | grep -F "$identity \"KongDD Code Signing\""
cargo build --release --locked -p herdr-gitui --target-dir target

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/GitUI for Herdr.app"
package="target/herdr-gitui-macOS-$(uname -m)"
osacompile -o "$app" herdr/installer.applescript
plist="$app/Contents/Info.plist"
plutil -replace CFBundleIdentifier -string io.github.kongdd.gitui.herdr "$plist"
if plutil -extract CFBundleIconName raw "$plist" >/dev/null 2>&1; then
    plutil -remove CFBundleIconName "$plist"
fi
# Keep the standalone download small: the installer only needs a Finder icon.
rm -f "$app/Contents/Resources/Assets.car"
./scripts/build-icon.sh "$app/Contents/Resources/applet.icns" 128
cp target/release/herdr-gitui "$app/Contents/MacOS/"

sign() {
    codesign --force --options runtime --sign "$identity" "$1"
    codesign --verify --strict "$1"
}

sign "$app/Contents/MacOS/herdr-gitui"
sign "$app"
ditto -c -k --keepParent "$app" "$package.zip"
hdiutil create -ov -srcfolder "$work" -volname 'GitUI for Herdr' -format UDZO "$package.dmg"
sign "$package.dmg"
hdiutil verify "$package.dmg"
