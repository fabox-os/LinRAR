//! WIM (Windows Imaging Format) reader.
//!
//! Reads the container, image metadata and directory tree, and resources stored or compressed
//! with XPRESS, LZX or LZMS, including solid (ESD-style) resources. A solid resource is decoded in
//! full the first time one of its files is needed, so very large solid WIMs need that much memory.
use crate::extra::{Callback, Item};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }
fn u16le(b: &[u8], o: usize) -> u64 { u16::from_le_bytes([b[o], b[o + 1]]) as u64 }
fn u32le(b: &[u8], o: usize) -> u64 { u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as u64 }
fn u64le(b: &[u8], o: usize) -> u64 { u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) }

const FLAG_COMPRESSED: u8 = 0x04;
const FLAG_METADATA: u8 = 0x02;
const HDR_COMPRESSION: u64 = 0x2;
const HDR_XPRESS: u64 = 0x2_0000;
const HDR_LZX: u64 = 0x4_0000;
const HDR_LZMS: u64 = 0x8_0000;
const FLAG_SOLID: u8 = 0x10;

#[derive(Clone, Copy, PartialEq)]
enum Codec { Xpress, Lzx, Lzms }

#[derive(Clone, Copy)]
struct Res { size: u64, flags: u8, offset: u64, orig: u64, solid: usize }

fn res_at(b: &[u8], o: usize) -> Res {
    let sf = u64le(b, o);
    Res { size: sf & 0x00ff_ffff_ffff_ffff, flags: (sf >> 56) as u8, offset: u64le(b, o + 8), orig: u64le(b, o + 16), solid: usize::MAX }
}

/// Magic stored as the "original size" of the entry that describes a whole solid resource.
const SOLID_MAGIC: u64 = 1 << 32;

fn decode_chunk(codec: Codec, comp: &[u8], dst: &mut [u8], chunk: usize) -> Result<(), String> {
    match codec {
        Codec::Xpress => ms_compress::decompress_xpress(comp, dst).map_err(|x| format!("WIM XPRESS: {x:?}")),
        Codec::Lzx => ms_compress::lzx::decompress_lzx(comp, dst, chunk).map_err(|x| format!("WIM LZX: {x:?}")),
        Codec::Lzms => ms_compress::lzms::decompress_lzms(comp, dst).map_err(|x| format!("WIM LZMS: {x:?}")),
    }
}

struct Wim {
    f: File, lookup: HashMap<[u8; 20], Res>, metadata: Vec<Res>, codec: Option<Codec>, chunk_size: u64,
    solids: Vec<(u64, u64)>, // (offset, size in file) of each solid resource
    solid_cache: HashMap<usize, Vec<u8>>,
}

impl Wim {
    fn read_raw(&mut self, offset: u64, size: u64) -> Result<Vec<u8>, String> {
        let mut b = vec![0u8; size as usize];
        self.f.seek(SeekFrom::Start(offset)).map_err(e)?;
        self.f.read_exact(&mut b).map_err(e)?;
        Ok(b)
    }

    /// Decode a whole solid resource: header, table of compressed chunk sizes, then the chunks.
    fn solid_data(&mut self, idx: usize) -> Result<&Vec<u8>, String> {
        if !self.solid_cache.contains_key(&idx) {
            let (off, size) = *self.solids.get(idx).ok_or("WIM: solid resource index out of range")?;
            let raw = self.read_raw(off, size)?;
            if raw.len() < 16 { return Err("WIM: solid resource too short".into()); }
            let (total, chunk, fmt) = (u64le(&raw, 0), u32le(&raw, 8), u32le(&raw, 12));
            if chunk == 0 || total > (1 << 34) { return Err("WIM: implausible solid resource header".into()); }
            let codec = match fmt { 1 => Codec::Xpress, 2 => Codec::Lzx, 3 => Codec::Lzms, _ => return Err("WIM: unknown solid compression type".into()) };
            let n = total.div_ceil(chunk) as usize;
            let mut pos = 16 + n * 4;
            if pos > raw.len() { return Err("WIM: solid chunk table past end".into()); }
            let mut out = vec![0u8; total as usize];
            for i in 0..n {
                let csize = u32le(&raw, 16 + i * 4) as usize;
                let comp = raw.get(pos..pos + csize).ok_or("WIM: solid chunk past end")?;
                pos += csize;
                let o_start = i as u64 * chunk;
                let o_len = (total - o_start).min(chunk) as usize;
                let dst = &mut out[o_start as usize..o_start as usize + o_len];
                if comp.len() == o_len { dst.copy_from_slice(comp); continue; }
                decode_chunk(codec, comp, dst, chunk as usize)?;
            }
            self.solid_cache.insert(idx, out);
        }
        Ok(&self.solid_cache[&idx])
    }

