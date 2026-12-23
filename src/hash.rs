use crate::archive::Progress;
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::Ordering;

#[derive(Clone, Debug)]
pub struct FileHashes {
    pub path: String,
    pub size: u64,
    pub crc32: String,
    pub md5: String,
    pub sha1: String,
    pub sha256: String,
    pub sha512: String,
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

pub fn hash_file(path: &Path, p: &Progress) -> Result<FileHashes, String> {
    let mut f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let (mut crc, mut md5, mut s1, mut s256, mut s512) =
        (crc32fast::Hasher::new(), Md5::new(), Sha1::new(), Sha256::new(), Sha512::new());
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if p.cancelled() { return Err("Cancelled".into()); }
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        let b = &buf[..n];
        crc.update(b); md5.update(b); s1.update(b); s256.update(b); s512.update(b);
        p.done.fetch_add(n as u64, Ordering::Relaxed);
    }
    Ok(FileHashes {
        path: path.display().to_string(),
        size,
        crc32: format!("{:08x}", crc.finalize()),
        md5: hex(&md5.finalize()),
        sha1: hex(&s1.finalize()),
        sha256: hex(&s256.finalize()),
        sha512: hex(&s512.finalize()),
    })
}
