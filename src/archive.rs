//! Archive engine: list / extract / test / create for the supported formats.
use crate::extra::{self, Kind};
use crate::methods::{Filter, Method};
use crate::util::safe_join;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub type Result<T> = std::result::Result<T, String>;
fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format { SevenZ, Zip, Tar, TarGz, TarBz2, TarXz, TarZst, Gz, Bz2, Xz, Zst, Lzma, Cab, Rar, Ar, Cpio, Iso, Arj, Lzh, Rpm, Z, Fat, Ntfs, Squash, Base64, Ihex, Vhd, Vdi, Qcow, Vmdk, Parts, Ext, Cramfs, Udf, Vhdx, Split, Elf, Sparse, Wim }

impl Format {
    pub fn extra_kind(self) -> Option<Kind> {
        Some(match self { Format::Cab => Kind::Cab, Format::Rar => Kind::Rar, Format::Ar => Kind::Ar, Format::Cpio => Kind::Cpio, Format::Iso => Kind::Iso, Format::Arj => Kind::Arj, Format::Lzh => Kind::Lzh, Format::Rpm => Kind::Rpm, Format::Fat => Kind::Fat, Format::Ntfs => Kind::Ntfs, Format::Squash => Kind::Squash, Format::Base64 => Kind::Base64, Format::Ihex => Kind::Ihex, Format::Vhd => Kind::Vhd, Format::Vdi => Kind::Vdi, Format::Qcow => Kind::Qcow, Format::Vmdk => Kind::Vmdk, Format::Parts => Kind::Parts, Format::Ext => Kind::Ext, Format::Cramfs => Kind::Cramfs, Format::Udf => Kind::Udf, Format::Vhdx => Kind::Vhdx, Format::Split => Kind::Split, Format::Elf => Kind::Elf, Format::Sparse => Kind::Sparse, Format::Wim => Kind::Wim, _ => return None })
    }
}

