#!/usr/bin/env bash
set -euo pipefail
cargo build --locked --release --bin crossdesk --target aarch64-apple-darwin --target x86_64-apple-darwin
bash scripts/makeicns.sh
app=target/bundle/CrossDesk.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" target/dist
lipo -create target/{aarch64,x86_64}-apple-darwin/release/crossdesk -output "$app/Contents/MacOS/crossdesk"
lipo "$app/Contents/MacOS/crossdesk" -verify_arch arm64 x86_64
cp target/icon.icns target/menubar-template.png "$app/Contents/Resources/"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>CrossDesk</string>
<key>CFBundleExecutable</key><string>crossdesk</string>
<key>CFBundleIdentifier</key><string>app.crossdesk.CrossDesk</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>icon.icns</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleShortVersionString</key><string>$version</string>
$(cat build-aux/macos-lsui-element.plist)
</dict></plist>
EOF
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ditto -c -k --keepParent "$app" target/dist/CrossDesk-macos-universal.zip

# Only the DMG needs the Applications shortcut. Stage just this build.
staging=$(mktemp -d target/crossdesk-dmg.XXXXXX)
trap 'rm -rf "$staging"' EXIT
ditto "$app" "$staging/CrossDesk.app"
ln -s /Applications "$staging/Applications"
hdiutil create -ov -volname CrossDesk -srcfolder "$staging" -format UDZO target/dist/CrossDesk-macos-universal.dmg
hdiutil verify target/dist/CrossDesk-macos-universal.dmg
git rev-parse HEAD > target/dist/commit.txt
