#!/bin/sh
# Install what LinRAR needs on this distribution and desktop.
#
#   packaging/deps.sh              install what is missing (asks for your password)
#   packaging/deps.sh --dry-run    only say what would be needed
#
# The package manager shows its own list and asks before it changes anything.
# For testing, OS_RELEASE names another os-release file and LINRAR_DESKTOP another desktop.
set -eu

dry=
[ "${1:-}" = --dry-run ] && dry=1
here=$(cd "$(dirname "$0")" && pwd)
# the newest Rust any of the libraries asks for
rust_needed=96

# ------------------------------------------------------------ which system

release=${OS_RELEASE:-/etc/os-release}
ids=
[ -r "$release" ] && ids=$(. "$release"; echo "${ID:-} ${ID_LIKE:-}")
family=
for id in $ids; do
    case $id in
    debian | ubuntu | linuxmint | pop) family=apt ;;
    arch | manjaro | endeavouros) family=pacman ;;
    fedora | rhel | centos) family=dnf ;;
    *suse* | sles) family=zypper ;;
    esac
    [ -n "$family" ] && break
done

# the desktop in use, and any other file manager that is installed
desktops=
add_desktop() { case " $desktops " in *" $1 "*) ;; *) desktops="$desktops $1" ;; esac; }
current=$(echo "${LINRAR_DESKTOP-${XDG_CURRENT_DESKTOP:-}}" | tr '[:upper:]' '[:lower:]')
case $current in
*cinnamon*) add_desktop cinnamon ;;
*mate*) add_desktop mate ;;
*kde*) add_desktop kde ;;
*xfce*) add_desktop xfce ;;
*lxqt*) add_desktop lxqt ;;
*gnome* | *unity* | *budgie*) add_desktop gnome ;;
esac
if [ -z "${LINRAR_DESKTOP+x}" ]; then
    command -v nautilus >/dev/null 2>&1 && add_desktop gnome
    command -v nemo >/dev/null 2>&1 && add_desktop cinnamon
    command -v caja >/dev/null 2>&1 && add_desktop mate
    command -v thunar >/dev/null 2>&1 && add_desktop xfce
fi

# ------------------------------------------------------------ what it needs
# Each word is a package; "a|b" means whichever of these names the system has.

building=
[ -x "${BUILD_DIR:-$here/../target/release}/linrar" ] || building=1
cargo_ok() {
    command -v cargo >/dev/null 2>&1 || return 1
    minor=$(cargo --version 2>/dev/null | sed -n 's/^cargo 1\.\([0-9]*\).*/\1/p')
    [ "${minor:-0}" -ge $rust_needed ]
}

case $family in
apt)
    wanted="libgl1 libegl1 libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libx11-6 libxcursor1 libxi6 libxrandr2 xdg-utils xdg-desktop-portal fontconfig fonts-noto-cjk"
    tools="build-essential pkg-config" ;;
pacman)
    wanted="libglvnd libxkbcommon libxkbcommon-x11 wayland libx11 libxcursor libxi libxrandr xdg-utils xdg-desktop-portal fontconfig noto-fonts-cjk"
    tools="base-devel" ;;
dnf)
    wanted="libglvnd-glx libglvnd-egl libxkbcommon libxkbcommon-x11 libwayland-client libX11 libXcursor libXi libXrandr xdg-utils xdg-desktop-portal fontconfig google-noto-sans-cjk-fonts|google-noto-sans-cjk-vf-fonts"
    tools="gcc gcc-c++ make pkgconf-pkg-config" ;;
zypper)
    wanted="Mesa-libGL1 Mesa-libEGL1 libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libX11-6 libXcursor1 libXi6 libXrandr2 xdg-utils xdg-desktop-portal fontconfig google-noto-sans-cjk-fonts|noto-sans-cjk-fonts"
    tools="gcc gcc-c++ make pkg-config" ;;