impl Format {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn single_file_fmt(self) -> bool { matches!(self, Format::Gz | Format::Bz2 | Format::Xz | Format::Zst | Format::Lzma | Format::Z) }
    pub const CREATABLE: [Format; 12] = [
        Format::SevenZ, Format::Zip, Format::Tar, Format::TarGz, Format::TarBz2,
        Format::TarXz, Format::TarZst, Format::Gz, Format::Bz2, Format::Xz, Format::Zst, Format::Lzma,
    ];
    pub fn ext(self) -> &'static str {
        match self {
            Format::SevenZ => "7z", Format::Zip => "zip", Format::Tar => "tar",
            Format::TarGz => "tar.gz", Format::TarBz2 => "tar.bz2", Format::TarXz => "tar.xz",
            Format::TarZst => "tar.zst", Format::Gz => "gz", Format::Bz2 => "bz2",
            Format::Xz => "xz", Format::Zst => "zst", Format::Lzma => "lzma",
            Format::Cab => "cab", Format::Rar => "rar", Format::Ar => "a", Format::Cpio => "cpio", Format::Iso => "iso",
            Format::Arj => "arj", Format::Lzh => "lzh", Format::Rpm => "rpm", Format::Z => "Z",
            Format::Fat => "img", Format::Ntfs => "ntfs", Format::Squash => "squashfs", Format::Base64 => "b64", Format::Ihex => "hex",
            Format::Vhd => "vhd", Format::Vdi => "vdi", Format::Qcow => "qcow2", Format::Vmdk => "vmdk", Format::Parts => "mbr", Format::Ext => "ext4", Format::Cramfs => "cramfs", Format::Udf => "udf", Format::Vhdx => "vhdx", Format::Split => "001", Format::Elf => "elf", Format::Sparse => "simg", Format::Wim => "wim",
        }
    }
    pub fn supports_password(self) -> bool { matches!(self, Format::SevenZ | Format::Zip) }
    pub fn detect(path: &Path) -> Option<Format> {
        let n = path.file_name()?.to_string_lossy().to_lowercase();
        for (suf, f) in [
            (".tar.gz", Format::TarGz), (".tgz", Format::TarGz),
            (".tar.bz2", Format::TarBz2), (".tbz2", Format::TarBz2), (".tbz", Format::TarBz2),
            (".tar.xz", Format::TarXz), (".txz", Format::TarXz),
            (".tar.zst", Format::TarZst), (".tzst", Format::TarZst),
            (".tar", Format::Tar), (".7z", Format::SevenZ),
            (".zip", Format::Zip), (".jar", Format::Zip), (".apk", Format::Zip),
            (".gz", Format::Gz), (".bz2", Format::Bz2), (".xz", Format::Xz), (".zst", Format::Zst), (".lzma", Format::Lzma),
            (".cab", Format::Cab), (".rar", Format::Rar), (".deb", Format::Ar), (".a", Format::Ar), (".cpio", Format::Cpio), (".iso", Format::Iso),
            (".arj", Format::Arj), (".lzh", Format::Lzh), (".lha", Format::Lzh), (".rpm", Format::Rpm), (".z", Format::Z),
            (".squashfs", Format::Squash), (".sqsh", Format::Squash), (".b64", Format::Base64), (".base64", Format::Base64),
            (".hex", Format::Ihex), (".ihx", Format::Ihex), (".ihex", Format::Ihex),
            (".001", Format::Split), (".simg", Format::Sparse), (".wim", Format::Wim), (".swm", Format::Wim), (".esd", Format::Wim), (".vhdx", Format::Vhdx), (".vhd", Format::Vhd), (".vdi", Format::Vdi), (".qcow2", Format::Qcow), (".qcow", Format::Qcow), (".vmdk", Format::Vmdk), (".cramfs", Format::Cramfs), (".ext2", Format::Ext), (".ext3", Format::Ext), (".ext4", Format::Ext),
        ] {
            if n.ends_with(suf) { return Some(f); }
        }
        // magic fallback
        let mut b = [0u8; 8];
        let mut fh = File::open(path).ok()?;
        let n = fh.read(&mut b).ok()?;
        let b6 = &b[..6.min(n)];
        if n >= 8 && &b[..8] == b"!<arch>\n" { return Some(Format::Ar); }
        if n >= 6 && (b6 == b"070701" || b6 == b"070702" || b6 == b"070707") { return Some(Format::Cpio); }
        if n >= 4 && &b[..4] == b"MSCF" { return Some(Format::Cab); }
        if n >= 6 && &b[..6] == b"Rar!\x1a\x07" { return Some(Format::Rar); }
        if n >= 4 && b[..4] == [0xed, 0xab, 0xee, 0xdb] { return Some(Format::Rpm); }
        if n >= 2 && b[0] == 0x60 && b[1] == 0xea { return Some(Format::Arj); }
        if n >= 2 && b[0] == 0x1f && b[1] == 0x9d { return Some(Format::Z); }
        if n >= 7 && b[2] == b'-' && b[3] == b'l' && (b[4] == b'h' || b[4] == b'z') && b[6] == b'-' { return Some(Format::Lzh); }
        {
            use std::io::Seek;
            // filesystem images: SquashFS and NTFS/FAT boot sectors
            if fh.seek(std::io::SeekFrom::Start(0)).is_ok() {
                let mut sec = [0u8; 512];
                let ns = fh.read(&mut sec).unwrap_or(0);
                if ns >= 4 && &sec[..4] == b"hsqs" { return Some(Format::Squash); }
                if ns >= 4 && (sec[..4] == [0x45, 0x3d, 0xcd, 0x28] || sec[..4] == [0x28, 0xcd, 0x3d, 0x45]) { return Some(Format::Cramfs); }
                if ns >= 4 && sec[..4] == [0x3a, 0xff, 0x26, 0xed] { return Some(Format::Sparse); }
                if ns >= 8 && &sec[..8] == b"MSWIM\0\0\0" { return Some(Format::Wim); }
                if ns >= 4 && &sec[..4] == b"\x7fELF" { return Some(Format::Elf); }
                if ns >= 4 && &sec[..4] == b"QFI\xfb" { return Some(Format::Qcow); }
                if ns >= 4 && &sec[..4] == b"KDMV" { return Some(Format::Vmdk); }
                if ns >= 8 && &sec[..8] == b"conectix" { return Some(Format::Vhd); }
                if ns >= 8 && &sec[..8] == b"vhdxfile" { return Some(Format::Vhdx); }
                if ns >= 68 && sec[64..68] == [0x7f, 0x10, 0xda, 0xbe] { return Some(Format::Vdi); }
                if ns >= 11 && &sec[3..11] == b"NTFS    " { return Some(Format::Ntfs); }
                if ns >= 512 && sec[510] == 0x55 && sec[511] == 0xAA
                    && (&sec[54..59] == b"FAT12" || &sec[54..59] == b"FAT16" || &sec[82..87] == b"FAT32") {
                    return Some(Format::Fat);
                }
            }
            if crate::udf::is_pure_udf(&mut fh) { return Some(Format::Udf); }
            // ext2/3/4 superblock magic at byte 1080
            if fh.seek(std::io::SeekFrom::Start(1080)).is_ok() {
                let mut m = [0u8; 2];
                if fh.read_exact(&mut m).is_ok() && m == [0x53, 0xEF] { return Some(Format::Ext); }
            }
            // fixed VHD disks carry only a trailing footer
            if let Ok(len) = fh.seek(std::io::SeekFrom::End(-512)) {
                let _ = len;
                let mut foot = [0u8; 8];
                if fh.read_exact(&mut foot).is_ok() && &foot == b"conectix" { return Some(Format::Vhd); }
            }
            if fh.seek(std::io::SeekFrom::Start(32769)).is_ok() {
                let mut iso = [0u8; 5];
                if fh.read_exact(&mut iso).is_ok() && &iso == b"CD001" { return Some(Format::Iso); }
            }
        }
        if crate::parts::looks_like_parts(&mut fh) { return Some(Format::Parts); }
        match [b[0], b[1], b[2], b[3], b[4], b[5]] {
            [0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C] => Some(Format::SevenZ),
            [b'P', b'K', ..] => Some(Format::Zip),
            [0x1F, 0x8B, ..] => Some(Format::Gz),
            [b'B', b'Z', b'h', ..] => Some(Format::Bz2),
            [0xFD, b'7', b'z', b'X', b'Z', 0] => Some(Format::Xz),
            [0x28, 0xB5, 0x2F, 0xFD, ..] => Some(Format::Zst),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub packed: Option<u64>,
    pub is_dir: bool,
    pub mtime: Option<i64>,
    pub crc: Option<u32>,
    pub encrypted: bool,
    pub mode: Option<u32>,
}

#[derive(Clone, Default)]
pub struct Progress {
    pub cancel: Arc<AtomicBool>,
    pub done: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
    pub current: Arc<Mutex<String>>,
}
impl Progress {
    pub fn set_current(&self, s: &str) { *self.current.lock().unwrap() = s.to_string(); }
    pub fn cancelled(&self) -> bool { self.cancel.load(Ordering::Relaxed) }
    fn check(&self) -> Result<()> { if self.cancelled() { Err("Cancelled".into()) } else { Ok(()) } }
    pub fn fraction(&self) -> f32 {
        let t = self.total.load(Ordering::Relaxed);
        if t == 0 { 0.0 } else { (self.done.load(Ordering::Relaxed) as f64 / t as f64).min(1.0) as f32 }
    }
}

/// Copy with progress and cancellation.
fn copy_p(r: &mut dyn Read, w: &mut dyn Write, p: &Progress) -> Result<u64> {
    let mut buf = vec![0u8; 256 * 1024];
    let mut n = 0u64;
    loop {
        p.check()?;
        let k = r.read(&mut buf).map_err(e)?;
        if k == 0 { break; }
        w.write_all(&buf[..k]).map_err(e)?;
        n += k as u64;
        p.done.fetch_add(k as u64, Ordering::Relaxed);
    }
    Ok(n)
}

fn tar_reader(path: &Path, f: Format) -> Result<Box<dyn Read>> {
    let file = BufReader::new(File::open(path).map_err(e)?);
    Ok(match f {
        Format::Tar => Box::new(file),
        Format::TarGz => Box::new(flate2::read::MultiGzDecoder::new(file)),
        Format::TarBz2 => Box::new(bzip2::read::MultiBzDecoder::new(file)),
        Format::TarXz => Box::new(liblzma::read::XzDecoder::new_multi_decoder(file)),
        Format::TarZst => Box::new(zstd::stream::read::Decoder::new(file).map_err(e)?),
        Format::Gz => Box::new(flate2::read::MultiGzDecoder::new(file)),
        Format::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(file)),
        Format::Xz => Box::new(liblzma::read::XzDecoder::new_multi_decoder(file)),
        Format::Zst => Box::new(zstd::stream::read::Decoder::new(file).map_err(e)?),
        Format::Lzma => Box::new(liblzma::read::XzDecoder::new_stream(file, lzma_stream_dec()?)),
        Format::Z => Box::new(std::io::Cursor::new(crate::lzw::decode(&fs::read(path).map_err(e)?)?)),
        _ => return Err("not a stream format".into()),
    })
}

