# Porting plan: 7-Zip (C/C++) → Rust + egui, Linux parity

Paths such as `CPP/`, `C/` and `DOC/` refer to the 7-Zip 26.06 source, which is not part of this repository.

Scope chosen: full Linux parity. Windows-only parts are skipped (see "Not ported").

Source sizes (lines of C/C++/asm, from the original tree):

| Area | Path | Lines | Target |
|---|---|---|---|
| Archive handlers (45) | `CPP/7zip/Archive` | ~117k | `src/formats/` |
| Codecs (~30 pairs) | `CPP/7zip/Compress` | ~25k | `src/codecs/` (crates where they exist) |
| GUI FileManager | `CPP/7zip/UI/FileManager`, `UI/GUI` | ~100k (UI total) | `src/gui/` (egui) |
| Console CLI | `CPP/7zip/UI/Console`, `UI/Client7z` | part of UI | `src/cli.rs` (`linrar-cli`) |
| C core | `C/` | ~56k | replaced by crates; checksums/AES via crates |
| Asm | `Asm/` | ~7k | not ported (portable Rust used instead) |
| Common / Windows wrappers | `CPP/Common`, `CPP/Windows` | ~32k | std / crates |

## Not ported (Windows-only, cannot run on Linux)

- `CPP/7zip/UI/Explorer` (shell context menu, COM)
- `CPP/7zip/UI/Far` (Far Manager plugin)
- `CPP/7zip/Bundles`, `Windows/*` COM and registry glue
- `.rc` resource and installer files (`7zip.wxs`, `*.rc`)

## Phases

Status key: `todo`, `doing`, `done`.

### Phase 1: archive formats (engine)
Format handlers live in `src/archive.rs` (7z, zip, tar family, single-file streams) and `src/extra.rs` (CAB, RAR, ar, CPIO, ISO). Read-only unless noted.

