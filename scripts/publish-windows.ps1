# Publish only the selected, verified Jenkins build. Never replace an existing release.
param(
    [Parameter(Mandatory)][ValidateRange(1, 2147483647)][int]$Number,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{40}$')][string]$BaseCommit,
    [string]$ReleaseNotes,
    [switch]$CheckOnly
)
$ErrorActionPreference = 'Stop'
$repo = 'joyboy123456/crossdesk'
$out = "target/windows/$Number"
$setup = 'CrossDesk-Setup-x86_64.exe'
$zip = 'crossdesk-windows-x86_64.zip'
$source = "CrossDesk-windows-build-$Number-source.tar.gz"
$manifest = "$out/SHA256SUMS-release.txt"
$checksums = Get-Content -LiteralPath "$out/SHA256SUMS.txt"
$lines = foreach ($name in $setup, $zip, $source) {
    $sha = (Get-FileHash -LiteralPath "$out/$name" -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($name -ne $source -and $checksums -notcontains "$sha  $name") {
        throw "Checksum mismatch: $name"
    }
    "$sha  $name"
}
$version = (Get-Item -LiteralPath "$out/$setup").VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Unexpected installer version' }
$tag = "windows-$version-build.$Number"
$notes = @"
Windows x64 preview, built by Jenkins #$Number.

- Install or upgrade with **$setup** after quitting CrossDesk from the tray.
- For portable use, extract **$zip**. The binaries are unsigned.
- Verify the downloads using **SHA256SUMS-release.txt**.

The tag points to the base commit $BaseCommit. This build includes local changes. Use **$source** for the corresponding source, not the automatic GitHub source archives.
"@
if ($ReleaseNotes) { $notes += "`n`n$ReleaseNotes" }
$lines | Set-Content -LiteralPath "$manifest" -Encoding ascii
if ($CheckOnly) { Write-Host "Verified $repo $tag"; return }

$existing = gh api "repos/$repo/git/matching-refs/tags/$tag" --jq '.[].ref'
if ($LASTEXITCODE -ne 0) { throw 'Unable to check release tags' }
if ($existing -contains "refs/tags/$tag") { throw "Tag already exists: $tag" }
gh release create "$tag" "$out/$setup" "$out/$zip" "$out/$source" "$manifest" `
    --repo "$repo" --target "$BaseCommit" --prerelease --latest=false `
    --title "CrossDesk $version - Windows x64 #$Number" --notes "$notes"
if ($LASTEXITCODE -ne 0) { throw "Release failed. Check GitHub drafts before retrying $tag." }
