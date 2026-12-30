#!/bin/sh
set -eu

catalog=src-tauri/gen/apple/Assets.xcassets/AppIcon.appiconset
test -f "$catalog/Contents.json"

# Isolate Tauri's multi-platform output from the desktop and Android projects.
output=$(mktemp -d)
trap 'rm -rf "$output"' EXIT
tauri icon src-tauri/icons/icon.png --output "$output/icons"
cp "$output"/icons/ios/*.png "$catalog/"
