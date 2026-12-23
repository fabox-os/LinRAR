//! Read-only archive formats: CAB, RAR, ar (incl. .deb), CPIO (newc/odc), ISO 9660.
//!
//! Each format is walked with one callback per entry, so list, extract and test
//! all share the same code path.
use std::fs::File;
use std::io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Cab, Rar, Ar, Cpio, Iso, Arj, Lzh, Rpm, Fat, Ntfs, Squash, Base64, Ihex, Vhd, Vdi, Qcow, Vmdk, Parts, Ext, Cramfs, Udf, Vhdx, Split, Elf, Sparse, Wim }

#[derive(Clone, Debug, Default)]
pub struct Item {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    pub mtime: Option<i64>,
    pub mode: Option<u32>,
    pub encrypted: bool,
}

pub type Callback<'a> = dyn FnMut(&Item, &mut dyn Read) -> Result<(), String> + 'a;

fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }

/// Entries read from headers alone (with their stored CRC32), for formats where that
/// is possible. Listing then needs no password for unencrypted names, costs no
/// decompression, and still works when some file inside is damaged.
pub fn headers(kind: Kind, path: &Path, pw: &str) -> Option<Result<Vec<(Item, Option<u32>)>, String>> {
    match kind {
        Kind::Rar => Some(rar_headers(path, pw)),
        Kind::Arj => Some(arj_headers(path)),
        Kind::Lzh => Some(lzh_headers(path)),
        _ => None,
    }
}

fn rar_item(hdr: &unrar::FileHeader) -> Item {
    Item {
        name: hdr.filename.to_string_lossy().into_owned(),
        size: hdr.unpacked_size,
        is_dir: hdr.is_directory(),
        mtime: None,
        mode: Some(hdr.file_attr),
        encrypted: hdr.is_encrypted(),
    }
}

fn rar_headers(path: &Path, pw: &str) -> Result<Vec<(Item, Option<u32>)>, String> {
    let p = path.to_path_buf();
    let open = if pw.is_empty() {
        unrar::Archive::new(&p).open_for_listing()
    } else {
        unrar::Archive::with_password(&p, &pw.to_string()).open_for_listing()
    };
    let mut out = Vec::new();
    for entry in open.map_err(|x| format!("{x:?}"))? {
        let hdr = entry.map_err(|x| format!("{x:?}"))?;
        out.push((rar_item(&hdr), (!hdr.is_directory()).then_some(hdr.file_crc)));
    }
    Ok(out)
}

fn arj_item(h: &unarj_rs::local_file_header::LocalFileHeader) -> Item {
    Item {
        name: h.name.replace('\\', "/"),
        size: h.original_size as u64,
        is_dir: matches!(h.file_type, unarj_rs::local_file_header::FileType::Directory),
        mtime: None,
        mode: None,
        encrypted: h.is_garbled(),
    }
}

fn arj_headers(path: &Path) -> Result<Vec<(Item, Option<u32>)>, String> {
    let file = BufReader::new(File::open(path).map_err(e)?);
    let mut arj = unarj_rs::arj_archive::ArjArchieve::new(file).map_err(e)?;
    let mut out = Vec::new();
    while let Some(h) = arj.get_next_entry().map_err(e)? {
        let item = arj_item(&h);
        let crc = (!item.is_dir).then_some(h.original_crc32);
        arj.skip(&h).map_err(e)?;
        out.push((item, crc));
    }
    Ok(out)
}

fn lzh_item(h: &delharc::LhaHeader) -> Item {
    Item {
        name: h.parse_pathname_to_str().replace('\\', "/"), // joins the directory and file-name extension headers
        size: h.original_size,
        is_dir: h.is_directory(),
        mtime: None,
        mode: None,
        encrypted: false,
    }
}

fn lzh_headers(path: &Path) -> Result<Vec<(Item, Option<u32>)>, String> {
    let file = BufReader::new(File::open(path).map_err(e)?);
    let mut lha = delharc::LhaDecodeReader::new(file).map_err(|x| format!("LZH: {x}"))?;
    let mut out = Vec::new();
    loop {
        out.push((lzh_item(lha.header()), None));
        if !lha.next_file().map_err(|x| format!("LZH: {x}"))? { break; }
    }
    Ok(out)
}

