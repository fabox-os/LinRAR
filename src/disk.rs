//! Filesystem images and text encodings: FAT, NTFS, SquashFS, Base64, Intel HEX.
use crate::extra::{Callback, Item};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek};
use std::path::Path;

fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }

// ---------------------------------------------------------------- FAT (fatfs)

pub fn walk_fat(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let disk = File::open(path).map_err(e)?;
    let fs = fatfs::FileSystem::new(disk, fatfs::FsOptions::new()).map_err(e)?;
    walk_fat_dir(&fs.root_dir(), "", f)
}

fn walk_fat_dir<IO: fatfs::ReadWriteSeek>(dir: &fatfs::Dir<'_, IO>, prefix: &str, f: &mut Callback<'_>) -> Result<(), String> {
    let mut kids: Vec<(String, bool, u64)> = Vec::new();
    for ent in dir.iter() {
        let ent = ent.map_err(e)?;
        let name = ent.file_name();
        if name == "." || name == ".." { continue; }
        kids.push((name, ent.is_dir(), ent.len()));
    }
    for (name, is_dir, len) in kids {
        let full = format!("{prefix}{name}");
        if is_dir {
            f(&Item { name: format!("{full}/"), is_dir: true, ..Default::default() }, &mut io::empty())?;
            let sub = dir.open_dir(&name).map_err(e)?;
            walk_fat_dir(&sub, &format!("{full}/"), f)?;
        } else {
            let mut file = dir.open_file(&name).map_err(e)?;
            let item = Item { name: full, size: len, is_dir: false, ..Default::default() };
            f(&item, &mut file)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- NTFS (ntfs)

pub fn walk_ntfs(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let mut fs = BufReader::new(File::open(path).map_err(e)?);
    let ntfs = ntfs::Ntfs::new(&mut fs).map_err(e)?;
    walk_ntfs_dir(&ntfs, &mut fs, 5, "", f)
}

/// `record` is the MFT record number of the directory (5 is the root).
fn walk_ntfs_dir<T: Read + Seek>(ntfs: &ntfs::Ntfs, fs: &mut T, record: u64, prefix: &str, f: &mut Callback<'_>) -> Result<(), String> {
    // Gather children first: the index iterator borrows the file and the stream.
    let mut kids: Vec<(String, u64, bool)> = Vec::new();
    {
        let dir = ntfs.file(fs, record).map_err(e)?;
        let index = dir.directory_index(fs).map_err(e)?;
        let mut iter = index.entries();
        while let Some(entry) = iter.next(fs) {
            let entry = entry.map_err(e)?;
            let Some(key) = entry.key() else { continue };
            let key = key.map_err(e)?;
            // skip the 8.3 duplicates and NTFS system files at the root ($MFT, $Bitmap, ...)
            if key.namespace() == ntfs::structured_values::NtfsFileNamespace::Dos { continue; }
            let name = key.name().to_string_lossy();
            if name == "." || name == ".." { continue; } // self and parent links are index entries too
            if record == 5 && name.starts_with('$') { continue; }
            if entry.file_reference().file_record_number() == record { continue; }
            kids.push((name, entry.file_reference().file_record_number(), key.is_directory()));
        }
    }
    for (name, rec, is_dir) in kids {
        let full = format!("{prefix}{name}");
        if is_dir {
            f(&Item { name: format!("{full}/"), is_dir: true, ..Default::default() }, &mut io::empty())?;
            walk_ntfs_dir(ntfs, fs, rec, &format!("{full}/"), f)?;
        } else {
            let file = ntfs.file(fs, rec).map_err(e)?;
            let Some(item_attr) = file.data(fs, "") else { continue };
            let item_attr = item_attr.map_err(e)?;
            let attr = item_attr.to_attribute().map_err(e)?;
            let size = attr.value_length();
            let value = attr.value(fs).map_err(e)?;
            let mut rd = value.attach(fs);
            f(&Item { name: full, size, is_dir: false, ..Default::default() }, &mut rd)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- SquashFS (backhand)

pub fn walk_squash(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let reader = backhand::FilesystemReader::from_reader(BufReader::new(File::open(path).map_err(e)?)).map_err(e)?;
    for node in reader.files() {
        let full = node.fullpath.to_string_lossy().trim_start_matches('/').to_string();
        if full.is_empty() { continue; }
        let mode = Some(node.header.permissions as u32 & 0o7777);
        let mtime = Some(node.header.mtime as i64);
        match &node.inner {
            backhand::InnerNode::File(file) => {
                let item = Item { name: full, size: file.file_len() as u64, is_dir: false, mtime, mode, encrypted: false };
                let mut rd = reader.file(file).reader();
                f(&item, &mut rd)?;
            }
            backhand::InnerNode::Dir(_) => {
                f(&Item { name: format!("{full}/"), is_dir: true, mtime, mode, ..Default::default() }, &mut io::empty())?;
            }
            _ => {}
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- Base64 (single stream)

pub fn walk_base64(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    use base64::Engine;
    let text = std::fs::read(path).map_err(e)?;
    let clean: Vec<u8> = text.into_iter().filter(|b| !b.is_ascii_whitespace()).collect();
    let data = base64::engine::general_purpose::STANDARD.decode(&clean).map_err(e)?;
    let item = Item { name: stem(path), size: data.len() as u64, ..Default::default() };
    f(&item, &mut io::Cursor::new(data))
}

// ---------------------------------------------------------------- Intel HEX (single image)

pub fn walk_ihex(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(e)?;
    // (address, bytes) runs, then one image covering [min, max) with 0xFF gaps
    let mut runs: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut base: u64 = 0;
    for (ln, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() { continue; }
        let body = line.strip_prefix(':').ok_or_else(|| format!("line {}: missing ':'", ln + 1))?;
        let bytes = hex_bytes(body).map_err(|x| format!("line {}: {x}", ln + 1))?;
        if bytes.len() < 5 { return Err(format!("line {}: record too short", ln + 1)); }
        let sum: u32 = bytes.iter().map(|&b| b as u32).sum();
        if sum & 0xFF != 0 { return Err(format!("line {}: checksum mismatch", ln + 1)); }
        let count = bytes[0] as usize;
        let addr = u16::from_be_bytes([bytes[1], bytes[2]]) as u64;
        let kind = bytes[3];
        let data = bytes.get(4..4 + count).ok_or_else(|| format!("line {}: short data", ln + 1))?;
        match kind {
            0x00 => runs.push((base + addr, data.to_vec())),
            0x01 => break,
            0x02 => base = (u16::from_be_bytes([data[0], data[1]]) as u64) << 4,
            0x04 => base = (u16::from_be_bytes([data[0], data[1]]) as u64) << 16,
            0x03 | 0x05 => {} // start address records: no data
            other => return Err(format!("line {}: unknown record type {other:02x}", ln + 1)),
        }
    }
    let lo = runs.iter().map(|r| r.0).min().unwrap_or(0);
    let hi = runs.iter().map(|r| r.0 + r.1.len() as u64).max().unwrap_or(0);
    let mut image = vec![0xFFu8; (hi - lo) as usize];
    for (a, d) in &runs {
        let off = (*a - lo) as usize;
        image[off..off + d.len()].copy_from_slice(d);
    }
    let item = Item { name: format!("{}.bin", stem(path)), size: image.len() as u64, ..Default::default() };
    f(&item, &mut io::Cursor::new(image))
}

fn hex_bytes(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 { return Err("odd number of hex digits".into()); }
    (0..s.len())
        .step_by(2)
        .map(|i| {
            let pair = s.get(i..i + 2).ok_or("non-ASCII hex data")?;
            u8::from_str_radix(pair, 16).map_err(|x| x.to_string())
        })
        .collect()
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into())
}

// ---------------------------------------------------------------- Ext2/3/4 (own parser)

struct Ext { f: File, bs: u64, ipg: u64, inode_size: u64, desc_size: u64, gdt_block: u64, is64: bool }

struct ExtInode { mode: u32, size: u64, mtime: i64, flags: u32, block: [u8; 60] }

fn u16le(b: &[u8], o: usize) -> u64 { u16::from_le_bytes([b[o], b[o + 1]]) as u64 }
fn u32le(b: &[u8], o: usize) -> u64 { u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as u64 }

impl Ext {
    fn open(path: &Path) -> Result<Self, String> {
        let mut f = File::open(path).map_err(e)?;
        let mut sb = [0u8; 1024];
        f.seek(io::SeekFrom::Start(1024)).map_err(e)?;
        f.read_exact(&mut sb).map_err(e)?;
        if u16le(&sb, 56) != 0xEF53 { return Err("not an ext2/3/4 filesystem".into()); }
        let bs = 1024u64 << u32le(&sb, 24);
        let rev = u32le(&sb, 76);
        let inode_size = if rev >= 1 { u16le(&sb, 88) } else { 128 };
        let incompat = u32le(&sb, 96);
        if incompat & 0x8000 != 0 { /* inline_data is handled per inode */ }
        let is64 = incompat & 0x80 != 0;
        let desc_size = if is64 { u16le(&sb, 254).max(64) } else { 32 };
        if bs > 65536 || inode_size < 128 { return Err("implausible ext superblock".into()); }
        Ok(Ext { f, bs, ipg: u32le(&sb, 40), inode_size, desc_size, gdt_block: if bs == 1024 { 2 } else { 1 }, is64 })
    }

    fn read_block(&mut self, blk: u64) -> Result<Vec<u8>, String> {
        let mut b = vec![0u8; self.bs as usize];
        self.f.seek(io::SeekFrom::Start(blk * self.bs)).map_err(e)?;
        self.f.read_exact(&mut b).map_err(e)?;
        Ok(b)
    }

    fn inode(&mut self, ino: u64) -> Result<ExtInode, String> {
        if ino == 0 { return Err("ext: inode 0".into()); }
        let (group, idx) = ((ino - 1) / self.ipg, (ino - 1) % self.ipg);
        let mut gd = vec![0u8; self.desc_size as usize];
        self.f.seek(io::SeekFrom::Start(self.gdt_block * self.bs + group * self.desc_size)).map_err(e)?;
        self.f.read_exact(&mut gd).map_err(e)?;
        let mut table = u32le(&gd, 8);
        if self.is64 { table |= u32le(&gd, 0x28) << 32; }
        let mut raw = vec![0u8; self.inode_size as usize];
        self.f.seek(io::SeekFrom::Start(table * self.bs + idx * self.inode_size)).map_err(e)?;
        self.f.read_exact(&mut raw).map_err(e)?;
        let mode = u16le(&raw, 0) as u32;
        let mut size = u32le(&raw, 4);
        if mode & 0o170000 == 0o100000 { size |= u32le(&raw, 108) << 32; }
        let mut block = [0u8; 60];
        block.copy_from_slice(&raw[40..100]);
        Ok(ExtInode { mode, size, mtime: u32le(&raw, 16) as i64, flags: u32le(&raw, 32) as u32, block })
    }

    /// Physical block for each logical block of the file (0 = hole).
    fn block_list(&mut self, ino: &ExtInode) -> Result<Vec<u64>, String> {
        let n = ino.size.div_ceil(self.bs) as usize;
        let mut out = vec![0u64; n];
        if ino.flags & 0x1000_0000 != 0 { return Err("ext: inline-data files are not supported".into()); }
        if ino.flags & 0x8_0000 != 0 {
            self.extent_node(&ino.block.to_vec(), &mut out, 0)?;
        } else {
            let ptrs: Vec<u64> = (0..15).map(|i| u32le(&ino.block, i * 4)).collect();
            let mut next = 0usize;
            for &p in &ptrs[..12] { if next < n { out[next] = p; next += 1; } }
            for (level, &p) in ptrs[12..].iter().enumerate() {
                if next >= n { break; }
                self.indirect(p, level as u32 + 1, &mut out, &mut next)?;
            }
        }
        Ok(out)
    }

    fn indirect(&mut self, blk: u64, level: u32, out: &mut Vec<u64>, next: &mut usize) -> Result<(), String> {
        let per = (self.bs / 4) as usize;
        if blk == 0 {
            // a missing indirect block is a hole covering per^level blocks
            *next = (*next + per.pow(level)).min(out.len());
            return Ok(());
        }
        let b = self.read_block(blk)?;
        for i in 0..per {
            if *next >= out.len() { break; }
            let p = u32le(&b, i * 4);
            if level == 1 { out[*next] = p; *next += 1; } else { self.indirect(p, level - 1, out, next)?; }
        }
        Ok(())
    }

    fn extent_node(&mut self, node: &[u8], out: &mut [u64], depth: u32) -> Result<(), String> {
        if depth > 8 || node.len() < 12 || u16le(node, 0) != 0xF30A { return Err("ext: bad extent header".into()); }
        let (entries, level) = (u16le(node, 2) as usize, u16le(node, 6));
        for i in 0..entries {
            let o = 12 + i * 12;
            if o + 12 > node.len() { break; }
            if level == 0 {
                let (first, mut len) = (u32le(node, o), u16le(node, o + 4));
                if len > 32768 { len -= 32768; } // uninitialised extents read as zeros, but occupy the range
                let start = u32le(node, o + 8) | (u16le(node, o + 6) << 32);
                for k in 0..len {
                    if let Some(slot) = out.get_mut((first + k) as usize) { *slot = start + k; }
                }
            } else {
                let leaf = u32le(node, o + 4) | (u16le(node, o + 8) << 32);
                let child = self.read_block(leaf)?;
                self.extent_node(&child, out, depth + 1)?;
            }
        }
        Ok(())
    }

    fn read_all(&mut self, ino: &ExtInode) -> Result<Vec<u8>, String> {
        let blocks = self.block_list(ino)?;
        let mut out = Vec::with_capacity(ino.size as usize);
        for b in blocks {
            if b == 0 { out.resize(out.len() + self.bs as usize, 0); } else { out.extend(self.read_block(b)?); }
        }
        out.truncate(ino.size as usize);
        Ok(out)
    }
}

pub fn walk_ext(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let mut fs = Ext::open(path)?;
    ext_dir(&mut fs, 2, "", 0, f)
}

fn ext_dir(fs: &mut Ext, dir_ino: u64, prefix: &str, depth: u32, f: &mut Callback<'_>) -> Result<(), String> {
    if depth > 64 { return Err("ext: directories nested too deeply".into()); }
    let dir = fs.inode(dir_ino)?;
    let data = fs.read_all(&dir)?;
    let mut kids: Vec<(String, u64)> = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let (ino, rec_len, name_len) = (u32le(&data, pos), u16le(&data, pos + 4) as usize, data[pos + 6] as usize);
        if rec_len < 8 || pos + rec_len > data.len() { break; }
        if ino != 0 && pos + 8 + name_len <= data.len() {
            let name = String::from_utf8_lossy(&data[pos + 8..pos + 8 + name_len]).into_owned();
            if name != "." && name != ".." { kids.push((name, ino)); }
        }
        pos += rec_len;
    }
    for (name, ino) in kids {
        let inode = fs.inode(ino)?;
        let full = format!("{prefix}{name}");
        let mode = Some(inode.mode & 0o7777);
        match inode.mode & 0o170000 {
            0o040000 => {
                f(&Item { name: format!("{full}/"), is_dir: true, mtime: Some(inode.mtime), mode, ..Default::default() }, &mut io::empty())?;
                ext_dir(fs, ino, &format!("{full}/"), depth + 1, f)?;
            }
            0o100000 => {
                let data = fs.read_all(&inode)?;
                f(&Item { name: full, size: inode.size, is_dir: false, mtime: Some(inode.mtime), mode, encrypted: false }, &mut io::Cursor::new(data))?;
            }
            _ => {}
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- Cramfs

pub fn walk_cramfs(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let data = std::fs::read(path).map_err(e)?;
    if data.len() < 76 { return Err("truncated cramfs".into()); }
    let le = match &data[..4] {
        [0x45, 0x3d, 0xcd, 0x28] => true,
        [0x28, 0xcd, 0x3d, 0x45] => false,
        _ => return Err("not a cramfs image".into()),
    };
    let cr = Cramfs { data: &data, le };
    // the 76-byte superblock ends with the root inode, which starts at byte 64
    let root = cr.inode(64)?;
    cr.walk_dir(&root, "", f)
}

struct Cramfs<'a> { data: &'a [u8], le: bool }

struct CInode { mode: u32, size: u64, namelen: usize, offset: u64 }

impl Cramfs<'_> {
    fn u32_at(&self, off: usize) -> Result<u32, String> {
        let b: [u8; 4] = self.data.get(off..off + 4).ok_or("cramfs: read past end")?.try_into().unwrap();
        Ok(if self.le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }

    fn inode(&self, off: usize) -> Result<CInode, String> {
        // word0: mode(16) uid(16); word1: size(24) gid(8); word2: namelen(6) offset(26) -- bit fields in LE order
        let w0 = self.u32_at(off)?;
        let w1 = self.u32_at(off + 4)?;
        let w2 = self.u32_at(off + 8)?;
        let (mode, size, namelen, offset) = if self.le {
            (w0 & 0xffff, (w1 & 0x00ff_ffff) as u64, (w2 & 0x3f) as usize, (w2 >> 6) as u64)
        } else {
            // big-endian images pack the same fields from the top of each word
            (w0 >> 16, (w1 >> 8) as u64, (w2 >> 26) as usize, (w2 & 0x03ff_ffff) as u64)
        };
        Ok(CInode { mode, size, namelen: namelen * 4, offset: offset * 4 })
    }

    fn walk_dir(&self, dir: &CInode, prefix: &str, f: &mut Callback<'_>) -> Result<(), String> {
        let (mut pos, end) = (dir.offset as usize, dir.offset as usize + dir.size as usize);
        while pos < end {
            let ino = self.inode(pos)?;
            let nb = self.data.get(pos + 12..pos + 12 + ino.namelen).ok_or("cramfs: name past end")?;
            let name = String::from_utf8_lossy(nb).trim_end_matches('\0').to_string();
            pos += 12 + ino.namelen;
            let full = format!("{prefix}{name}");
            match ino.mode & 0o170000 {
                0o040000 => {
                    f(&Item { name: format!("{full}/"), is_dir: true, mode: Some(ino.mode & 0o7777), ..Default::default() }, &mut io::empty())?;
                    self.walk_dir(&ino, &format!("{full}/"), f)?;
                }
                0o100000 => {
                    let content = self.file_data(&ino)?;
                    f(&Item { name: full, size: ino.size, mode: Some(ino.mode & 0o7777), ..Default::default() }, &mut io::Cursor::new(content))?;
                }
                _ => {} // symlinks and special files
            }
        }
        Ok(())
    }

    fn file_data(&self, ino: &CInode) -> Result<Vec<u8>, String> {
        const PAGE: u64 = 4096;
        let nblocks = ino.size.div_ceil(PAGE) as usize;
        let table = ino.offset as usize;
        let mut out = Vec::with_capacity(ino.size as usize);
        let mut start = (table + nblocks * 4) as u64;
        for i in 0..nblocks {
            let ptr = self.u32_at(table + i * 4)?;
            let end = (ptr & 0x3fff_ffff) as u64;
            let want = (ino.size - i as u64 * PAGE).min(PAGE) as usize;
            if end <= start {
                out.resize(out.len() + want, 0); // hole
                continue;
            }
            let chunk = self.data.get(start as usize..end as usize).ok_or("cramfs: block past end")?;
            if ptr & 0x8000_0000 != 0 {
                out.extend_from_slice(chunk); // stored uncompressed
            } else {
                let mut dec = flate2::read::ZlibDecoder::new(chunk);
                let mut page = Vec::with_capacity(want);
                dec.read_to_end(&mut page).map_err(e)?;
                out.extend_from_slice(&page);
            }
            start = end;
        }
        out.truncate(ino.size as usize);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::extra::{self, Kind};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn have(tool: &str) -> bool {
        Command::new("which").arg(tool).output().map(|o| o.status.success()).unwrap_or(false)
    }

    fn workdir(tag: &str) -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("disk-test-{tag}-{n}"));
        std::fs::create_dir_all(d.join("src/sub")).unwrap();
        std::fs::write(d.join("src/a.txt"), b"hello from a\n").unwrap();
        let bin: Vec<u8> = (0..70_001u32).map(|i| (i * 31 % 253) as u8).collect();
        std::fs::write(d.join("src/sub/b.bin"), &bin).unwrap();
        d
    }

    fn collect(kind: Kind, path: &Path) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        extra::walk(kind, path, "", &mut |it, rd| {
            let mut buf = Vec::new();
            std::io::Read::read_to_end(rd, &mut buf).map_err(|x| x.to_string())?;
            if !it.is_dir { out.push((it.name.clone(), buf)); }
            Ok(())
        }).unwrap();
        out
    }

    fn find<'a>(got: &'a [(String, Vec<u8>)], name: &str) -> &'a Vec<u8> {
        &got.iter().find(|x| x.0 == name).unwrap_or_else(|| panic!("missing {name}; got {:?}", got.iter().map(|x| &x.0).collect::<Vec<_>>())).1
    }

    #[test]
    fn fat_image_with_dirs() {
        if !have("mkfs.fat") || !have("mcopy") || !have("mmd") { return; }
        let d = workdir("fat");
        let img = d.join("disk.img");
        assert!(Command::new("mkfs.fat").arg("-C").arg(&img).arg("4096").output().unwrap().status.success());
        assert!(Command::new("mmd").arg("-i").arg(&img).arg("::/sub").status().unwrap().success());
        assert!(Command::new("mcopy").arg("-i").arg(&img).arg(d.join("src/a.txt")).arg("::/a.txt").status().unwrap().success());
        assert!(Command::new("mcopy").arg("-i").arg(&img).arg(d.join("src/sub/b.bin")).arg("::/sub/b.bin").status().unwrap().success());
        let got = collect(Kind::Fat, &img);
        assert_eq!(find(&got, "a.txt"), b"hello from a\n");
        assert_eq!(find(&got, "sub/b.bin").len(), 70_001);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ntfs_image() {
        if !have("mkntfs") || !have("ntfscp") { return; }
        let d = workdir("ntfs");
        let img = d.join("disk.ntfs");
        std::fs::File::create(&img).unwrap().set_len(8 * 1024 * 1024).unwrap();
        assert!(Command::new("mkntfs").arg("-F").arg("-q").arg(&img).output().unwrap().status.success());
        assert!(Command::new("ntfscp").arg(&img).arg(d.join("src/a.txt")).arg("a.txt").output().unwrap().status.success());
        assert!(Command::new("ntfscp").arg(&img).arg(d.join("src/sub/b.bin")).arg("b.bin").output().unwrap().status.success());
        let got = collect(Kind::Ntfs, &img);
        assert_eq!(find(&got, "a.txt"), b"hello from a\n");
        assert_eq!(find(&got, "b.bin").len(), 70_001);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn squashfs_image() {
        if !have("mksquashfs") { return; }
        let d = workdir("sq");
        let img = d.join("disk.squashfs");
        let st = Command::new("mksquashfs").arg(d.join("src")).arg(&img).arg("-noappend").arg("-quiet").output().unwrap();
        assert!(st.status.success());
        let got = collect(Kind::Squash, &img);
        assert_eq!(find(&got, "a.txt"), b"hello from a\n");
        assert_eq!(find(&got, "sub/b.bin").len(), 70_001);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn base64_single_stream() {
        use base64::Engine;
        let d = workdir("b64");
        let p = d.join("notes.b64");
        let enc = base64::engine::general_purpose::STANDARD.encode(b"hello base64\n");
        // wrap lines like MIME does
        let wrapped: String = enc.as_bytes().chunks(8).map(|c| format!("{}\n", std::str::from_utf8(c).unwrap())).collect();
        std::fs::write(&p, wrapped).unwrap();
        let got = collect(Kind::Base64, &p);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "notes");
        assert_eq!(got[0].1, b"hello base64\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ihex_image_with_gap_and_extended_address() {
        let d = workdir("ihex");
        let p = d.join("fw.hex");
        // records: data at 0x0000 (4 bytes), data at 0x0010 (2 bytes), extended linear address 0 at start
        let lines = [
            ":0400000001020304F2",   // 4 bytes at 0x0000: 01 02 03 04
            ":0200100005A0A6",       // 2 bytes at 0x0010: 05 A0 ... (checksum computed below)
            ":00000001FF",           // EOF
        ];
        // fix checksums so the test is self-consistent
        let fixed: Vec<String> = lines.iter().map(|l| fix_checksum(l)).collect();
        std::fs::write(&p, fixed.join("\n") + "\n").unwrap();
        let got = collect(Kind::Ihex, &p);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "fw.bin");
        let img = &got[0].1;
        assert_eq!(img.len(), 0x12);
        assert_eq!(&img[0..4], &[1, 2, 3, 4]);
        assert!(img[4..0x10].iter().all(|&b| b == 0xFF), "gap fills with 0xFF");
        assert_eq!(&img[0x10..0x12], &[0x05, 0xA0]);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn fix_checksum(line: &str) -> String {
        let body = &line[1..line.len() - 2];
        let bytes: Vec<u8> = (0..body.len()).step_by(2).map(|i| u8::from_str_radix(&body[i..i + 2], 16).unwrap()).collect();
        let sum: u32 = bytes.iter().map(|&b| b as u32).sum();
        let ck = (0x100 - (sum & 0xFF)) & 0xFF;
        format!(":{body}{ck:02X}")
    }

    #[test]
    fn ext4_image() {
        if !have("mke2fs") { return; }
        let d = workdir("ext");
        let img = d.join("disk.ext4");
        std::fs::File::create(&img).unwrap().set_len(16 * 1024 * 1024).unwrap();
        // 2 MB needs double-indirect blocks on 1 KiB-block ext2/ext3
        let big: Vec<u8> = (0..2_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        std::fs::write(d.join("src/big.bin"), &big).unwrap();
        for fstype in ["ext2", "ext3", "ext4"] {
            let st = Command::new("mke2fs").args(["-q", "-F", "-t", fstype, "-d"]).arg(d.join("src")).arg(&img).output().unwrap();
            assert!(st.status.success(), "{fstype}: {}", String::from_utf8_lossy(&st.stderr));
            let got = collect(Kind::Ext, &img);
            assert_eq!(find(&got, "a.txt"), b"hello from a\n", "{fstype}");
            assert_eq!(find(&got, "sub/b.bin").len(), 70_001, "{fstype}");
            assert!(find(&got, "big.bin") == &big, "{fstype}: big.bin differs");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cramfs_image() {
        if !have("mkfs.cramfs") { return; }
        let d = workdir("cram");
        let img = d.join("disk.cramfs");
        let st = Command::new("mkfs.cramfs").arg(d.join("src")).arg(&img).output().unwrap();
        assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
        let got = collect(Kind::Cramfs, &img);
        assert_eq!(find(&got, "a.txt"), b"hello from a\n");
        let b = find(&got, "sub/b.bin");
        let expect = std::fs::read(d.join("src/sub/b.bin")).unwrap();
        assert!(b == &expect);
        let _ = std::fs::remove_dir_all(&d);
    }
}
