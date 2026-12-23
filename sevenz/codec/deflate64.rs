//! Deflate64 encoder (LinRAR addition; the upstream crate can only decode it).
//!
//! LZ77 with hash chains over the 64 KiB window, then per block the smallest of a dynamic
//! Huffman block, a fixed Huffman block and stored blocks. Deflate64 differs from Deflate in
//! three ways: the window is 64 KiB, length code 285 carries 16 extra bits (lengths up to
//! 65538), and distance codes 30 and 31 are valid.
use std::io::{self, Write};

const WINDOW: usize = 65536;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 65538;
/// Uncompressed bytes gathered before a block is emitted.
const BLOCK_BYTES: usize = 256 * 1024;

const LEN_BASE: [u32; 28] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227];
const LEN_EXTRA: [u8; 28] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5];
const DIST_BASE: [u32; 32] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385,
    24577, 32769, 49153,
];
const DIST_EXTRA: [u8; 32] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14];
const CL_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

#[derive(Clone, Copy)]
enum Token { Lit(u8), Match { len: u32, dist: u32 } }

pub struct Deflate64Writer<W: Write> {
    inner: W,
    acc: u64,
    nbits: u32,
    buf: Vec<u8>,
    /// Bytes at the front of `buf` that are history only (already encoded).
    done: usize,
    chain: usize,
    finished: bool,
}

impl<W: Write> Deflate64Writer<W> {
    /// `level` is 1..=9 and only controls how hard the match finder searches.
    pub fn new(inner: W, level: u32) -> Self {
        let chain = [0usize, 4, 8, 16, 32, 64, 128, 256, 512, 1024][level.clamp(1, 9) as usize];
        Self { inner, acc: 0, nbits: 0, buf: Vec::new(), done: 0, chain, finished: false }
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.encode(true)?;
        self.flush_bits(true)?;
        self.finished = true;
        Ok(self.inner)
    }

    // ---- bit output (LSB first) ----

    fn put(&mut self, value: u32, n: u32) -> io::Result<()> {
        self.acc |= (value as u64) << self.nbits;
        self.nbits += n;
        while self.nbits >= 8 {
            self.inner.write_all(&[(self.acc & 0xff) as u8])?;
            self.acc >>= 8;
            self.nbits -= 8;
        }
        Ok(())
    }

    fn flush_bits(&mut self, pad: bool) -> io::Result<()> {
        if pad && self.nbits > 0 {
            self.inner.write_all(&[(self.acc & 0xff) as u8])?;
            self.acc = 0;
            self.nbits = 0;
        }
        Ok(())
    }

    /// Huffman codes are sent most significant bit first, so reverse before the LSB-first writer.
    fn put_code(&mut self, code: u16, len: u8) -> io::Result<()> {
        let rev = (code.reverse_bits() >> (16 - len as u32)) as u32;
        self.put(rev, len as u32)
    }

    // ---- block production ----

    fn encode(&mut self, last: bool) -> io::Result<()> {
        let end = self.buf.len();
        let start = self.done;
        if start == end && !last { return Ok(()); }
        let tokens = self.lz77(start, end);
        let raw = self.buf[start..end].to_vec();
        self.emit_block(&tokens, &raw, last)?;
        // keep only the window as history for the next block
        let keep_from = end.saturating_sub(WINDOW);
        self.buf.drain(..keep_from);
        self.done = end - keep_from;
        Ok(())
    }

    fn lz77(&self, start: usize, end: usize) -> Vec<Token> {
        let b = &self.buf;
        let mut head = vec![u32::MAX; 1 << 16];
        let mut prev = vec![u32::MAX; end];
        let hash = |p: usize| -> usize {
            let v = (b[p] as u32) << 16 | (b[p + 1] as u32) << 8 | b[p + 2] as u32;
            (v.wrapping_mul(2654435761) >> 16) as usize
        };
        let insert = |p: usize, head: &mut Vec<u32>, prev: &mut Vec<u32>| {
            if p + MIN_MATCH <= end {
                let h = hash(p);
                prev[p] = head[h];
                head[h] = p as u32;
            }
        };
        for p in 0..start { insert(p, &mut head, &mut prev); } // history is searchable
        let mut tokens = Vec::with_capacity((end - start) / 2);
        let mut p = start;
        while p < end {
            let (mut best_len, mut best_dist) = (0usize, 0usize);
            if p + MIN_MATCH <= end {
                let max_len = (end - p).min(MAX_MATCH);
                let mut cand = head[hash(p)];
                let mut tries = self.chain;
                while cand != u32::MAX && tries > 0 {
                    let c = cand as usize;
                    let dist = p - c;
                    if dist > WINDOW { break; }
                    // cheap reject, then full compare
                    if best_len < max_len && b[c + best_len] == b[p + best_len] {
                        let mut l = 0;
                        while l < max_len && b[c + l] == b[p + l] { l += 1; }
                        if l > best_len { best_len = l; best_dist = dist; if l == max_len { break; } }
                    }
                    cand = prev[c];
                    tries -= 1;
                }
            }
            if best_len >= MIN_MATCH && !(best_len == 3 && best_dist > 8192) {
                tokens.push(Token::Match { len: best_len as u32, dist: best_dist as u32 });
                for q in p..p + best_len { insert(q, &mut head, &mut prev); }
                p += best_len;
            } else {
                tokens.push(Token::Lit(b[p]));
                insert(p, &mut head, &mut prev);
                p += 1;
            }
        }
        tokens
    }

