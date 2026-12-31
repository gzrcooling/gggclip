#!/usr/bin/env bash
# Run on a macOS desktop. The only eligible destination is this disposable app.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d "${TMPDIR:-/tmp}/gggclip-drop.XXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
bundle="test.invalid.gggclip.drop.$(uuidgen)"
app="$tmp/Fixture.app/Contents"
mkdir -p "$app/MacOS"
cat > "$app/Info.plist" <<PLIST
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>DropFixture</string>
  <key>CFBundleIdentifier</key><string>$bundle</string>
  <key>CFBundleName</key><string>DropFixture</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSUIElement</key><true/>
</dict></plist>
PLIST

sed "s/^private let dingBundle = \"com\\.alibaba\\.DingTalkMac\"$/private let dingBundle = \"$bundle\"/" \
  src-tauri/src/DingTalkDrop.swift > "$tmp/DingTalkDrop.swift"
if ! grep -Fqx "private let dingBundle = \"$bundle\"" "$tmp/DingTalkDrop.swift" ||
   grep -Fq 'com.alibaba.DingTalkMac' "$tmp/DingTalkDrop.swift"; then
  echo "Cannot isolate the test destination." >&2
  exit 1
fi
xcrun swiftc -swift-version 5 "$tmp/DingTalkDrop.swift" scripts/ding-drop-fixture.swift \
  -o "$app/MacOS/DropFixture"
# Launch in the background so the fixture never takes the user's focus.
# open returns the launch status, so also verify the fixture's success marker.
for scenario in native drop mixed outside; do
  /usr/bin/open -g -n -W --stdout "$tmp/$scenario.out" --stderr "$tmp/$scenario.err" "$tmp/Fixture.app" --args "$scenario"
  cat "$tmp/$scenario.out" "$tmp/$scenario.err"
  grep -Fqx "AppKit $scenario passed." "$tmp/$scenario.out" || exit 1
done
