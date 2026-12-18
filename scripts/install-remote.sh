#!/bin/sh
# Usage: ./scripts/install-remote.sh <host> [GitUI.dmg ...] [extension.vsix ...]
set -eu
cd "$(dirname "$0")/.."

host=${1:?Usage: $0 <host> [file ...]}
shift
[ $# -gt 0 ] || set -- target/GitUI-local-arm64.dmg
for file; do
    [ -f "$file" ] || { echo "Missing $file" >&2; exit 1; }
    case "$file" in *.dmg|*.vsix) ;; *) echo "Unsupported file: $file" >&2; exit 1 ;; esac
done

# Never interpolate local filenames into remote shell commands.
dir=$(ssh -- "$host" 'mktemp -d /tmp/gitui-install.XXXXXXXX')
case "$dir" in /tmp/gitui-install.????????) ;; *) exit 1 ;; esac
case "${dir#/tmp/gitui-install.}" in *[!a-zA-Z0-9]*) exit 1 ;; esac
trap 'ssh -- "$host" "rm -rf -- $dir"' EXIT
index=0
for file; do
    index=$((index + 1))
    target=$dir/$index.${file##*.}
    hash=$(shasum -a 256 < "$file")
    scp -q -- "$file" "$host:$target"
    printf '%s  %s\n' "${hash%% *}" "$target" | ssh -- "$host" 'shasum -a 256 -c -'
done

ssh -- "$host" sh -s -- "$dir" "$#" < scripts/install-upload.sh
