//! Virtual disk containers: VHD (fixed and dynamic), VDI, QCOW2, VMDK (sparse).
//!
//! Each opens as one stream holding the raw disk, which is how 7-Zip shows them.
use crate::extra::{Callback, Item};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }
fn bad(msg: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, msg.to_string()) }

fn be32(b: &[u8]) -> u32 { u32::from_be_bytes(b[..4].try_into().unwrap()) }
fn be64(b: &[u8]) -> u64 { u64::from_be_bytes(b[..8].try_into().unwrap()) }
fn le32(b: &[u8]) -> u32 { u32::from_le_bytes(b[..4].try_into().unwrap()) }
fn le64(b: &[u8]) -> u64 { u64::from_le_bytes(b[..8].try_into().unwrap()) }

fn read_exact_at(f: &mut File, off: u64, buf: &mut [u8]) -> io::Result<()> {
    f.seek(SeekFrom::Start(off))?;
    f.read_exact(buf)
}

/// A virtual disk: random access by virtual offset. `read_at` never crosses an
/// allocation unit, so callers loop.
trait Mapper {
    fn size(&self) -> u64;
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<usize>;
}

struct VDisk<M: Mapper> { m: M, pos: u64 }

impl<M: Mapper> Read for VDisk<M> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let size = self.m.size();
        if self.pos >= size || buf.is_empty() { return Ok(0); }
        let want = ((size - self.pos) as usize).min(buf.len());
        let n = self.m.read_at(self.pos, &mut buf[..want])?;
        self.pos += n as u64;
        Ok(n)
    }
}

// ---------------------------------------------------------------- VHD

struct Vhd { f: File, size: u64, fixed: bool, block_size: u64, bat: Vec<u32>, bitmap: u64 }

impl Vhd {
    fn open(path: &Path) -> io::Result<Self> {
        let mut f = File::open(path)?;
        let len = f.metadata()?.len();
        let mut foot = [0u8; 512];
        read_exact_at(&mut f, 0, &mut foot)?;
        if &foot[..8] != b"conectix" {
            if len < 512 { return Err(bad("not a VHD")); }
            read_exact_at(&mut f, len - 512, &mut foot)?;
            if &foot[..8] != b"conectix" { return Err(bad("not a VHD")); }
        }
        let size = be64(&foot[48..]);
        match be32(&foot[60..]) {
            2 => Ok(Vhd { f, size, fixed: true, block_size: 0, bat: vec![], bitmap: 0 }),
            3 => {
                let hdr_off = be64(&foot[16..]);
                let mut h = [0u8; 1024];
                read_exact_at(&mut f, hdr_off, &mut h)?;
                if &h[..8] != b"cxsparse" { return Err(bad("bad VHD dynamic header")); }
                let table = be64(&h[16..]);
                let entries = be32(&h[28..]) as usize;
                let block_size = be32(&h[32..]) as u64;
                let mut raw = vec![0u8; entries * 4];
                read_exact_at(&mut f, table, &mut raw)?;
                let bat = raw.chunks(4).map(be32).collect();
                // sector bitmap: one bit per sector, rounded up to a whole sector
                let bitmap = (block_size / 512 / 8).div_ceil(512) * 512;
                Ok(Vhd { f, size, fixed: false, block_size, bat, bitmap })
            }
            _ => Err(bad("differencing VHD disks are not supported")),
        }
    }
}

impl Mapper for Vhd {
    fn size(&self) -> u64 { self.size }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        if self.fixed {
            self.f.seek(SeekFrom::Start(off))?;
            return self.f.read(buf);
        }
        let blk = (off / self.block_size) as usize;
        let within = off % self.block_size;
        let n = buf.len().min((self.block_size - within) as usize);
        match self.bat.get(blk).copied() {
            Some(s) if s != 0xFFFF_FFFF => read_exact_at(&mut self.f, s as u64 * 512 + self.bitmap + within, &mut buf[..n])?,
            _ => buf[..n].fill(0),
        }
        Ok(n)
    }
}

// ---------------------------------------------------------------- VDI

struct Vdi { f: File, size: u64, block_size: u64, map: Vec<u32>, data_off: u64 }

