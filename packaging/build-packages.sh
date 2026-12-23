#!/bin/sh
# Build the release packages into dist/: .deb, .rpm and the Arch package.
# Needs dpkg-deb, rpmbuild and makepkg (on Ubuntu: rpm makepkg
# pacman-package-manager libarchive-tools). A format whose tool is missing is skipped.
set -eu
umask 022

here=$(cd "$(dirname "$0")" && pwd)
top=$here/..
cd "$top"
version=$(sed -n 's/^version = "\(.*\)\.0"/\1/p' Cargo.toml | head -1)
arch=$(uname -m)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
dist=$top/dist
mkdir -p "$dist"

# one build for all three, which also starts on older distributions
cc -O2 -fPIC -c "$here/compat/glibc-math.c" -o "$work/glibc-math.o"
flags="-C link-arg=$work/glibc-math.o"
for f in acosf acoshf asinf atan2f coshf sinhf; do flags="$flags -C link-arg=-Wl,--wrap=$f"; done
# keep the object at a fixed path, so that cargo does not rebuild needlessly
mkdir -p "$top/target/compat"
cp "$work/glibc-math.o" "$top/target/compat/"
flags=$(echo "$flags" | sed "s|$work/|$top/target/compat/|")
# packages are published: keep the folders of the machine that built them out
flags="$flags --remap-path-prefix=$HOME=/build --remap-path-prefix=$top=/linrar"
CFLAGS="${CFLAGS:-} -ffile-prefix-map=$HOME=/build" CXXFLAGS="${CXXFLAGS:-} -ffile-prefix-map=$HOME=/build" \
    RUSTFLAGS=$flags cargo build --release --target-dir "$top/target/compat"
build=$top/target/compat/release

BUILD_DIR=$build "$here/build-deb.sh"
cp target/linrar_"$version"_*.deb "$dist/"

if command -v rpmbuild >/dev/null; then
    rpmbuild -bb "$here/rpm/linrar.spec" --nodeps --define "_rpmformat 4" --define "_buildhost linrar" \
        --define "_topdir $work/rpm" --define "linrar_version $version" \
        --define "linrar_source $top" --define "linrar_build $build" >"$work/rpm.log" 2>&1 \
        || { tail -30 "$work/rpm.log" >&2; exit 1; }
    cp "$work"/rpm/RPMS/*/*.rpm "$dist/"
else
    echo "rpmbuild is missing: no .rpm" >&2
fi

if command -v makepkg >/dev/null; then
    # makepkg notes the PKGBUILD's folder in the package: give it a temporary one
    install -Dm644 "$here/arch/PKGBUILD" "$work/recipe/PKGBUILD"
    LINRAR_SOURCE=$top LINRAR_PREBUILT=$build BUILDDIR=$work/arch PKGDEST=$dist SRCDEST=$work/arch-src \
        PKGEXT=.pkg.tar.zst makepkg -p PKGBUILD -D "$work/recipe" --nodeps --force >"$work/arch.log" 2>&1 \
        || { tail -30 "$work/arch.log" >&2; exit 1; }
else
    echo "makepkg is missing: no Arch package" >&2
fi

(cd "$dist" && sha256sum -- *.deb *.rpm *.pkg.tar.zst 2>/dev/null > SHA256SUMS) || true
ls -l "$dist"