fn zname(f: &zip::read::ZipFile<'_, impl Read>) -> String {
    f.name().map(|c| c.into_owned()).unwrap_or_else(|_| String::from_utf8_lossy(f.name_raw()).into_owned())
}

fn lzma_stream_dec() -> Result<liblzma::stream::Stream> {
    liblzma::stream::Stream::new_lzma_decoder(u64::MAX).map_err(e)
}

fn single_name(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into())
}

pub fn is_password_error(msg: &str) -> bool {
    let m = msg.to_lowercase();
    m.contains("password") || m.contains("encrypt") || m.contains("decrypt") || m.contains("aes")
}

/// 7-Zip keeps the Unix mode in the high half of the Windows attributes.
pub(crate) fn unix_mode_7z(f: &sevenz_rust2::ArchiveEntry) -> Option<u32> {
    (f.has_windows_attributes && f.windows_attributes & 0x8000 != 0).then(|| f.windows_attributes >> 16)
}

fn set_meta(path: &Path, mtime: Option<std::time::SystemTime>, mode: Option<u32>) {
    if let Some(t) = mtime {
        if let Ok(f) = File::options().write(true).open(path) { let _ = f.set_modified(t); }
    }
    #[cfg(unix)]
    if let Some(m) = mode {
        use std::os::unix::fs::PermissionsExt;
        if m & 0o400 != 0 { let _ = fs::set_permissions(path, fs::Permissions::from_mode(m & 0o7777)); }
    }
}

/// The exact modification time from a zip entry's NTFS or "UT" extra field.
fn zip_extra_mtime(mut extra: &[u8]) -> Option<std::time::SystemTime> {
    let mut found = None;
    while extra.len() >= 4 {
        let id = u16::from_le_bytes([extra[0], extra[1]]);
        let len = u16::from_le_bytes([extra[2], extra[3]]) as usize;
        let data = extra.get(4..4 + len)?;
        // NTFS: 4 reserved bytes, then tag 1 (size 24) holding mtime in 100 ns since 1601
        if id == 0x000a && len >= 32 && data[4..8] == [1, 0, 24, 0] {
            let t = u64::from_le_bytes(data[8..16].try_into().ok()?);
            let unix = t.checked_sub(116_444_736_000_000_000)?;
            return Some(std::time::UNIX_EPOCH + std::time::Duration::new(unix / 10_000_000, (unix % 10_000_000) as u32 * 100));
        }
        if id == 0x5455 && len >= 5 && data[0] & 1 != 0 {
            let t = u32::from_le_bytes(data[1..5].try_into().ok()?);
            found = Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(t as u64));
        }
        extra = &extra[4 + len..];
    }
    found
}

// ---------------------------------------------------------------- list

pub fn list(path: &Path, pw: &str) -> Result<(Format, Vec<Entry>)> {
    let fmt = Format::detect(path).ok_or("Unknown or unsupported archive format")?;
    if let Some(k) = fmt.extra_kind() {
        if let Some(items) = extra::headers(k, path, pw) {
            let v = items?.into_iter().map(|(it, crc)| Entry {
                path: it.name, size: it.size, packed: None, is_dir: it.is_dir,
                mtime: it.mtime, crc, encrypted: it.encrypted, mode: it.mode,
            }).collect();
            return Ok((fmt, v));
        }
        let mut v = Vec::new();
        extra::walk(k, path, pw, &mut |it, rd| {
            v.push(Entry {
                path: it.name.clone(), size: it.size, packed: None, is_dir: it.is_dir,
                mtime: it.mtime, crc: None, encrypted: it.encrypted, mode: it.mode,
            });
            io::copy(rd, &mut io::sink()).map_err(e)?;
            Ok(())
        })?;
        return Ok((fmt, v));
    }
    let entries = match fmt {
        Format::Zip => {
            let mut z = zip::ZipArchive::new(BufReader::new(File::open(path).map_err(e)?)).map_err(e)?;
            let mut v = Vec::with_capacity(z.len());
            for i in 0..z.len() {
                let f = match z.by_index_raw(i) { Ok(f) => f, Err(x) => return Err(e(x)) };
                let t = f.last_modified().and_then(|d| {
                    let (y, mo, da) = (d.year() as i64, d.month() as i64, d.day() as i64);
                    // days from civil
                    let y2 = if mo <= 2 { y - 1 } else { y };
                    let era = y2.div_euclid(400);
                    let yoe = y2 - era * 400;
                    let mp = (mo + 9) % 12;
                    let doy = (153 * mp + 2) / 5 + da - 1;
                    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
                    let days = era * 146097 + doe - 719468;
                    Some(days * 86400 + d.hour() as i64 * 3600 + d.minute() as i64 * 60 + d.second() as i64)
                });
                v.push(Entry {
                    path: zname(&f),
                    size: f.size(),
                    packed: Some(f.compressed_size()),
                    is_dir: f.is_dir(),
                    mtime: t,
                    crc: Some(f.crc32()),
                    encrypted: f.encrypted(),
                    mode: f.unix_mode(),
                });
            }
            v
        }
        Format::SevenZ => {
            let r = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::from(pw)).map_err(e)?;
            let a = r.archive();
            a.files.iter().enumerate().map(|(i, f)| {
                let t = std::time::SystemTime::from(f.last_modified_date())
                    .duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64);
                Entry {
                    path: f.name().to_string(),
                    size: f.size(),
                    packed: None,
                    is_dir: f.is_directory(),
                    mtime: t,
                    crc: f.has_crc.then_some(f.crc as u32),
                    encrypted: a.is_file_encrypted(i),
                    mode: unix_mode_7z(f),
                }
            }).collect()
        }
        Format::Tar | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst => {
            let mut ar = tar::Archive::new(tar_reader(path, fmt)?);
            let mut v = Vec::new();
            for ent in ar.entries().map_err(e)? {
                let ent = ent.map_err(e)?;
                let h = ent.header();
                v.push(Entry {
                    path: ent.path().map_err(e)?.to_string_lossy().into_owned(),
                    size: h.size().unwrap_or(0),
                    packed: None,
                    is_dir: h.entry_type().is_dir(),
                    mtime: h.mtime().ok().map(|m| m as i64),
                    crc: None,
                    encrypted: false,
                    mode: h.mode().ok(),
                });
            }
            v
        }
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst | Format::Lzma | Format::Z => {
            let packed = fs::metadata(path).map_err(e)?.len();
            // size requires a full decode pass
            let mut r = tar_reader(path, fmt)?;
            let size = io::copy(&mut r, &mut io::sink()).map_err(e)?;
            vec![Entry { path: single_name(path), size, packed: Some(packed), ..Default::default() }]
        }
        Format::Cab | Format::Rar | Format::Ar | Format::Cpio | Format::Iso | Format::Arj | Format::Lzh | Format::Rpm | Format::Fat | Format::Ntfs | Format::Squash | Format::Base64 | Format::Ihex | Format::Vhd | Format::Vdi | Format::Qcow | Format::Vmdk | Format::Parts | Format::Ext | Format::Cramfs | Format::Udf | Format::Vhdx | Format::Split | Format::Elf | Format::Sparse | Format::Wim => unreachable!("{fmt:?} should have been handled above"),
    };
    Ok((fmt, entries))
}