impl Vdi {
    fn open(path: &Path) -> io::Result<Self> {
        let mut f = File::open(path)?;
        let mut h = [0u8; 512];
        read_exact_at(&mut f, 0, &mut h)?;
        if le32(&h[64..]) != 0xBEDA_107F { return Err(bad("not a VDI")); }
        let off_blocks = le32(&h[0x154..]) as u64;
        let data_off = le32(&h[0x158..]) as u64;
        let size = le64(&h[0x170..]);
        let block_size = le32(&h[0x178..]) as u64;
        let blocks = le32(&h[0x180..]) as usize;
        let mut raw = vec![0u8; blocks * 4];
        read_exact_at(&mut f, off_blocks, &mut raw)?;
        Ok(Vdi { f, size, block_size, map: raw.chunks(4).map(le32).collect(), data_off })
    }
}

impl Mapper for Vdi {
    fn size(&self) -> u64 { self.size }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        let blk = (off / self.block_size) as usize;
        let within = off % self.block_size;
        let n = buf.len().min((self.block_size - within) as usize);
        match self.map.get(blk).copied() {
            Some(v) if v < 0xFFFF_FFFE => read_exact_at(&mut self.f, self.data_off + v as u64 * self.block_size + within, &mut buf[..n])?,
            _ => buf[..n].fill(0), // unallocated or zero block
        }
        Ok(n)
    }
}

// ---------------------------------------------------------------- QCOW2

struct Qcow2 {
    f: File, size: u64, cluster_bits: u32, l1: Vec<u64>,
    l2_cache: Option<(u64, Vec<u64>)>,
    comp_cache: Option<(u64, Vec<u8>)>,
}

impl Qcow2 {
    fn open(path: &Path) -> io::Result<Self> {
        let mut f = File::open(path)?;
        let mut h = [0u8; 104];
        read_exact_at(&mut f, 0, &mut h)?;
        if &h[..4] != b"QFI\xfb" { return Err(bad("not a QCOW image")); }
        let version = be32(&h[4..]);
        if version != 2 && version != 3 { return Err(bad("unsupported QCOW version")); }
        if be64(&h[8..]) != 0 { return Err(bad("QCOW images with a backing file are not supported")); }
        if be32(&h[32..]) != 0 { return Err(bad("encrypted QCOW images are not supported")); }
        let cluster_bits = be32(&h[20..]);
        let size = be64(&h[24..]);
        let l1_size = be32(&h[36..]) as usize;
        let l1_off = be64(&h[40..]);
        let mut raw = vec![0u8; l1_size * 8];
        read_exact_at(&mut f, l1_off, &mut raw)?;
        Ok(Qcow2 { f, size, cluster_bits, l1: raw.chunks(8).map(be64).collect(), l2_cache: None, comp_cache: None })
    }
}

impl Mapper for Qcow2 {
    fn size(&self) -> u64 { self.size }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        let cs = 1u64 << self.cluster_bits;
        let l2_entries = cs / 8;
        let cluster = off / cs;
        let within = off % cs;
        let n = buf.len().min((cs - within) as usize);
        let l1_idx = (cluster / l2_entries) as usize;
        let l2_idx = (cluster % l2_entries) as usize;
        let l2_off = self.l1.get(l1_idx).copied().unwrap_or(0) & 0x00ff_ffff_ffff_fe00;
        if l2_off == 0 { buf[..n].fill(0); return Ok(n); }
        if self.l2_cache.as_ref().map(|c| c.0) != Some(l2_off) {
            let mut raw = vec![0u8; cs as usize];
            read_exact_at(&mut self.f, l2_off, &mut raw)?;
            self.l2_cache = Some((l2_off, raw.chunks(8).map(be64).collect()));
        }
        let entry = self.l2_cache.as_ref().unwrap().1[l2_idx];
        if entry & (1 << 62) != 0 {
            // compressed cluster: offset and sector count packed into the low bits
            let x = 62 - (self.cluster_bits - 8);
            let host = entry & ((1u64 << x) - 1);
            if self.comp_cache.as_ref().map(|c| c.0) != Some(cluster) {
                let sectors = ((entry >> x) & ((1u64 << (self.cluster_bits - 8)) - 1)) + 1;
                let len = (sectors * 512 - (host & 511)) as usize;
                let mut raw = vec![0u8; len];
                self.f.seek(SeekFrom::Start(host))?;
                let got = self.f.read(&mut raw)?; // may run to EOF, so tolerate a short read
                raw.truncate(got);
                let mut out = vec![0u8; cs as usize];
                let mut dec = flate2::read::DeflateDecoder::new(&raw[..]);
                let mut filled = 0;
                while filled < out.len() {
                    let k = dec.read(&mut out[filled..])?;
                    if k == 0 { break; }
                    filled += k;
                }
                self.comp_cache = Some((cluster, out));
            }
            let data = &self.comp_cache.as_ref().unwrap().1;
            buf[..n].copy_from_slice(&data[within as usize..within as usize + n]);
            return Ok(n);
        }
        let host = entry & 0x00ff_ffff_ffff_fe00;
        if host == 0 || entry & 1 != 0 { buf[..n].fill(0); return Ok(n); } // unallocated or zero cluster
        read_exact_at(&mut self.f, host + within, &mut buf[..n])?;
        Ok(n)
    }
}