*)
    echo "Unknown distribution ($ids): install OpenGL, xkbcommon, Wayland and X11 libraries," >&2
    echo "xdg-utils, a desktop portal and, to build, a C++ compiler and Rust 1.$rust_needed or newer." >&2
    exit 0 ;;
esac

# the right-click menu and the file pickers of each desktop
for d in $desktops; do
    case $d:$family in
    gnome:apt) wanted="$wanted python3-nautilus xdg-desktop-portal-gnome" ;;
    gnome:zypper) wanted="$wanted python3-nautilus|python-nautilus|python313-nautilus xdg-desktop-portal-gnome" ;;
    gnome:*) wanted="$wanted nautilus-python xdg-desktop-portal-gnome" ;;
    cinnamon:zypper) wanted="$wanted nemo-python|python3-nemo|python313-nemo xdg-desktop-portal-gtk" ;;
    cinnamon:*) wanted="$wanted nemo-python xdg-desktop-portal-gtk" ;;
    mate:pacman) wanted="$wanted python-caja xdg-desktop-portal-gtk" ;;
    mate:*) wanted="$wanted python3-caja|python-caja|caja-python xdg-desktop-portal-gtk" ;;
    kde:*) wanted="$wanted xdg-desktop-portal-kde" ;;
    xfce:pacman) wanted="$wanted python xdg-desktop-portal-gtk" ;;
    xfce:*) wanted="$wanted python3 xdg-desktop-portal-gtk" ;;
    lxqt:*) wanted="$wanted xdg-desktop-portal-lxqt" ;;
    esac
done

if [ -n "$building" ]; then
    wanted="$wanted $tools"
    # an old distribution compiler cannot build this; rustup fetches a current one
    cargo_ok || wanted="$wanted rustup"
fi

echo "System: $family; desktop:${desktops:- none found}"
if [ -n "$dry" ]; then
    echo "Needed: $wanted"
    exit 0
fi

# ------------------------------------------------------------ install

installed() {
    case $family in
    apt) dpkg-query -W -f='${Status}' "$1" 2>/dev/null | grep -q 'ok installed' ;;
    pacman) pacman -Qq "$1" >/dev/null 2>&1 || pacman -Qg "$1" >/dev/null 2>&1 ;;
    *) rpm -q --whatprovides "$1" >/dev/null 2>&1 ;;
    esac
}
available() {
    case $family in
    apt) apt-cache show "$1" >/dev/null 2>&1 ;;
    pacman) pacman -Si "$1" >/dev/null 2>&1 || pacman -Sg "$1" >/dev/null 2>&1 ;;
    dnf) dnf -q info "$1" >/dev/null 2>&1 ;;
    zypper) zypper -q search -x "$1" >/dev/null 2>&1 ;;
    esac
}

missing=
unknown=
for choice in $wanted; do
    names=$(echo "$choice" | tr '|' ' ')
    have=
    for n in $names; do installed "$n" && have=1 && break; done
    [ -n "$have" ] && continue
    pick=
    for n in $names; do available "$n" && pick=$n && break; done
    if [ -n "$pick" ]; then missing="$missing $pick"; else unknown="$unknown $choice"; fi
done
[ -n "$unknown" ] && echo "Not offered by your package manager, skipped:$unknown" >&2

if [ -z "$missing" ]; then
    echo "Everything needed is installed."
else
    echo "Installing:$missing"
    as_root=
    [ "$(id -u)" = 0 ] || as_root=sudo
    case $family in
    apt) $as_root apt-get install $missing ;;
    pacman) $as_root pacman -S --needed $missing ;;
    dnf) $as_root dnf install $missing ;;
    zypper) $as_root zypper install $missing ;;
    esac
fi

if [ -n "$building" ] && ! cargo_ok; then
    if command -v rustup >/dev/null 2>&1; then
        rustup default stable
    else
        echo "Rust 1.$rust_needed or newer is needed to build: see https://rustup.rs" >&2
    fi
fi
