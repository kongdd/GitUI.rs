#!/bin/sh
set -eu

output=${1:?Usage: build-icon.sh output.icns [max-size]}
max_size=${2:-512}
svg="$(dirname "$0")/../assets/GitUI.svg"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

iconset="$work/GitUI.iconset"
mkdir "$iconset"
sips -s format png "$svg" --out "$work/GitUI.png" >/dev/null

for size in 16 32 128 256 512; do
    [ "$size" -le "$max_size" ] || break
    name="$iconset/icon_${size}x${size}"
    sips -Z "$size" "$work/GitUI.png" --out "$name.png" >/dev/null
    sips -Z "$((size * 2))" "$work/GitUI.png" --out "$name@2x.png" >/dev/null
done

iconutil -c icns "$iconset" -o "$output"