// ---------------------------------------------------------------- VMDK (sparse extent)

struct Vmdk { f: File, size: u64, grain: u64, gtes: u64, gd: Vec<u32>, gt_cache: Option<(u32, Vec<u32>)> }

impl Vmdk {
    fn open(path: &Path) -> io::Result<Self> {
        let mut f = File::open(path)?;
        let mut h = [0u8; 512];
        read_exact_at(&mut f, 0, &mut h)?;
        if &h[..4] != b"KDMV" { return Err(bad("not a sparse VMDK (flat and split extents are not supported)")); }
        let flags = le32(&h[8..]);
        if flags & (1 << 16) != 0 { return Err(bad("compressed (stream-optimized) VMDK is not supported")); }
        let capacity = le64(&h[12..]);
        let grain = le64(&h[20..]);
        let gtes = le32(&h[44..]) as u64;
        let gd_off = le64(&h[56..]);
        if gd_off == u64::MAX { return Err(bad("VMDK grain directory is at the end of the file; not supported")); }
        let gd_count = (capacity / grain).div_ceil(gtes) as usize;
        let mut raw = vec![0u8; gd_count * 4];
        read_exact_at(&mut f, gd_off * 512, &mut raw)?;
        Ok(Vmdk { f, size: capacity * 512, grain, gtes, gd: raw.chunks(4).map(le32).collect(), gt_cache: None })
    }
}

impl Mapper for Vmdk {
    fn size(&self) -> u64 { self.size }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        let gbytes = self.grain * 512;
        let g = off / gbytes;
        let within = off % gbytes;
        let n = buf.len().min((gbytes - within) as usize);
        let gd_idx = (g / self.gtes) as usize;
        let gt_sector = self.gd.get(gd_idx).copied().unwrap_or(0);
        if gt_sector == 0 { buf[..n].fill(0); return Ok(n); }
        if self.gt_cache.as_ref().map(|c| c.0) != Some(gt_sector) {
            let mut raw = vec![0u8; self.gtes as usize * 4];
            read_exact_at(&mut self.f, gt_sector as u64 * 512, &mut raw)?;
            self.gt_cache = Some((gt_sector, raw.chunks(4).map(le32).collect()));
        }
        let grain_sector = self.gt_cache.as_ref().unwrap().1[(g % self.gtes) as usize];
        if grain_sector <= 1 { buf[..n].fill(0); return Ok(n); } // 0 unallocated, 1 zero grain
        read_exact_at(&mut self.f, grain_sector as u64 * 512 + within, &mut buf[..n])?;
        Ok(n)
    }
}

// ---------------------------------------------------------------- VHDX

const GUID_BAT: [u8; 16] = [0x66, 0x77, 0xC2, 0x2D, 0x23, 0xF6, 0x00, 0x42, 0x9D, 0x64, 0x11, 0x5E, 0x9B, 0xFD, 0x4A, 0x08];
const GUID_META: [u8; 16] = [0x06, 0xA2, 0x7C, 0x8B, 0x90, 0x47, 0x9A, 0x4B, 0xB8, 0xFE, 0x57, 0x5F, 0x05, 0x0F, 0x88, 0x6E];
const GUID_FILE_PARAMS: [u8; 16] = [0x37, 0x67, 0xA1, 0xCA, 0x36, 0xFA, 0x43, 0x4D, 0xB3, 0xB6, 0x33, 0xF0, 0xAA, 0x44, 0xE7, 0x6B];
const GUID_DISK_SIZE: [u8; 16] = [0x24, 0x42, 0xA5, 0x2F, 0x1B, 0xCD, 0x76, 0x48, 0xB2, 0x11, 0x5D, 0xBE, 0xD8, 0x3B, 0xF4, 0xB8];
const GUID_SECTOR: [u8; 16] = [0x1D, 0xBF, 0x41, 0x81, 0x6F, 0xA9, 0x09, 0x47, 0xBA, 0x47, 0xF2, 0x33, 0xA8, 0xFA, 0xAB, 0x5F];

