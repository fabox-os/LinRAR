//! UDF (ECMA-167) reader: single physical partition, 2048-byte blocks.
use crate::extra::{Callback, Item};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

const SEC: u64 = 2048;

fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }
fn u16le(b: &[u8], o: usize) -> u64 { u16::from_le_bytes([b[o], b[o + 1]]) as u64 }
fn u32le(b: &[u8], o: usize) -> u64 { u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as u64 }
fn u64le(b: &[u8], o: usize) -> u64 { u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) }

struct Udf { f: File, part_start: u64 }

/// True when the volume recognition area (sectors 16..32) has an NSR descriptor and no ISO 9660 one.
pub fn is_pure_udf(f: &mut File) -> bool {
    let (mut nsr, mut cd001) = (false, false);
    for s in 16u64..32 {
        let mut b = [0u8; 8];
        if f.seek(SeekFrom::Start(s * SEC)).is_err() || f.read_exact(&mut b).is_err() { break; }
        if &b[1..6] == b"CD001" { cd001 = true; }
        if &b[1..5] == b"NSR0" { nsr = true; }
    }
    nsr && !cd001
}

struct Entry { ftype: u64, size: u64, data: Vec<u8> }

impl Udf {
    fn read(&mut self, byte_off: u64, len: usize) -> Result<Vec<u8>, String> {
        let mut b = vec![0u8; len];
        self.f.seek(SeekFrom::Start(byte_off)).map_err(e)?;
        self.f.read_exact(&mut b).map_err(e)?;
        Ok(b)
    }

    fn open(path: &Path) -> Result<(Self, u64), String> {
        let mut u = Udf { f: File::open(path).map_err(e)?, part_start: 0 };
        let avdp = u.read(256 * SEC, SEC as usize)?;
        if u16le(&avdp, 0) != 2 { return Err("UDF: no anchor volume descriptor pointer".into()); }
        let (vds_len, vds_loc) = (u32le(&avdp, 16), u32le(&avdp, 20));
        let mut fsd: Option<u64> = None;
        let mut part: Option<u64> = None;
        for i in 0..(vds_len / SEC).min(64) {
            let d = u.read((vds_loc + i) * SEC, SEC as usize)?;
            match u16le(&d, 0) {
                5 if part.is_none() => part = Some(u32le(&d, 188)),
                6 if fsd.is_none() => fsd = Some(u32le(&d, 252)),
                8 => break,
                _ => {}
            }
        }
        u.part_start = part.ok_or("UDF: no partition descriptor")?;
        let fsd_lbn = fsd.ok_or("UDF: no logical volume descriptor")?;
        let fsd = u.read((u.part_start + fsd_lbn) * SEC, SEC as usize)?;
        if u16le(&fsd, 0) != 256 { return Err("UDF: bad file set descriptor".into()); }
        let root = u32le(&fsd, 404);
        Ok((u, root))
    }

    /// Read a File Entry (or Extended File Entry) and its data.
    fn entry(&mut self, lbn: u64) -> Result<Entry, String> {
        let fe = self.read((self.part_start + lbn) * SEC, SEC as usize)?;
        let tag = u16le(&fe, 0);
        let (ea_off, ad_base) = match tag { 261 => (168, 176), 266 => (208, 216), _ => return Err(format!("UDF: bad file entry tag {tag}")) };
        let ftype = fe[27] as u64;
        let flags = u16le(&fe, 34);
        let size = u64le(&fe, 56);
        let l_ea = u32le(&fe, ea_off) as usize;
        let l_ad = u32le(&fe, ea_off + 4) as usize;
        let start = ad_base + l_ea;
        let mut ads = fe.get(start..(start + l_ad).min(fe.len())).ok_or("UDF: allocation descriptors past block")?.to_vec();
        let alloc = flags & 7;
        if alloc == 3 { // embedded in the file entry
            ads.truncate(size as usize);
            return Ok(Entry { ftype, size, data: ads });
        }
        let step = if alloc == 0 { 8 } else if alloc == 1 { 16 } else { return Err("UDF: unsupported allocation type".into()) };
        let mut data: Vec<u8> = Vec::new();
        let mut pos = 0usize;
        while pos + step <= ads.len() && (data.len() as u64) < size {
            let raw = u32le(&ads, pos);
            let (len, typ) = ((raw & 0x3fff_ffff) as usize, raw >> 30);
            let loc = u32le(&ads, pos + 4); // block number is at +4 in both short and long descriptors
            pos += step;
            if len == 0 { break; }
            match typ {
                0 => data.extend(self.read((self.part_start + loc) * SEC, len)?),
                1 | 2 => data.resize(data.len() + len, 0),
                _ => {
                    // pointer to the next block of allocation descriptors (24-byte header first)
                    let more = self.read((self.part_start + loc) * SEC, len)?;
                    let rest = more.get(24..).unwrap_or(&[]);
                    ads.truncate(pos);
                    ads.extend_from_slice(rest);
                }
            }
        }
        data.truncate(size as usize);
        Ok(Entry { ftype, size, data })
    }
}

