#!/usr/bin/env bash
# Runs only on the publishing agent. Never source or execute build artifacts.
set -euo pipefail
repo=joyboy123456/crossdesk
setup=CrossDesk-Setup-x86_64.exe
zip=crossdesk-windows-x86_64.zip
source="CrossDesk-windows-build-$BUILD_NUMBER-source.tar.gz"
version=$(cat version.txt)
base=$(cat base.txt)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && "$base" =~ ^[a-f0-9]{40}$ ]]
tag="windows-$version-build.$BUILD_NUMBER"
for file in "$setup" "$zip" "$source"; do
    test -f "$file" && test ! -L "$file" || exit 1
    grep -Fxq "$(sha256sum "$file")" SHA256SUMS-release.txt
done
test "$(gh api "repos/$repo/commits/$base" --jq .sha)" = "$base"
notes="Windows x64 preview built by Jenkins #$BUILD_NUMBER.
Quit CrossDesk from the tray before upgrading with $setup. Portable ZIP: $zip.
The packages are unsigned. Verify downloads with SHA256SUMS-release.txt.
The tag points to the base commit $base. Use $source for the exact build snapshot, including workspace changes."
gh release create "$tag" "$setup" "$zip" "$source" SHA256SUMS-release.txt \
    --repo "$repo" --target "$base" --prerelease --latest=false \
    --title "CrossDesk $version - Windows x64 #$BUILD_NUMBER" --notes "$notes"
