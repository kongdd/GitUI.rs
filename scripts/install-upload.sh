#!/bin/sh
# Executed on the destination Mac by install-remote.sh.
set -eu
dir=$1
app=/Applications/GitUI.app

verify() {
    codesign --verify --strict -R='certificate leaf = H"889212A448F34BC42B2424035BB9485DE4942F52"' "$1"
}

extract_app() (
    mkdir -p "$dir/mount"
    hdiutil attach -nobrowse -readonly -mountpoint "$dir/mount" "$1" >/dev/null
    trap 'hdiutil detach "$dir/mount" -quiet' EXIT
    ditto "$dir/mount/GitUI.app" "$2"
    verify "$2"
)

cleanup() {
    if [ -d "$stage/previous.app" ]; then
        echo "Backup: $stage/previous.app" >&2
    else
        rm -rf "$stage"
    fi
}

install_app() (
    verify "$1"
    hdiutil verify "$1"
    stage=$(mktemp -d /Applications/.gitui.XXXXXXXX)
    trap 'cleanup' EXIT
    extract_app "$1" "$stage/GitUI.app"

    [ ! -L "$app" ] || exit 1
    if [ -d "$app" ]; then
        osascript -e 'if application "GitUI" is running then tell application "GitUI" to quit'
        mv "$app" "$stage/previous.app"
    fi
    if mv "$stage/GitUI.app" "$app" && verify "$app" && open "$app"; then
        rm -rf "$stage/previous.app"
    else
        if [ -d "$app" ]; then mv "$app" "$stage/failed.app"; fi
        if [ -d "$stage/previous.app" ]; then mv "$stage/previous.app" "$app"; fi
        exit 1
    fi
)

code=$(command -v code || echo "/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code")
for index in $(seq 1 "$2"); do
    if [ -f "$dir/$index.dmg" ]; then
        install_app "$dir/$index.dmg"
    else
        "$code" --install-extension "$dir/$index.vsix" --force
    fi
done
