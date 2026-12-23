# Building and installing LinRAR

An archive manager for Linux: a Rust port of 7-Zip with a window (`linrar`) and a
`7z`-style command line (`linrar-cli`).

It creates and edits 7z, zip and tar archives and reads RAR, CAB, ISO, WIM, disk
images and many other formats. See [file.md](file.md) for what is and is not done.

## Build and install

You need a current Rust toolchain and a C/C++ compiler.

```bash
cargo build --release
```

```bash
packaging/install.sh
```

That installs into `~/.local` (programs, menu entry, icon, man pages). Remove it
with `packaging/install.sh --uninstall`. No file associations are changed; choose
LinRAR in your file manager's "Open With" if you want it.

To make a Debian/Ubuntu package instead (written to `target/`):

```bash
MAINTAINER="Your Name <you@example.com>" packaging/build-deb.sh
```

The package depends on the C library of the machine that built it, so it may not
install on an older release.

## Tests

```bash
cargo test --release
```

Tests that compare with 7-Zip, or build disk images, use `7z`, `mke2fs`,
`mksquashfs`, `qemu-img` and similar tools when they are installed.

## Licences

7-Zip is Copyright (C) 1999-2026 Igor Pavlov, under the GNU LGPL. RAR reading
uses the unRAR source, whose licence forbids using it to build a RAR compressor.

## Languages

English, Português, Español, Français, 中文, 日本語, 한국어, Nederlands, Norsk and Русский.
LinRAR follows the language of your desktop; choose another under **File > Settings**
(stored in `~/.config/linrar/language`). Error texts from the archive engine and the
command-line tool stay in English.

## Right-click menu

Right-click files or folders and choose **LinRAR** to add them to an archive or to extract archives.
`packaging/install.sh` installs the menu for every file manager below; some need one extra package.
Restart the file manager afterwards.

| Desktop | File manager | Also needed |
|---|---|---|
| GNOME | Files (Nautilus) | Debian/Ubuntu `python3-nautilus`, Arch/Fedora `nautilus-python` |
| Cinnamon | Nemo | `nemo-python` |
| MATE | Caja | Debian/Ubuntu `python3-caja`, Arch `python-caja` |
| KDE Plasma | Dolphin | nothing |
| XFCE | Thunar | `python3` (to add the entries) |
| LXQt | PCManFM-Qt | nothing |

Outside GNOME, Nemo and Caja the entry names are fixed ("Add to .zip archive" rather than the
new file's name). For Thunar, a system-wide install needs each user to run
`/usr/share/linrar/thunar-actions.py install` once.

## Installing on other distributions

The programs must be built on the system (or one at least as old as it) that runs them.
On Arch: `cd packaging/arch && makepkg -si`. Elsewhere, one command detects the distribution
(Debian/Ubuntu/Mint, Arch, Fedora, openSUSE) and the desktop, installs the missing packages
with your package manager, builds and installs (after `makepkg` on Arch, run `packaging/deps.sh`
for your desktop's extras):

```bash
packaging/install.sh
```

`packaging/deps.sh --dry-run` shows what it would need; `--no-deps` skips that step.