struct Vhdx { f: File, size: u64, block_size: u64, chunk_ratio: u64, bat: Vec<u64> }

impl Vhdx {
    fn open(path: &Path) -> io::Result<Self> {
        let mut f = File::open(path)?;
        let mut id = [0u8; 8];
        read_exact_at(&mut f, 0, &mut id)?;
        if &id != b"vhdxfile" { return Err(bad("not a VHDX")); }
        // region table (first copy at 192 KiB)
        let mut rt = vec![0u8; 65536];
        read_exact_at(&mut f, 192 * 1024, &mut rt)?;
        if &rt[..4] != b"regi" { return Err(bad("bad VHDX region table")); }
        let count = le32(&rt[8..]) as usize;
        let (mut bat_off, mut bat_len, mut meta_off) = (0u64, 0u64, 0u64);
        for i in 0..count.min(2047) {
            let e = &rt[16 + i * 32..16 + i * 32 + 32];
            if e[..16] == GUID_BAT { bat_off = le64(&e[16..]); bat_len = le32(&e[24..]) as u64; }
            if e[..16] == GUID_META { meta_off = le64(&e[16..]); }
        }
        if bat_off == 0 || meta_off == 0 { return Err(bad("VHDX regions missing")); }
        // metadata items
        let mut mt = vec![0u8; 65536];
        read_exact_at(&mut f, meta_off, &mut mt)?;
        if &mt[..8] != b"metadata" { return Err(bad("bad VHDX metadata table")); }
        let n = u16::from_le_bytes([mt[10], mt[11]]) as usize;
        let (mut block_size, mut flags, mut size, mut sector) = (0u64, 0u32, 0u64, 512u64);
        for i in 0..n.min(2047) {
            let e = &mt[32 + i * 32..32 + i * 32 + 32];
            let (off, len) = (le32(&e[16..]) as u64, le32(&e[20..]) as usize);
            let mut item = vec![0u8; len.min(64)];
            read_exact_at(&mut f, meta_off + off, &mut item)?;
            if e[..16] == GUID_FILE_PARAMS { block_size = le32(&item) as u64; flags = le32(&item[4..]); }
            if e[..16] == GUID_DISK_SIZE { size = le64(&item); }
            if e[..16] == GUID_SECTOR { sector = le32(&item) as u64; }
        }
        if flags & 2 != 0 { return Err(bad("differencing VHDX disks are not supported")); }
        if block_size == 0 || size == 0 { return Err(bad("VHDX metadata incomplete")); }
        let chunk_ratio = (1u64 << 23) * sector / block_size;
        let mut raw = vec![0u8; bat_len as usize];
        read_exact_at(&mut f, bat_off, &mut raw)?;
        Ok(Vhdx { f, size, block_size, chunk_ratio, bat: raw.chunks_exact(8).map(le64).collect() })
    }
}

impl Mapper for Vhdx {
    fn size(&self) -> u64 { self.size }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        let blk = off / self.block_size;
        let within = off % self.block_size;
        let n = buf.len().min((self.block_size - within) as usize);
        // sector-bitmap entries are interleaved after every `chunk_ratio` payload entries
        let idx = (blk + blk / self.chunk_ratio) as usize;
        match self.bat.get(idx).copied() {
            Some(entry) if entry & 7 == 6 => read_exact_at(&mut self.f, (entry >> 20) * 1024 * 1024 + within, &mut buf[..n])?,
            Some(entry) if entry & 7 == 7 => return Err(bad("partially present VHDX blocks need a parent disk")),
            _ => buf[..n].fill(0), // not present, zero or unmapped
        }
        Ok(n)
    }
}

// ---------------------------------------------------------------- Android sparse image

struct Chunk { out_start: u64, len: u64, kind: u16, file_off: u64, fill: [u8; 4] }
struct Sparse { f: File, size: u64, chunks: Vec<Chunk> }

