//! Damaged archives of every format must produce an error, never a crash or a hang;
//! and listings must agree with the real 7-Zip.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CLI: &str = env!("CARGO_BIN_EXE_linrar-cli");

struct TmpDir(PathBuf);
impl Drop for TmpDir {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn tmp(tag: &str) -> TmpDir {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let d = std::env::temp_dir().join(format!("robust-{tag}-{n}"));
    fs::create_dir_all(d.join("src/sub")).unwrap();
    let text: String = (0..1500).map(|i| format!("line {i}\n")).collect();
    fs::write(d.join("src/a.txt"), text).unwrap();
    fs::write(d.join("src/sub/b.bin"), (0..20_000u32).map(|i| (i.wrapping_mul(2654435761) >> 11) as u8).collect::<Vec<_>>()).unwrap();
    TmpDir(d)
}

/// Run a tool that builds a sample; false when it is not installed or fails.
fn tool(dir: &Path, program: &str, args: &[&str]) -> bool {
    Command::new(program).args(args).current_dir(dir).stdout(Stdio::null()).stderr(Stdio::null())
        .status().is_ok_and(|s| s.success())
}

/// One sample per format we can get hold of.
fn samples(t: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let out = t.join("samples");
    fs::create_dir_all(&out).unwrap();
    for name in ["a.7z", "a.zip", "a.tar", "a.tar.gz", "a.tar.bz2", "a.tar.xz", "a.tar.zst"] {
        let p = out.join(name);
        if tool(t, CLI, &["a", p.to_str().unwrap(), "src"]) { v.push(p); }
    }
    for name in ["a.gz", "a.bz2", "a.xz", "a.zst", "a.lzma"] {
        let p = out.join(name);
        if tool(t, CLI, &["a", p.to_str().unwrap(), "src/a.txt"]) { v.push(p); }
    }
    let enc = out.join("enc.7z");
    if tool(t, CLI, &["a", "-psecret", "-mhe=on", enc.to_str().unwrap(), "src"]) { v.push(enc); }

    let o = |n: &str| out.join(n).to_str().unwrap().to_string();
    let built: [(&str, &str, Vec<String>); 8] = [
        ("x.iso", "genisoimage", vec!["-quiet".into(), "-J".into(), "-r".into(), "-o".into(), o("x.iso"), "src".into()]),
        ("x.udf", "genisoimage", vec!["-quiet".into(), "-udf".into(), "-o".into(), o("x.udf"), "src".into()]),
        ("x.squashfs", "mksquashfs", vec!["src".into(), o("x.squashfs"), "-quiet".into()]),
        ("x.ext4", "mke2fs", vec!["-q".into(), "-t".into(), "ext4".into(), "-d".into(), "src".into(), o("x.ext4"), "600k".into()]),
        ("x.cramfs", "mkfs.cramfs", vec!["src".into(), o("x.cramfs")]),
        ("x.qcow2", "qemu-img", vec!["create".into(), "-q".into(), "-f".into(), "qcow2".into(), o("x.qcow2"), "1M".into()]),
        ("x.vhdx", "qemu-img", vec!["create".into(), "-q".into(), "-f".into(), "vhdx".into(), o("x.vhdx"), "1M".into()]),
        ("x.vmdk", "qemu-img", vec!["create".into(), "-q".into(), "-f".into(), "vmdk".into(), o("x.vmdk"), "1M".into()]),
    ];
    for (name, program, args) in built {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        if tool(t, program, &args) { v.push(out.join(name)); }
    }
    // the committed real-world files
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    for dir in [data.clone(), data.join("rar"), data.join("lzh"), data.join("wim")] {
        let Ok(rd) = fs::read_dir(dir) else { continue };
        for f in rd.flatten().map(|f| f.path()) {
            let ext = f.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
            if f.is_file() && ["rar", "lzh", "arj", "rpm", "wim"].contains(&ext.as_str()) { v.push(f); }
        }
    }
    v.sort();
    v
}

/// Damaged copies of `data`: cut short, or with a few bytes overwritten.
fn mutations(data: &[u8], seed: u64) -> Vec<Vec<u8>> {
    let mut s = seed | 1;
    let mut rnd = move |n: usize| { s ^= s << 13; s ^= s >> 7; s ^= s << 17; (s % n.max(1) as u64) as usize };
    let mut out = Vec::new();
    for keep in [data.len() / 2, data.len().saturating_sub(7), 40.min(data.len())] {
        out.push(data[..keep].to_vec());
    }
    for round in 0..24 {
        let mut d = data.to_vec();
        // most headers live at the start or the end
        let window = data.len().min(2048);
        for _ in 0..1 + rnd(4) {
            let at = match round % 3 { 0 => rnd(window), 1 => data.len() - 1 - rnd(window), _ => rnd(data.len()) };
            let fill: [u8; 4] = [[0xff; 4], [0; 4], [0xff, 0xff, 0xff, 0x7f], (rnd(usize::MAX) as u32).to_le_bytes()][rnd(4)];
            let len = [1, 2, 4][rnd(3)].min(d.len() - at);
            d[at..at + len].copy_from_slice(&fill[..len]);
        }
        out.push(d);
    }
    out
}

/// Exit code of a run limited in memory and time; Err describes a crash or hang.
fn run_limited(dir: &Path, args: &[&str]) -> Result<i32, String> {
    let mut child = Command::new("sh")
        .args(["-c", "ulimit -v 6000000; ulimit -f 200000; exec \"$0\" \"$@\"", CLI])
        .args(args).current_dir(dir)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped())
        .spawn().map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut stderr = child.stderr.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stderr, &mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let text = reader.join().unwrap_or_default();
            let line = text.lines().find(|l| l.contains("panicked") || l.contains("memory")).unwrap_or("").to_string();
            return match status.code() {
                Some(c @ (0 | 1 | 2)) => Ok(c),
                c => Err(format!("crashed ({c:?} {status}) {line}")),
            };
        }
        if start.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("hung for 20 s".into());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn damaged_archives_never_crash() {
    let t = tmp("damaged");
    let all = samples(&t.0);
    assert!(all.len() > 20, "only {} samples", all.len());
    // the harness must really run the program: most untouched samples pass the test command
    let good = all.iter().filter(|s| run_limited(&t.0, &["t", "-psecret", s.to_str().unwrap()]) == Ok(0)).count();
    eprintln!("{good} of {} undamaged samples test OK", all.len());
    assert!(good * 10 >= all.len() * 8, "only {good} of {} undamaged samples test OK", all.len());
    let failures = std::sync::Mutex::new(Vec::<String>::new());
    std::thread::scope(|scope| {
        for (chunk_no, chunk) in all.chunks(all.len().div_ceil(12)).enumerate() {
            let (t, failures) = (&t, &failures);
            scope.spawn(move || {
                let work = t.0.join(format!("w{chunk_no}"));
                fs::create_dir_all(&work).unwrap();
                for (i, sample) in chunk.iter().enumerate() {
                    let data = fs::read(sample).unwrap();
                    let name = sample.file_name().unwrap().to_str().unwrap();
                    for (m, bad) in mutations(&data, (chunk_no * 1000 + i) as u64 * 7919 + 17).iter().enumerate() {
                        let file = work.join(name);
                        fs::write(&file, bad).unwrap();
                        let out = work.join("out");
                        let dest = format!("-o{}", out.display());
                        for args in [vec!["t", "-psecret", file.to_str().unwrap()], vec!["x", "-psecret", "-y", &dest, file.to_str().unwrap()]] {
                            if let Err(e) = run_limited(&work, &args) {
                                let keep = std::env::var("LINRAR_KEEP").ok();
                                if let Some(k) = &keep { let _ = fs::write(Path::new(k).join(format!("{m}-{name}")), bad); }
                                failures.lock().unwrap().push(format!("{name} mutation {m} {}: {e}", args[0]));
                            }
                        }
                        let _ = fs::remove_dir_all(&out);
                    }
                }
            });
        }
    });
    let f = failures.into_inner().unwrap();
    assert!(f.is_empty(), "{} crash(es):\n{}", f.len(), f.join("\n"));
}