// ---------------------------------------------------------------- extract

/// Extract `selected` (exact entry paths; directories select their children) or everything if None.
pub fn extract(
    path: &Path, dest: &Path, pw: &str, selected: Option<&HashSet<String>>,
    overwrite: bool, flat: bool, p: &Progress,
) -> Result<usize> {
    let fmt = Format::detect(path).ok_or("Unknown archive format")?;
    fs::create_dir_all(dest).map_err(e)?;
    let want = |name: &str| -> bool {
        match selected {
            None => true,
            Some(s) => s.contains(name) || s.iter().any(|d| d.ends_with('/') && name.starts_with(d.as_str())),
        }
    };
    let target = |name: &str| -> Option<PathBuf> {
        if flat {
            let base = Path::new(name.trim_end_matches('/')).file_name()?.to_string_lossy().into_owned();
            safe_join(dest, &base)
        } else {
            safe_join(dest, name)
        }
    };
    let mut count = 0usize;
    if let Some(k) = fmt.extra_kind() {
        extra::walk(k, path, pw, &mut |it, rd| {
            p.check()?;
            if !want(&it.name) { io::copy(rd, &mut io::sink()).map_err(e)?; return Ok(()); }
            let Some(out) = target(&it.name) else { return Ok(()) };
            p.set_current(&it.name);
            if it.is_dir {
                if !flat { fs::create_dir_all(&out).map_err(e)?; }
                return Ok(());
            }
            if out.exists() && !overwrite { io::copy(rd, &mut io::sink()).map_err(e)?; return Ok(()); }
            if let Some(par) = out.parent() { fs::create_dir_all(par).map_err(e)?; }
            let mut w = BufWriter::new(File::create(&out).map_err(e)?);
            copy_p(rd, &mut w, p).map_err(|x| format!("{}: {x}", it.name))?;
            w.flush().map_err(e)?;
            #[cfg(unix)]
            if let Some(m) = it.mode {
                use std::os::unix::fs::PermissionsExt;
                // keep sane permissions: ignore modes that would make the file unreadable to its owner
                if m & 0o400 != 0 { let _ = fs::set_permissions(&out, fs::Permissions::from_mode(m & 0o7777)); }
            }
            count += 1;
            Ok(())
        })?;
        return Ok(count);
    }
    match fmt {
        Format::Zip => {
            let mut z = zip::ZipArchive::new(BufReader::new(File::open(path).map_err(e)?)).map_err(e)?;
            let mut total = 0u64;
            for i in 0..z.len() { if let Ok(f) = z.by_index_raw(i) { if want(&zname(&f)) { total += f.size(); } } }
            p.total.store(total, Ordering::Relaxed);
            for i in 0..z.len() {
                p.check()?;
                let (name, is_dir, enc, mode, mtime) = {
                    let f = z.by_index_raw(i).map_err(e)?;
                    let mtime = f.extra_data().as_deref().and_then(zip_extra_mtime)
                        .or_else(|| f.last_modified().map(|d| crate::util::from_local(d.year(), d.month(), d.day(), d.hour(), d.minute(), d.second())));
                    (zname(&f), f.is_dir(), f.encrypted(), f.unix_mode(), mtime)
                };
                if !want(&name) { continue; }
                let Some(out) = target(&name) else { continue };
                p.set_current(&name);
                if is_dir {
                    if !flat { fs::create_dir_all(&out).map_err(e)?; }
                    continue;
                }
                if out.exists() && !overwrite { continue; }
                if let Some(par) = out.parent() { fs::create_dir_all(par).map_err(e)?; }
                let mut f = if enc {
                    z.by_index_decrypt(i, pw.as_bytes()).map_err(|x| format!("{x} (password required or wrong)"))?
                } else {
                    z.by_index(i).map_err(e)?
                };
                let mut w = BufWriter::new(File::create(&out).map_err(e)?);
                copy_p(&mut f, &mut w, p).map_err(|x| format!("{name}: {x}"))?;
                w.flush().map_err(e)?;
                drop(w);
                set_meta(&out, mtime, mode);
                count += 1;
            }
        }
        Format::SevenZ => {
            let mut r = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::from(pw)).map_err(e)?;
            let total: u64 = r.archive().files.iter().filter(|f| want(f.name())).map(|f| f.size()).sum();
            p.total.store(total, Ordering::Relaxed);
            let mut err: Option<String> = None;
            let res = r.for_each_entries(|ent, rd| {
                if p.cancelled() { err = Some("Cancelled".into()); return Ok(false); }
                let name = ent.name().to_string();
                if !want(&name) {
                    // must still drain the stream for solid blocks
                    io::copy(rd, &mut io::sink())?;
                    return Ok(true);
                }
                let Some(out) = target(&name) else { io::copy(rd, &mut io::sink())?; return Ok(true) };
                p.set_current(&name);
                if ent.is_directory() {
                    if !flat { let _ = fs::create_dir_all(&out); }
                    return Ok(true);
                }
                if out.exists() && !overwrite { io::copy(rd, &mut io::sink())?; return Ok(true); }
                if let Some(par) = out.parent() { let _ = fs::create_dir_all(par); }
                let mut w = BufWriter::new(File::create(&out)?);
                if let Err(x) = copy_p(rd, &mut w, p) { err = Some(x); return Ok(false); }
                w.flush()?;
                drop(w);
                let mtime = ent.has_last_modified_date.then(|| std::time::SystemTime::from(ent.last_modified_date()));
                set_meta(&out, mtime, unix_mode_7z(ent));
                count += 1;
                Ok(true)
            });
            if let Some(x) = err { return Err(x); }
            res.map_err(e)?;
        }
        Format::Tar | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst => {
            p.total.store(fs::metadata(path).map_err(e)?.len().saturating_mul(3), Ordering::Relaxed);
            let mut ar = tar::Archive::new(tar_reader(path, fmt)?);
            ar.set_preserve_permissions(true);
            for ent in ar.entries().map_err(e)? {
                p.check()?;
                let mut ent = ent.map_err(e)?;
                let name = ent.path().map_err(e)?.to_string_lossy().into_owned();
                let probe = if ent.header().entry_type().is_dir() && !name.ends_with('/') { format!("{name}/") } else { name.clone() };
                if !want(&probe) && !want(&name) { continue; }
                p.set_current(&name);
                p.done.fetch_add(ent.size(), Ordering::Relaxed);
                if flat {
                    if ent.header().entry_type().is_dir() { continue; }
                    let Some(out) = target(&name) else { continue };
                    if out.exists() && !overwrite { continue; }
                    ent.unpack(&out).map_err(e)?;
                } else {
                    let Some(out) = target(&name) else { continue };
                    if out.exists() && !overwrite && !ent.header().entry_type().is_dir() { continue; }
                    // unpack_in refuses to write through a symlink that leaves `dest`
                    if !ent.unpack_in(dest).map_err(|x| format!("{name}: {x}"))? { continue; }
                }
                count += 1;
            }
        }
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst | Format::Lzma | Format::Z => {
            p.total.store(fs::metadata(path).map_err(e)?.len().saturating_mul(4), Ordering::Relaxed);
            let name = single_name(path);
            let out = safe_join(dest, &name).ok_or("bad name")?;
            if out.exists() && !overwrite { return Ok(0); }
            p.set_current(&name);
            let mut r = tar_reader(path, fmt)?;
            let mut w = BufWriter::new(File::create(&out).map_err(e)?);
            copy_p(&mut r, &mut w, p)?;
            w.flush().map_err(e)?;
            count = 1;
        }
        Format::Cab | Format::Rar | Format::Ar | Format::Cpio | Format::Iso | Format::Arj | Format::Lzh | Format::Rpm | Format::Fat | Format::Ntfs | Format::Squash | Format::Base64 | Format::Ihex | Format::Vhd | Format::Vdi | Format::Qcow | Format::Vmdk | Format::Parts | Format::Ext | Format::Cramfs | Format::Udf | Format::Vhdx | Format::Split | Format::Elf | Format::Sparse | Format::Wim => unreachable!("{fmt:?} should have been handled above"),
    }
    Ok(count)
}