/// Walk every entry of `path`. Directories are passed with an empty reader.
pub fn walk(kind: Kind, path: &Path, pw: &str, f: &mut Callback<'_>) -> Result<(), String> {
    match kind {
        Kind::Cab => walk_cab(path, f),
        Kind::Rar => walk_rar(path, pw, f),
        Kind::Ar => walk_ar(path, f),
        Kind::Cpio => walk_cpio(path, f),
        Kind::Iso => walk_iso(path, f),
        Kind::Arj => walk_arj(path, f),
        Kind::Lzh => walk_lzh(path, f),
        Kind::Rpm => walk_rpm(path, f),
        Kind::Fat => crate::disk::walk_fat(path, f),
        Kind::Ntfs => crate::disk::walk_ntfs(path, f),
        Kind::Squash => crate::disk::walk_squash(path, f),
        Kind::Base64 => crate::disk::walk_base64(path, f),
        Kind::Ihex => crate::disk::walk_ihex(path, f),
        Kind::Vhd => crate::vdisk::walk_vhd(path, f),
        Kind::Vdi => crate::vdisk::walk_vdi(path, f),
        Kind::Qcow => crate::vdisk::walk_qcow(path, f),
        Kind::Vmdk => crate::vdisk::walk_vmdk(path, f),
        Kind::Vhdx => crate::vdisk::walk_vhdx(path, f),
        Kind::Split => crate::misc::walk_split(path, f),
        Kind::Elf => crate::misc::walk_elf(path, f),
        Kind::Sparse => crate::vdisk::walk_sparse(path, f),
        Kind::Wim => crate::wim::walk_wim(path, f),
        Kind::Parts => crate::parts::walk_parts(path, f),
        Kind::Ext => crate::disk::walk_ext(path, f),
        Kind::Cramfs => crate::disk::walk_cramfs(path, f),
        Kind::Udf => crate::udf::walk_udf(path, f),
    }
}

// ---------------------------------------------------------------- CAB

