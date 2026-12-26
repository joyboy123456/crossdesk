#!/usr/bin/env bash
set -euo pipefail
umask 022
case "$1" in
    x86_64) debarch=amd64 ;;
    aarch64) debarch=arm64
        export PKG_CONFIG_ALLOW_CROSS=1
        export PKG_CONFIG_LIBDIR=/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig ;;
    *) exit 2 ;;
esac
target="$1-unknown-linux-gnu"
bin="${CARGO_TARGET_DIR:-$PWD/target}/$target/release"
out="$PWD/target/dist"
root="$PWD/target/linux-$1"
cargo build --release --locked --target "$target" --bins
version=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c '
import json,sys
print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="lan-mouse"))')
mkdir -p "$out" "$root/DEBIAN" "$root/usr/bin" "$root/usr/share/doc/crossdesk"
install -m755 "$bin/crossdesk" "$bin/lan-mouse" "$root/usr/bin/"
install -m644 LICENSE "$root/usr/share/doc/crossdesk/copyright"
readelf -h "$bin/crossdesk" | grep 'Machine:'
tar -czf "$out/CrossDesk-linux-$debarch.tar.gz" -C "$root/usr/bin" crossdesk lan-mouse -C "$PWD" LICENSE
cat > "$root/DEBIAN/control" <<EOF
Package: crossdesk
Version: $version
Architecture: $debarch
Maintainer: CrossDesk <noreply@github.com>
Depends: libc6 (>= 2.41), libgcc-s1, libx11-6, libxtst6, libxkbcommon0, libwayland-client0, libgl1, libegl1
Description: CrossDesk LAN keyboard and mouse sharing
EOF
dpkg-deb --root-owner-group --build "$root" "$out/CrossDesk-linux-$debarch.deb"
dpkg-deb --info "$out/CrossDesk-linux-$debarch.deb"
tar -tzf "$out/CrossDesk-linux-$debarch.tar.gz"