/// Integrity test: decode every entry, verifying CRCs where the format has them.
pub fn test(path: &Path, pw: &str, p: &Progress) -> Result<usize> {
    test_selected(path, pw, None, p)
}

/// Like [`test`], limited to the named entries.
pub fn test_selected(path: &Path, pw: &str, selected: Option<&HashSet<String>>, p: &Progress) -> Result<usize> {
    let want = |name: &str| selected.is_none_or(|s| s.contains(name));
    let fmt = Format::detect(path).ok_or("Unknown archive format")?;
    let mut sink = io::sink();
    let mut n = 0usize;
    if let Some(k) = fmt.extra_kind() {
        extra::walk(k, path, pw, &mut |it, rd| {
            p.set_current(&it.name);
            if it.is_dir || !want(&it.name) { io::copy(rd, &mut io::sink()).map_err(e)?; return Ok(()); }
            copy_p(rd, &mut sink, p).map_err(|x| format!("{}: {x}", it.name))?;
            n += 1;
            Ok(())
        })?;
        return Ok(n);
    }
    match fmt {
        Format::Zip => {
            let mut z = zip::ZipArchive::new(BufReader::new(File::open(path).map_err(e)?)).map_err(e)?;
            let mut total = 0u64;
            for i in 0..z.len() { if let Ok(f) = z.by_index_raw(i) { total += f.size(); } }
            p.total.store(total, Ordering::Relaxed);
            for i in 0..z.len() {
                p.check()?;
                let enc = { let f = z.by_index_raw(i).map_err(e)?; if !want(&zname(&f)) { continue; } f.encrypted() };
                let mut f = if enc { z.by_index_decrypt(i, pw.as_bytes()).map_err(e)? } else { z.by_index(i).map_err(e)? };
                p.set_current(&zname(&f));
                // the zip reader verifies CRC32 at EOF and returns an error on mismatch
                copy_p(&mut f, &mut sink, p).map_err(|x| format!("{}: {x}", zname(&f)))?;
                n += 1;
            }
        }
        Format::SevenZ => {
            let mut r = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::from(pw)).map_err(e)?;
            p.total.store(r.archive().files.iter().map(|f| f.size()).sum(), Ordering::Relaxed);
            let mut err = None;
            r.for_each_entries(|ent, rd| {
                p.set_current(ent.name());
                if !want(ent.name()) { io::copy(rd, &mut io::sink())?; return Ok(true); }
                if let Err(x) = copy_p(rd, &mut io::sink(), p) { err = Some(format!("{}: {x}", ent.name())); return Ok(false); }
                n += 1;
                Ok(true)
            }).map_err(e)?;
            if let Some(x) = err { return Err(x); }
        }
        Format::Tar | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst => {
            p.total.store(fs::metadata(path).map_err(e)?.len().saturating_mul(3), Ordering::Relaxed);
            let mut ar = tar::Archive::new(tar_reader(path, fmt)?);
            for ent in ar.entries().map_err(e)? {
                let mut ent = ent.map_err(e)?;
                let name = ent.path().map_err(e)?.to_string_lossy().into_owned();
                if !want(&name) { continue; }
                p.set_current(&name);
                copy_p(&mut ent, &mut sink, p)?;
                n += 1;
            }
        }
        Format::Cab | Format::Rar | Format::Ar | Format::Cpio | Format::Iso | Format::Arj | Format::Lzh | Format::Rpm | Format::Fat | Format::Ntfs | Format::Squash | Format::Base64 | Format::Ihex | Format::Vhd | Format::Vdi | Format::Qcow | Format::Vmdk | Format::Parts | Format::Ext | Format::Cramfs | Format::Udf | Format::Vhdx | Format::Split | Format::Elf | Format::Sparse | Format::Wim => unreachable!("{fmt:?} should have been handled above"),
        _ => {
            p.total.store(fs::metadata(path).map_err(e)?.len().saturating_mul(4), Ordering::Relaxed);
            copy_p(&mut tar_reader(path, fmt)?, &mut sink, p)?;
            n = 1;
        }
    }
    Ok(n)
}