fn walk_cab(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let file = BufReader::new(File::open(path).map_err(e)?);
    let mut cab = cab::Cabinet::new(file).map_err(e)?;
    // Collect names first: reading borrows the cabinet mutably.
    let mut files: Vec<Item> = Vec::new();
    for folder in cab.folder_entries() {
        for fe in folder.file_entries() {
            files.push(Item {
                name: fe.name().to_string(),
                size: fe.uncompressed_size() as u64,
                is_dir: false,
                mtime: fe.datetime().map(|d| d.assume_utc().unix_timestamp()),
                ..Default::default()
            });
        }
    }
    for it in files {
        let mut r = cab.read_file(&it.name).map_err(|x| format!("{}: {x}", it.name))?;
        f(&it, &mut r)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- RAR (read-only, unrar licence)

fn walk_rar(path: &Path, pw: &str, f: &mut Callback<'_>) -> Result<(), String> {
    let p = path.to_path_buf();
    let open = if pw.is_empty() {
        unrar::Archive::new(&p).open_for_processing()
    } else {
        unrar::Archive::with_password(&p, &pw.to_string()).open_for_processing()
    };
    let mut arc = open.map_err(|x| format!("{x:?}"))?;
    loop {
        let before = match arc.read_header().map_err(|x| format!("{x:?}"))? {
            Some(b) => b,
            None => break,
        };
        let item = rar_item(before.entry());
        if item.is_dir {
            f(&item, &mut io::empty())?;
            arc = before.skip().map_err(|x| format!("{x:?}"))?;
        } else {
            let (data, next) = before.read().map_err(|x| format!("{x:?}"))?;
            f(&item, &mut Cursor::new(data))?;
            arc = next;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- ar (.a, .deb)

fn walk_ar(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let file = BufReader::new(File::open(path).map_err(e)?);
    let mut ar = ar::Archive::new(file);
    while let Some(ent) = ar.next_entry() {
        let mut ent = ent.map_err(e)?;
        let id = String::from_utf8_lossy(ent.header().identifier()).into_owned();
        // GNU symbol and long-name tables are bookkeeping, not files.
        if id == "/" || id == "//" || id == "/SYM64/" { continue; }
        let item = Item {
            name: id.trim_end_matches('/').to_string(),
            size: ent.header().size(),
            is_dir: false,
            mtime: Some(ent.header().mtime() as i64),
            mode: Some(ent.header().mode()),
            encrypted: false,
        };
        f(&item, &mut ent)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- CPIO (newc, crc, odc)

fn hex(b: &[u8]) -> Result<u64, String> {
    let s = std::str::from_utf8(b).map_err(e)?;
    u64::from_str_radix(s, 16).map_err(e)
}
fn oct(b: &[u8]) -> Result<u64, String> {
    let s = std::str::from_utf8(b).map_err(e)?;
    u64::from_str_radix(s, 8).map_err(e)
}

fn walk_cpio(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    walk_cpio_from(BufReader::new(File::open(path).map_err(e)?), f)
}

fn walk_cpio_from<R: Read>(mut r: R, f: &mut Callback<'_>) -> Result<(), String> {
    loop {
        let mut magic = [0u8; 6];
        r.read_exact(&mut magic).map_err(|_| "truncated CPIO header".to_string())?;
        let (mode, mtime, size, namesize, header_rest_pad);
        match &magic {
            b"070701" | b"070702" => {
                let mut h = [0u8; 104];
                r.read_exact(&mut h).map_err(e)?;
                // fields: ino mode uid gid nlink mtime filesize devmaj devmin rdevmaj rdevmin namesize check
                let field = |i: usize| hex(&h[i * 8..i * 8 + 8]);
                mode = field(1)? as u32;
                mtime = field(5)? as i64;
                size = field(6)?;
                namesize = field(11)? as usize;
                header_rest_pad = (110 + namesize) % 4;
            }
            b"070707" => {
                let mut h = [0u8; 70];
                r.read_exact(&mut h).map_err(e)?;
                // after the magic: dev ino mode uid gid nlink rdev mtime(11) namesize(6) filesize(11)
                mode = oct(&h[12..18])? as u32;
                mtime = oct(&h[42..53])? as i64;
                namesize = oct(&h[53..59])? as usize;
                size = oct(&h[59..70])?;
                header_rest_pad = 0; // odc has no padding
            }
            _ => return Err("not a CPIO archive".into()),
        }
        let mut name = vec![0u8; namesize];
        r.read_exact(&mut name).map_err(e)?;
        if header_rest_pad > 0 {
            let mut pad = vec![0u8; (4 - header_rest_pad) % 4];
            r.read_exact(&mut pad).map_err(e)?;
        }
        let name = String::from_utf8_lossy(&name).trim_end_matches('\0').to_string();
        if name == "TRAILER!!!" { break; }
        let is_dir = (mode & 0o170000) == 0o040000;
        let item = Item {
            name: name.trim_start_matches("./").to_string(),
            size,
            is_dir,
            mtime: Some(mtime),
            mode: Some(mode & 0o7777),
            encrypted: false,
        };
        let mut data = (&mut r).take(size);
        f(&item, &mut data)?;
        // skip any unread remainder of this entry
        io::copy(&mut data, &mut io::sink()).map_err(e)?;
        drop(data);
        // data padding: newc pads data to 4 bytes; odc does not
        if matches!(&magic, b"070701" | b"070702") {
            let pad = (4 - (size % 4)) % 4;
            let mut skip = vec![0u8; pad as usize];
            r.read_exact(&mut skip).map_err(e)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- ARJ

fn walk_arj(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let file = BufReader::new(File::open(path).map_err(e)?);
    let mut arj = unarj_rs::arj_archive::ArjArchieve::new(file).map_err(e)?;
    while let Some(h) = arj.get_next_entry().map_err(e)? {
        let item = arj_item(&h);
        let is_dir = item.is_dir;
        if is_dir {
            f(&item, &mut io::empty())?;
            arj.skip(&h).map_err(e)?;
        } else {
            let data = arj.read(&h).map_err(|x| format!("{}: {x}", item.name))?;
            f(&item, &mut Cursor::new(data))?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- LZH / LHA (delharc)

fn walk_lzh(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let file = BufReader::new(File::open(path).map_err(e)?);
    let mut lha = delharc::LhaDecodeReader::new(file).map_err(|x| format!("LZH: {x}"))?;
    loop {
        let item = lzh_item(lha.header());
        let is_dir = item.is_dir;
        if !is_dir {
            f(&item, &mut lha)?;
        }
        let more = lha.next_file().map_err(|x| format!("LZH: {x}"))?;
        if !more { break; }
    }
    Ok(())
}

// ---------------------------------------------------------------- RPM

const RPM_LEAD: usize = 96;

fn be32(b: &[u8]) -> u64 { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as u64 }

/// Read one RPM header structure (signature or main) at `pos`; return its total length.
fn rpm_header_len<R: Read + Seek>(r: &mut R, pos: u64) -> Result<u64, String> {
    r.seek(SeekFrom::Start(pos)).map_err(e)?;
    let mut h = [0u8; 16];
    r.read_exact(&mut h).map_err(e)?;
    if h[0..3] != [0x8e, 0xad, 0xe8] { return Err("bad RPM header magic".into()); }
    let nindex = be32(&h[8..12]);
    let hsize = be32(&h[12..16]);
    Ok(16 + nindex * 16 + hsize)
}

fn walk_rpm(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let mut r = BufReader::new(File::open(path).map_err(e)?);
    let mut lead = [0u8; RPM_LEAD];
    r.read_exact(&mut lead).map_err(e)?;
    if lead[0..4] != [0xed, 0xab, 0xee, 0xdb] { return Err("not an RPM package".into()); }
    // signature header: padded to 8 bytes
    let mut pos = RPM_LEAD as u64;
    let sig = rpm_header_len(&mut r, pos)?;
    pos += sig;
    pos = (pos + 7) / 8 * 8;
    // main header: not padded
    let main = rpm_header_len(&mut r, pos)?;
    pos += main;
    // payload starts at `pos`; sniff its compression
    r.seek(SeekFrom::Start(pos)).map_err(e)?;
    let head = r.fill_buf().map_err(e)?.to_vec();
    let mut payload: Box<dyn Read> = if head.starts_with(&[0x1f, 0x8b]) {
        Box::new(flate2::read::MultiGzDecoder::new(r))
    } else if head.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) {
        Box::new(liblzma::read::XzDecoder::new_multi_decoder(r))
    } else if head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Box::new(zstd::stream::read::Decoder::new(r).map_err(e)?)
    } else if head.starts_with(b"BZh") {
        Box::new(bzip2::read::MultiBzDecoder::new(r))
    } else if head.starts_with(&[0x5d, 0x00, 0x00]) {
        let stream = liblzma::stream::Stream::new_lzma_decoder(u64::MAX).map_err(e)?;
        Box::new(liblzma::read::XzDecoder::new_stream(r, stream))
    } else {
        Box::new(r)
    };
    walk_cpio_from(&mut payload, f)
}

// ---------------------------------------------------------------- ISO 9660

const SECTOR: u64 = 2048;

fn le32(b: &[u8]) -> u32 { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) }

fn walk_iso(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let mut file = BufReader::new(File::open(path).map_err(e)?);
    // Primary Volume Descriptor starts at sector 16; type 1 and id "CD001".
    let mut root: Option<(u32, u32)> = None;
    let mut joliet: Option<(u32, u32)> = None;
    for sector in 16u64..32 {
        file.seek(SeekFrom::Start(sector * SECTOR)).map_err(e)?;
        let mut vd = [0u8; 2048];
        file.read_exact(&mut vd).map_err(e)?;
        if &vd[1..6] != b"CD001" { return Err("not an ISO 9660 image".into()); }
        match vd[0] {
            1 => {
                let rec = &vd[156..190];
                root = Some((le32(&rec[2..6]), le32(&rec[10..14])));
            }
            // Joliet supplementary descriptor: UCS-2 names, selected by an escape sequence
            2 if matches!(&vd[88..91], b"%/@" | b"%/C" | b"%/E") => {
                let rec = &vd[156..190];
                joliet = Some((le32(&rec[2..6]), le32(&rec[10..14])));
            }
            255 => break,
            _ => continue,
        }
    }
    // prefer Joliet (full Unicode names); otherwise primary names plus Rock Ridge
    let (lba, len, is_joliet) = match (joliet, root) {
        (Some((l, n)), _) => (l, n, true),
        (None, Some((l, n))) => (l, n, false),
        _ => return Err("ISO: no primary volume descriptor".into()),
    };
    iso_dir(&mut file, lba, len, "", is_joliet, f)
}

fn iso_dir<R: Read + Seek>(r: &mut R, lba: u32, len: u32, prefix: &str, joliet: bool, f: &mut Callback<'_>) -> Result<(), String> {
    r.seek(SeekFrom::Start(lba as u64 * SECTOR)).map_err(e)?;
    let mut buf = vec![0u8; len as usize];
    r.read_exact(&mut buf).map_err(e)?;
    let mut pos = 0usize;
    let mut subdirs: Vec<(u32, u32, String)> = Vec::new();
    while pos < buf.len() {
        let rl = buf[pos] as usize;
        if rl == 0 {
            // records do not span sectors: skip to the next sector boundary
            pos = ((pos as u64 / SECTOR + 1) * SECTOR) as usize;
            continue;
        }
        let rec = &buf[pos..pos + rl];
        let ext_lba = le32(&rec[2..6]);
        let data_len = le32(&rec[10..14]);
        let flags = rec[25];
        let nlen = rec[32] as usize;
        let raw = &rec[33..33 + nlen];
        pos += rl;
        if nlen == 1 && (raw[0] == 0 || raw[0] == 1) { continue; } // "." and ".."
        let mut name = if joliet {
            let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&units)
        } else {
            String::from_utf8_lossy(raw).into_owned()
        };
        if let Some(i) = name.rfind(';') { name.truncate(i); } // strip ";1"
        if !joliet {
            // Rock Ridge alternate name (NM) lives in the System Use area after the name
            let su = 33 + nlen + if nlen % 2 == 0 { 1 } else { 0 };
            if let Some(nm) = rock_ridge_name(rec.get(su..).unwrap_or(&[])) { name = nm; }
        }
        let full = format!("{prefix}{name}");
        if flags & 0x02 != 0 {
            let item = Item { name: format!("{full}/"), is_dir: true, ..Default::default() };
            f(&item, &mut io::empty())?;
            subdirs.push((ext_lba, data_len, format!("{full}/")));
        } else {
            let item = Item { name: full.clone(), size: data_len as u64, is_dir: false, ..Default::default() };
            r.seek(SeekFrom::Start(ext_lba as u64 * SECTOR)).map_err(e)?;
            let mut data = (&mut *r).take(data_len as u64);
            f(&item, &mut data)?;
        }
    }
    for (l, n, p) in subdirs {
        iso_dir(r, l, n, &p, joliet, f)?;
    }
    Ok(())
}

/// Concatenate the SUSP "NM" entries of a System Use area, if any.
fn rock_ridge_name(mut su: &[u8]) -> Option<String> {
    let mut out: Vec<u8> = Vec::new();
    let mut found = false;
    while su.len() >= 4 {
        let len = su[2] as usize;
        if len < 4 || len > su.len() { break; }
        if &su[..2] == b"NM" && len > 5 {
            let flags = su[4];
            if flags & 0x06 == 0 { // not "." or ".."
                out.extend_from_slice(&su[5..len]);
                found = true;
            }
        }
        su = &su[len..];
    }
    found.then(|| String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn tool_ok(name: &str) -> bool {
        Command::new(name).arg("--version").output().is_ok() || Command::new("which").arg(name).output().map(|o| o.status.success()).unwrap_or(false)
    }

    fn workdir(tag: &str) -> std::path::PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("extra-test-{tag}-{n}"));
        std::fs::create_dir_all(d.join("src/sub")).unwrap();
        std::fs::write(d.join("src/a.txt"), b"hello from a\n").unwrap();
        let bin: Vec<u8> = (0..70_001u32).map(|i| (i * 31 % 253) as u8).collect();
        std::fs::write(d.join("src/sub/b.bin"), &bin).unwrap();
        d
    }

    fn collect(kind: Kind, path: &Path) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        walk(kind, path, "", &mut |it, rd| {
            let mut buf = Vec::new();
            rd.read_to_end(&mut buf).map_err(|x| x.to_string())?;
            if !it.is_dir { out.push((it.name.clone(), buf)); }
            Ok(())
        }).unwrap();
        out
    }

    #[test]
    fn cab_roundtrip() {
        use std::io::Write;
        let d = workdir("cab");
        let cab_path = d.join("out.cab");
        let mut b = cab::CabinetBuilder::new();
        {
            let f = b.add_folder(cab::CompressionType::MsZip);
            f.add_file("a.txt");
            f.add_file("sub_b.bin");
        }
        let mut w = b.build(std::io::Cursor::new(Vec::new())).unwrap();
        let data = [b"hello from a\n".to_vec(), std::fs::read(d.join("src/sub/b.bin")).unwrap()];
        let mut i = 0;
        while let Some(mut fw) = w.next_file().unwrap() {
            fw.write_all(&data[i]).unwrap();
            i += 1;
        }
        let bytes = w.finish().unwrap().into_inner();
        std::fs::write(&cab_path, bytes).unwrap();
        let got = collect(Kind::Cab, &cab_path);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].1, data[0]);
        assert_eq!(got[1].1, data[1]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ar_roundtrip() {
        if !tool_ok("ar") { return; }
        let d = workdir("ar");
        let out = d.join("a.a");
        let st = Command::new("ar").current_dir(d.join("src")).arg("rcs").arg(&out).arg("a.txt").arg("sub/b.bin").status().unwrap();
        assert!(st.success());
        let got = collect(Kind::Ar, &out);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].1, b"hello from a\n");
        assert_eq!(got[1].1.len(), 70_001);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn cpio_roundtrip(fmt: &str) {
        if !tool_ok("cpio") { return; }
        let d = workdir(&format!("cpio-{fmt}"));
        let out = d.join("x.cpio");
        let list = Command::new("sh").current_dir(d.join("src"))
            .arg("-c").arg(format!("find a.txt sub/b.bin | cpio -o -H {fmt} > {}", out.display()))
            .status().unwrap();
        assert!(list.success());
        let got = collect(Kind::Cpio, &out);
        assert_eq!(got.len(), 2, "{fmt}");
        assert_eq!(got.iter().find(|x| x.0.ends_with("a.txt")).unwrap().1, b"hello from a\n");
        assert_eq!(got.iter().find(|x| x.0.ends_with("b.bin")).unwrap().1.len(), 70_001);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cpio_newc() { cpio_roundtrip("newc"); }

    #[test]
    fn cpio_odc() { cpio_roundtrip("odc"); }

    #[test]
    fn iso_roundtrip() {
        if !tool_ok("genisoimage") { return; }
        let d = workdir("iso");
        let out = d.join("disk.iso");
        let st = Command::new("genisoimage").arg("-quiet").arg("-r").arg("-o").arg(&out).arg(d.join("src")).status().unwrap();
        assert!(st.success());
        let got = collect(Kind::Iso, &out);
        // -r alone: Rock Ridge names
        assert_eq!(got.len(), 2);
        assert!(got.iter().any(|x| x.0 == "a.txt" && x.1 == b"hello from a\n"), "{:?}", got.iter().map(|x| &x.0).collect::<Vec<_>>());
        assert!(got.iter().any(|x| x.0 == "sub/b.bin" && x.1.len() == 70_001));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn iso_joliet_and_plain_names() {
        if !tool_ok("genisoimage") { return; }
        let d = workdir("isoj");
        // Joliet only (no Rock Ridge): long mixed-case names
        std::fs::write(d.join("src/Long Mixed Name.txt"), b"x").unwrap();
        let out = d.join("j.iso");
        assert!(Command::new("genisoimage").arg("-quiet").arg("-J").arg("-o").arg(&out).arg(d.join("src")).status().unwrap().success());
        let got = collect(Kind::Iso, &out);
        assert!(got.iter().any(|x| x.0 == "Long Mixed Name.txt"), "{:?}", got.iter().map(|x| &x.0).collect::<Vec<_>>());
        assert!(got.iter().any(|x| x.0 == "sub/b.bin"));
        // plain ISO 9660 level 1: primary names only
        let plain = d.join("p.iso");
        assert!(Command::new("genisoimage").arg("-quiet").arg("-o").arg(&plain).arg(d.join("src/a.txt")).status().unwrap().success());
        let got = collect(Kind::Iso, &plain);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0.to_uppercase(), "A.TXT");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
    }

    #[test]
    fn arj_samples() {
        // unarj-rs test fixtures: each holds LICENSE, the same text as tests/data/ARJ_LICENSE.txt
        let expected = std::fs::read(fixture("ARJ_LICENSE.txt")).unwrap();
        for name in ["stored.arj", "method1.arj", "method2.arj", "method3.arj", "method4.arj"] {
            let got = collect(Kind::Arj, &fixture(name));
            let lic = got.iter().find(|x| x.0 == "LICENSE").unwrap_or_else(|| panic!("{name}: no LICENSE"));
            assert!(lic.1 == expected, "{name}: content differs");
        }
    }

    #[test]
    fn rpm_sample_lists_payload() {
        // a real noarch RPM from the rpm crate's test assets
        let got = collect(Kind::Rpm, &fixture("rpm-basic-2.3.4-5.el9.noarch.rpm"));
        assert!(!got.is_empty());
        assert!(got.iter().all(|x| !x.0.is_empty()));
    }
}
