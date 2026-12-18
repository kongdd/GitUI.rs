#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

app=/Applications/GitUI.app

app_running() {
    pgrep -u "$(id -u)" -fl '^/Applications/GitUI[.]app/Contents/MacOS/gitui(-rs)?($| )' |
        grep -qv ' --serve-ssh-checks$'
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

if [ -L "$app" ]; then
    echo "Refusing to replace a symlink: $app" >&2
    exit 1
fi
./scripts/build-app.sh "$@"
quit_installed_app
# Mirror the signed bundle so removed executables cannot survive an upgrade.
rsync -a --delete target/GitUI.app/ "$app/"
codesign --verify --strict "$app"
bin="$HOME/.local/bin"
mkdir -p "$bin"
for executable in Resources/gitui MacOS/gitui-launcher; do
    link="$bin/${executable##*/}"
    if [ ! -e "$link" ] && [ ! -L "$link" ]; then
        ln -s "$app/Contents/$executable" "$link"
    fi
done
open "$app"
