//! Compatibility tests against the real 7-Zip (`7z`): archives it writes must extract identically here.
#![cfg(test)]
use crate::archive::{self, Progress};
use std::path::{Path, PathBuf};
use std::process::Command;

fn have_7z() -> bool { Command::new("7z").arg("i").output().map(|o| o.status.success()).unwrap_or(false) }

/// A scratch folder that is deleted when dropped, so failed runs do not leave gigabytes behind.
struct TmpDir(PathBuf);
impl std::ops::Deref for TmpDir { type Target = Path; fn deref(&self) -> &Path { &self.0 } }
impl AsRef<Path> for TmpDir { fn as_ref(&self) -> &Path { &self.0 } }
impl Drop for TmpDir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn tmp(tag: &str) -> TmpDir {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let d = std::env::temp_dir().join(format!("compat-{tag}-{n}"));
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

/// Text, noise, an executable and nested folders: gives every method and filter real work to do.
fn sample(root: &Path) -> PathBuf {
    let src = root.join("data");
    std::fs::create_dir_all(src.join("sub/deeper")).unwrap();
    let mut text = Vec::new();
    for i in 0..12_000 { text.extend_from_slice(format!("line {i}: the quick brown fox jumps\n").as_bytes()); }
    std::fs::write(src.join("text.txt"), &text).unwrap();
    let noise: Vec<u8> = (0..150_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    std::fs::write(src.join("sub/noise.bin"), &noise).unwrap();
    std::fs::write(src.join("sub/deeper/empty.dat"), b"").unwrap();
    if let Ok(exe) = std::fs::read("/bin/ls") { std::fs::write(src.join("sub/prog.elf"), exe).unwrap(); }
    src
}

fn trees_equal(a: &Path, b: &Path) -> Result<(), String> {
    fn files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
        let rd = std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        for e in rd {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.is_dir() { files(root, &p, out)?; } else { out.push(p.strip_prefix(root).unwrap().to_path_buf()); }
        }
        Ok(())
    }
    let (mut fa, mut fb) = (Vec::new(), Vec::new());
    files(a, a, &mut fa)?;
    files(b, b, &mut fb)?;
    fa.sort(); fb.sort();
    if fa != fb { return Err(format!("file lists differ: {fa:?} vs {fb:?}")); }
    for f in fa {
        if std::fs::read(a.join(&f)).unwrap() != std::fs::read(b.join(&f)).unwrap() { return Err(format!("{} differs", f.display())); }
    }
    Ok(())
}

/// Create with 7z (`args` include the archive type and methods), extract with us, compare.
fn run_case(label: &str, ext: &str, args: &[&str], pw: &str) -> Result<(), String> {
    let root = tmp("case");
    let src = sample(&root);
    let arc = root.join(format!("out.{ext}"));
    let mut cmd = Command::new("7z");
    cmd.current_dir(&root).arg("a").arg("-bd").arg("-y");
    for a in args { cmd.arg(a); }
    if !pw.is_empty() { cmd.arg(format!("-p{pw}")); }
    let o = cmd.arg(&arc).arg("data").output().map_err(|e| e.to_string())?;
    if !o.status.success() { return Err(format!("{label}: 7z could not create it: {}", String::from_utf8_lossy(&o.stdout).lines().last().unwrap_or(""))); }
    let p = Progress::default();
    let (fmt, ents) = archive::list(&arc, pw).map_err(|e| format!("{label}: list: {e}"))?;
    if ents.is_empty() { return Err(format!("{label}: list returned nothing ({fmt:?})")); }
    archive::test(&arc, pw, &p).map_err(|e| format!("{label}: test: {e}"))?;
    let out = root.join("out");
    archive::extract(&arc, &out, pw, None, true, false, &p).map_err(|e| format!("{label}: extract: {e}"))?;
    trees_equal(&src, &out.join("data")).map_err(|e| format!("{label}: {e}"))?;
        Ok(())
}

fn run_all(cases: &[(&str, &str, &[&str], &str)]) {
    if !have_7z() { return; }
    let mut failures = Vec::new();
    for (label, ext, args, pw) in cases {
        if let Err(e) = run_case(label, ext, args, pw) { failures.push(e); }
    }
    assert!(failures.is_empty(), "{} of {} cases failed:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

#[test]
fn sevenz_methods_from_real_7zip() {
    run_all(&[
        ("7z lzma", "7z", &["-t7z", "-m0=LZMA"], ""),
        ("7z lzma2 mx9", "7z", &["-t7z", "-mx=9"], ""),
        ("7z ppmd", "7z", &["-t7z", "-m0=PPMd"], ""),
        ("7z bzip2", "7z", &["-t7z", "-m0=BZip2"], ""),
        ("7z deflate", "7z", &["-t7z", "-m0=Deflate"], ""),
        ("7z deflate64", "7z", &["-t7z", "-m0=Deflate64"], ""),
        ("7z copy", "7z", &["-t7z", "-mx=0"], ""),
        ("7z non-solid", "7z", &["-t7z", "-ms=off"], ""),
        ("7z header not compressed", "7z", &["-t7z", "-mhc=off"], ""),
        ("7z bcj", "7z", &["-t7z", "-mf=BCJ"], ""),
        ("7z bcj2", "7z", &["-t7z", "-mf=BCJ2", "-mx=9"], ""),
        ("7z bcj2 explicit", "7z", &["-t7z", "-m0=BCJ2", "-m1=LZMA", "-m2=LZMA:d20", "-m3=LZMA:d20", "-mb0:1", "-mb0s1:2", "-mb0s2:3"], ""),
        ("7z arm64", "7z", &["-t7z", "-mf=ARM64"], ""),
        ("7z delta", "7z", &["-t7z", "-m0=Delta:4", "-m1=LZMA2"], ""),
        ("7z aes", "7z", &["-t7z"], "secret"),
        ("7z aes header", "7z", &["-t7z", "-mhe=on"], "secret"),
    ]);
}

#[test]
fn zip_methods_from_real_7zip() {
    run_all(&[
        ("zip deflate", "zip", &["-tzip"], ""),
        ("zip deflate64", "zip", &["-tzip", "-mm=Deflate64"], ""),
        ("zip bzip2", "zip", &["-tzip", "-mm=BZip2"], ""),
        ("zip lzma", "zip", &["-tzip", "-mm=LZMA"], ""),
        ("zip ppmd", "zip", &["-tzip", "-mm=PPMd"], ""),
        ("zip copy", "zip", &["-tzip", "-mm=Copy"], ""),
        ("zip aes256", "zip", &["-tzip", "-mem=AES256"], "secret"),
        ("zip zipcrypto", "zip", &["-tzip", "-mem=ZipCrypto"], "secret"),
    ]);
}

#[test]
fn other_formats_from_real_7zip() {
    run_all(&[
        ("tar", "tar", &["-ttar"], ""),
        ("wim", "wim", &["-twim"], ""),
    ]);
}

// ---- the read-only formats, extracted through `archive::extract` (the path the app uses) ----

fn have(tool: &str) -> bool { Command::new("which").arg(tool).output().map(|o| o.status.success()).unwrap_or(false) }

fn sh(dir: &Path, cmd: &str) {
    let o = Command::new("sh").current_dir(dir).arg("-c").arg(cmd).output().unwrap();
    assert!(o.status.success(), "`{cmd}` failed: {}", String::from_utf8_lossy(&o.stderr));
}

/// Extract with the app's code and require `data/...` (or the given prefix) to equal the source tree.
fn expect_extract(label: &str, arc: &Path, root: &Path, src: &Path, prefix: &str) {
    let p = Progress::default();
    let out = root.join(format!("out-{label}"));
    archive::test(arc, "", &p).unwrap_or_else(|e| panic!("{label}: test: {e}"));
    let n = archive::extract(arc, &out, "", None, true, false, &p).unwrap_or_else(|e| panic!("{label}: extract: {e}"));
    assert!(n > 0, "{label}: extracted nothing");
    let base = if prefix.is_empty() { out.clone() } else { out.join(prefix) };
    trees_equal(src, &base).unwrap_or_else(|e| panic!("{label}: {e}"));
}

#[test]
fn read_only_formats_extract_through_the_app_path() {
    let root = tmp("ro");
    let src = sample(&root);
    // keep the sample small and ASCII-named so every filesystem accepts it
    let _ = std::fs::remove_file(src.join("sub/deeper/empty.dat"));
    let _ = std::fs::remove_dir(src.join("sub/deeper"));
    let r = |s: &str| root.join(s);
    let mut tried = Vec::new();

    if have("cpio") {
        sh(&root, "cd data && find . -type f | cpio -o -H newc 2>/dev/null > ../x.cpio");
        expect_extract("cpio", &r("x.cpio"), &root, &src, ""); tried.push("cpio");
    }
    if have("genisoimage") {
        sh(&root, "genisoimage -quiet -r -J -o x.iso data");
        expect_extract("iso", &r("x.iso"), &root, &src, ""); tried.push("iso");
    }
    if have("mksquashfs") {
        sh(&root, "mksquashfs data x.squashfs -noappend -quiet >/dev/null");
        expect_extract("squashfs", &r("x.squashfs"), &root, &src, ""); tried.push("squashfs");
    }
    if have("mkfs.cramfs") {
        sh(&root, "mkfs.cramfs data x.cramfs >/dev/null");
        expect_extract("cramfs", &r("x.cramfs"), &root, &src, ""); tried.push("cramfs");
    }
    if have("mke2fs") {
        sh(&root, "truncate -s 64M x.ext4 && mke2fs -q -F -t ext4 -d data x.ext4");
        expect_extract("ext4", &r("x.ext4"), &root, &src, ""); tried.push("ext4");
    }
    if have("mkfs.fat") && have("mcopy") {
        sh(&root, "mkfs.fat -C x.fat 8192 >/dev/null && mmd -i x.fat ::/sub && mcopy -i x.fat data/text.txt ::/text.txt && mcopy -i x.fat data/sub/noise.bin ::/sub/noise.bin");
        // FAT 8.3 names: only compare files we copied, so build a matching expected tree
        let exp = root.join("fat-expected");
        std::fs::create_dir_all(exp.join("sub")).unwrap();
        std::fs::copy(src.join("text.txt"), exp.join("text.txt")).unwrap();
        std::fs::copy(src.join("sub/noise.bin"), exp.join("sub/noise.bin")).unwrap();
        expect_extract("fat", &r("x.fat"), &root, &exp, ""); tried.push("fat");
    }
    if have("split") {
        sh(&root, "tar -C data -cf x.tar . && split -b 200000 -d -a 3 --numeric-suffixes=1 x.tar x.tar.");
        let p = Progress::default();
        let out = r("out-split");
        // a .001 volume joins to "x.tar"; extracting gives the tar back, so check the size
        archive::extract(&r("x.tar.001"), &out, "", None, true, false, &p).unwrap();
        assert_eq!(std::fs::read(out.join("x.tar")).unwrap(), std::fs::read(r("x.tar")).unwrap());
        tried.push("split");
    }
    assert!(!tried.is_empty() || !have("7z"), "no tool was available to build test images");
    }

// ---- archives we write must be readable by the real 7-Zip ----

fn write_with_us(root: &Path, src: &Path, name: &str, method: crate::methods::Method, filter: crate::methods::Filter, level: u32) -> PathBuf {
    let arc = root.join(name);
    let opts = archive::CreateOpts { format: archive::Format::SevenZ, level, password: String::new(), method, filter };
    archive::create(&[src.to_path_buf()], &arc, &opts, &Progress::default()).unwrap_or_else(|e| panic!("{name}: create: {e}"));
    arc
}

/// Real 7-Zip must test and extract our archive to the same bytes; so must our own reader.
fn try_real_7z(root: &Path, src: &Path, arc: &Path, label: &str, pw: &str) -> Result<(), String> {
    let mut t = Command::new("7z");
    t.arg("t").arg(arc);
    if !pw.is_empty() { t.arg(format!("-p{pw}")); }
    let t = t.output().map_err(|e| e.to_string())?;
    if !t.status.success() { return Err(format!("{label}: real 7z rejected it: {}", String::from_utf8_lossy(&t.stdout).lines().rev().find(|l| l.contains("ERROR") || l.contains("Unsupported")).unwrap_or(""))); }
    let out7 = root.join(format!("x7-{label}"));
    let mut x = Command::new("7z");
    x.arg("x").arg("-y").arg(format!("-o{}", out7.display())).arg(arc);
    if !pw.is_empty() { x.arg(format!("-p{pw}")); }
    let o = x.output().map_err(|e| e.to_string())?;
    if !o.status.success() { return Err(format!("{label}: real 7z could not extract it")); }
    // a .tar.gz unpacks to a .tar first; unpack that too, as 7-Zip users do
    if !out7.join(src.file_name().unwrap()).exists() {
        let inner: Vec<PathBuf> = std::fs::read_dir(&out7).map_err(|e| e.to_string())?
            .filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().map(|x| x == "tar").unwrap_or(false)).collect();
        for t in inner {
            let o = Command::new("7z").arg("x").arg("-y").arg(format!("-o{}", out7.display())).arg(&t).output().map_err(|e| e.to_string())?;
            if !o.status.success() { return Err(format!("{label}: real 7z could not unpack the inner tar")); }
        }
    }
    trees_equal(src, &out7.join(src.file_name().unwrap())).map_err(|e| format!("{label}: real 7z output: {e}"))?;
    let ours = root.join(format!("xo-{label}"));
    archive::extract(arc, &ours, pw, None, true, false, &Progress::default()).map_err(|e| format!("{label}: our extract: {e}"))?;
    trees_equal(src, &ours.join(src.file_name().unwrap())).map_err(|e| format!("{label}: our output: {e}"))
}

fn real_7z_accepts(root: &Path, src: &Path, arc: &Path, label: &str) {
    try_real_7z(root, src, arc, label, "").unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn deflate64_written_by_us_is_readable_by_real_7zip() {
    if !have_7z() { return; }
    let root = tmp("d64");
    let src = sample(&root);
    // edge cases: tiny and empty files, and a run long enough to need length code 285 (> 258)
    std::fs::write(src.join("one.byte"), b"x").unwrap();
    std::fs::write(src.join("zeros.bin"), vec![0u8; 6_000_000]).unwrap();
    let pattern: Vec<u8> = b"0123456789abcdef".iter().cycle().take(1_000_000).cloned().collect();
    std::fs::write(src.join("periodic.bin"), &pattern).unwrap();
    for level in [1u32, 5, 9] {
        let arc = write_with_us(&root, &src, &format!("d64-l{level}.7z"), crate::methods::Method::Deflate64, crate::methods::Filter::None, level);
        real_7z_accepts(&root, &src, &arc, &format!("d64-l{level}"));
    }
    // compression should be in the same league as plain Deflate on the same data
    let d64 = std::fs::metadata(root.join("d64-l5.7z")).unwrap().len();
    let plain = write_with_us(&root, &src, "defl.7z", crate::methods::Method::Deflate, crate::methods::Filter::None, 5);
    let defl = std::fs::metadata(plain).unwrap().len();
    assert!(d64 < defl * 13 / 10, "Deflate64 output {d64} bytes vs Deflate {defl} bytes");
    }

#[test]
fn everything_we_write_is_readable_by_real_7zip() {
    use crate::methods::{Filter, Method};
    if !have_7z() { return; }
    let root = tmp("ours");
    let src = sample(&root);
    let mut failures: Vec<String> = Vec::new();
    let mut check = |label: &str, arc: Result<PathBuf, String>, pw: &str| match arc {
        Ok(a) => { if let Err(e) = try_real_7z(&root, &src, &a, label, pw) { failures.push(e); } }
        Err(e) => failures.push(format!("{label}: could not create: {e}")),
    };
    let make = |fmt: archive::Format, name: &str, method: Method, filter: Filter, level: u32, pw: &str| -> Result<PathBuf, String> {
        let arc = root.join(name);
        let opts = archive::CreateOpts { format: fmt, level, password: pw.into(), method, filter };
        archive::create(&[src.clone()], &arc, &opts, &Progress::default()).map(|_| arc)
    };
    use archive::Format as F;
    // 7z: methods the original 7-Zip implements
    for (m, label) in [(Method::Lzma2, "lzma2"), (Method::Lzma, "lzma"), (Method::Ppmd, "ppmd"), (Method::Bzip2, "bzip2"), (Method::Deflate, "deflate"), (Method::Copy, "copy")] {
        check(&format!("7z-{label}"), make(F::SevenZ, &format!("o-{label}.7z"), m, Filter::None, 5, ""), "");
    }
    check("7z-lzma2-level9", make(F::SevenZ, "o-l9.7z", Method::Lzma2, Filter::None, 9, ""), "");
    // 7z: filters
    for (f, label) in [(Filter::Delta(4), "delta"), (Filter::BcjX86, "bcj-x86"), (Filter::BcjArm, "bcj-arm"), (Filter::BcjArmThumb, "bcj-armt"),
        (Filter::BcjArm64, "bcj-arm64"), (Filter::BcjPpc, "bcj-ppc"), (Filter::BcjIa64, "bcj-ia64"), (Filter::BcjSparc, "bcj-sparc"), (Filter::BcjRiscv, "bcj-riscv")] {
        check(&format!("7z-filter-{label}"), make(F::SevenZ, &format!("o-f-{label}.7z"), Method::Lzma2, f, 5, ""), "");
    }
    check("7z-aes", make(F::SevenZ, "o-aes.7z", Method::Lzma2, Filter::None, 5, "secret"), "secret");
    check("7z-aes-ppmd-bcj", make(F::SevenZ, "o-aes2.7z", Method::Ppmd, Filter::BcjX86, 5, "secret"), "secret");
    // zip
    for (m, label) in [(Method::Deflate, "deflate"), (Method::Bzip2, "bzip2"), (Method::Ppmd, "ppmd"), (Method::Copy, "copy")] {
        check(&format!("zip-{label}"), make(F::Zip, &format!("o-{label}.zip"), m, Filter::None, 5, ""), "");
    }
    check("zip-aes", make(F::Zip, "o-aes.zip", Method::Deflate, Filter::None, 5, "secret"), "secret");
    // tar family
    for (f, label) in [(F::Tar, "tar"), (F::TarGz, "tar.gz"), (F::TarBz2, "tar.bz2"), (F::TarXz, "tar.xz"), (F::TarZst, "tar.zst")] {
        check(label, make(f, &format!("o.{label}"), Method::Copy, Filter::None, 5, ""), "");
    }
    assert!(failures.is_empty(), "{} case(s) rejected by the real 7-Zip:\n{}", failures.len(), failures.join("\n"));
    }

// ---- RAR: real archives (from the unrar crate's test data), compared with real 7-Zip's extraction ----

/// (size, CRC32) per file path, as stored in the archive and shown by `7z l -slt`.
fn listed_crcs(arc: &Path, pw: &str) -> std::collections::HashMap<String, (u64, u32)> {
    let mut c = Command::new("7z");
    c.arg("l").arg("-slt").arg(arc);
    if !pw.is_empty() { c.arg(format!("-p{pw}")); }
    let out = String::from_utf8_lossy(&c.output().unwrap().stdout).into_owned();
    let mut map = std::collections::HashMap::new();
    for block in out.split("\n\n") {
        let get = |k: &str| block.lines().find_map(|l| l.strip_prefix(&format!("{k} = ")));
        if get("Folder") != Some("-") { continue; }
        if let (Some(path), Some(size), Some(crc)) = (get("Path"), get("Size"), get("CRC")) {
            if let (Ok(sz), Ok(cr)) = (size.parse::<u64>(), u32::from_str_radix(crc, 16)) { map.insert(path.replace('\\', "/"), (sz, cr)); }
        }
    }
    map
}

fn crc32_of(path: &Path) -> u32 { let mut h = crc32fast::Hasher::new(); h.update(&std::fs::read(path).unwrap()); h.finalize() }

/// Real RAR archives from the unrar crate's test data. The Linux build of 7-Zip cannot decode compressed
/// RAR data (it lacks the proprietary RAR codec), but it lists each file's size and CRC, so every file we
/// extract must match those. Where 7-Zip can extract, the whole tree must match too.
#[test]
fn rar_archives_extract_like_real_7zip() {
    if !have_7z() { return; }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rar");
    let cases: &[(&str, &str)] = &[
        ("version.rar", ""), ("solid.rar", ""), ("unicode.rar", ""), ("unicode-entry.rar", ""), ("utf8.rar", ""),
        ("comment.rar", ""), ("locked.rar", ""), ("recovery-record.rar", ""),
        ("crypted.rar", "unrar"), ("comment-hpw-password.rar", "password"),
    ];
    let root = tmp("rar");
    let mut failures = Vec::new();
    let mut compared_tree = 0;
    let mut compared_crc = 0;
    for (name, pw) in cases {
        let arc = dir.join(name);
        let p = Progress::default();
        let ours = root.join(format!("our-{name}"));
        let r = archive::list(&arc, pw).map_err(|e| format!("list: {e}"))
            .and_then(|_| archive::test(&arc, pw, &p).map_err(|e| format!("test: {e}")))
            .and_then(|_| archive::extract(&arc, &ours, pw, None, true, false, &p).map_err(|e| format!("extract: {e}")));
        if let Err(e) = r { failures.push(format!("{name}: {e}")); continue; }
        // 1. size and CRC against what the archive itself records, as 7-Zip lists it
        let listed = listed_crcs(&arc, pw);
        if listed.is_empty() {
            // headers are encrypted and 7-Zip's free build cannot read them: use the contents the
            // unrar crate's own tests state for this archive
            if *name == "comment-hpw-password.rar" {
                match std::fs::read(ours.join(".gitignore")) {
                    Ok(b) if b == b"target\nCargo.lock\n" => compared_crc += 1,
                    other => failures.push(format!("{name}: .gitignore is {other:?}")),
                }
            } else { failures.push(format!("{name}: 7z listed no files")); }
            continue;
        }
        for (path, (size, crc)) in &listed {
            let f = ours.join(path);
            if !f.is_file() { failures.push(format!("{name}: {path} was not extracted")); continue; }
            if std::fs::metadata(&f).unwrap().len() != *size { failures.push(format!("{name}: {path} has the wrong size")); }
            else if crc32_of(&f) != *crc { failures.push(format!("{name}: {path} has the wrong CRC")); }
            else { compared_crc += 1; }
        }
        // 2. whole-tree comparison where real 7-Zip can extract it itself
        let ref_out = root.join(format!("ref-{name}"));
        let mut x = Command::new("7z");
        x.arg("x").arg("-y").arg(format!("-o{}", ref_out.display())).arg(&arc);
        if !pw.is_empty() { x.arg(format!("-p{pw}")); }
        if x.output().unwrap().status.success() {
            match trees_equal(&ref_out, &ours) { Ok(()) => compared_tree += 1, Err(e) => failures.push(format!("{name}: {e}")) }
        }
    }
    assert!(failures.is_empty(), "{} RAR problem(s):\n{}", failures.len(), failures.join("\n"));
    assert!(compared_crc >= 8, "only {compared_crc} files were CRC-checked");
    eprintln!("RAR: {compared_crc} files CRC-checked, {compared_tree} archives compared whole against real 7-Zip");
}

#[test]
fn rar_wrong_or_missing_password_is_a_clear_error() {
    let arc = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rar/crypted.rar");
    let root = tmp("rarpw");
    let p = Progress::default();
    let err = archive::extract(&arc, &root.join("o"), "", None, true, false, &p).unwrap_err();
    assert!(archive::is_password_error(&err) || err.to_lowercase().contains("password"), "{err}");
    // encrypted headers: even listing needs the password
    let hdr = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rar/comment-hpw-password.rar");
    let err = archive::list(&hdr, "").unwrap_err();
    assert!(archive::is_password_error(&err) || err.to_lowercase().contains("password"), "{err}");
}

// ---- LZH/LHA: real archives (header levels 0, 1, 2; methods lh0 and lh5) compared with real 7-Zip ----

#[test]
fn lzh_archives_extract_like_real_7zip() {
    if !have_7z() { return; }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/lzh");
    let root = tmp("lzh");
    let mut failures = Vec::new();
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let arc = e.unwrap().path();
        if arc.extension().map(|x| x != "lzh").unwrap_or(true) { continue; }
        let name = arc.file_name().unwrap().to_string_lossy().into_owned();
        let ref_out = root.join(format!("ref-{name}"));
        let o = Command::new("7z").arg("x").arg("-y").arg(format!("-o{}", ref_out.display())).arg(&arc).output().unwrap();
        if !o.status.success() { failures.push(format!("{name}: real 7z could not extract it")); continue; }
        let p = Progress::default();
        let ours = root.join(format!("our-{name}"));
        let r = archive::list(&arc, "").map_err(|e| format!("list: {e}"))
            .and_then(|_| archive::test(&arc, "", &p).map_err(|e| format!("test: {e}")))
            .and_then(|_| archive::extract(&arc, &ours, "", None, true, false, &p).map_err(|e| format!("extract: {e}")))
            .and_then(|_| trees_equal(&ref_out, &ours));
        match r { Ok(()) => n += 1, Err(e) => failures.push(format!("{name}: {e}")) }
    }
    assert!(failures.is_empty(), "{} LZH problem(s):\n{}", failures.len(), failures.join("\n"));
    assert!(n >= 5, "only {n} LZH archives were compared");
}

#[test]
fn bcj2_written_by_us_is_readable_by_real_7zip() {
    use crate::methods::{Filter, Method};
    if !have_7z() { return; }
    let root = tmp("bcj2");
    let src = sample(&root);
    std::fs::write(src.join("one.byte"), b"\xE8").unwrap(); // a lone call opcode with nothing after it
    std::fs::write(src.join("opcodes.bin"), [0xE8u8, 1, 0, 0, 0, 0xE9, 2, 0, 0, 0, 0x0F, 0x84, 3, 0, 0, 0, 0xE8, 0xFF]).unwrap();
    let mut failures = Vec::new();
    let mut sizes = Vec::new();
    for (m, label) in [(Method::Lzma2, "lzma2"), (Method::Lzma, "lzma"), (Method::Copy, "copy")] {
        let arc = write_with_us(&root, &src, &format!("bcj2-{label}.7z"), m, Filter::Bcj2, 5);
        sizes.push((label, std::fs::metadata(&arc).unwrap().len()));
        if let Err(e) = try_real_7z(&root, &src, &arc, &format!("bcj2-{label}"), "") { failures.push(e); }
    }
    assert!(failures.is_empty(), "{} BCJ2 case(s) failed:\n{}", failures.len(), failures.join("\n"));
    // the converter must not make compression worse than the plain coder on a real executable
    let plain = std::fs::metadata(write_with_us(&root, &src, "plain.7z", Method::Lzma2, Filter::None, 5)).unwrap().len();
    let bcj2 = sizes.iter().find(|s| s.0 == "lzma2").unwrap().1;
    eprintln!("BCJ2+LZMA2: {bcj2} bytes, LZMA2 alone: {plain} bytes");
    assert!(bcj2 < plain + plain / 20, "BCJ2 output {bcj2} vs plain {plain}");
    // encrypting BCJ2 is refused with a clear message
    let opts = archive::CreateOpts { format: archive::Format::SevenZ, level: 5, password: "x".into(), method: Method::Lzma2, filter: Filter::Bcj2 };
    let err = archive::create(&[src.clone()], &root.join("enc.7z"), &opts, &Progress::default()).unwrap_err();
    assert!(err.contains("BCJ2"), "{err}");
}
