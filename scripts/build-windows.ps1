# Run from the repository root. Include local Rust edits without uploading .git or target.
param(
    [ValidatePattern('^[a-zA-Z0-9][a-zA-Z0-9_.-]*$')][string]$Builder = 'sandcf',
    [switch]$ShowFolder,
    [switch]$Publish
)
$ErrorActionPreference = 'Stop'
$baseCommit = git rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $baseCommit -notmatch '^[0-9a-f]{40}$') { throw 'Cannot identify base commit' }
$publishFlag = $Publish.IsPresent.ToString().ToLowerInvariant()
$archive = 'target/windows-source.tar.gz'
New-Item -ItemType Directory -Force -Path "target" | Out-Null
$files = git ls-files --cached --others --exclude-standard -- 'build.rs' 'src/*.rs' '*/src/*.rs' '*/build.rs' 'Cargo.toml' '*/Cargo.toml' 'Cargo.lock' 'LICENSE' 'build-aux/windows-installer.nsi' 'scripts/package-windows.sh'
if ($LASTEXITCODE -ne 0 -or !($files -contains 'Cargo.lock')) { throw 'Run from the CrossDesk repo root' }
tar -czf "$archive" -- $files
if ($LASTEXITCODE -ne 0) { throw 'Source archive failed' }
$hash = (Get-FileHash "$archive" -Algorithm SHA256).Hash.ToLowerInvariant()
scp "$archive" "${Builder}:crossdesk-ci/source/$hash"
if ($LASTEXITCODE -ne 0) { throw 'Source upload failed' }
$number = ssh -o ServerAliveInterval=30 "$Builder" "bash crossdesk-ci/ops/build.sh $hash $baseCommit $publishFlag"
if ($LASTEXITCODE -ne 0 -or "$number" -notmatch '^[0-9]+$') { throw 'Jenkins build failed' }
$out = "target/windows/$number"
New-Item -ItemType Directory -Force -Path "$out" | Out-Null
scp "${Builder}:crossdesk-ci/out/$number/*" "$out/"
if ($LASTEXITCODE -ne 0) { throw 'Artifact download failed' }
$checksums = Get-Content "$out/SHA256SUMS.txt"
foreach ($file in 'CrossDesk-Setup-x86_64.exe', 'crossdesk-windows-x86_64.zip') {
    $digest = (Get-FileHash "$out/$file" -Algorithm SHA256).Hash
    if ($checksums -notcontains "$digest  $file") { throw "Invalid checksum: $file" }
}
Write-Host "Verified Windows artifacts: $((Resolve-Path "$out").Path)"
if ($Publish) {
    Write-Host "Published by Jenkins: https://github.com/joyboy123456/crossdesk/releases"
}
if ($ShowFolder) { Invoke-Item "$out" }
