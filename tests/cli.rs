//! `linrar-cli` driven end to end, cross-checked with the real `7z` when it is installed.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct TmpDir(PathBuf);
impl Drop for TmpDir {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

/// A fresh folder holding `src/d/{a.txt,sub/b.bin}` and `src/e/c.txt`.
fn setup(tag: &str) -> (TmpDir, PathBuf) {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("cli-{tag}-{n}"));
    let src = root.join("src");
    fs::create_dir_all(src.join("d/sub")).unwrap();
    fs::create_dir_all(src.join("e")).unwrap();
    let text: String = (0..5000).map(|i| format!("line {i}\n")).collect();
    fs::write(src.join("d/a.txt"), text).unwrap();
    fs::write(src.join("d/sub/b.bin"), (0..60_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect::<Vec<_>>()).unwrap();
    fs::write(src.join("e/c.txt"), "three\n").unwrap();
    (TmpDir(root), src)
}

fn run(program: &str, dir: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(program).args(args).current_dir(dir)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().unwrap();
    // the program may exit without reading
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

fn cli(dir: &Path, args: &[&str]) -> Output { run(env!("CARGO_BIN_EXE_linrar-cli"), dir, args, "") }

#[track_caller]
fn ok(dir: &Path, args: &[&str]) -> String {
    let o = cli(dir, args);
    assert!(o.status.success(), "{args:?}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn code(dir: &Path, args: &[&str]) -> i32 { cli(dir, args).status.code().unwrap() }

fn have_7z() -> bool { Command::new("7z").output().is_ok() }

/// Every file under `dir` with its contents.
fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, d: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let Ok(rd) = fs::read_dir(d) else { return };
        for k in rd.flatten() {
            let p = k.path();
            if p.is_dir() { walk(base, &p, out); }
            else { out.push((p.strip_prefix(base).unwrap().display().to_string(), fs::read(&p).unwrap())); }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn names(files: &[(String, Vec<u8>)]) -> Vec<&str> { files.iter().map(|f| f.0.as_str()).collect() }

#[test]
fn create_update_delete_rename_every_type() {
    let cases: [(&str, &[&str]); 5] = [("x.7z", &[]), ("x.zip", &[]), ("x.tar", &[]), ("x.tar.gz", &[]), ("enc.7z", &["-psecret", "-mhe=on"])];
    for (arc, extra) in cases {
        let (tmp, src) = setup("update");
        let arc = tmp.0.join(arc).display().to_string();
        let with = |args: &[&str]| { let mut v = args.to_vec(); v.extend_from_slice(extra); ok(&src, &v) };
        with(&["a", &arc, "d", "e"]);
        with(&["t", &arc]);
        with(&["d", &arc, "d/a.txt"]);
        with(&["rn", &arc, "d/sub", "d/moved", "e/c.txt", "e/c2.txt"]);
        fs::write(src.join("new.txt"), "added\n").unwrap();
        with(&["a", &arc, "new.txt"]);
        fs::write(src.join("new.txt"), "newer contents\n").unwrap();
        fs::File::options().write(true).open(src.join("new.txt")).unwrap()
            .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(3600)).unwrap();
        with(&["u", &arc, "new.txt"]);
        let out = tmp.0.join("out");
        with(&["x", &arc, &format!("-o{}", out.display())]);
        let got = tree(&out);
        assert_eq!(names(&got), ["d/moved/b.bin", "e/c2.txt", "new.txt"], "{arc}");
        assert_eq!(got[0].1, fs::read(src.join("d/sub/b.bin")).unwrap(), "{arc}");
        assert_eq!(got[2].1, b"newer contents\n", "{arc}");
        if have_7z() && !arc.ends_with(".gz") {
            let mut args = vec!["t", arc.as_str()];
            args.extend(extra.iter().take(1));
            assert!(run("7z", &src, &args, "").status.success(), "real 7z rejects {arc}");
        }
    }
}

#[test]
fn archives_made_by_real_7zip_can_be_changed() {
    if !have_7z() { return; }
    for switches in [&[][..], &["-ms=off"], &["-mf=BCJ2"]] {
        let (tmp, src) = setup("theirs");
        let arc = tmp.0.join("x.7z").display().to_string();
        let mut args = vec!["a", arc.as_str(), "d", "e"];
        args.extend_from_slice(switches);
        assert!(run("7z", &src, &args, "").status.success());
        ok(&src, &["d", &arc, "d/a.txt"]);
        ok(&src, &["rn", &arc, "e/c.txt", "e/c2.txt"]);
        let out = tmp.0.join("out");
        assert!(run("7z", &src, &["x", &format!("-o{}", out.display()), &arc], "").status.success(), "{switches:?}");
        assert_eq!(names(&tree(&out)), ["d/sub/b.bin", "e/c2.txt"], "{switches:?}");
    }
}

#[test]
fn selection_and_overwrite_modes() {
    let (tmp, src) = setup("select");
    let arc = tmp.0.join("x.7z").display().to_string();
    ok(&src, &["a", &arc, "d", "e"]);
    let cases: [(&[&str], &[&str]); 5] = [
        (&["d/sub"], &["d/sub/b.bin"]),
        (&["*.txt", "-r"], &["d/a.txt", "e/c.txt"]),
        (&["-x!d"], &["e/c.txt"]),
        (&["-xr!*.txt"], &["d/sub/b.bin"]),
        (&["-i!e"], &["e/c.txt"]),
    ];
    for (i, (args, want)) in cases.iter().enumerate() {
        let out = tmp.0.join(format!("o{i}"));
        let dest = format!("-o{}", out.display());
        let mut v = vec!["x", arc.as_str(), dest.as_str()];
        v.extend_from_slice(args);
        ok(&src, &v);
        assert_eq!(names(&tree(&out)), *want, "{args:?}");
    }
    for (mode, want) in [("-aoa", vec!["d/a.txt"]), ("-aos", vec!["d/a.txt"]), ("-aou", vec!["d/a.txt", "d/a_1.txt"]), ("-aot", vec!["d/a.txt", "d/a_1.txt"])] {
        let out = tmp.0.join(format!("m{mode}"));
        fs::create_dir_all(out.join("d")).unwrap();
        fs::write(out.join("d/a.txt"), "old\n").unwrap();
        ok(&src, &["x", &arc, "d/a.txt", &format!("-o{}", out.display()), mode]);
        assert_eq!(names(&tree(&out)), want, "{mode}");
        assert_eq!(fs::read(out.join("d/a.txt")).unwrap() == b"old\n", matches!(mode, "-aos" | "-aou"), "{mode}");
    }
    // without -y or -ao the user is asked
    let out = tmp.0.join("ask");
    fs::create_dir_all(out.join("d")).unwrap();
    fs::write(out.join("d/a.txt"), "old\n").unwrap();
    run(env!("CARGO_BIN_EXE_linrar-cli"), &src, &["x", &arc, "d/a.txt", &format!("-o{}", out.display())], "n\n");
    assert_eq!(fs::read(out.join("d/a.txt")).unwrap(), b"old\n");
    // flat extraction, stdout
    let flat = tmp.0.join("flat");
    ok(&src, &["e", &arc, &format!("-o{}", flat.display())]);
    assert_eq!(names(&tree(&flat)), ["a.txt", "b.bin", "c.txt"]);
    assert_eq!(cli(&src, &["x", "-so", &arc, "e/c.txt"]).stdout, b"three\n");
}

#[test]
fn volumes_passwords_and_exit_codes() {
    let (tmp, src) = setup("codes");
    let arc = tmp.0.join("v.7z").display().to_string();
    ok(&src, &["a", "-v20k", &arc, "d"]);
    let first = format!("{arc}.001");
    ok(&src, &["t", &first]);
    if have_7z() { assert!(run("7z", &src, &["t", &first], "").status.success()); }

    let enc = tmp.0.join("p.7z").display().to_string();
    ok(&src, &["a", "-psecret", &enc, "d"]);
    let out = tmp.0.join("out");
    let dest = format!("-o{}", out.display());
    assert_eq!(code(&src, &["x", "-pwrong", &enc, &dest]), 2);
    assert!(tree(&out).is_empty());
    assert!(run(env!("CARGO_BIN_EXE_linrar-cli"), &src, &["t", &enc], "secret\n").status.success());

    assert_eq!(code(&src, &["l", "nothing.7z"]), 2);
    assert_eq!(code(&src, &["q"]), 7);
    assert_eq!(code(&src, &["a", "-qq", &enc]), 7);
    assert_eq!(code(&src, &["a", &tmp.0.join("w.7z").display().to_string(), "nosuch"]), 1);
}

#[test]
fn tar_links_cannot_leave_the_destination() {
    let (tmp, src) = setup("evil");
    let outside = tmp.0.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let arc = tmp.0.join("evil.tar");
    let mut b = tar::Builder::new(fs::File::create(&arc).unwrap());
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Symlink);
    h.set_size(0);
    b.append_link(&mut h, "link", &outside).unwrap();
    let mut h = tar::Header::new_gnu();
    h.set_size(4);
    h.set_mode(0o644);
    b.append_data(&mut h, "link/x", &b"pwn\n"[..]).unwrap();
    b.finish().unwrap();
    drop(b);
    cli(&src, &["x", "-y", &arc.display().to_string(), &format!("-o{}", tmp.0.join("out").display())]);
    assert!(!outside.join("x").exists());
}

#[test]
fn hashes_match_real_7zip() {
    if !have_7z() { return; }
    let (_tmp, src) = setup("hash");
    let sums = |o: Output| String::from_utf8_lossy(&o.stdout).lines().filter(|l| l.contains(" for data")).map(str::to_string).collect::<Vec<_>>();
    for algo in ["-scrcCRC32", "-scrcCRC64", "-scrcSHA1", "-scrcSHA256"] {
        let theirs = sums(run("7z", &src, &["h", algo, "d", "e"], ""));
        let ours = sums(cli(&src, &["h", algo, "d", "e"]));
        assert_eq!(theirs.len(), 2, "{algo}");
        assert_eq!(ours, theirs, "{algo}");
    }
}
