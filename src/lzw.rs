//! LZW decoder for Unix `compress` (.Z) streams.
//!
//! Codes are LSB-first with a width from 9 up to `maxbits`. In block mode, code
//! 256 clears the dictionary and the bit position is rounded up to a multiple of
//! the current code width times 8, as `compress` and `gzip -d` do.

pub fn decode(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 3 || data[0] != 0x1f || data[1] != 0x9d {
        return Err("not a compress (.Z) stream".into());
    }
    let maxbits = (data[2] & 0x1f) as u32;
    let block = data[2] & 0x80 != 0;
    if !(9..=16).contains(&maxbits) {
        return Err("bad .Z max code width".into());
    }
    let body = &data[3..];
    let total_bits = body.len() as u64 * 8;
    let max_table = 1usize << maxbits;

    let mut prefix = vec![u32::MAX; max_table];
    let mut suffix = vec![0u8; max_table];
    for i in 0..256 {
        suffix[i] = i as u8;
    }

    let read = |pos: u64, n: u32| -> u32 {
        let mut v = 0u32;
        for i in 0..n {
            let b = pos + i as u64;
            v |= (((body[(b >> 3) as usize] >> (b & 7)) & 1) as u32) << i;
        }
        v
    };

    let mut out = Vec::new();
    let mut stack: Vec<u8> = Vec::new();
    let mut n_bits: u32 = 9;
    let mut maxcode: u32 = (1 << n_bits) - 1;
    let mut free_ent: usize = if block { 257 } else { 256 };
    let mut posbits: u64 = 0;
    let mut prev: Option<u32> = None;

    // Append the string for `code` to `out`; return its first byte.
    fn expand(code: u32, prefix: &[u32], suffix: &[u8], stack: &mut Vec<u8>, out: &mut Vec<u8>) -> u8 {
        let mut c = code;
        stack.clear();
        while c >= 256 {
            stack.push(suffix[c as usize]);
            c = prefix[c as usize];
        }
        let first = c as u8;
        stack.push(first);
        out.extend(stack.iter().rev());
        first
    }

    while posbits + n_bits as u64 <= total_bits {
        let code = read(posbits, n_bits);
        posbits += n_bits as u64;

        if block && code == 256 {
            let g = n_bits as u64 * 8;
            // round up to the next multiple of g, as compress does
            let x = posbits - 1;
            posbits = x + g - ((x + g) % g);
            n_bits = 9;
            maxcode = (1 << n_bits) - 1;
            free_ent = 257;
            prev = None;
            continue;
        }

        let Some(p) = prev else {
            if code >= 256 {
                return Err("bad .Z stream: first code is not a literal".into());
            }
            out.push(code as u8);
            prev = Some(code);
            continue;
        };

        let first = if (code as usize) < free_ent {
            expand(code, &prefix, &suffix, &mut stack, &mut out)
        } else if code as usize == free_ent {
            // KwKwK case: the new entry is prev's string plus its own first byte
            let f = expand(p, &prefix, &suffix, &mut stack, &mut out);
            out.push(f);
            f
        } else {
            return Err("bad .Z stream: code beyond dictionary".into());
        };

        if free_ent < max_table {
            prefix[free_ent] = p;
            suffix[free_ent] = first;
            free_ent += 1;
        }
        if free_ent as u32 > maxcode && n_bits < maxbits {
            n_bits += 1;
            maxcode = (1 << n_bits) - 1;
        }
        prev = Some(code);
    }
    Ok(out)
}

#[cfg(test)]
pub mod test_encoder {
    //! Encoder used only by the tests. It mirrors the decoder's width rules, and the
    //! tests check its output with `gzip -dc`, which decodes .Z streams.
    use std::collections::HashMap;

