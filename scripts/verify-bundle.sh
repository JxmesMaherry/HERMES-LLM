#!/bin/bash
set -euo pipefail
[ "$#" -eq 2 ] || { echo 'Usage: verify-bundle.sh /path/Anamnesis.app /path/file.dmg' >&2; exit 1; }
app="$1"
dmg="$2"
[ -d "$app" ] && [ -s "$dmg" ]
version="$(node -p "require(process.argv[1]).version" "$(cd "$(dirname "$0")/.." && pwd)/package.json")"
plist="$app/Contents/Info.plist"
[ "$(/usr/libexec/PlistBuddy -c 'Print CFBundleName' "$plist")" = "Anamnesis" ]
[ "$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$plist")" = "$version" ]
[ "$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$plist")" = "com.jxmesmaherry.hermesllm" ]
[ -s "$app/Contents/Resources/infra/compose.yaml" ]
[ -s "$app/Contents/Resources/THIRD-PARTY-LICENSES.txt" ]
[ -s "$app/Contents/Resources/LICENSE" ]
[ -s "$app/Contents/Resources/RESTIC-LICENSE.txt" ]
[ -x "$app/Contents/MacOS/restic" ]
"$app/Contents/MacOS/restic" version
executable="$(/usr/libexec/PlistBuddy -c 'Print CFBundleExecutable' "$app/Contents/Info.plist")"
[ -x "$app/Contents/MacOS/$executable" ]
[ "$("$app/Contents/MacOS/$executable" --vault-protocol)" = HERMES_VAULT_CLI_V1 ]
file "$app/Contents/MacOS/$executable"
strings_file="$(mktemp)"
trap 'rm -f "$strings_file"' EXIT
strings "$app/Contents/MacOS/$executable" > "$strings_file"
grep -q 'index\.html' "$strings_file" || { echo 'Embedded frontend index missing' >&2; exit 1; }
codesign --verify --deep --strict "$app"
hdiutil verify "$dmg"
echo 'Verified app executable, embedded frontend index, bundled Compose resource, signature integrity and DMG.'