    fn emit_block(&mut self, tokens: &[Token], raw: &[u8], last: bool) -> io::Result<()> {
        let (mut lf, mut df) = ([0u32; 286], [0u32; 32]);
        for t in tokens {
            match *t {
                Token::Lit(c) => lf[c as usize] += 1,
                Token::Match { len, dist } => { lf[len_symbol(len).0] += 1; df[dist_symbol(dist).0] += 1; }
            }
        }
        lf[256] += 1; // end of block
        let ll = huffman_lengths(&lf, 15);
        let mut dl = huffman_lengths(&df, 15);
        if dl.iter().all(|&l| l == 0) { dl[0] = 1; } // a block without matches still needs one distance code

        // sizes in bits, to choose the cheapest encoding
        let payload = |ll: &[u8], dl: &[u8]| -> u64 {
            let mut bits = 0u64;
            for (s, &f) in lf.iter().enumerate() {
                if f == 0 { continue; }
                bits += f as u64 * ll[s] as u64;
                if s > 256 { bits += f as u64 * if s == 285 { 16 } else { LEN_EXTRA[s - 257] as u64 }; }
            }
            for (s, &f) in df.iter().enumerate() { bits += f as u64 * (dl[s] as u64 + DIST_EXTRA[s] as u64); }
            bits
        };
        let (hlit, hdist) = ((ll.iter().rposition(|&l| l > 0).unwrap_or(256) + 1).max(257), (dl.iter().rposition(|&l| l > 0).unwrap_or(0) + 1).max(1));
        let mut all: Vec<u8> = ll[..hlit].to_vec();
        all.extend_from_slice(&dl[..hdist]);
        let rle = rle_lengths(&all);
        let mut cf = [0u32; 19];
        for &(sym, _, _) in &rle { cf[sym as usize] += 1; }
        let cl = huffman_lengths(&cf, 7);
        let hclen = (CL_ORDER.iter().rposition(|&i| cl[i] > 0).unwrap_or(3) + 1).max(4);
        let mut dyn_bits = 3 + 14 + 3 * hclen as u64;
        for &(sym, extra_bits, _) in &rle { dyn_bits += cl[sym as usize] as u64 + extra_bits as u64; }
        dyn_bits += payload(&ll, &dl);

        let fixed_ll = fixed_litlen_lengths();
        let fixed_dl = [5u8; 32];
        let fixed_bits = 3 + payload(&fixed_ll, &fixed_dl);
        let stored_bits = raw.len().div_ceil(65535).max(1) as u64 * (3 + 7 + 32) + raw.len() as u64 * 8;

        if stored_bits <= dyn_bits && stored_bits <= fixed_bits {
            return self.emit_stored(raw, last);
        }
        let (use_fixed, ll_use, dl_use) = if fixed_bits <= dyn_bits { (true, fixed_ll.to_vec(), fixed_dl.to_vec()) } else { (false, ll.clone(), dl.clone()) };
        self.put(last as u32, 1)?;
        if use_fixed {
            self.put(1, 2)?;
        } else {
            self.put(2, 2)?;
            self.put((hlit - 257) as u32, 5)?;
            self.put((hdist - 1) as u32, 5)?;
            self.put((hclen - 4) as u32, 4)?;
            for &i in &CL_ORDER[..hclen] { self.put(cl[i] as u32, 3)?; }
            let ccodes = canonical_codes(&cl);
            for &(sym, extra_bits, extra) in &rle {
                self.put_code(ccodes[sym as usize], cl[sym as usize])?;
                if extra_bits > 0 { self.put(extra, extra_bits as u32)?; }
            }
        }
        let lcodes = canonical_codes(&ll_use);
        let dcodes = canonical_codes(&dl_use);
        for t in tokens {
            match *t {
                Token::Lit(c) => self.put_code(lcodes[c as usize], ll_use[c as usize])?,
                Token::Match { len, dist } => {
                    let (ls, lextra_bits, lextra) = len_symbol(len);
                    self.put_code(lcodes[ls], ll_use[ls])?;
                    if lextra_bits > 0 { self.put(lextra, lextra_bits)?; }
                    let (ds, dextra_bits, dextra) = dist_symbol(dist);
                    self.put_code(dcodes[ds], dl_use[ds])?;
                    if dextra_bits > 0 { self.put(dextra, dextra_bits)?; }
                }
            }
        }
        self.put_code(lcodes[256], ll_use[256])
    }