    fn read_res(&mut self, r: Res) -> Result<Vec<u8>, String> {
        if r.flags & FLAG_SOLID != 0 {
            let data = self.solid_data(r.solid)?;
            let (a, b) = (r.offset as usize, (r.offset + r.size) as usize);
            return data.get(a..b).map(|x| x.to_vec()).ok_or_else(|| "WIM: file lies outside its solid resource".to_string());
        }
        if r.flags & FLAG_COMPRESSED == 0 {
            return self.read_raw(r.offset, r.size);
        }
        let codec = self.codec.ok_or("WIM: compressed resource in a WIM that declares no compression")?;
        if self.chunk_size == 0 || r.orig > (1 << 34) { return Err("WIM: implausible chunk size or resource size".into()); }
        let raw = self.read_raw(r.offset, r.size)?;
        let chunk = self.chunk_size;
        let n_chunks = r.orig.div_ceil(chunk) as usize;
        // chunk table: offsets of chunks 1.. relative to the end of the table (4 bytes each, 8 for >= 4 GiB)
        let width = if r.orig >= (1 << 32) { 8 } else { 4 };
        let table_len = (n_chunks.saturating_sub(1)) * width;
        if table_len > raw.len() { return Err("WIM: chunk table past end of resource".into()); }
        let data = &raw[table_len..];
        let off = |i: usize| -> usize {
            if i == 0 { 0 } else if i >= n_chunks { data.len() } else {
                let o = &raw[(i - 1) * width..i * width];
                if width == 4 { u32::from_le_bytes(o.try_into().unwrap()) as usize } else { u64::from_le_bytes(o.try_into().unwrap()) as usize }
            }
        };
        let mut out = vec![0u8; r.orig as usize];
        for i in 0..n_chunks {
            let (start, end) = (off(i), off(i + 1));
            let comp = data.get(start..end).ok_or("WIM: chunk offsets out of range")?;
            let o_start = i as u64 * chunk;
            let o_len = (r.orig - o_start).min(chunk) as usize;
            let dst = &mut out[o_start as usize..o_start as usize + o_len];
            if comp.len() == o_len {
                dst.copy_from_slice(comp); // stored: compression did not help
                continue;
            }
            decode_chunk(codec, comp, dst, chunk as usize)?;
        }
        Ok(out)
    }
}

pub fn walk_wim(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let mut file = File::open(path).map_err(e)?;
    let mut h = [0u8; 208];
    file.read_exact(&mut h).map_err(e)?;
    if &h[..8] != b"MSWIM\0\0\0" { return Err("not a WIM file".into()); }
    let flags = u32le(&h, 16);
    let images = u32le(&h, 44) as usize;
    let table = res_at(&h, 48);
    let codec = if flags & HDR_COMPRESSION == 0 { None } else if flags & HDR_XPRESS != 0 { Some(Codec::Xpress) }
        else if flags & HDR_LZX != 0 { Some(Codec::Lzx) } else if flags & HDR_LZMS != 0 { Some(Codec::Lzms) }
        else { return Err("WIM: unknown compression type".into()) };
    let mut wim = Wim { f: file, lookup: HashMap::new(), metadata: Vec::new(), codec, chunk_size: u32le(&h, 20), solids: Vec::new(), solid_cache: HashMap::new() };

    // lookup table: 50-byte entries (resource header, part, refcount, SHA-1)
    let raw = wim.read_res(table)?;
    for ent in raw.chunks_exact(50) {
        let mut r = res_at(ent, 0);
        if r.flags & FLAG_SOLID != 0 {
            if r.orig == SOLID_MAGIC {
                // describes one whole solid resource; the entries after it are blobs inside it
                wim.solids.push((r.offset, r.size));
                continue;
            }
            r.solid = wim.solids.len().checked_sub(1).ok_or("WIM: solid blob before any solid resource")?;
        }
        if r.flags & FLAG_METADATA != 0 {
            wim.metadata.push(r);
        } else {
            let mut hash = [0u8; 20];
            hash.copy_from_slice(&ent[30..50]);
            wim.lookup.insert(hash, r);
        }
    }
    let n = images.min(wim.metadata.len());
    for i in 0..n {
        let prefix = if images > 1 { format!("{}/", i + 1) } else { String::new() };
        let meta = wim.read_res(wim.metadata[i])?;
        walk_image(&mut wim, &meta, &prefix, f)?;
    }
    Ok(())
}

struct Dentry { length: u64, attrs: u32, subdir: u64, hash: [u8; 20], name: String, next: usize }

fn parse_dentry(m: &[u8], off: usize) -> Result<Option<Dentry>, String> {
    if off + 8 > m.len() { return Ok(None); }
    let length = u64le(m, off);
    if length == 0 { return Ok(None); } // end of a directory's child list
    if length < 102 || off + length as usize > m.len() { return Err("WIM: corrupt directory entry".into()); }
    let attrs = u32le(m, off + 8) as u32;
    let subdir = u64le(m, off + 16);
    let mut hash = [0u8; 20];
    hash.copy_from_slice(&m[off + 64..off + 84]);
    let streams = u16le(m, off + 96) as usize;
    let short = u16le(m, off + 98) as usize;
    let nlen = u16le(m, off + 100) as usize;
    let units: Vec<u16> = m.get(off + 102..off + 102 + nlen).ok_or("WIM: name past end")?
        .chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let name = String::from_utf16_lossy(&units);
    let _ = short;
    let mut next = off + ((length as usize + 7) & !7);
    // alternate data streams follow the entry; the unnamed one carries the file's hash
    for _ in 0..streams {
        if next + 38 > m.len() { return Err("WIM: stream entry past end".into()); }
        let slen = u64le(m, next) as usize;
        let snlen = u16le(m, next + 36) as usize;
        if snlen == 0 { hash.copy_from_slice(&m[next + 16..next + 36]); }
        next += (slen.max(38) + 7) & !7;
    }
    Ok(Some(Dentry { length, attrs, subdir, hash, name, next }))
}

