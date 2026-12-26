#!/usr/bin/env bash
# Cross-compile in the Linux build agent. Only the GUI feature is needed on Windows.
set -euo pipefail
target=x86_64-pc-windows-gnu
bin="${CARGO_TARGET_DIR:-$PWD/target}/$target/release"
out="$PWD/target/windows"
mkdir -p "$out"
version=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c '
import json, sys
print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "lan-mouse"))
')
echo "$version" > "$out/version.txt"
cargo build --locked --release --bins --no-default-features --features gui --target "$target"
for exe in crossdesk lan-mouse; do
    imports=$(x86_64-w64-mingw32-objdump -p "$bin/$exe.exe")
    grep -q 'file format pei-x86-64' <<< "$imports"
    if grep -Ei 'DLL Name: (libgcc|libwinpthread|libstdc\+\+)' <<< "$imports"; then
        echo "Unexpected MinGW runtime dependency" >&2
        exit 1
    fi
done
install -m 755 "$bin/crossdesk.exe" "$out/CrossDesk.exe"
zip -qj "$out/crossdesk-windows-x86_64.zip" "$out/CrossDesk.exe" "$bin/lan-mouse.exe" LICENSE
unzip -tq "$out/crossdesk-windows-x86_64.zip"
makensis -V2 -INPUTCHARSET UTF8 "-DVERSION=$version" "-DSOURCE_DIR=$PWD" \
    "-DBINARY_DIR=$bin" "-DOUTFILE=$out/CrossDesk-Setup-x86_64.exe" build-aux/windows-installer.nsi
(cd "$out" && sha256sum CrossDesk-Setup-x86_64.exe crossdesk-windows-x86_64.zip > SHA256SUMS.txt)
