# Native Windows alternative to the Linux cross-build, also used by GitHub Releases.
$ErrorActionPreference = 'Stop'
$nsis = "${env:ProgramFiles(x86)}/NSIS/makensis.exe"
if (!(Test-Path "$nsis")) { $nsis = (Get-Command makensis.exe).Source }
$metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Cargo metadata failed' }
$version = ($metadata.packages | Where-Object name -eq 'lan-mouse').version
$bin = Join-Path $metadata.target_directory 'release'
$out = "$PWD/target/windows/native"
$setup = 'CrossDesk-Setup-x86_64.exe'
$zip = 'crossdesk-windows-x86_64.zip'
cargo build --locked --release --bins
if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }
New-Item -ItemType Directory -Force -Path "$out" | Out-Null
Copy-Item "$bin/crossdesk.exe" "$out/CrossDesk.exe"
Compress-Archive -Path "$out/CrossDesk.exe","$bin/lan-mouse.exe","LICENSE" -DestinationPath "$out/$zip" -Force
& $nsis /V2 /INPUTCHARSET UTF8 "/DVERSION=$version" "/DSOURCE_DIR=$PWD" "/DBINARY_DIR=$bin" "/DOUTFILE=$out/$setup" "build-aux/windows-installer.nsi"
if ($LASTEXITCODE -ne 0) { throw 'NSIS failed' }
@($setup, $zip) | ForEach-Object {
    "$((Get-FileHash "$out/$_" -Algorithm SHA256).Hash.ToLowerInvariant())  $_"
} | Set-Content -Encoding ascii "$out/SHA256SUMS.txt"
Write-Host "Windows packages: $out"
