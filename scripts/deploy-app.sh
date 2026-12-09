#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

app=/Applications/GitUI.app

app_running() {
    pgrep -q -u "$(id -u)" -f '^/Applications/GitUI[.]app/Contents/MacOS/gitui-rs($| )'
}

quit_installed_app() {
    app_running || return 0
    osascript -l JavaScript - "$app" <<'JXA'
ObjC.import('AppKit');
function run([path]) {
    const apps = $.NSRunningApplication.runningApplicationsWithBundleIdentifier('io.github.kongdd.gitui');
    for (let i = 0; i < apps.count; i++) {
        const app = apps.objectAtIndex(i);
        if (ObjC.unwrap(app.bundleURL.path) === path) app.terminate;
    }
}
JXA
    attempts=0
    while app_running; do
        if [ "$attempts" -ge 10 ]; then
            echo 'GitUI is still running. Quit it before deploying.' >&2
            return 1
        fi
        sleep 1
        attempts=$((attempts + 1))
    done
}

./scripts/build-app.sh "$@"
quit_installed_app
ditto target/GitUI.app "$app"
codesign --verify --strict "$app"
launcher="$HOME/.local/bin/gitui"
mkdir -p "$(dirname "$launcher")"
if [ ! -e "$launcher" ] && [ ! -L "$launcher" ]; then
    ln -s "$app/Contents/Resources/gitui" "$launcher"
fi
open "$app"