/// (path, size, CRC) of every file, from a `-slt` listing.
/// None when the program cannot open the archive (another password, say).
fn listing(program: &str, dir: &Path, arc: &Path) -> Option<Vec<(String, String, String)>> {
    let o = Command::new(program).args(["l", "-slt", "-psecret"]).arg(arc).current_dir(dir).output().unwrap();
    if !o.status.success() { return None; }
    let text = String::from_utf8_lossy(&o.stdout);
    let Some((_, body)) = text.split_once("\n----------\n") else { return Some(Vec::new()) };
    let mut v: Vec<_> = body.split("\n\n").filter_map(|block| {
        let get = |k: &str| block.lines().find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix(" = "))).unwrap_or("").to_string();
        let folder = get("Folder") == "+" || get("Attributes").starts_with('D');
        // 7-Zip adds the WIM's XML description as a pseudo file
        let pseudo = get("Path").starts_with('[') && get("Path").ends_with("].xml");
        (!get("Path").is_empty() && !folder && !pseudo && !get("Size").is_empty()).then(|| (get("Path"), get("Size"), get("CRC")))
    }).collect();
    v.sort();
    Some(v)
}

#[test]
fn listings_agree_with_real_7zip() {
    if Command::new("7z").output().is_err() { return; }
    let t = tmp("listing");
    let mut compared = 0;
    let mut differences = Vec::new();
    for arc in samples(&t.0) {
        let name = arc.file_name().unwrap().to_str().unwrap().to_lowercase();
        // formats where both programs present the same entries
        if ![".7z", ".zip", ".tar", ".rar", ".lzh", ".arj", ".wim", ".iso", ".squashfs", ".cramfs"].iter().any(|x| name.ends_with(x)) { continue; }
        let Some(theirs) = listing("7z", &t.0, &arc) else { continue };
        let Some(ours) = listing(CLI, &t.0, &arc) else {
            differences.push(format!("{name}: 7z lists it, we cannot"));
            continue;
        };
        compared += 1;
        // CRC is compared only where we report one
        let strip = |v: &[(String, String, String)], crc: bool| v.iter().map(|x| (x.0.replace('\\', "/"), x.1.clone(), if crc { x.2.clone() } else { String::new() })).collect::<Vec<_>>();
        let crc = ours.iter().all(|x| !x.2.is_empty());
        if strip(&theirs, crc) != strip(&ours, crc) {
            differences.push(format!("{name}:\n  7z  {:?}\n  us  {:?}", &theirs[..theirs.len().min(4)], &ours[..ours.len().min(4)]));
        }
    }
    assert!(compared > 20, "only {compared} compared");
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}