// ---------------------------------------------------------------- create

#[derive(Clone)]
pub struct CreateOpts {
    pub format: Format,
    /// 0 (store) ..= 9 (ultra)
    pub level: u32,
    pub password: String,
    /// Main coder (7z and zip only; other formats ignore it).
    pub method: Method,
    /// Pre-filter (7z only).
    pub filter: Filter,
}

/// Collect (absolute path, archive name, is_dir) for all sources, recursively.
pub fn collect(sources: &[PathBuf]) -> Result<Vec<(PathBuf, String, bool)>> {
    fn walk(base: &Path, rel: &str, out: &mut Vec<(PathBuf, String, bool)>) -> io::Result<()> {
        let md = fs::metadata(base)?;
        if md.is_dir() {
            out.push((base.to_path_buf(), format!("{rel}/"), true));
            let mut kids: Vec<_> = fs::read_dir(base)?.collect::<io::Result<Vec<_>>>()?;
            kids.sort_by_key(|k| k.file_name());
            for k in kids {
                walk(&k.path(), &format!("{rel}/{}", k.file_name().to_string_lossy()), out)?;
            }
        } else if md.is_file() {
            out.push((base.to_path_buf(), rel.to_string(), false));
        }
        Ok(())
    }
    let mut out = Vec::new();
    for s in sources {
        let name = s.file_name().ok_or("invalid source path")?.to_string_lossy().into_owned();
        walk(s, &name, &mut out).map_err(|x| format!("{}: {x}", s.display()))?;
    }
    Ok(out)
}

struct ProgressRead<'a, R: Read> { inner: R, p: &'a Progress }
impl<R: Read> Read for ProgressRead<'_, R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.p.cancelled() { return Err(io::Error::other("Cancelled")); }
        let n = self.inner.read(b)?;
        self.p.done.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

pub fn create(sources: &[PathBuf], dest: &Path, o: &CreateOpts, p: &Progress) -> Result<usize> {
    create_from(&collect(sources)?, dest, o, true, p)
}

/// Create `dest` from (source path, archive name, is_dir) items. `encrypt_names` hides the 7z header.
pub fn create_from(items: &[(PathBuf, String, bool)], dest: &Path, o: &CreateOpts, encrypt_names: bool, p: &Progress) -> Result<usize> {
    let total: u64 = items.iter().filter(|i| !i.2).filter_map(|i| fs::metadata(&i.0).ok()).map(|m| m.len()).sum();
    p.total.store(total, Ordering::Relaxed);
    let nfiles = items.iter().filter(|i| !i.2).count();
    let res = create_inner(items, dest, o, encrypt_names, p);
    if res.is_err() { let _ = fs::remove_file(dest); }
    res.map(|_| nfiles)
}

/// The compressing writer behind a tar archive.
pub(crate) fn tar_sink(format: Format, file: File, level: u32) -> Result<Box<dyn Write>> {
    let out = BufWriter::new(file);
    Ok(match format {
        Format::Tar => Box::new(out),
        Format::TarGz => Box::new(flate2::write::GzEncoder::new(out, flate2::Compression::new(level.max(1)))),
        Format::TarBz2 => Box::new(bzip2::write::BzEncoder::new(out, bzip2::Compression::new(level.max(1)))),
        Format::TarXz => Box::new(liblzma::write::XzEncoder::new(out, level)),
        _ => Box::new(zstd::stream::write::Encoder::new(out, (level * 2 + 1) as i32).map_err(e)?.auto_finish()),
    })
}

pub(crate) fn tar_source(path: &Path, f: Format) -> Result<Box<dyn Read>> { tar_reader(path, f) }

