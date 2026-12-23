# Packs programs that are already built: see ../build-packages.sh
%global debug_package %{nil}
%global _build_id_links none
%global __os_install_post %{nil}

Name:           linrar
Version:        %{linrar_version}
Release:        1
Summary:        Archive manager for Linux
License:        GPL-3.0-or-later AND LGPL-2.1-or-later AND unRAR AND OFL-1.1
URL:            https://github.com/fabox-os/LinRAR

# opened by the window system code at run time, so not found by rpm itself;
# named by library, which every distribution understands
Requires:       libGL.so.1()(64bit)
Requires:       libEGL.so.1()(64bit)
Requires:       libxkbcommon.so.0()(64bit)
Requires:       libxkbcommon-x11.so.0()(64bit)
Requires:       libwayland-client.so.0()(64bit)
Requires:       libX11.so.6()(64bit)
Requires:       libXcursor.so.1()(64bit)
Requires:       libXi.so.6()(64bit)
Requires:       libXrandr.so.2()(64bit)
# right-click menu in GNOME Files; other desktops have their own
Recommends:     nautilus-python
Recommends:     xdg-utils
Recommends:     google-noto-sans-cjk-fonts
Suggests:       nemo-python

%description
Creates and edits 7z, zip and tar archives and reads many more formats,
from a window (linrar) or the command line (linrar-cli).

%install
DESTDIR=%{buildroot} PREFIX=/usr BUILD_DIR=%{linrar_build} %{linrar_source}/packaging/install.sh
strip %{buildroot}/usr/bin/linrar %{buildroot}/usr/bin/linrar-cli
install -Dm644 %{linrar_source}/LICENSE %{buildroot}/usr/share/licenses/linrar/LICENSE

%files
/usr/bin/linrar
/usr/bin/linrar-cli
/usr/share/applications/linrar.desktop
/usr/share/icons/hicolor/*/apps/linrar.png
/usr/share/man/man1/linrar*
/usr/share/linrar
/usr/share/licenses/linrar
/usr/share/nautilus-python/extensions/linrar.py
/usr/share/nemo-python/extensions/linrar.py
/usr/share/caja-python/extensions/linrar.py
/usr/share/kio/servicemenus/linrar-*.desktop
/usr/share/kservices5/ServiceMenus/linrar-*.desktop
/usr/share/file-manager/actions/linrar-*.desktop
