//! Partition tables (MBR with extended partitions, GPT). Each partition is one stream.
use crate::extra::{Callback, Item};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }
fn le32(b: &[u8]) -> u32 { u32::from_le_bytes(b[..4].try_into().unwrap()) }
fn le64(b: &[u8]) -> u64 { u64::from_le_bytes(b[..8].try_into().unwrap()) }

struct Part { start: u64, sectors: u64, name: String }

/// True when sector 0 looks like a partition table rather than a filesystem boot sector.
pub fn looks_like_parts(f: &mut File) -> bool {
    let len = match f.metadata() { Ok(m) => m.len(), Err(_) => return false };
    let mut buf = [0u8; 1024];
    if f.seek(SeekFrom::Start(0)).is_err() || f.read(&mut buf).unwrap_or(0) < 1024 { return false; }
    if &buf[512..520] == b"EFI PART" { return true; }
    if buf[510] != 0x55 || buf[511] != 0xAA { return false; }
    let mut used = 0;
    for i in 0..4 {
        let ent = &buf[446 + i * 16..446 + i * 16 + 16];
        if ent[0] != 0x00 && ent[0] != 0x80 { return false; }
        if ent[4] != 0 {
            let (start, n) = (le32(&ent[8..]) as u64, le32(&ent[12..]) as u64);
            if start == 0 || n == 0 || start * 512 >= len { return false; }
            used += 1;
        }
    }
    used > 0
}

fn read_sector(f: &mut File, lba: u64) -> Result<[u8; 512], String> {
    let mut b = [0u8; 512];
    f.seek(SeekFrom::Start(lba * 512)).map_err(e)?;
    f.read_exact(&mut b).map_err(e)?;
    Ok(b)
}

fn gpt_parts(f: &mut File) -> Result<Vec<Part>, String> {
    let h = read_sector(f, 1)?;
    if &h[..8] != b"EFI PART" { return Err("bad GPT header".into()); }
    let table = le64(&h[72..]);
    let count = le32(&h[80..]) as usize;
    let size = le32(&h[84..]) as usize;
    if size < 128 || count > 4096 { return Err("implausible GPT header".into()); }
    let mut raw = vec![0u8; count * size];
    f.seek(SeekFrom::Start(table * 512)).map_err(e)?;
    f.read_exact(&mut raw).map_err(e)?;
    let mut out = Vec::new();
    for ent in raw.chunks(size) {
        if ent[..16].iter().all(|&b| b == 0) { continue; } // unused slot
        let (first, last) = (le64(&ent[32..]), le64(&ent[40..]));
        if last < first { continue; }
        let units: Vec<u16> = ent[56..128].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        out.push(Part { start: first, sectors: last - first + 1, name: String::from_utf16_lossy(&units) });
    }
    Ok(out)
}

fn mbr_parts(f: &mut File) -> Result<Vec<Part>, String> {
    let sec = read_sector(f, 0)?;
    let mut out = Vec::new();
    let mut extended: Option<u64> = None;
    for i in 0..4 {
        let ent = &sec[446 + i * 16..446 + i * 16 + 16];
        let (ty, start, n) = (ent[4], le32(&ent[8..]) as u64, le32(&ent[12..]) as u64);
        match ty {
            0 => {}
            0x05 | 0x0F | 0x85 => extended = Some(start),
            _ => out.push(Part { start, sectors: n, name: String::new() }),
        }
    }
    // logical partitions: a chain of EBRs, offsets relative to the extended start / this EBR
    if let Some(ext) = extended {
        let mut ebr = ext;
        for _ in 0..128 {
            let s = read_sector(f, ebr)?;
            if s[510] != 0x55 || s[511] != 0xAA { break; }
            let (ty, rel, n) = (s[446 + 4], le32(&s[446 + 8..]) as u64, le32(&s[446 + 12..]) as u64);
            if ty != 0 { out.push(Part { start: ebr + rel, sectors: n, name: String::new() }); }
            let (nty, nrel) = (s[462 + 4], le32(&s[462 + 8..]) as u64);
            if nty == 0 || nrel == 0 { break; }
            ebr = ext + nrel;
        }
    }
    Ok(out)
}

