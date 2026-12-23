# LinRAR: what is done and what is left

LinRAR is a Rust + egui port of 7-Zip for Linux. The goal is parity with the original tree (about 350,000 lines of C/C++/asm). Details per format and codec are in [PORTING.md](PORTING.md).

Status: 71 tests pass and the build has no warnings of its own. Phase 1 (formats) is partly done. Phase 2 (codecs) is mostly done. Phases 3 (command line), 4 (GUI) and 5 (packaging and testing) are done for everyday use.

## Done

### Languages
- Ten languages in the window and the right-click menus (`src/app/i18n.rs`, `strings.rs`); automatic from the desktop or system, or chosen in File > Settings
- Not checked by native speakers. English only: engine error messages, `linrar-cli`, a few technical names

### Desktop and distribution support
- Right-click menu for GNOME Files, Nemo, Caja, Dolphin, Thunar and PCManFM (`packaging/menus`)
- `packaging/deps.sh` installs what the distribution (apt, pacman, dnf, zypper) and desktop need; `packaging/arch/PKGBUILD` for Arch
- Only tried on Ubuntu with GNOME; the other menus and distributions have not been run for real

### App (egui window, title "LinRAR")

Dark design with its own title bar, round corners, icon toolbar and resize edges (`src/app/theme.rs`, `view.rs`, `icons.rs`). It uses bundled Noto Sans (`packaging/fonts`, SIL Open Font License).
- Open from the menu, by drag and drop, or as a command-line argument; first volumes (`.7z.001`, `.zip.001`) open as the archive inside
- Folder browsing with file-type icons, sorting, search, Ctrl and Shift selection, right-click menu, keyboard shortcuts
- Change 7z, zip and tar archives: add (also by dropping files), delete, rename, new folder
- Open a file with its default program; if you edit it, LinRAR offers to put it back. Programs and scripts ask first
- Browse an archive inside an archive (read-only)
- Extract dialog with overwrite modes and "no paths"; asks when files already exist
- Create dialog: format, level, method, filter, password, hidden file names, volumes, delete sources afterwards (only after the new archive tests OK)
- File hashes (CRC32, MD5, SHA-1, SHA-256, SHA-512), compression benchmark, progress bar with cancel

The window is tested headlessly with real clicks and key presses (`cargo test --bin linrar`; set `LINRAR_SHOTS=<folder>` for screenshots). Not tried by hand in a real window: the system file pickers, drag and drop from a file manager, and opening files with `xdg-open`.

### Create and read
| Format | Notes |
|---|---|
| 7z | all coders below, Delta and BCJ filters, AES-256 |
| zip | Deflate, BZip2, Zstandard, PPMd, Copy; AES-256 |
| tar, tar.gz, tar.bz2, tar.xz, tar.zst | |
| gz, bz2, xz, zst, lzma | single file |

7z coders: LZMA2, LZMA, PPMd, BZip2, Deflate, Zstandard, Brotli, LZ4, Copy.
7z filters: Delta, BCJ for x86, ARM, ARM Thumb, ARM64, PowerPC, IA-64, SPARC, RISC-V.

### Read only
| Format | Notes |
|---|---|
| CAB | tested |
| RAR | read only (unRAR licence); tested on 10 real archives incl. solid and encrypted; RAR1–5 |
| ar, .deb, .a | tested |
| CPIO (newc, odc) | tested |
| ISO 9660 | Joliet, Rock Ridge and plain names; tested |
| ARJ | tested on real samples |
| LZH/LHA | tested on 5 real archives (header levels 0, 1, 2) |
| Z (compress) | own LZW decoder; encoder checked with `gzip -dc`; no real `compress` file to test against |
| RPM | payload listed and decompressed; tested by listing one real RPM |
| Base64, Intel HEX | tested |
| FAT, NTFS, SquashFS | tested on images built with system tools |
| VHD (fixed, dynamic), VDI, QCOW2, VMDK (sparse) | shown as one raw `.img`; tested with `qemu-img` |
| MBR (with logical partitions), GPT | each partition is one stream; tested |
| Ext2/3/4 | own parser; tested incl. large files (indirect blocks) |
| Cramfs | tested |
| WIM | stored, XPRESS, LZX, LZMS (also solid, multi-image); tested on files from real 7-Zip and from wimlib |
| UDF | tested on a bridge image; single partition only |
| VHDX | tested with `qemu-img`; no differencing disks |
| Split volumes (.001, .002, ...) | tested |
| ELF | sections as files; tested against `objcopy` |
| Android sparse image | tested on a hand-built image only |

### Command line: `linrar-cli`
Run it with `cargo run --bin linrar-cli -- <command> ...`, or use `target/release/linrar-cli` after `cargo build --release`.

