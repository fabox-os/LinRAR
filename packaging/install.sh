#!/bin/sh
# Install LinRAR, building it first if that has not been done.
#
#   packaging/install.sh                      into ~/.local, with what this desktop needs
#   packaging/install.sh --no-deps            without installing packages
#   sudo PREFIX=/usr/local packaging/install.sh
#   packaging/install.sh --uninstall
#
# DESTDIR is honoured, for package builders. No file associations are changed.
set -eu
umask 022

PREFIX=${PREFIX:-$HOME/.local}
DESTDIR=${DESTDIR:-}
here=$(cd "$(dirname "$0")" && pwd)
build=${BUILD_DIR:-$here/../target/release}
root=$DESTDIR$PREFIX

files="bin/linrar bin/linrar-cli share/applications/linrar.desktop
share/man/man1/linrar.1 share/man/man1/linrar-cli.1
share/nautilus-python/extensions/linrar.py share/nemo-python/extensions/linrar.py
share/caja-python/extensions/linrar.py
share/kio/servicemenus/linrar-compress.desktop share/kio/servicemenus/linrar-extract.desktop
share/kservices5/ServiceMenus/linrar-compress.desktop share/kservices5/ServiceMenus/linrar-extract.desktop
share/linrar/thunar-actions.py"
for n in 48 64 128 256 512; do
    files="$files share/icons/hicolor/${n}x$n/apps/linrar.png"
done
# the drawn icon of earlier versions; desktops would prefer it over the PNGs
old_icon=share/icons/hicolor/scalable/apps/linrar.svg
for a in add add7z addzip extract here folder menu; do
    files="$files share/file-manager/actions/linrar-$a.desktop"
done

# Thunar's menu lives in the user's own settings, so only a personal install edits it
personal() { [ -z "$DESTDIR" ] && case $PREFIX in "$HOME"/*) true ;; *) false ;; esac; }

refresh() {
    [ -n "$DESTDIR" ] && return 0
    command -v update-desktop-database >/dev/null && update-desktop-database -q "$root/share/applications" || true
    # only refresh a cache that is already there: a new one would go stale and hide other icons
    [ -f "$root/share/icons/hicolor/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -qtf "$root/share/icons/hicolor" 2>/dev/null || true
}

deps=1
[ "${1:-}" = --no-deps ] && { deps=; shift; }

case ${1:-} in
--uninstall)
    if personal && [ -f "$root/share/linrar/thunar-actions.py" ]; then
        python3 "$root/share/linrar/thunar-actions.py" remove || echo "Thunar's actions were left as they are" >&2
    fi
    for f in $files $old_icon; do rm -f "$root/$f"; done
    for m in nautilus nemo caja; do rm -f "$root/share/$m-python/extensions/__pycache__"/linrar.*.pyc; done
    refresh
    echo "Removed LinRAR from $root"
    ;;
"")
    # package builders declare their dependencies themselves
    if [ -z "$DESTDIR" ] && [ -n "$deps" ]; then
        BUILD_DIR=$build "$here/deps.sh" || echo "Some packages were not installed; carrying on" >&2
    fi
    if [ -z "$DESTDIR" ] && [ ! -x "$build/linrar" ] && command -v cargo >/dev/null; then
        cargo build --release --manifest-path "$here/../Cargo.toml"
    fi
    for p in linrar linrar-cli; do
        [ -x "$build/$p" ] || { echo "$build/$p is missing; run: cargo build --release" >&2; exit 1; }
    done
    install -Dm755 "$build/linrar" "$root/bin/linrar"
    install -Dm755 "$build/linrar-cli" "$root/bin/linrar-cli"
    install -Dm644 "$here/linrar.desktop" "$root/share/applications/linrar.desktop"
    rm -f "$root/$old_icon"
    for n in 48 64 128 256 512; do
        install -Dm644 "$here/icons/$n.png" "$root/share/icons/hicolor/${n}x$n/apps/linrar.png"
    done
    install -Dm644 "$here/linrar.1" "$root/share/man/man1/linrar.1"
    install -Dm644 "$here/linrar-cli.1" "$root/share/man/man1/linrar-cli.1"
    # right-click menus: GNOME Files, Nemo (Cinnamon) and Caja (MATE)
    for m in Nautilus:nautilus Nemo:nemo Caja:caja; do
        ext=$root/share/${m#*:}-python/extensions/linrar.py
        install -Dm644 "$here/menus/linrar-menu.py" "$ext"
        sed -i "s|^FILE_MANAGER = \"Nautilus\"|FILE_MANAGER = \"${m%:*}\"|; s|^LINRAR = \"linrar\"|LINRAR = \"$PREFIX/bin/linrar\"|" "$ext"
    done
    # Dolphin (KDE Plasma 6 and 5); it only runs menu files that are executable
    for d in kio/servicemenus kservices5/ServiceMenus; do
        for f in linrar-compress.desktop linrar-extract.desktop; do
            install -Dm755 "$here/menus/$f" "$root/share/$d/$f"
            sed -i "s|^Exec=linrar |Exec=$PREFIX/bin/linrar |" "$root/share/$d/$f"
        done
    done
    # PCManFM-Qt (LXQt) and PCManFM
    for f in "$here"/menus/action-*.desktop; do
        out=$root/share/file-manager/actions/$(basename "$f" | sed 's/^action-//')
        install -Dm644 "$f" "$out"
        sed -i "s|^Exec=linrar |Exec=$PREFIX/bin/linrar |" "$out"
    done
    # Thunar (XFCE)
    install -Dm755 "$here/menus/thunar-actions.py" "$root/share/linrar/thunar-actions.py"
    if personal && command -v thunar >/dev/null; then
        python3 "$root/share/linrar/thunar-actions.py" install "$PREFIX/bin/linrar" || echo "Could not add LinRAR to Thunar's menu" >&2
    fi
    # menus do not always search PATH, so point the entry at the installed program
    sed -i "s|^Exec=linrar |Exec=$PREFIX/bin/linrar |" "$root/share/applications/linrar.desktop"
    refresh
    echo "Installed LinRAR into $root"
    echo "Right-click menus: GNOME Files, Nemo and Caja also need their Python binding"
    echo "(nautilus-python, nemo-python or python-caja) and a restart of the file manager."
    ;;
*)
    echo "usage: $0 [--no-deps] [--uninstall]" >&2
    exit 2
    ;;
esac