pub fn walk_parts(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let mut file = File::open(path).map_err(e)?;
    let len = file.metadata().map_err(e)?.len();
    let head = read_sector(&mut file, 0)?;
    let is_gpt = &read_sector(&mut file, 1)?[..8] == b"EFI PART";
    let parts = if is_gpt { gpt_parts(&mut file)? } else {
        if head[510] != 0x55 || head[511] != 0xAA { return Err("no partition table".into()); }
        mbr_parts(&mut file)?
    };
    for (i, p) in parts.iter().enumerate() {
        let start = p.start * 512;
        if start >= len { continue; }
        let size = (p.sectors * 512).min(len - start);
        let name = if p.name.is_empty() { format!("{}.img", i + 1) } else { format!("{}.{}.img", i + 1, p.name.replace('/', "_")) };
        file.seek(SeekFrom::Start(start)).map_err(e)?;
        let mut rd = (&mut file).take(size);
        f(&Item { name, size, ..Default::default() }, &mut rd)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::extra::{self, Kind};
    use std::process::Command;

    fn dir(tag: &str) -> std::path::PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("parts-{tag}-{n}"));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn pattern(seed: u8, len: usize) -> Vec<u8> { (0..len).map(|i| (i as u8).wrapping_mul(3).wrapping_add(seed)).collect() }
    fn put_entry(mbr: &mut [u8], slot: usize, ty: u8, start: u32, n: u32) {
        let o = 446 + slot * 16;
        mbr[o + 4] = ty;
        mbr[o + 8..o + 12].copy_from_slice(&start.to_le_bytes());
        mbr[o + 12..o + 16].copy_from_slice(&n.to_le_bytes());
    }
    fn collect(path: &std::path::Path) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        extra::walk(Kind::Parts, path, "", &mut |it, rd| {
            let mut b = Vec::new();
            std::io::Read::read_to_end(rd, &mut b).map_err(|x| x.to_string())?;
            assert_eq!(it.size, b.len() as u64);
            out.push((it.name.clone(), b));
            Ok(())
        }).unwrap();
        out
    }

    #[test]
    fn mbr_primary_and_logical() {
        let d = dir("mbr");
        let mut img = vec![0u8; 8 * 1024 * 1024];
        // primary 1 at sector 2048 (2048 sectors); extended at 8192 (8192 sectors) holding one logical at 10240
        put_entry(&mut img, 0, 0x83, 2048, 2048);
        put_entry(&mut img, 1, 0x05, 8192, 8192);
        img[510] = 0x55; img[511] = 0xAA;
        let ebr = 8192 * 512;
        put_entry(&mut img[ebr..ebr + 512], 0, 0x83, 2048, 2048); // relative to the EBR
        img[ebr + 510] = 0x55; img[ebr + 511] = 0xAA;
        let (p1, p2) = (pattern(1, 2048 * 512), pattern(9, 2048 * 512));
        img[2048 * 512..4096 * 512].copy_from_slice(&p1);
        img[10240 * 512..12288 * 512].copy_from_slice(&p2);
        let path = d.join("disk.img");
        std::fs::write(&path, &img).unwrap();
        // detection by content, no extension help
        assert_eq!(crate::archive::Format::detect(&path), Some(crate::archive::Format::Parts));
        let got = collect(&path);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, "1.img");
        assert!(got[0].1 == p1);
        assert!(got[1].1 == p2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn gpt_names_and_contents() {
        if Command::new("which").arg("sgdisk").output().map(|o| !o.status.success()).unwrap_or(true) { return; }
        let d = dir("gpt");
        let path = d.join("disk.img");
        std::fs::File::create(&path).unwrap().set_len(8 * 1024 * 1024).unwrap();
        let st = Command::new("sgdisk").args(["-n", "1:2048:4095", "-c", "1:boot", "-n", "2:4096:6143", "-c", "2:data"]).arg(&path).output().unwrap();
        assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
        let mut img = std::fs::read(&path).unwrap();
        let (p1, p2) = (pattern(4, 2048 * 512), pattern(7, 2048 * 512));
        img[2048 * 512..4096 * 512].copy_from_slice(&p1);
        img[4096 * 512..6144 * 512].copy_from_slice(&p2);
        std::fs::write(&path, &img).unwrap();
        assert_eq!(crate::archive::Format::detect(&path), Some(crate::archive::Format::Parts));
        let got = collect(&path);
        assert_eq!(got.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["1.boot.img", "2.data.img"]);
        assert!(got[0].1 == p1 && got[1].1 == p2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
