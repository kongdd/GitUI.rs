#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

: "${SIGN_IDENTITY:?Select a 40-character signing fingerprint with security find-identity -v -p codesigning}"
security find-identity -v -p codesigning |
    awk -v id="$SIGN_IDENTITY" 'length(id) == 40 && $2 == id { found = 1 } END { exit !found }'

APP=target/GitUI.app
cargo build --locked --release --target-dir target
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/gitui-rs "$APP/Contents/MacOS/"
cp packaging/Info.plist "$APP/Contents/"
install -m 755 scripts/gitui "$APP/Contents/Resources/gitui"
./scripts/build-icon.sh "$APP/Contents/Resources/GitUI.icns"
codesign --force --options runtime --sign "$SIGN_IDENTITY" "$APP"
codesign --verify --strict "$APP"
codesign -d -r- "$APP"
