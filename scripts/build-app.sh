#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

build_app() {
    case "$#:${1-}" in
        0:|1:--trial) set -- --features trial ;;
        1:--no-trial) set -- ;;
        *) echo "Usage: $0 [--trial|--no-trial]" >&2; return 2 ;;
    esac

    : "${SIGN_IDENTITY:?Select a 40-character signing fingerprint with security find-identity -v -p codesigning}"
    security find-identity -v -p codesigning |
        awk -v id="$SIGN_IDENTITY" 'length(id) == 40 && $2 == id { found = 1 } END { exit !found }'

    app=target/GitUI.app
    cargo build --locked --release --target-dir target "$@"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp target/release/gitui target/release/gitui-rs "$app/Contents/MacOS/"
    cp assets/Info.plist "$app/Contents/"
    # Keep existing external links to the launcher working.
    ln -sfn ../MacOS/gitui "$app/Contents/Resources/gitui"
    ./scripts/build-icon.sh "$app/Contents/Resources/GitUI.icns"
    codesign --force --options runtime --sign "$SIGN_IDENTITY" "$app/Contents/MacOS/gitui"
    codesign --force --options runtime --sign "$SIGN_IDENTITY" "$app"
    codesign --verify --strict "$app"
    codesign -d -r- "$app"
}

build_app "$@"