| Handler | Status | Notes |
|---|---|---|
| 7z | done | read+write, all coders, AES |
| zip | done | read+write (zip crate limits: no LZMA write) |
| tar, gz, bz2, xz, zst, lzma | done | read+write |
| Ppmd (raw) | todo | |
| Cab (read) | done | `cab` crate; tested with CAB files built by the crate's builder |
| Rar (read) | done | `unrar` crate (unRAR licence): RAR 1 to 5 methods, solid, encrypted data and encrypted headers. Tested on 10 real archives from that crate's test data: every file's size and CRC32 matches what real 7-Zip lists, and 6 archives also match a whole-tree extraction by real 7-Zip. The Linux build of 7-Zip cannot decode compressed RAR data, so for those it is only the CRC check. Whole files are read into memory (the crate has no streaming API) |
| Ar, .deb, .a (read) | done | `ar` crate; GNU symbol and long-name tables skipped |
| Cpio newc, odc (read) | done | own parser; tested against the system `cpio` |
| Cpio (write) | todo | |
| Iso 9660 (read) | done | own parser; Joliet names preferred, else Rock Ridge `NM` names, else primary names. Tested with `genisoimage` (-r, -J, plain). Not read: SUSP continuation areas, multi-extent files |
| Arj (read) | done | `unarj-rs` crate; tested on the crate's method1–4 and stored fixtures |
| Lzh/Lha (read) | done | `delharc` crate. Tested on 5 real archives (Unix lha 1.14i with header levels 0, 1, 2; LHA 2.55e; methods lh0 and lh5), each identical to real 7-Zip's extraction. Fixed along the way: level-2 headers need the path helper to get the file name |
| Z (compress, read) | done | own LZW decoder (`src/lzw.rs`); encoder checked with `gzip -dc`. No real `compress` sample is on this machine |
| Rpm (read) | done | own header parser; payload decompressed by magic (gzip, xz, lzma, zstd, bzip2, raw). Tested only by listing a real noarch RPM |
| Base64 (read) | done | `base64` crate; detected by `.b64`/`.base64` extension only |
| Ihex (read) | done | own parser (`src/disk.rs`); gaps filled with 0xFF; checksums checked |
| Fat (read) | done | `fatfs` crate; tested on `mkfs.fat` + `mcopy`/`mmd` images, with subdirectories |
| Ntfs (read) | done | `ntfs` crate; tested on `mkntfs` + `ntfscp` images. Fixed a self-reference (`.`) loop found by this test |
| Squashfs (read) | done | `backhand` crate; tested on `mksquashfs` images, with subdirectories |
| Wim (read) | done | `src/wim.rs`; stored, XPRESS, LZX and LZMS, non-solid and solid, multi-image. Tested on WIMs from real 7-Zip (stored) and from wimlib 1.14.4 (every codec, several chunk sizes, solid, two images). Solid resources are decoded whole into memory. Not read: split WIMs (.swm parts), integrity tables, ACLs and alternate streams |
| Chm, Swf, Nsis, Mslz, Xar, Dmg, Hfs, Apfs | todo | no creator tool for WIM, XAR, DMG or HFS is installed, so a parser could not be tested here |
| Vhd (fixed, dynamic), Vdi, Qcow2, Vmdk (sparse) (read) | done | `src/vdisk.rs`; shown as one `.img` stream. Tested against `qemu-img` images, incl. compressed QCOW2 and small clusters. Not supported: VHD differencing, QCOW backing files/encryption, VMDK flat/split/stream-optimized |
| Mbr (primary + extended/logical), Gpt (read) | done | `src/parts.rs`; each partition is one stream. Tested with a hand-built MBR and `sgdisk` GPT |
| Ext2/3/4 (read) | done | own parser (`src/disk.rs`): indirect blocks, extents, 64-bit descriptors. Tested with `mke2fs -d` for ext2, ext3, ext4, incl. a 2 MB file. Not supported: inline-data files |
| Cramfs (read) | done | own parser; little- and big-endian; tested on `mkfs.cramfs` (LE only) |
| Udf (read) | done | own parser (`src/udf.rs`); tested on a `genisoimage -udf` bridge image. A pure-UDF image (no ISO 9660) is detected as UDF, but only the bridge case has been tested. Single partition only; no virtual/sparing maps |
| Vhdx (read) | done | `src/vdisk.rs`; tested with `qemu-img` dynamic, fixed and 1 MB-block images. Differencing disks not supported |
| Split (.001, .002, ...) (read) | done | `src/misc.rs`; joined into one stream; tested with `split` |
| Elf (read) | done | sections as files; tested byte for byte against `objcopy --dump-section` |
| Sparse (Android) (read) | done | raw, fill and don't-care chunks; tested on a hand-built image only (no creator tool here) |
| Pe, Macho, Flv, Mub, Uefi, Lp, Lvm, Avb, Com, Apm | todo | no sample or creator tools on this machine for most of these |

### Phase 2: codecs
Compare each `Compress/*` coder against an existing crate. Missing crates get a port.

| Codec | Status |
|---|---|
| LZMA, LZMA2, PPMd, BZip2, Deflate, Copy, Delta, BCJ (x86, ARM, ARMT, ARM64, PPC, IA64, SPARC, RISC-V) | done | write and read; real 7-Zip 26.00 accepts what we write |
| Zstd, Brotli, LZ4 (in 7z) | done | write and read with our own reader; standard 7-Zip does not support these methods (7-Zip-zstd fork only), so not checked against it |
| BCJ2 (decode in 7z) | done | works through `sevenz-rust2`; checked on archives written by real 7-Zip, incl. an explicit 4-stream BCJ2 layout |
| BCJ2 (encode, in 7z) | done | main, call, jump and range-coder streams via `lzma-rust2`'s `Bcj2Writer`; the block layout is assembled in the writer in `sevenz/` (`write_bcj2_block`). Real 7-Zip tests and extracts it; on a real executable it beat plain LZMA2. Streams are held in memory per block, and BCJ2 cannot be combined with a password |
| Deflate64 (decode, in 7z and zip) | done | zip via the `zip` crate; 7z via a patch to the copy of `sevenz-rust2` in `sevenz/` (Apache-2.0). Checked on archives from real 7-Zip |
| Deflate64 (encode, in 7z) | done | own encoder in `sevenz/codec/deflate64.rs`: hash-chain LZ77 over a 64 KiB window, dynamic or fixed Huffman or stored blocks, whichever is smallest. Real 7-Zip 26.00 tests and extracts our archives at levels 1, 5 and 9, including 6 MB of zeros and a periodic 1 MB file (lengths above 258). Not available for zip (the `zip` crate cannot write method 9) |
| Shrink, Reduce, Implode (zip decode) | enabled, untested | `legacy-zip` feature of the `zip` crate; no tool here can write such a zip |
| Lzx, Xpress (Huffman), Lzms (decode) | done | for WIM, via `ms-compress`; verified on wimlib-made files. LZX in CAB is decoded by the `cab` crate |
| Quantum, Lzfse, Zlib | todo |
| Rar1, Rar2, Rar3 (VM), Rar5 decoders | done | through the `unrar` crate (see Rar above); no separate port needed |

