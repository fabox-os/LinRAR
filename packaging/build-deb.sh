#!/bin/sh
# Build target/linrar_<version>_<arch>.deb
# Set MAINTAINER="Name <mail>" before publishing the package.
set -eu
umask 022

here=$(cd "$(dirname "$0")" && pwd)
top=$here/..
cd "$top"
# BUILD_DIR names programs that are already built
[ -n "${BUILD_DIR:-}" ] || cargo build --release

version=$(sed -n 's/^version = "\(.*\)\.0"/\1/p' Cargo.toml | head -1)
arch=$(dpkg --print-architecture)
maintainer=${MAINTAINER:-"LinRAR local build <root@localhost>"}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
stage=$work/pkg
chmod 755 "$work"

DESTDIR=$stage PREFIX=/usr "$here/install.sh" >/dev/null
strip "$stage/usr/bin/linrar" "$stage/usr/bin/linrar-cli"

doc=$stage/usr/share/doc/linrar
mkdir -p "$doc" "$stage/DEBIAN" "$work/debian"
{
    cat <<'NOTICE'
LinRAR is under the GNU GPL version 3; see /usr/share/common-licenses/GPL-3.
It is a Rust port of 7-Zip. 7-Zip is Copyright (C) 1999-2026 Igor Pavlov,
under the GNU LGPL; see
/usr/share/common-licenses/LGPL-2.1).

RAR archives are read with the unRAR source code. Its licence allows use to
handle RAR archives, but the code may not be used to develop a RAR-compatible
compressor.

The Noto Sans fonts built into the window program are Copyright Google and
others, under the SIL Open Font License 1.1 (https://openfontlicense.org).

Libraries built into the programs, with their licences:

NOTICE
    cargo metadata --format-version 1 --filter-platform "$(rustc -vV | sed -n 's/^host: //p')" \
        | python3 -I -c 'import json,sys
for p in sorted(json.load(sys.stdin)["packages"], key=lambda p: p["name"]):
    if p["name"] != "linrar":
        print(" ", p["name"], p["version"], "-", p["license"] or "see its licence file")'
} > "$doc/copyright"
chmod 644 "$doc/copyright"
gzip -9n "$stage"/usr/share/man/man1/*.1
printf 'linrar (%s) unstable; urgency=low\n\n  * Local build.\n\n -- %s  %s\n' "$version" "$maintainer" "$(date -R)" \
    | gzip -9n > "$doc/changelog.gz"

# libraries the programs link against...
: > "$work/debian/control"
linked=$(cd "$work" && dpkg-shlibdeps -O pkg/usr/bin/linrar pkg/usr/bin/linrar-cli 2>/dev/null | sed -n 's/^shlibs:Depends=//p')
# ...and the ones the window system code loads at run time
# python3-nautilus gives GNOME Files the right-click menu; other desktops have theirs
loaded="python3-nautilus, libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libx11-6, libxcursor1, libxi6, libxrandr2"

cat > "$stage/DEBIAN/control" <<CONTROL
Package: linrar
Version: $version
Architecture: $arch
Maintainer: $maintainer
Installed-Size: $(du -sk "$stage/usr" | cut -f1)
Depends: $linked, $loaded
Recommends: xdg-utils, xdg-desktop-portal | zenity, fontconfig, fonts-noto-cjk
Suggests: nemo-python, python3-caja
Section: utils
Priority: optional
Description: archive manager, a Rust port of 7-Zip
 Creates and edits 7z, zip and tar archives and reads many more formats,
 from a window (linrar) or the command line (linrar-cli).
CONTROL

mkdir -p target
out=target/linrar_${version}_${arch}.deb
dpkg-deb --root-owner-group --build "$stage" "$out" >/dev/null
echo "$out"