    pub fn encode(data: &[u8], maxbits: u32, block: bool) -> Vec<u8> {
        let mut out = vec![0x1f, 0x9d, maxbits as u8 | if block { 0x80 } else { 0 }];
        let max_table = 1usize << maxbits;
        let start = if block { 257 } else { 256 };
        let mut n_bits: u32 = 9;
        let mut maxcode: u32 = (1 << n_bits) - 1;
        let mut free_ent = start;
        let mut table: HashMap<(u32, u8), u32> = HashMap::new();
        let mut posbits: u64 = 0;

        fn put(out: &mut Vec<u8>, posbits: &mut u64, code: u32, n: u32) {
            for i in 0..n {
                let b = *posbits + i as u64;
                let byte = (b >> 3) as usize;
                if out.len() <= byte + 3 { out.resize(byte + 4, 0); }
                if (code >> i) & 1 == 1 { out[byte + 3] |= 1 << (b & 7); }
            }
            *posbits += n as u64;
        }
        // Data bytes start after the 3-byte header; index body bytes from 3.
        fn put_body(out: &mut Vec<u8>, posbits: &mut u64, code: u32, n: u32) {
            put(out, posbits, code, n);
        }

        if data.is_empty() { return out; }
        let mut w = data[0] as u32;
        for &c in &data[1..] {
            if let Some(&code) = table.get(&(w, c)) {
                w = code;
                continue;
            }
            put_body(&mut out, &mut posbits, w, n_bits);
            if free_ent < max_table {
                table.insert((w, c), free_ent as u32);
                free_ent += 1;
            }
            // decoder lags one entry behind, so the width rule uses free_ent - 1
            if (free_ent as u32 - 1) > maxcode && n_bits < maxbits {
                n_bits += 1;
                maxcode = (1 << n_bits) - 1;
            }
            if block && free_ent >= max_table {
                put_body(&mut out, &mut posbits, 256, n_bits);
                let g = n_bits as u64 * 8;
                let x = posbits - 1;
                posbits = x + g - ((x + g) % g);
                n_bits = 9;
                maxcode = (1 << n_bits) - 1;
                free_ent = start;
                table.clear();
            }
            w = c as u32;
        }
        put_body(&mut out, &mut posbits, w, n_bits);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    fn sample() -> Vec<u8> {
        let mut v = Vec::new();
        let mut s = 12345u32;
        for i in 0..200_000u32 {
            s = s.wrapping_mul(1103515245).wrapping_add(12345);
            if i % 7 == 0 { v.extend_from_slice(b"the quick brown fox "); }
            else { v.push((s >> 16) as u8 % 40 + b'a'); }
        }
        v
    }

    #[test]
    fn roundtrip_block_and_plain() {
        let data = sample();
        for &(bits, block) in &[(16u32, true), (12, true), (16, false), (9, true)] {
            let enc = test_encoder::encode(&data, bits, block);
            let dec = decode(&enc).unwrap_or_else(|e| panic!("bits={bits} block={block}: {e}"));
            assert!(dec == data, "bits={bits} block={block}");
        }
    }

    #[test]
    fn accepted_by_gzip() {
        // gzip's decoder reads compress(1) streams; this checks the encoder against it.
        let data = sample();
        for &(bits, block) in &[(16u32, true), (13, true)] {
            let enc = test_encoder::encode(&data, bits, block);
            let mut child = match Command::new("gzip").arg("-dc").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() {
                Ok(c) => c,
                Err(_) => return,
            };
            let mut stdin = child.stdin.take().unwrap();
            let writer = std::thread::spawn(move || { stdin.write_all(&enc).unwrap(); });
            let out = child.wait_with_output().unwrap();
            writer.join().unwrap();
            assert!(out.status.success(), "gzip rejected bits={bits} block={block}");
            assert!(out.stdout == data, "gzip output differs bits={bits} block={block}");
        }
    }

    #[test]
    fn rejects_non_z() {
        assert!(decode(b"not lzw").is_err());
    }

    #[test]
    fn archive_level_z_list_and_extract() {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("z-test-{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        let data = sample();
        let arc = dir.join("notes.txt.Z");
        std::fs::write(&arc, test_encoder::encode(&data, 16, true)).unwrap();

        let (fmt, entries) = crate::archive::list(&arc, "").unwrap();
        assert_eq!(fmt, crate::archive::Format::Z);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "notes.txt");
        assert_eq!(entries[0].size, data.len() as u64);

        let out = dir.join("out");
        let p = crate::archive::Progress::default();
        crate::archive::extract(&arc, &out, "", None, true, false, &p).unwrap();
        assert!(std::fs::read(out.join("notes.txt")).unwrap() == data);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
