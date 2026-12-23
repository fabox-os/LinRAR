use rayon::prelude::*;
use std::io::{Read, Write};
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct BenchRow {
    pub name: &'static str,
    pub ratio: f64,
    pub comp_mbs: f64,
    pub decomp_mbs: f64,
}

/// Semi-compressible pseudo text (deterministic).
fn make_data(n: usize) -> Vec<u8> {
    let words: [&[u8]; 16] = [b"archive ", b"seven ", b"zip ", b"lzma ", b"stream ", b"block ", b"header ",
        b"entry ", b"crc ", b"dictionary ", b"match ", b"literal ", b"window ", b"filter ", b"solid ", b"rust "];
    let mut s = 0x9E3779B97F4A7C15u64;
    let mut v = Vec::with_capacity(n + 16);
    while v.len() < n {
        s ^= s << 13; s ^= s >> 7; s ^= s << 17;
        if s % 11 == 0 { v.extend_from_slice(format!("{} ", s % 100000).as_bytes()); }
        else { v.extend_from_slice(words[(s >> 20) as usize % 16]); }
    }
    v.truncate(n);
    v
}

type Comp = fn(&[u8]) -> Vec<u8>;
type Decomp = fn(&[u8]) -> usize;

fn lzma_c(d: &[u8]) -> Vec<u8> { let mut w = liblzma::write::XzEncoder::new(Vec::new(), 5); w.write_all(d).unwrap(); w.finish().unwrap() }
fn lzma_d(d: &[u8]) -> usize { let mut o = Vec::new(); liblzma::read::XzDecoder::new(d).read_to_end(&mut o).unwrap(); o.len() }
fn defl_c(d: &[u8]) -> Vec<u8> { let mut w = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(6)); w.write_all(d).unwrap(); w.finish().unwrap() }
fn defl_d(d: &[u8]) -> usize { let mut o = Vec::new(); flate2::read::DeflateDecoder::new(d).read_to_end(&mut o).unwrap(); o.len() }
fn bz_c(d: &[u8]) -> Vec<u8> { let mut w = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(9)); w.write_all(d).unwrap(); w.finish().unwrap() }
fn bz_d(d: &[u8]) -> usize { let mut o = Vec::new(); bzip2::read::BzDecoder::new(d).read_to_end(&mut o).unwrap(); o.len() }
fn zs_c(d: &[u8]) -> Vec<u8> { zstd::encode_all(d, 3).unwrap() }
fn zs_d(d: &[u8]) -> usize { zstd::decode_all(d).unwrap().len() }

/// `mb` megabytes of data per thread-chunk; `threads` parallel chunks.
pub fn run(mb: usize, threads: usize, mut progress: impl FnMut(&str)) -> Vec<BenchRow> {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads.max(1)).build().unwrap();
    let data = make_data(mb * 1024 * 1024);
    let algos: [(&'static str, Comp, Decomp); 4] =
        [("LZMA2 (xz) lvl5", lzma_c, lzma_d), ("Deflate lvl6", defl_c, defl_d), ("BZip2 lvl9", bz_c, bz_d), ("Zstd lvl3", zs_c, zs_d)];
    let mut rows = Vec::new();
    for (name, c, d) in algos {
        progress(&format!("Benchmarking {name}…"));
        let chunks: Vec<&[u8]> = (0..threads.max(1)).map(|_| &data[..]).collect();
        let t = Instant::now();
        let packed: Vec<Vec<u8>> = pool.install(|| chunks.par_iter().map(|x| c(x)).collect());
        let ct = t.elapsed().as_secs_f64().max(1e-9);
        let t = Instant::now();
        let n: usize = pool.install(|| packed.par_iter().map(|x| d(x)).sum());
        let dt = t.elapsed().as_secs_f64().max(1e-9);
        let total_in = (data.len() * chunks.len()) as f64;
        let total_out: usize = packed.iter().map(|p| p.len()).sum();
        assert_eq!(n as f64, total_in);
        rows.push(BenchRow {
            name,
            ratio: total_out as f64 / total_in * 100.0,
            comp_mbs: total_in / ct / 1048576.0,
            decomp_mbs: total_in / dt / 1048576.0,
        });
    }
    rows
}