pub fn walk_udf(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let (mut u, root) = Udf::open(path)?;
    walk_dir(&mut u, root, "", 0, f)
}

fn walk_dir(u: &mut Udf, icb: u64, prefix: &str, depth: u32, f: &mut Callback<'_>) -> Result<(), String> {
    if depth > 64 { return Err("UDF: directories nested too deeply".into()); }
    let dir = u.entry(icb)?;
    let d = &dir.data;
    let mut pos = 0usize;
    let mut kids: Vec<(String, u64)> = Vec::new();
    while pos + 38 <= d.len() {
        if u16le(d, pos) != 257 { break; }
        let chars = d[pos + 18];
        let l_fi = d[pos + 19] as usize;
        let child = u32le(d, pos + 24);
        let l_iu = u16le(d, pos + 36) as usize;
        let name_off = pos + 38 + l_iu;
        if name_off + l_fi > d.len() { break; }
        if chars & 0x0c == 0 && l_fi > 0 { // skip deleted entries and the parent link
            let raw = &d[name_off..name_off + l_fi];
            let name = match raw[0] {
                16 => String::from_utf16_lossy(&raw[1..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
                _ => raw[1..].iter().map(|&b| b as char).collect(),
            };
            kids.push((name, child));
        }
        pos += (38 + l_iu + l_fi + 3) / 4 * 4;
    }
    for (name, lbn) in kids {
        let full = format!("{prefix}{name}");
        let ent = u.entry(lbn)?;
        match ent.ftype {
            4 => {
                f(&Item { name: format!("{full}/"), is_dir: true, ..Default::default() }, &mut io::empty())?;
                walk_dir(u, lbn, &format!("{full}/"), depth + 1, f)?;
            }
            5 | 0 => f(&Item { name: full, size: ent.size, ..Default::default() }, &mut io::Cursor::new(ent.data))?,
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::extra::{self, Kind};
    use std::process::Command;

    #[test]
    fn udf_bridge_image() {
        if Command::new("which").arg("genisoimage").output().map(|o| !o.status.success()).unwrap_or(true) { return; }
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("udf-{n}"));
        std::fs::create_dir_all(d.join("src/Sub Dir")).unwrap();
        std::fs::write(d.join("src/Hello World.txt"), b"hello udf\n").unwrap();
        let big: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        std::fs::write(d.join("src/Sub Dir/big.bin"), &big).unwrap();
        std::fs::write(d.join("src/empty.dat"), b"").unwrap();
        let img = d.join("disk.iso");
        let st = Command::new("genisoimage").args(["-quiet", "-udf", "-o"]).arg(&img).arg(d.join("src")).output().unwrap();
        assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
        let mut got: Vec<(String, Vec<u8>)> = Vec::new();
        extra::walk(Kind::Udf, &img, "", &mut |it, rd| {
            let mut b = Vec::new();
            io::Read::read_to_end(rd, &mut b).map_err(|x| x.to_string())?;
            if !it.is_dir { assert_eq!(it.size, b.len() as u64); got.push((it.name.clone(), b)); }
            Ok(())
        }).unwrap();
        let find = |n: &str| got.iter().find(|x| x.0 == n).unwrap_or_else(|| panic!("missing {n}: {:?}", got.iter().map(|x| &x.0).collect::<Vec<_>>())).1.clone();
        assert_eq!(find("Hello World.txt"), b"hello udf\n");
        assert!(find("Sub Dir/big.bin") == big);
        assert_eq!(find("empty.dat").len(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }
    use std::io;
}