fn walk_image(wim: &mut Wim, meta: &[u8], prefix: &str, f: &mut Callback<'_>) -> Result<(), String> {
    if meta.len() < 8 { return Err("WIM: empty image metadata".into()); }
    // security data first; the root directory entry follows, 8-byte aligned
    let sec_len = u32le(meta, 0) as usize;
    let root_off = (sec_len.max(8) + 7) & !7;
    let root = parse_dentry(meta, root_off)?.ok_or("WIM: no root directory")?;
    walk_dir(wim, meta, root.subdir as usize, prefix, 0, f)
}

fn walk_dir(wim: &mut Wim, meta: &[u8], mut off: usize, prefix: &str, depth: u32, f: &mut Callback<'_>) -> Result<(), String> {
    if depth > 64 { return Err("WIM: directories nested too deeply".into()); }
    if off == 0 { return Ok(()); }
    while let Some(d) = parse_dentry(meta, off)? {
        let full = format!("{prefix}{}", d.name);
        if d.attrs & 0x10 != 0 {
            f(&Item { name: format!("{full}/"), is_dir: true, ..Default::default() }, &mut io::empty())?;
            walk_dir(wim, meta, d.subdir as usize, &format!("{full}/"), depth + 1, f)?;
        } else {
            let data = if d.hash == [0u8; 20] {
                Vec::new() // empty file
            } else {
                let r = *wim.lookup.get(&d.hash).ok_or_else(|| format!("WIM: no data for {full}"))?;
                wim.read_res(r)?
            };
            f(&Item { name: full, size: data.len() as u64, ..Default::default() }, &mut io::Cursor::new(data))?;
        }
        let _ = d.length;
        off = d.next;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::archive::{self, Progress};
    use std::path::{Path, PathBuf};

    fn data(name: &str) -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/wim").join(name) }

    fn same_tree(a: &Path, b: &Path) {
        fn files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() { files(root, &p, out); } else { out.push(p.strip_prefix(root).unwrap().to_path_buf()); }
            }
        }
        let (mut fa, mut fb) = (Vec::new(), Vec::new());
        files(a, a, &mut fa);
        files(b, b, &mut fb);
        fa.sort(); fb.sort();
        assert_eq!(fa, fb);
        for f in fa { assert!(std::fs::read(a.join(&f)).unwrap() == std::fs::read(b.join(&f)).unwrap(), "{} differs", f.display()); }
    }

    /// WIMs written by wimlib 1.14.4 (the reference implementation) with each codec and chunk size.
    #[test]
    fn wimlib_made_wims_extract_exactly() {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("wim-{n}"));
        for name in ["xpress", "xpress4k", "xpress64k", "lzx", "lzx64k", "lzms", "lzms32k", "solid-xpress", "solid-lzx", "solid-lzms-small-chunks"] {
            let out = root.join(name);
            let p = Progress::default();
            let (_, entries) = archive::list(&data(&format!("{name}.wim")), "").unwrap_or_else(|e| panic!("{name}: list: {e}"));
            assert!(entries.iter().any(|e| e.path == "t.txt"), "{name}: {:?}", entries.iter().map(|e| &e.path).collect::<Vec<_>>());
            archive::test(&data(&format!("{name}.wim")), "", &p).unwrap_or_else(|e| panic!("{name}: test: {e}"));
            archive::extract(&data(&format!("{name}.wim")), &out, "", None, true, false, &p).unwrap_or_else(|e| panic!("{name}: extract: {e}"));
            same_tree(&data("src"), &out);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn multi_image_wim_prefixes_each_image() {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let out = std::env::temp_dir().join(format!("wim-multi-{n}"));
        let p = Progress::default();
        archive::extract(&data("multi.wim"), &out, "", None, true, false, &p).unwrap();
        same_tree(&data("src"), &out.join("1"));
        assert_eq!(std::fs::read(out.join("2/second.txt")).unwrap(), b"two\n");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn solid_lzms_wim_extracts_exactly() {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let out = std::env::temp_dir().join(format!("wim-solid-{n}"));
        let p = Progress::default();
        archive::extract(&data("lzms-solid.wim"), &out, "", None, true, false, &p).unwrap();
        same_tree(&data("src"), &out);
        let _ = std::fs::remove_dir_all(&out);
    }
}
