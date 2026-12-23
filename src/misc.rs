//! Split volumes (.001, .002, ...) and ELF executables.
use crate::extra::{Callback, Item};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }

// ---------------------------------------------------------------- split volumes

/// Reads a list of files back to back.
struct Chain { files: Vec<PathBuf>, idx: usize, cur: Option<File> }

impl Read for Chain {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.cur.is_none() {
                match self.files.get(self.idx) {
                    Some(p) => { self.cur = Some(File::open(p)?); self.idx += 1; }
                    None => return Ok(0),
                }
            }
            let n = self.cur.as_mut().unwrap().read(buf)?;
            if n > 0 || buf.is_empty() { return Ok(n); }
            self.cur = None; // this volume is exhausted, go on with the next
        }
    }
}

/// Collect `name.001`, `name.002`, ... starting from the first volume.
fn volumes(first: &Path) -> Result<Vec<PathBuf>, String> {
    let name = first.file_name().ok_or("no file name")?.to_string_lossy().into_owned();
    let (stem, ext) = name.rsplit_once('.').ok_or("not a split volume")?;
    if ext.is_empty() || !ext.chars().all(|c| c.is_ascii_digit()) { return Err("not a split volume".into()); }
    let width = ext.len();
    let start: u32 = ext.parse().map_err(e)?;
    let mut out = Vec::new();
    for n in start.. {
        let p = first.with_file_name(format!("{stem}.{n:0width$}"));
        if !p.exists() { break; }
        out.push(p);
    }
    if out.is_empty() { return Err("split volume not found".into()); }
    Ok(out)
}

pub fn walk_split(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let files = volumes(path)?;
    let size: u64 = files.iter().map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum();
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "joined".into());
    let mut chain = Chain { files, idx: 0, cur: None };
    f(&Item { name: stem, size, ..Default::default() }, &mut chain)
}

// ---------------------------------------------------------------- ELF sections

fn rd(b: &[u8], o: usize, n: usize, le: bool) -> u64 {
    let mut v = 0u64;
    for i in 0..n {
        let byte = b[if le { o + n - 1 - i } else { o + i }] as u64;
        v = (v << 8) | byte;
    }
    v
}

pub fn walk_elf(path: &Path, f: &mut Callback<'_>) -> Result<(), String> {
    let mut file = File::open(path).map_err(e)?;
    let mut h = [0u8; 64];
    file.read_exact(&mut h).map_err(e)?;
    if &h[..4] != b"\x7fELF" { return Err("not an ELF file".into()); }
    let is64 = match h[4] { 1 => false, 2 => true, _ => return Err("bad ELF class".into()) };
    let le = match h[5] { 1 => true, 2 => false, _ => return Err("bad ELF byte order".into()) };
    let (shoff, shentsize, shnum, shstrndx) = if is64 {
        (rd(&h, 0x28, 8, le), rd(&h, 0x3A, 2, le) as usize, rd(&h, 0x3C, 2, le) as usize, rd(&h, 0x3E, 2, le) as usize)
    } else {
        (rd(&h, 0x20, 4, le), rd(&h, 0x2E, 2, le) as usize, rd(&h, 0x30, 2, le) as usize, rd(&h, 0x32, 2, le) as usize)
    };
    if shoff == 0 || shnum == 0 || shentsize < 40 { return Err("ELF file has no section headers".into()); }
    let mut table = vec![0u8; shnum * shentsize];
    file.seek(SeekFrom::Start(shoff)).map_err(e)?;
    file.read_exact(&mut table).map_err(e)?;
    // (name offset, type, file offset, size)
    let sec = |i: usize| -> (u64, u64, u64, u64) {
        let s = &table[i * shentsize..];
        if is64 { (rd(s, 0, 4, le), rd(s, 4, 4, le), rd(s, 24, 8, le), rd(s, 32, 8, le)) }
        else { (rd(s, 0, 4, le), rd(s, 4, 4, le), rd(s, 16, 4, le), rd(s, 20, 4, le)) }
    };
    if shstrndx >= shnum { return Err("bad ELF string table index".into()); }
    let (_, _, stroff, strsize) = sec(shstrndx);
    let mut strtab = vec![0u8; strsize as usize];
    file.seek(SeekFrom::Start(stroff)).map_err(e)?;
    file.read_exact(&mut strtab).map_err(e)?;
    for i in 0..shnum {
        let (name_off, ty, off, size) = sec(i);
        if ty == 0 || ty == 8 { continue; } // NULL and NOBITS sections have no bytes in the file
        let tail = strtab.get(name_off as usize..).unwrap_or(&[]);
        let name = String::from_utf8_lossy(&tail[..tail.iter().position(|&b| b == 0).unwrap_or(tail.len())]).into_owned();
        if name.is_empty() { continue; }
        file.seek(SeekFrom::Start(off)).map_err(e)?;
        let mut data = (&mut file).take(size);
        f(&Item { name, size, ..Default::default() }, &mut data)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::extra::{self, Kind};
    use std::process::Command;

    #[test]
    fn split_volumes_join() {
        if Command::new("which").arg("split").output().map(|o| !o.status.success()).unwrap_or(true) { return; }
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("split-{n}"));
        std::fs::create_dir_all(&d).unwrap();
        let data: Vec<u8> = (0..250_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        std::fs::write(d.join("big.bin"), &data).unwrap();
        let st = Command::new("split").current_dir(&d).args(["-b", "100000", "-d", "-a", "3", "--numeric-suffixes=1", "big.bin", "big.bin."]).status().unwrap();
        assert!(st.success());
        let mut got = Vec::new();
        let mut name = String::new();
        extra::walk(Kind::Split, &d.join("big.bin.001"), "", &mut |it, rd| {
            name = it.name.clone();
            assert_eq!(it.size, 250_000);
            std::io::Read::read_to_end(rd, &mut got).map_err(|x| x.to_string())?;
            Ok(())
        }).unwrap();
        assert_eq!(name, "big.bin");
        assert!(got == data);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn elf_sections_of_the_test_binary() {
        if Command::new("which").arg("objcopy").output().map(|o| !o.status.success()).unwrap_or(true) { return; }
        let exe = std::env::current_exe().unwrap();
        let mut sections: Vec<(String, Vec<u8>)> = Vec::new();
        extra::walk(Kind::Elf, &exe, "", &mut |it, rd| {
            let mut b = Vec::new();
            std::io::Read::read_to_end(rd, &mut b).map_err(|x| x.to_string())?;
            assert_eq!(it.size, b.len() as u64);
            sections.push((it.name.clone(), b));
            Ok(())
        }).unwrap();
        assert!(sections.iter().any(|s| s.0 == ".text" && !s.1.is_empty()));
        // compare two sections byte for byte with objcopy's own dump
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("elf-{n}"));
        std::fs::create_dir_all(&d).unwrap();
        for name in [".text", ".rodata"] {
            let out = d.join("dump.bin");
            let st = Command::new("objcopy").arg(format!("--dump-section={name}={}", out.display())).arg(&exe).arg(d.join("copy")).output().unwrap();
            assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
            let ours = &sections.iter().find(|s| s.0 == name).unwrap().1;
            assert!(*ours == std::fs::read(&out).unwrap(), "{name} differs from objcopy");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