- Commands: `a`, `u`, `d`, `rn`, `l`, `t`, `x`, `e`, `h`, `b`, `i`
- Switches: `-t`, `-o` (with `*`), `-p` (asks when needed), `-ao{a,s,u,t}`, `-y`, `-r`, `-i`, `-x`, `@listfile`, `--`, `-mx`, `-m0=`, `-mf=`, `-mhe=`, `-slt`, `-so`, `-si`, `-sdel`, `-stl`, `-v`, `-scrc`, `-bso0`
- Changing archives: 7z, zip and the tar family. Zip entries and untouched 7z blocks are copied without recompressing; a 7z solid block that loses a file is compressed again
- Exit codes as in 7-Zip: 0, 1 (warning), 2 (error), 7 (bad command line), 255 (stopped)
- Checked against real `7z`: stored path names, selections, `e`, overwrite modes, volumes, hashes (including the "data and names" sums), and changing archives it made (solid, non-solid, BCJ2, encrypted, zip AES, tar)

## Checked against real 7-Zip 26.00
Archives written by the original `7z` program extract identically here: 7z (LZMA, LZMA2, PPMd, BZip2, Deflate, Deflate64, Copy, BCJ, BCJ2, ARM64, Delta, solid and non-solid, AES with encrypted headers), zip (Deflate, Deflate64, BZip2, LZMA, PPMd, Copy, AES-256, ZipCrypto), tar, and WIM. WIM compression (XPRESS, LZX, LZMS, solid) is checked against files written by wimlib 1.14.4. The test is `cargo test compat`.

## Checked in the other direction too
Archives written by LinRAR are tested and extracted by the real `7z` to the same bytes: 7z with LZMA2 (levels 5 and 9), LZMA, PPMd, BZip2, Deflate, Deflate64, Copy, every filter (Delta and all BCJ variants), and AES (also with PPMd and BCJ); zip with Deflate, BZip2, PPMd, Copy and AES-256; tar, tar.gz, tar.bz2, tar.xz and tar.zst. Not checked this way: 7z written with Zstandard, Brotli or LZ4. Standard 7-Zip does not read those; they need the 7-Zip-zstd fork.

## Not done

### Phase 1: remaining formats (read)
- WIM: split parts (.swm), integrity tables, ACLs
- DMG, HFS, APFS, CHM, SWF, NSIS, MSLZ, XAR
- PE, Mach-O, FLV, MUB, UEFI, LP, LVM, AVB, COM, APM
- Most of the formats above could not be tested here: no creator tool or sample file is installed for WIM, XAR, DMG, HFS and others
- Raw PPMd stream
- CPIO writing
- Known gaps in what exists: VHD differencing disks, QCOW backing files and encryption, VMDK flat/split/compressed extents, ISO continuation areas and multi-extent files
- Opening the filesystem inside a partition or disk image (partitions come out as raw `.img` streams)

### Phase 2: codecs
- Quantum (CAB), LZFSE (Apple DMG), Zlib streams
- LZS and Lizard (7-Zip-zstd methods); not in any crate used here
- Shrink, Reduce and Implode inside zip are switched on but untested: nothing here can write such a zip
- Done in this phase: all the 7z methods and filters including BCJ2 and Deflate64 (read and write), WIM codecs, RAR 1–5 reading

### Phase 3: command line, what is left
- Switches not supported: `-sfx`, `-u` update rules, `-snl`/`-snh` (links are followed when adding), `-ai`/`-ax`/`-an`, `-w`, `-spe`, `-spf`, `-md` and other dictionary or thread settings, solid mode
- `l` does not show method, solid or block details, or packed sizes for 7z
- No progress percentage
- `b` reports MiB/s, not 7-Zip's MIPS rating
- XXH64 and BLAKE2sp hashes

### Phase 4: GUI, what is left
- Dragging files out of the window (the windowing library cannot start a drag on Linux)
- Dictionary, thread and solid-mode settings; self-extracting archives
- Changing method or level when adding to an archive (it uses level 5)
- The FileManager's two-panel view, browsing the disk, and favorites
- Comments, and translations

### Phase 5: packaging and testing
Done:
- `packaging/install.sh` (into `~/.local` or a prefix, with uninstall), menu entry, icon, man pages
- `packaging/build-deb.sh` makes an amd64 `.deb`
- Damaged copies (cut short or with bytes overwritten) of 55 samples across the formats: no crash or hang in `t` or `x`
- Listings match real 7-Zip for 7z, zip, tar, RAR, LZH, ARJ, WIM, ISO, SquashFS and Cramfs samples

Left:
- Other package formats (Flatpak, AppImage, RPM); only x86_64 has been built
- The package has a placeholder maintainer unless `MAINTAINER` is set
- The package has not been installed on a system, only checked with `lintian` and `apt-get --simulate`
- Damage testing is a fixed set of 27 changes per sample, not real fuzzing; raw disk formats without a creator tool here (GPT, MBR, VDI, VHD, NTFS, FAT, Android sparse) are not in it

## Skipped on purpose (Windows only)
Explorer shell integration, the Far Manager plugin, COM and registry glue, `.rc` resources, and the installer files.

## Licences
Most of 7-Zip is LGPL. The RAR code carries the unRAR restriction, so RAR can be read but never written. LZFSE and Zstd decoder files are BSD. Licence notices must be kept for anything derived from those files.