impl Sparse {
    fn open(path: &Path) -> io::Result<Self> {
        let mut f = File::open(path)?;
        let mut h = [0u8; 28];
        read_exact_at(&mut f, 0, &mut h)?;
        if le32(&h) != 0xED26_FF3A { return Err(bad("not an Android sparse image")); }
        let (file_hdr, chunk_hdr) = (u16::from_le_bytes([h[8], h[9]]) as u64, u16::from_le_bytes([h[10], h[11]]) as u64);
        let (blk, total_chunks) = (le32(&h[12..]) as u64, le32(&h[20..]) as usize);
        let (mut pos, mut out) = (file_hdr, 0u64);
        let mut chunks = Vec::with_capacity(total_chunks);
        for _ in 0..total_chunks {
            let mut c = [0u8; 12];
            read_exact_at(&mut f, pos, &mut c)?;
            let (kind, blocks, total) = (u16::from_le_bytes([c[0], c[1]]), le32(&c[4..]) as u64, le32(&c[8..]) as u64);
            let len = blocks * blk;
            let mut fill = [0u8; 4];
            if kind == 0xCAC2 { read_exact_at(&mut f, pos + chunk_hdr, &mut fill)?; }
            match kind {
                0xCAC1 | 0xCAC2 | 0xCAC3 => { chunks.push(Chunk { out_start: out, len, kind, file_off: pos + chunk_hdr, fill }); out += len; }
                0xCAC4 => {} // CRC chunk: no output
                _ => return Err(bad("unknown sparse chunk type")),
            }
            pos += total;
        }
        Ok(Sparse { f, size: out, chunks })
    }
}

impl Mapper for Sparse {
    fn size(&self) -> u64 { self.size }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        let i = self.chunks.partition_point(|c| c.out_start + c.len <= off);
        let c = self.chunks.get(i).ok_or_else(|| bad("offset past sparse image"))?;
        let within = off - c.out_start;
        let n = buf.len().min((c.len - within) as usize);
        match c.kind {
            0xCAC1 => read_exact_at(&mut self.f, c.file_off + within, &mut buf[..n])?,
            0xCAC2 => for (k, b) in buf[..n].iter_mut().enumerate() { *b = c.fill[((within as usize) + k) % 4]; },
            _ => buf[..n].fill(0),
        }
        Ok(n)
    }
}

// ---------------------------------------------------------------- entry points

fn emit<M: Mapper>(path: &Path, m: M, f: &mut Callback<'_>) -> Result<(), String> {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "disk".into());
    let item = Item { name: format!("{stem}.img"), size: m.size(), ..Default::default() };
    f(&item, &mut VDisk { m, pos: 0 })
}