/// Zip entry options for a file on disk: method, level, mode, timestamp and encryption.
pub(crate) fn zip_options<'a>(o: &'a CreateOpts, path: &Path) -> Result<zip::write::FullFileOptions<'a, 'a>> {
    use zip::{CompressionMethod, write::FullFileOptions};
    let level = o.level.min(9);
    let method = match (o.method, level) {
        (_, 0) | (Method::Copy, _) => CompressionMethod::Stored,
        (Method::Deflate, _) => CompressionMethod::Deflated,
        (Method::Bzip2, _) => CompressionMethod::Bzip2,
        (Method::Zstd, _) => CompressionMethod::Zstd,
        (Method::Ppmd, _) => CompressionMethod::Ppmd,
        (m, _) => return Err(format!("{} is not available for zip archives; use 7z", m.name())),
    };
    let mut opts = FullFileOptions::default().compression_method(method);
    if level > 0 && method == CompressionMethod::Deflated { opts = opts.compression_level(Some(level as i64)); }
    if let Ok(md) = fs::metadata(path) {
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            opts = opts.unix_permissions(md.permissions().mode() & 0o7777);
        }
        if let Ok(t) = md.modified() {
            let (y, mo, d, h, mi, s) = crate::util::to_local(t);
            if let Ok(dt) = zip::DateTime::from_date_and_time(y, mo, d, h, mi, s) { opts = opts.last_modified_time(dt); }
            // the DOS field only has two second steps; add the exact UTC time
            if let Ok(u) = t.duration_since(std::time::UNIX_EPOCH) {
                let mut data = vec![1u8];
                data.extend_from_slice(&(u.as_secs() as u32).to_le_bytes());
                opts.add_extra_field(0x5455, data.into_boxed_slice(), false).map_err(e)?;
            }
        }
        opts = opts.large_file(md.len() > u32::MAX as u64);
    }
    if !o.password.is_empty() { opts = opts.with_aes_encryption(zip::AesMode::Aes256, &o.password); }
    Ok(opts)
}

pub(crate) fn sevenz_methods(o: &CreateOpts) -> Result<Vec<sevenz_rust2::EncoderConfiguration>> {
    use sevenz_rust2::{Password, encoder_options::AesEncoderOptions};
    let level = o.level.min(9);
    if o.filter == Filter::Bcj2 && !o.password.is_empty() {
        return Err("BCJ2 cannot be combined with a password; pick another filter or remove the password".into());
    }
    let mut methods = Vec::new();
    if !o.password.is_empty() { methods.push(AesEncoderOptions::new(Password::from(o.password.as_str())).into()); }
    if let Some(f) = o.filter.sevenz() { methods.push(f); }
    let main = if level == 0 { Method::Copy } else { o.method };
    methods.push(main.sevenz(level));
    Ok(methods)
}

/// A 7z header entry for a file on disk, keeping its Unix mode the way 7-Zip does.
pub(crate) fn sevenz_entry(path: &Path, name: &str) -> sevenz_rust2::ArchiveEntry {
    let mut ent = sevenz_rust2::ArchiveEntry::from_path(path, name.trim_end_matches('/').to_string());
    #[cfg(unix)]
    if let Ok(md) = fs::metadata(path) {
        use std::os::unix::fs::PermissionsExt;
        let attr = if md.is_dir() { 0x10 } else { 0x20 };
        ent.windows_attributes = (md.permissions().mode() << 16) | 0x8000 | attr;
        ent.has_windows_attributes = true;
    }
    ent
}

