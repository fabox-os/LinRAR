<p align="center">
  <img src="packaging/icons/128.png" alt="LinRAR icon" width="128">
</p>

# LinRAR

<p align="center">
  <a href="https://github.com/fabox-os/LinRAR/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/fabox-os/LinRAR/ci.yml?branch=main&label=CI&logo=github" alt="CI status"></a>
  <a href="https://github.com/fabox-os/LinRAR/releases/latest"><img src="https://img.shields.io/github/v/release/fabox-os/LinRAR?label=release&color=e8743b" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-0a7bbb" alt="License: GPL-3.0"></a>
  <a href="#install"><img src="https://img.shields.io/badge/rust-1.96%2B-b7410e?logo=rust" alt="Rust 1.96 or newer"></a>
  <a href="#platforms"><img src="https://img.shields.io/badge/platforms-Linux-555555" alt="Platform: Linux"></a>
  <a href="#features"><img src="https://img.shields.io/badge/languages-10-3b4a7a" alt="10 languages"></a>
</p>

<p align="center">
  <a href="https://www.opensourcealternatives.to"><img src="https://www.opensourcealternatives.to/badge-osa.svg" alt="As seen on Open Source Alternatives"></a>
</p>

<p align="center">
  <a href="https://fabox-os.github.io/LinRAR/">Website</a> •
  <a href="https://github.com/fabox-os/LinRAR/releases/latest">Download</a> •
  <a href="#features">Features</a> •
  <a href="#platforms">Platforms</a> •
  <a href="#install">Build from source</a> •
  <a href="https://github.com/fabox-os/LinRAR/releases">Changelog</a>
</p>

An archive manager for Linux. LinRAR is a port of [7-Zip](https://github.com/ip7z/7zip) to Rust, with a
graphical window (`linrar`) and a `7z`-style command line (`linrar-cli`).

![LinRAR main window](screenshots/main-window.png)

## Right-click menu

Right-click any file or folder, choose **LinRAR**, and compress it without opening the app first.

<p>
  <img src="screenshots/right-click-menu.png" alt="LinRAR entry in the right-click menu" width="300" valign="top">
  <img src="screenshots/linrar-submenu.png" alt="LinRAR submenu with compression choices" width="300" valign="top">
</p>

Archives also get **Extract files…**, **Extract Here** and **Extract to "name/"**.

## Features

- Create and edit **7z, zip and tar** archives
- Open and extract **RAR, CAB, ISO, WIM**, disk images and many other formats
- Passwords, encrypted file names and split volumes
- File hashes and a compression benchmark
- Ten languages, following your desktop: English, Português, Español, Français, 中文, 日本語,
  한국어, Nederlands, Norsk and Русский
- Right-click menus for GNOME, Cinnamon, MATE, KDE Plasma, XFCE and LXQt

## Platforms

LinRAR runs on Linux only.

| Desktop | File manager with the right-click menu |
|---|---|
| GNOME | Files (Nautilus) |
| Cinnamon | Nemo |
| MATE | Caja |
| KDE Plasma | Dolphin |
| XFCE | Thunar |
| LXQt | PCManFM-Qt |

The install script knows Debian/Ubuntu/Mint, Arch, Fedora and openSUSE. See [Status](#status) for
what has been tried.

## Install

From the source folder:

```bash
packaging/install.sh
```

The script detects your distribution (Debian/Ubuntu/Mint, Arch, Fedora, openSUSE) and desktop,
asks your package manager to install what is missing, builds LinRAR and installs it into
`~/.local`. Building needs Rust 1.96 or newer. In GNOME Files, run `nautilus -q` afterwards so
the menu appears.

To remove it:

```bash
packaging/install.sh --uninstall
```

### Packages

Download a `.deb`, `.rpm` or Arch package from the
[latest release](https://github.com/fabox-os/LinRAR/releases/latest), or build all three into
`dist/` with `packaging/build-packages.sh`. They need glibc 2.39 or newer (for example
Ubuntu 24.04, Fedora 40 or a current Arch).

```bash
sudo apt install ./linrar_1.0_amd64.deb
```

```bash
sudo dnf install ./linrar-1.0-1.x86_64.rpm
```

```bash
sudo pacman -U linrar-1.0-1-x86_64.pkg.tar.zst
```

More details are in [BUILDING.md](BUILDING.md).

## Status

LinRAR has been run on Ubuntu with GNOME. The other desktop menus and distributions have not
been tried on real systems yet. It does not cover everything 7-Zip does: see
[file.md](file.md) for what is done and what is left.

## Credits and licences

7-Zip is Copyright (C) 1999-2026 Igor Pavlov, under the GNU LGPL; see
[licenses/7-Zip-License.txt](licenses/7-Zip-License.txt). RAR reading uses the unRAR source, whose licence forbids
using it to build a RAR compressor. The bundled Noto Sans fonts are under the SIL Open Font
License.
