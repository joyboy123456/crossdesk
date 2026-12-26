#!/usr/bin/env bash
# Trusted publishing node: never run checked-out scripts here.
set -euo pipefail
repo=joyboy123456/crossdesk
export GH_REPO="$repo"
[[ "$REVISION" =~ ^[0-9a-f]{40}$ && "$BUILD_NUMBER" =~ ^[0-9]+$ ]]
case "$1" in
macos)
    key="$BUILD_NUMBER-$REVISION-$(date +%s)"
    gh workflow run release.yml --ref main -f "request_id=$key" -f "commit=$REVISION" -f "fast=$FAST"
    for i in {1..36}; do
        id=$(gh run list --workflow release.yml --event workflow_dispatch --limit 50 \
            --json databaseId,displayTitle --jq ".[] | select(.displayTitle == \"CrossDesk macOS $key\") | .databaseId")
        [[ -z "$id" ]] || break
        sleep 5
    done
    [[ "$id" =~ ^[0-9]+$ ]] || { echo 'Cannot identify dispatched run'; exit 1; }
    echo "https://github.com/$repo/actions/runs/$id"
    while :; do
        result=$(gh run view "$id" --json status,conclusion --jq 'if .status == "completed" then .conclusion else "waiting" end')
        [[ "$result" == waiting ]] || break
        sleep 20
    done
    [[ "$result" == success ]] || { echo "macOS: $result"; exit 1; }
    gh run download "$id" --name crossdesk-macos-universal --dir mac
    [[ "$(cat mac/commit.txt)" == "$REVISION" ]]
    mkdir -p dist
    cp mac/CrossDesk-macos-universal.{zip,dmg} dist/
    ;;
release)
    [[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
    files=()
    if [[ "$WINDOWS" == true ]]; then files+=(CrossDesk-Setup-x86_64.exe crossdesk-windows-x86_64.zip); fi
    if [[ "$LINUX" == true ]]; then files+=(CrossDesk-linux-amd64.{deb,tar.gz}); fi
    if [[ "$ARM64" == true ]]; then files+=(CrossDesk-linux-arm64.{deb,tar.gz}); fi
    if [[ "$MACOS" == true ]]; then files+=(CrossDesk-macos-universal.{zip,dmg}); fi
    (( ${#files[@]} > 0 ))
    for file in "${files[@]}"; do
        [[ -f "$file" && -s "$file" && ! -L "$file" ]] || exit 1
    done
    sha256sum "${files[@]}" > SHA256SUMS.txt
    sha256sum -c SHA256SUMS.txt
    if [[ "$PUBLISH" == true ]]; then
        tag="preview-$VERSION-$BUILD_NUMBER"
        flags=(--prerelease --latest=false)
        if [[ "$STABLE" == true ]]; then
            tag="v$VERSION"
            flags=(--latest)
        fi
        [[ "$(gh api "repos/$repo/commits/$REVISION" --jq .sha)" == "$REVISION" ]]
        [[ -z "$(gh api "repos/$repo/git/matching-refs/tags/$tag" --jq ".[] | select(.ref == \"refs/tags/$tag\") | .ref")" ]]
        gh release create "$tag" "${files[@]}" SHA256SUMS.txt --target "$REVISION" "${flags[@]}" \
            --title "CrossDesk $VERSION · Jenkins #$BUILD_NUMBER" \
            --notes "Built from $REVISION. Verify downloads with SHA256SUMS.txt. Windows packages are unsigned. macOS builds are ad-hoc signed, not notarized."
    fi
    ;;
*) exit 2 ;;
esac