    fn emit_stored(&mut self, raw: &[u8], last: bool) -> io::Result<()> {
        let chunks: Vec<&[u8]> = if raw.is_empty() { vec![&[][..]] } else { raw.chunks(65535).collect() };
        let n = chunks.len();
        for (i, c) in chunks.into_iter().enumerate() {
            self.put((last && i + 1 == n) as u32, 1)?;
            self.put(0, 2)?;
            self.flush_bits(true)?;
            let len = c.len() as u16;
            self.inner.write_all(&len.to_le_bytes())?;
            self.inner.write_all(&(!len).to_le_bytes())?;
            self.inner.write_all(c)?;
        }
        Ok(())
    }
}

impl<W: Write> Write for Deflate64Writer<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        while self.buf.len() - self.done >= BLOCK_BYTES {
            // cut off exactly one block's worth, leaving the rest for the next
            let tail = self.buf.split_off(self.done + BLOCK_BYTES);
            self.encode(false)?;
            self.buf.extend_from_slice(&tail);
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> { self.inner.flush() }
}

// ---------------------------------------------------------------- tables and Huffman helpers

fn len_symbol(len: u32) -> (usize, u32, u32) {
    if len > 258 { return (285, 16, len - 3); }
    let i = LEN_BASE.partition_point(|&b| b <= len) - 1;
    (257 + i, LEN_EXTRA[i] as u32, len - LEN_BASE[i])
}

fn dist_symbol(dist: u32) -> (usize, u32, u32) {
    let i = DIST_BASE.partition_point(|&b| b <= dist) - 1;
    (i, DIST_EXTRA[i] as u32, dist - DIST_BASE[i])
}

fn fixed_litlen_lengths() -> [u8; 288] {
    let mut l = [8u8; 288];
    for x in &mut l[144..256] { *x = 9; }
    for x in &mut l[256..280] { *x = 7; }
    l
}

/// Code lengths for `freqs`, none longer than `max_bits`. Frequencies are flattened and the tree
/// rebuilt until it fits, which costs a little ratio but needs no package-merge.
fn huffman_lengths(freqs: &[u32], max_bits: u8) -> Vec<u8> {
    let mut f: Vec<u64> = freqs.iter().map(|&x| x as u64).collect();
    loop {
        let lens = build_lengths(&f);
        if lens.iter().all(|&l| l <= max_bits) { return lens; }
        for x in f.iter_mut() { if *x > 0 { *x = (*x + 1) / 2; } }
    }
}

fn build_lengths(freqs: &[u64]) -> Vec<u8> {
    let used: Vec<usize> = (0..freqs.len()).filter(|&i| freqs[i] > 0).collect();
    let mut lens = vec![0u8; freqs.len()];
    match used.len() {
        0 => return lens,
        1 => { lens[used[0]] = 1; return lens; }
        _ => {}
    }
    // nodes: (weight, index); internal nodes get indices >= freqs.len()
    let mut parent: Vec<usize> = vec![usize::MAX; freqs.len()];
    let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize)>> = used.iter().map(|&i| std::cmp::Reverse((freqs[i], i))).collect();
    let mut next = freqs.len();
    while heap.len() > 1 {
        let std::cmp::Reverse((w1, a)) = heap.pop().unwrap();
        let std::cmp::Reverse((w2, b)) = heap.pop().unwrap();
        parent.resize(next + 1, usize::MAX);
        parent[a] = next;
        parent[b] = next;
        heap.push(std::cmp::Reverse((w1 + w2, next)));
        next += 1;
    }
    for &i in &used {
        let (mut d, mut n) = (0u8, i);
        while parent[n] != usize::MAX { n = parent[n]; d += 1; }
        lens[i] = d;
    }
    lens
}

fn canonical_codes(lens: &[u8]) -> Vec<u16> {
    let mut count = [0u32; 16];
    for &l in lens { count[l as usize] += 1; }
    count[0] = 0;
    let mut next = [0u32; 16];
    let mut code = 0u32;
    for bits in 1..16 {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lens.iter().map(|&l| if l == 0 { 0 } else { let c = next[l as usize]; next[l as usize] += 1; c as u16 }).collect()
}

/// Run-length encode code lengths into (symbol, extra bit count, extra value).
fn rle_lengths(l: &[u8]) -> Vec<(u8, u8, u32)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < l.len() {
        let v = l[i];
        let mut run = 1;
        while i + run < l.len() && l[i + run] == v { run += 1; }
        if v == 0 && run >= 3 {
            let mut left = run;
            while left >= 3 {
                if left >= 11 { let n = left.min(138); out.push((18, 7, (n - 11) as u32)); left -= n; }
                else { let n = left.min(10); out.push((17, 3, (n - 3) as u32)); left -= n; }
            }
            for _ in 0..left { out.push((0, 0, 0)); }
        } else if run >= 4 {
            out.push((v, 0, 0));
            let mut left = run - 1;
            while left >= 3 { let n = left.min(6); out.push((16, 2, (n - 3) as u32)); left -= n; }
            for _ in 0..left { out.push((v, 0, 0)); }
        } else {
            for _ in 0..run { out.push((v, 0, 0)); }
        }
        i += run;
    }
    out
}