pub fn walk_vhd(path: &Path, f: &mut Callback<'_>) -> Result<(), String> { emit(path, Vhd::open(path).map_err(e)?, f) }
pub fn walk_vdi(path: &Path, f: &mut Callback<'_>) -> Result<(), String> { emit(path, Vdi::open(path).map_err(e)?, f) }
pub fn walk_qcow(path: &Path, f: &mut Callback<'_>) -> Result<(), String> { emit(path, Qcow2::open(path).map_err(e)?, f) }
pub fn walk_vhdx(path: &Path, f: &mut Callback<'_>) -> Result<(), String> { emit(path, Vhdx::open(path).map_err(e)?, f) }
pub fn walk_sparse(path: &Path, f: &mut Callback<'_>) -> Result<(), String> { emit(path, Sparse::open(path).map_err(e)?, f) }
pub fn walk_vmdk(path: &Path, f: &mut Callback<'_>) -> Result<(), String> { emit(path, Vmdk::open(path).map_err(e)?, f) }

#[cfg(test)]
mod tests {
    use crate::extra::{self, Kind};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn have(tool: &str) -> bool {
        Command::new("which").arg(tool).output().map(|o| o.status.success()).unwrap_or(false)
    }

    /// 6 MiB raw disk, mostly zero, with patterns that cross cluster, grain and block edges.
    fn raw_disk(dir: &Path) -> (PathBuf, Vec<u8>) {
        let mut v = vec![0u8; 6 * 1024 * 1024];
        for (start, len) in [(0usize, 4096usize), (65_000, 3000), (1_048_000, 2000), (3_000_000, 70_000), (6 * 1024 * 1024 - 100, 100)] {
            for i in 0..len { v[start + i] = ((start + i) * 7 % 251 + 1) as u8; }
        }
        let p = dir.join("raw.img");
        std::fs::write(&p, &v).unwrap();
        (p, v)
    }

    fn check(kind: Kind, fmt: &str, extra: &[&str]) {
        if !have("qemu-img") { return; }
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("vdisk-{fmt}-{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        let (raw, expect) = raw_disk(&dir);
        let out = dir.join(format!("disk.{fmt}"));
        let st = Command::new("qemu-img").args(["convert", "-f", "raw", "-O", fmt]).args(extra).arg(&raw).arg(&out).output().unwrap();
        assert!(st.status.success(), "qemu-img: {}", String::from_utf8_lossy(&st.stderr));
        let mut got = Vec::new();
        let mut name = String::new();
        extra::walk(kind, &out, "", &mut |it, rd| {
            name = it.name.clone();
            // VHD rounds the virtual size up to a CHS geometry boundary; the tail must be zero
            assert!(it.size >= expect.len() as u64 && it.size - (expect.len() as u64) < 64 * 1024);
            std::io::Read::read_to_end(rd, &mut got).map_err(|x| x.to_string())?;
            Ok(())
        }).unwrap();
        assert_eq!(name, "disk.img");
        assert!(got.len() >= expect.len());
        assert!(got[..expect.len()] == expect[..], "{fmt} {extra:?}: content differs");
        assert!(got[expect.len()..].iter().all(|&b| b == 0), "{fmt} {extra:?}: padding not zero");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test] fn vhd_dynamic() { check(Kind::Vhd, "vpc", &[]); }
    #[test] fn vhd_fixed() { check(Kind::Vhd, "vpc", &["-o", "subformat=fixed"]); }
    #[test] fn vdi() { check(Kind::Vdi, "vdi", &[]); }
    #[test] fn qcow2() { check(Kind::Qcow, "qcow2", &[]); }
    #[test] fn qcow2_compressed() { check(Kind::Qcow, "qcow2", &["-c"]); }
    #[test] fn qcow2_small_clusters() { check(Kind::Qcow, "qcow2", &["-o", "cluster_size=4096"]); }
    #[test] fn vhdx_dynamic() { check(Kind::Vhdx, "vhdx", &[]); }
    #[test] fn vhdx_fixed() { check(Kind::Vhdx, "vhdx", &["-o", "subformat=fixed"]); }
    #[test] fn vhdx_small_blocks() { check(Kind::Vhdx, "vhdx", &["-o", "block_size=1048576"]); }
    #[test]
    fn android_sparse() {
        let blk = 4096usize;
        let raw1: Vec<u8> = (0..2 * blk).map(|i| (i % 251) as u8).collect();
        let raw2: Vec<u8> = (0..blk).map(|i| (i % 13) as u8 + 1).collect();
        let mut img = Vec::new();
        let hdr = |img: &mut Vec<u8>| {
            img.extend_from_slice(&0xED26_FF3Au32.to_le_bytes());
            img.extend_from_slice(&[1, 0, 0, 0, 28, 0, 12, 0]); // major 1, minor 0, file hdr 28, chunk hdr 12
            img.extend_from_slice(&(blk as u32).to_le_bytes());
            img.extend_from_slice(&6u32.to_le_bytes()); // total blocks: 2 raw + 1 fill + 2 skip + 1 raw
            img.extend_from_slice(&4u32.to_le_bytes()); // total chunks
            img.extend_from_slice(&0u32.to_le_bytes());
        };
        hdr(&mut img);
        let chunk = |img: &mut Vec<u8>, kind: u16, blocks: u32, payload: &[u8]| {
            img.extend_from_slice(&kind.to_le_bytes());
            img.extend_from_slice(&0u16.to_le_bytes());
            img.extend_from_slice(&blocks.to_le_bytes());
            img.extend_from_slice(&(12 + payload.len() as u32).to_le_bytes());
            img.extend_from_slice(payload);
        };
        chunk(&mut img, 0xCAC1, 2, &raw1);
        chunk(&mut img, 0xCAC2, 1, &[0xDE, 0xAD, 0xBE, 0xEF]);
        chunk(&mut img, 0xCAC3, 2, &[]);
        chunk(&mut img, 0xCAC1, 1, &raw2);
        let mut expect = raw1.clone();
        expect.extend((0..blk).map(|i| [0xDE, 0xAD, 0xBE, 0xEF][i % 4]));
        expect.extend(vec![0u8; 2 * blk]);
        expect.extend(&raw2);
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("sparse-{n}"));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("system.simg");
        std::fs::write(&p, &img).unwrap();
        let mut got = Vec::new();
        extra::walk(Kind::Sparse, &p, "", &mut |it, rd| {
            assert_eq!(it.name, "system.img");
            assert_eq!(it.size, expect.len() as u64);
            std::io::Read::read_to_end(rd, &mut got).map_err(|x| x.to_string())?;
            Ok(())
        }).unwrap();
        assert!(got == expect);
        assert_eq!(crate::archive::Format::detect(&p), Some(crate::archive::Format::Sparse));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test] fn vmdk_sparse() { check(Kind::Vmdk, "vmdk", &["-o", "subformat=monolithicSparse"]); }
}