### Phase 3: console CLI
`linrar-cli`, a `7z`-style command line built on the engine (`src/cli.rs`). Changing existing archives is in `src/update.rs`, ready for the GUI to use in phase 4.

| Part | Status |
|---|---|
| a, u, d, rn, l, t, x, e, h, b, i | done; see `file.md` for switches |
| SFX, `-u` rules, storing links, solid mode, dictionary and thread settings, progress line | todo |

Tests: `tests/cli.rs`.

### Phase 4: GUI parity with FileManager
The window is in `src/app/`; extraction rules and volumes shared with the CLI are in `src/place.rs`.

| Part | Status |
|---|---|
| Add, delete, rename, new folder, edit and put back | done for 7z, zip, tar family |
| Icons, context menu, shortcuts, selection, nested archives | done |
| Extract and create options, volumes, header encryption | done |
| Drag out of the window | not possible: winit has no drag source on Linux |
| Dictionary / thread / solid settings, SFX, two-panel view, comments, translations | todo |

Tests: `src/app/tests.rs` (headless, `egui_kittest`).

### Phase 5: packaging
Done: `packaging/` (install script, desktop entry, icon, man pages, `.deb` builder). The crate and programs are now named `linrar` and `linrar-cli`.
Tests: `src/compat.rs` (both directions against real 7-Zip), `tests/robust.rs` (listings against 7-Zip; damaged archives).
Todo: other package formats and architectures, real fuzzing.

## Licences

`DOC/License.txt` in the original: most files are LGPL. `Compress/Rar*` carries the unRAR restriction. `LzfseDecoder.cpp` and `ZstdDec.c` are BSD. `ms-compress` (WIM codecs) is LGPL-2.1 with Zlib, Apache-2.0 and MIT parts; its notices travel with the crate. Any port must keep the licence notices for the files it derives from, and the RAR decoder must keep the unRAR restriction.

## Progress log

- Current: phase 5 done. Its tests found that listing RAR and ARJ decompressed every file, so a RAR with encrypted contents needed the password just to list, and an ARJ with one bad checksum could not be listed. Both now read headers only.
- Earlier: phase 4 done for everyday use. It also fixed: folders not listed in an archive were invisible; extracting a selected folder skipped its contents; button emoji that egui's fonts cannot draw.
- Earlier: phase 3 done for everyday use; phase 1 partly done, phase 2 mostly done. Phase 3 also fixed an extraction bug: a crafted tar with a symbolic link could write outside the destination folder. 7z and zip extraction now restore file times and Unix permissions.
- Earlier: phase 2. Added: BCJ2 writing, real-archive tests for RAR (10) and LZH (5). Remaining in phase 2: Quantum, LZFSE, Zlib, LZS and Lizard.
- Next: formats that need sample files (DMG, HFS, APFS, XAR, CHM, SWF, NSIS, MSLZ, PE, Mach-O), then phase 2.
- Fixed a bug found by the new compatibility tests: extracting CAB, RAR, ISO, RPM, FAT, NTFS and the other read-only formats through the app's extract function panicked, because the branch for them was missing. Listing and testing were not affected.
- Switched the xz/lzma backend from `xz2` to `liblzma` so that `backhand` (SquashFS) can link in the same process.