fn create_inner(items: &[(PathBuf, String, bool)], dest: &Path, o: &CreateOpts, encrypt_names: bool, p: &Progress) -> Result<()> {
    let level = o.level.min(9);
    match o.format {
        Format::Cab | Format::Rar | Format::Ar | Format::Iso | Format::Arj | Format::Lzh | Format::Rpm | Format::Fat | Format::Ntfs | Format::Squash | Format::Base64 | Format::Ihex | Format::Vhd | Format::Vdi | Format::Qcow | Format::Vmdk | Format::Parts | Format::Ext | Format::Cramfs | Format::Udf | Format::Vhdx | Format::Split | Format::Elf | Format::Sparse | Format::Wim | Format::Z => {
            return Err(format!("{} archives are read-only; create a 7z, zip or tar instead", o.format.ext()));
        }
        Format::Cpio => return Err("CPIO creation is not implemented yet; read-only for now".into()),
        Format::Zip => {
            let mut zw = zip::ZipWriter::new(BufWriter::new(File::create(dest).map_err(e)?));
            for (path, name, is_dir) in items {
                p.check()?;
                p.set_current(name);
                let opts = zip_options(o, path)?;
                if *is_dir {
                    zw.add_directory(name.as_str(), opts).map_err(e)?;
                } else {
                    zw.start_file(name.as_str(), opts).map_err(e)?;
                    let mut r = ProgressRead { inner: BufReader::new(File::open(path).map_err(e)?), p };
                    io::copy(&mut r, &mut zw).map_err(e)?;
                }
            }
            zw.finish().map_err(e)?;
        }
        Format::SevenZ => {
            let mut w = sevenz_rust2::ArchiveWriter::create(dest).map_err(e)?;
            w.set_content_methods(sevenz_methods(o)?);
            w.set_encrypt_header(encrypt_names && !o.password.is_empty());
            for (path, name, is_dir) in items {
                p.check()?;
                p.set_current(name);
                let ent = sevenz_entry(path, name);
                if *is_dir {
                    w.push_archive_entry::<File>(ent, None).map_err(e)?;
                } else {
                    let r = ProgressRead { inner: BufReader::new(File::open(path).map_err(e)?), p };
                    w.push_archive_entry(ent, Some(r)).map_err(e)?;
                }
            }
            w.finish().map_err(e)?;
        }
        Format::Tar | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst => {
            let mut tw = tar::Builder::new(tar_sink(o.format, File::create(dest).map_err(e)?, level)?);
            tw.follow_symlinks(false);
            for (path, name, is_dir) in items {
                p.check()?;
                p.set_current(name);
                if *is_dir {
                    tw.append_dir(name.trim_end_matches('/'), path).map_err(e)?;
                } else {
                    let md = fs::metadata(path).map_err(e)?;
                    let mut h = tar::Header::new_gnu();
                    h.set_metadata(&md);
                    let r = ProgressRead { inner: BufReader::new(File::open(path).map_err(e)?), p };
                    tw.append_data(&mut h, name, r).map_err(e)?;
                }
            }
            let mut inner = tw.into_inner().map_err(e)?;
            inner.flush().map_err(e)?;
            drop(inner); // finalizes gz/bz2/xz/zstd trailer
        }
        Format::Lzma => {
            let files: Vec<_> = items.iter().filter(|i| !i.2).collect();
            if files.len() != 1 { return Err("LZMA compresses exactly one file; choose tar.* for multiple files/folders.".into()); }
            let out = BufWriter::new(File::create(dest).map_err(e)?);
            let mut r = ProgressRead { inner: BufReader::new(File::open(&files[0].0).map_err(e)?), p };
            p.set_current(&files[0].1);
            let opts = liblzma::stream::LzmaOptions::new_preset(level).map_err(e)?;
            let stream = liblzma::stream::Stream::new_lzma_encoder(&opts).map_err(e)?;
            let mut w = liblzma::write::XzEncoder::new_stream(out, stream);
            io::copy(&mut r, &mut w).map_err(e)?;
            w.finish().map_err(e)?;
        }
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst => {
            let files: Vec<_> = items.iter().filter(|i| !i.2).collect();
            if files.len() != 1 { return Err("This format compresses exactly one file; choose tar.* for multiple files/folders.".into()); }
            let out = BufWriter::new(File::create(dest).map_err(e)?);
            let mut r = ProgressRead { inner: BufReader::new(File::open(&files[0].0).map_err(e)?), p };
            p.set_current(&files[0].1);
            match o.format {
                Format::Gz => { let mut w = flate2::write::GzEncoder::new(out, flate2::Compression::new(level.max(1))); io::copy(&mut r, &mut w).map_err(e)?; w.finish().map_err(e)?; }
                Format::Bz2 => { let mut w = bzip2::write::BzEncoder::new(out, bzip2::Compression::new(level.max(1))); io::copy(&mut r, &mut w).map_err(e)?; w.finish().map_err(e)?; }
                Format::Xz => { let mut w = liblzma::write::XzEncoder::new(out, level); io::copy(&mut r, &mut w).map_err(e)?; w.finish().map_err(e)?; }
                _ => { let mut w = zstd::stream::write::Encoder::new(out, (level * 2 + 1) as i32).map_err(e)?; io::copy(&mut r, &mut w).map_err(e)?; w.finish().map_err(e)?; }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("sz-test-{tag}-{}-{nonce}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample(dir: &Path) -> PathBuf {
        let src = dir.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        let mut text = Vec::new();
        for i in 0..20000 { text.extend_from_slice(format!("line {i} the quick brown fox\n").as_bytes()); }
        fs::write(src.join("a.txt"), &text).unwrap();
        // x86-like binary blob so BCJ has something to do
        let bin: Vec<u8> = (0..300_000u32).map(|i| if i % 5 == 0 { 0xE8 } else { (i * 7 % 251) as u8 }).collect();
        fs::write(src.join("sub/b.bin"), &bin).unwrap();
        fs::write(src.join("empty.dat"), b"").unwrap();
        src
    }

    fn roundtrip(fmt: Format, method: Method, filter: Filter, level: u32, pw: &str) {
        let tag = format!("{fmt:?}-{method:?}-{filter:?}-{level}-{}", !pw.is_empty());
        let dir = tmpdir(&tag.replace(['(', ')', ':', ' '], "_"));
        let src = sample(&dir);
        let ext = fmt.ext();
        let arc = dir.join(format!("out.{ext}"));
        let opts = CreateOpts { format: fmt, level, password: pw.into(), method, filter };
        let p = Progress::default();
        let srcs = if fmt.single_file_fmt() { vec![src.join("a.txt")] } else { vec![src.clone()] };
        create(&srcs, &arc, &opts, &p).unwrap_or_else(|x| panic!("create {tag}: {x}"));
        let (f, ents) = list(&arc, pw).unwrap_or_else(|x| panic!("list {tag}: {x}"));
        assert_eq!(f, fmt, "{tag}");
        assert!(!ents.is_empty(), "{tag}");
        test(&arc, pw, &p).unwrap_or_else(|x| panic!("test {tag}: {x}"));
        let out = dir.join("out");
        extract(&arc, &out, pw, None, true, false, &p).unwrap_or_else(|x| panic!("extract {tag}: {x}"));
        if fmt.single_file_fmt() {
            assert_eq!(fs::read(out.join("out")).unwrap(), fs::read(src.join("a.txt")).unwrap(), "{tag}");
        } else {
            assert_eq!(fs::read(out.join("src/a.txt")).unwrap(), fs::read(src.join("a.txt")).unwrap(), "{tag}");
            assert_eq!(fs::read(out.join("src/sub/b.bin")).unwrap(), fs::read(src.join("sub/b.bin")).unwrap(), "{tag}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sevenz_every_method() {
        for m in Method::SEVEN_Z {
            roundtrip(Format::SevenZ, m, Filter::None, 5, "");
        }
    }

    #[test]
    fn sevenz_every_filter() {
        for f in Filter::ALL {
            roundtrip(Format::SevenZ, Method::Lzma2, f, 5, "");
        }
    }

    #[test]
    fn sevenz_encrypted() {
        roundtrip(Format::SevenZ, Method::Lzma2, Filter::BcjX86, 5, "hunter2");
        roundtrip(Format::SevenZ, Method::Ppmd, Filter::None, 5, "hunter2");
    }

    #[test]
    fn zip_methods_and_encryption() {
        for m in Method::ZIP {
            roundtrip(Format::Zip, m, Filter::None, 6, "");
        }
        roundtrip(Format::Zip, Method::Deflate, Filter::None, 6, "pw");
    }

    #[test]
    fn stream_and_tar_formats() {
        for f in [Format::Tar, Format::TarGz, Format::TarBz2, Format::TarXz, Format::TarZst] {
            roundtrip(f, Method::Copy, Filter::None, 5, "");
        }
        for f in [Format::Gz, Format::Bz2, Format::Xz, Format::Zst, Format::Lzma] {
            roundtrip(f, Method::Copy, Filter::None, 5, "");
        }
    }
}
