//! `linrar-cli`: a command line front end that follows the `7z` console tool.
use crate::archive::{self, CreateOpts, Entry, Format, Progress};
use crate::methods::{Filter, Method};
use crate::place::{self, Answer, Overwrite, TempDir};
use crate::update::{self, Changes};
use crate::util::{fmt_time, to_local};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

const OK: i32 = 0;
const WARNING: i32 = 1;
const FATAL: i32 = 2;
const USAGE_ERROR: i32 = 7;
const STOPPED: i32 = 255;
const BREAK: &str = "Break signaled";

const USAGE: &str = "\
Usage: linrar-cli <command> [<switches>...] <archive_name> [<file_names>...] [@listfile]

<Commands>
  a : Add files to archive
  b : Benchmark
  d : Delete files from archive
  e : Extract files from archive (without using directory names)
  h : Calculate hash values for files
  i : Show information about supported formats
  l : List contents of archive
  rn : Rename files in archive
  t : Test integrity of archive
  u : Update files to archive
  x : eXtract files with full paths

<Switches>
  -- : Stop switches and @listfile parsing
  -ao{a|s|t|u} : set Overwrite mode
  -bso0 : no normal output
  -i[r[-|0]]{@listfile|!wildcard} : Include filenames
  -m{Parameters} : -mx[0-9], -m0={method}, -mf={filter|off}, -mhe={on|off}
  -o{Directory} : set Output directory
  -p{Password} : set Password
  -r[-|0] : Recurse subdirectories for name search
  -scrc{CRC32|CRC64|SHA1|SHA256|SHA512|MD5|*} : hash function for h
  -sdel : delete files after compression
  -si{name} : read data from stdin
  -slt : show technical information for l command
  -so : write data to stdout
  -stl : set archive timestamp from the most recently modified file
  -t{Type} : 7z, zip, tar, gzip, bzip2, xz, zstd, lzma, tar.gz, tar.xz, ...
  -v{Size}[b|k|m|g] : Create volumes
  -x[r[-|0]]{@listfile|!wildcard} : eXclude filenames
  -y : assume Yes on all queries
";

struct Fail {
    code: i32,
    msg: String,
}
type Res<T> = Result<T, Fail>;
fn fatal(msg: impl ToString) -> Fail { Fail { code: FATAL, msg: msg.to_string() } }
fn usage(msg: impl ToString) -> Fail { Fail { code: USAGE_ERROR, msg: msg.to_string() } }

// ---------------------------------------------------------------- switches

/// A wildcard filter from `-i`, `-x` or a file name argument.
#[derive(Clone, Debug)]
struct Pattern {
    text: String,
    recurse: bool,
}

struct Opts {
    command: String,
    names: Vec<String>,
    include: Vec<Pattern>,
    exclude: Vec<Pattern>,
    recurse: Option<char>,
    out_dir: Option<PathBuf>,
    overwrite: Overwrite,
    yes: bool,
    password: Option<String>,
    type_name: Option<String>,
    level: u32,
    method: Option<Method>,
    filter: Filter,
    encrypt_names: bool,
    slt: bool,
    stdout: bool,
    stdin_name: Option<String>,
    delete_after: bool,
    set_time: bool,
    volume: Option<u64>,
    hashes: Vec<String>,
    quiet: bool,
}

fn method_by_name(s: &str) -> Res<Method> {
    Ok(match s.split(':').next().unwrap_or("").to_lowercase().as_str() {
        "lzma2" => Method::Lzma2,
        "lzma" => Method::Lzma,
        "ppmd" => Method::Ppmd,
        "bzip2" => Method::Bzip2,
        "deflate" => Method::Deflate,
        "deflate64" => Method::Deflate64,
        "zstd" => Method::Zstd,
        "brotli" => Method::Brotli,
        "lz4" => Method::Lz4,
        "copy" => Method::Copy,
        _ => return Err(usage(format!("Unsupported method: {s}"))),
    })
}

fn filter_by_name(s: &str) -> Res<Filter> {
    let l = s.to_lowercase();
    if let Some(d) = l.strip_prefix("delta") {
        let n = d.trim_start_matches(':');
        return Ok(Filter::Delta(if n.is_empty() { 1 } else { n.parse().map_err(|_| usage(format!("Bad filter: {s}")))? }));
    }
    Ok(match l.as_str() {
        "off" | "-" => Filter::None,
        "on" | "bcj" => Filter::BcjX86,
        "bcj2" => Filter::Bcj2,
        "arm" => Filter::BcjArm,
        "armt" => Filter::BcjArmThumb,
        "arm64" => Filter::BcjArm64,
        "ppc" => Filter::BcjPpc,
        "ia64" => Filter::BcjIa64,
        "sparc" => Filter::BcjSparc,
        "riscv" => Filter::BcjRiscv,
        _ => return Err(usage(format!("Unsupported filter: {s}"))),
    })
}

fn parse_size(s: &str) -> Res<u64> {
    let l = s.to_lowercase();
    let (num, mul) = match l.chars().last() {
        Some('b') => (&l[..l.len() - 1], 1),
        Some('k') => (&l[..l.len() - 1], 1 << 10),
        Some('m') => (&l[..l.len() - 1], 1 << 20),
        Some('g') => (&l[..l.len() - 1], 1 << 30),
        _ => (&l[..], 1),
    };
    num.parse::<u64>().ok().and_then(|n| n.checked_mul(mul)).filter(|n| *n > 0).ok_or_else(|| usage(format!("Bad volume size: {s}")))
}

fn read_list(file: &str) -> Res<Vec<String>> {
    let text = fs::read_to_string(file).map_err(|x| fatal(format!("{file}: {x}")))?;
    Ok(text.trim_start_matches('\u{feff}').lines().map(|l| l.trim().trim_matches('"').to_string()).filter(|l| !l.is_empty()).collect())
}

/// `-i` / `-x` take `[r[-|0]]` then `!wildcard` or `@listfile`.
fn parse_filter(rest: &str, switch: &str) -> Res<Vec<Pattern>> {
    let mut r = rest;
    let mut recurse = false;
    if let Some(t) = r.strip_prefix('r') {
        recurse = !t.starts_with('-');
        r = t.trim_start_matches(['-', '0']);
    }
    let pat = |text: String| Pattern { text, recurse };
    if let Some(w) = r.strip_prefix('!') {
        Ok(vec![pat(w.to_string())])
    } else if let Some(f) = r.strip_prefix('@') {
        Ok(read_list(f)?.into_iter().map(pat).collect())
    } else {
        Err(usage(format!("Incorrect switch: {switch}")))
    }
}

fn parse(args: &[String]) -> Res<Opts> {
    let mut o = Opts {
        command: String::new(), names: Vec::new(), include: Vec::new(), exclude: Vec::new(), recurse: None,
        out_dir: None, overwrite: Overwrite::Ask, yes: false, password: None, type_name: None, level: 5,
        method: None, filter: Filter::None, encrypt_names: false, slt: false, stdout: false, stdin_name: None,
        delete_after: false, set_time: false, volume: None, hashes: Vec::new(), quiet: false,
    };
    let mut switches_done = false;
    for a in args {
        if !switches_done && a == "--" { switches_done = true; continue; }
        if !switches_done && a.len() > 1 && a.starts_with('-') {
            let s = &a[1..];
            let after = |p: &str| s.strip_prefix(p);
            // longest switch names first, so "-slt" is not read as "-s"
            if s == "slt" { o.slt = true; }
            else if s == "so" { o.stdout = true; }
            else if s == "sdel" { o.delete_after = true; }
            else if s == "stl" { o.set_time = true; }
            else if s == "y" { o.yes = true; }
            else if s == "bd" || s == "bt" || after("bb").is_some() { /* we print no progress line */ }
            else if let Some(v) = after("bso") { o.quiet = v == "0"; }
            else if after("bse").is_some() || after("bsp").is_some() {}
            else if s == "ssw" || s == "sse" || s == "ssc-" || s == "ssp" {}
            else if let Some(v) = after("scc").or_else(|| after("scs")) {
                if !v.eq_ignore_ascii_case("utf-8") { return Err(usage(format!("Only UTF-8 is supported: {a}"))); }
            }
            else if let Some(v) = after("scrc") { o.hashes.push(v.to_uppercase()); }
            else if let Some(v) = after("si") { o.stdin_name = Some(v.to_string()); }
            else if let Some(v) = after("ao") {
                o.overwrite = match v {
                    "a" => Overwrite::All,
                    "s" => Overwrite::Skip,
                    "u" => Overwrite::RenameNew,
                    "t" => Overwrite::RenameOld,
                    _ => return Err(usage(format!("Incorrect switch: {a}"))),
                };
            }
            else if let Some(v) = after("o") { o.out_dir = Some(PathBuf::from(v)); }
            else if let Some(v) = after("p") { o.password = Some(v.to_string()); }
            else if let Some(v) = after("t") { o.type_name = Some(v.to_lowercase()); }
            else if let Some(v) = after("v") { o.volume = Some(parse_size(v)?); }
            else if let Some(v) = after("i") { o.include.extend(parse_filter(v, a)?); }
            else if let Some(v) = after("x") { o.exclude.extend(parse_filter(v, a)?); }
            else if let Some(v) = after("r") {
                o.recurse = match v { "" => Some('r'), "-" => None, "0" => Some('0'), _ => return Err(usage(format!("Incorrect switch: {a}"))) };
            }
            else if let Some(v) = after("m") { parse_method(&mut o, v)?; }
            else { return Err(usage(format!("Unsupported switch: {a}"))); }
        } else if o.command.is_empty() {
            o.command = a.to_lowercase();
        } else if !switches_done && a.len() > 1 && a.starts_with('@') {
            o.names.extend(read_list(&a[1..])?);
        } else {
            o.names.push(a.clone());
        }
    }
    Ok(o)
}

fn parse_method(o: &mut Opts, v: &str) -> Res<()> {
    let (k, val) = match v.split_once('=') {
        Some((k, val)) => (k.to_lowercase(), val.to_string()),
        None if v.to_lowercase().starts_with("mt") => ("mt".into(), v[2..].to_string()),
        None if v.to_lowercase().starts_with('x') => ("x".into(), v[1..].to_string()),
        None => (v.to_lowercase(), String::new()),
    };
    match k.as_str() {
        "x" => o.level = if val.is_empty() { 9 } else { val.parse().ok().filter(|l| *l <= 9).ok_or_else(|| usage(format!("Bad level: -m{v}")))? },
        "0" | "m" => o.method = Some(method_by_name(&val)?),
        "f" => o.filter = filter_by_name(&val)?,
        "he" => o.encrypt_names = matches!(val.as_str(), "" | "on" | "+"),
        // thread count and solid mode have no effect on this engine's non-solid writer
        "mt" => {}
        "s" if matches!(val.as_str(), "off" | "-") => {}
        // AES-256 is the only cipher offered for zip
        "em" if val.eq_ignore_ascii_case("aes256") => {}
        _ => return Err(usage(format!("Unsupported parameter: -m{v}"))),
    }
    Ok(())
}

// ---------------------------------------------------------------- wildcards

fn wild(pat: &[char], s: &[char]) -> bool {
    match pat.split_first() {
        None => s.is_empty(),
        Some(('*', rest)) => (0..=s.len()).any(|i| wild(rest, &s[i..])),
        Some(('?', rest)) => !s.is_empty() && wild(rest, &s[1..]),
        Some((c, rest)) => s.first() == Some(c) && wild(rest, &s[1..]),
    }
}

fn parts(s: &str) -> Vec<&str> { s.split('/').filter(|p| !p.is_empty() && *p != ".").collect() }

/// Does `pattern` name `entry` or one of its parent folders?
fn matches(pat: &Pattern, entry: &str, recurse: Option<char>) -> bool {
    let p = parts(&pat.text);
    let n = parts(entry);
    if p.is_empty() || p.len() > n.len() { return false; }
    let deep = pat.recurse || match recurse {
        Some('0') => pat.text.contains(['*', '?']),
        Some(_) => true,
        None => false,
    };
    let last = if deep { n.len() - p.len() } else { 0 };
    (0..=last).any(|at| p.iter().zip(&n[at..]).all(|(a, b)| {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        wild(&a, &b)
    }))
}

impl Opts {
    fn patterns(&self, names: &[String]) -> Vec<Pattern> {
        names.iter().map(|n| Pattern { text: n.clone(), recurse: false }).chain(self.include.iter().cloned()).collect()
    }
    /// Is this archive entry picked by the file name arguments and the `-i` / `-x` switches?
    fn picks(&self, wanted: &[Pattern], entry: &str) -> bool {
        (wanted.is_empty() || wanted.iter().any(|p| matches(p, entry, self.recurse)))
            && !self.excluded(entry)
    }
    fn excluded(&self, entry: &str) -> bool { self.exclude.iter().any(|p| matches(p, entry, self.recurse)) }
}

// ---------------------------------------------------------------- collecting files from disk

type Items = Vec<(PathBuf, String, bool)>;

struct Scan {
    items: Items,
    seen: HashSet<String>,
    warnings: Vec<String>,
}

impl Scan {
    fn add(&mut self, path: &Path, name: String) {
        if !self.seen.insert(name.clone()) { return; }
        match fs::metadata(path) {
            Ok(md) if md.is_dir() => {
                self.items.push((path.to_path_buf(), format!("{name}/"), true));
                match fs::read_dir(path) {
                    Ok(rd) => {
                        // filesystem order, like 7-Zip (it shows in the "data and names" hash)
                        for k in rd.flatten().map(|k| k.file_name()) {
                            self.add(&path.join(&k), format!("{name}/{}", k.to_string_lossy()));
                        }
                    }
                    Err(x) => self.warnings.push(format!("{}: {x}", path.display())),
                }
            }
            Ok(md) if md.is_file() => self.items.push((path.to_path_buf(), name, false)),
            Ok(_) => {}
            Err(x) => self.warnings.push(format!("{}: {x}", path.display())),
        }
    }

    /// Add what matches `rel` under `dir`; with `deep`, also search the subfolders.
    fn matching(&mut self, dir: &Path, prefix: &str, rel: &[&str], deep: bool) {
        let Ok(rd) = fs::read_dir(if dir.as_os_str().is_empty() { Path::new(".") } else { dir }) else { return };
        let pat: Vec<char> = rel[0].chars().collect();
        for k in rd.flatten().map(|k| k.file_name()) {
            let s = k.to_string_lossy().into_owned();
            let path = dir.join(&k);
            let name = if prefix.is_empty() { s.clone() } else { format!("{prefix}/{s}") };
            let hit = wild(&pat, &s.chars().collect::<Vec<_>>());
            if hit && rel.len() == 1 { self.add(&path, name.clone()); }
            else if hit && path.is_dir() { self.matching(&path, &name, &rel[1..], false); }
            if deep && path.is_dir() && !(hit && rel.len() == 1) { self.matching(&path, &name, rel, true); }
        }
    }

    /// One file name argument, stored the way 7-Zip stores it.
    fn argument(&mut self, arg: &str, recurse: Option<char>) {
        let arg = if arg.len() > 1 { arg.trim_end_matches('/') } else { arg };
        let comps = parts(arg);
        let first_wild = comps.iter().position(|c| c.contains(['*', '?']));
        // absolute paths and paths with ".." are stored from the last fixed folder down
        let outside = arg.starts_with('/') || comps.contains(&"..");
        let root = if arg.starts_with('/') { "/" } else { "" };
        match first_wild {
            None => {
                let path = Path::new(arg);
                if !path.exists() {
                    let found = self.items.len();
                    if recurse == Some('r') && !outside && comps.len() == 1 {
                        self.matching(Path::new(""), "", &comps, true);
                    }
                    if self.items.len() == found { self.warnings.push(format!("{arg}: No such file or directory")); }
                    return;
                }
                if comps.is_empty() || comps.last() == Some(&"..") {
                    // "." or "..": store what is inside
                    self.matching(path, "", &["*"], false);
                } else if outside {
                    self.add(path, comps[comps.len() - 1].to_string());
                } else {
                    self.add(path, comps.join("/"));
                }
            }
            Some(i) => {
                let dir = PathBuf::from(format!("{root}{}", comps[..i].join("/")));
                let prefix = if outside { String::new() } else { comps[..i].join("/") };
                self.matching(&dir, &prefix, &comps[i..], recurse.is_some());
            }
        }
    }
}

fn scan(o: &Opts, args: &[String]) -> Scan {
    let mut s = Scan { items: Vec::new(), seen: HashSet::new(), warnings: Vec::new() };
    if args.is_empty() && o.include.is_empty() { s.argument(".", o.recurse); }
    for a in args { s.argument(a, o.recurse); }
    for p in &o.include { s.argument(&p.text, if p.recurse { Some('r') } else { o.recurse }); }
    s.items.retain(|i| !o.excluded(&i.1));
    s
}

// ---------------------------------------------------------------- console

struct Console {
    quiet: bool,
    /// with -so the data goes to stdout, so messages go to stderr
    to_stderr: bool,
}

impl Console {
    fn line(&self, s: impl std::fmt::Display) {
        if self.quiet { return; }
        // a closed pipe (`| head`) is not an error
        let _ = if self.to_stderr { writeln!(io::stderr(), "{s}") } else { writeln!(io::stdout(), "{s}") };
    }
}

fn read_line() -> Res<String> {
    let mut s = String::new();
    if io::stdin().lock().read_line(&mut s).map_err(fatal)? == 0 {
        return Err(Fail { code: STOPPED, msg: "Break signaled".into() });
    }
    Ok(s.trim().to_string())
}

fn ask_password() -> Res<String> {
    let tty = io::stdin().is_terminal();
    let mut err = io::stderr();
    let _ = write!(err, "\nEnter password (will not be echoed):");
    let _ = err.flush();
    let echo = |on: bool| {
        if tty { let _ = std::process::Command::new("stty").arg(if on { "echo" } else { "-echo" }).status(); }
    };
    echo(false);
    let r = read_line();
    echo(true);
    let _ = writeln!(err);
    r
}

// ---------------------------------------------------------------- opening archives

struct Opened {
    path: PathBuf,
    format: Format,
    entries: Vec<Entry>,
    password: String,
    size: u64,
    /// keeps the joined copy of a split archive alive
    _joined: Option<TempDir>,
}

/// Open and list an archive, asking for the password when one is needed.
fn open(o: &Opts, path: &Path, need_data: bool) -> Res<Opened> {
    let size = fs::metadata(path).map_err(|x| fatal(format!("{}: {x}", path.display())))?.len();
    let (joined, real) = match place::join_volumes(path).map_err(fatal)? {
        Some((t, p)) => (Some(t), p),
        None => (None, path.to_path_buf()),
    };
    let mut password = o.password.clone().unwrap_or_default();
    // `-p` with nothing after it means "ask me"
    let mut may_ask = !o.yes && o.password.as_deref().is_none_or(str::is_empty);
    loop {
        match archive::list(&real, &password) {
            Ok((format, entries)) => {
                if need_data && password.is_empty() && may_ask && entries.iter().any(|x| x.encrypted) {
                    password = ask_password()?;
                }
                return Ok(Opened { path: real, format, entries, password, size, _joined: joined });
            }
            Err(x) if may_ask && archive::is_password_error(&x) => {
                password = ask_password()?;
                may_ask = false;
            }
            Err(x) => return Err(fatal(format!("{}: {x}", path.display()))),
        }
    }
}

/// The archive argument of l / t / x / e may be a wildcard.
fn archives(name: &str) -> Res<Vec<PathBuf>> {
    if !name.contains(['*', '?']) || Path::new(name).exists() { return Ok(vec![PathBuf::from(name)]); }
    let p = Path::new(name);
    let dir = p.parent().unwrap_or(Path::new(""));
    let pat: Vec<char> = p.file_name().map(|f| f.to_string_lossy().chars().collect()).unwrap_or_default();
    let mut found: Vec<PathBuf> = fs::read_dir(if dir.as_os_str().is_empty() { Path::new(".") } else { dir })
        .map_err(fatal)?
        .flatten()
        .filter(|e| wild(&pat, &e.file_name().to_string_lossy().chars().collect::<Vec<_>>()))
        .map(|e| dir.join(e.file_name()))
        .collect();
    found.sort();
    if found.is_empty() { return Err(fatal(format!("{name}: No such file or directory"))); }
    Ok(found)
}

fn type_label(f: Format) -> &'static str {
    match f {
        Format::SevenZ => "7z",
        Format::Zip => "zip",
        Format::Gz | Format::TarGz => "gzip",
        Format::Bz2 | Format::TarBz2 => "bzip2",
        Format::Xz | Format::TarXz => "xz",
        Format::Zst | Format::TarZst => "zstd",
        other => other.ext(),
    }
}

fn header(c: &Console, verb: &str, path: &Path, a: &Opened) {
    c.line(format!("\n{verb} archive: {}\n\n--\nPath = {}\nType = {}\nPhysical Size = {}\n",
        path.display(), path.display(), type_label(a.format), a.size));
}

/// Zip stores local wall-clock time, everything else an absolute instant.
fn show_time(format: Format, t: Option<i64>) -> String {
    match t {
        None => String::new(),
        Some(t) if format == Format::Zip => fmt_time(t),
        Some(t) => {
            let st = std::time::UNIX_EPOCH + std::time::Duration::from_secs(t.max(0) as u64);
            let (y, mo, d, h, mi, s) = to_local(st);
            format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
        }
    }
}

fn counts(files: usize, dirs: usize) -> String {
    let mut s = format!("{files} file{}", if files == 1 { "" } else { "s" });
    if dirs > 0 { s += &format!(", {dirs} folder{}", if dirs == 1 { "" } else { "s" }); }
    s
}

// ---------------------------------------------------------------- l

fn list_cmd(o: &Opts, c: &Console) -> Res<i32> {
    let (name, rest) = o.names.split_first().ok_or_else(|| usage("Cannot find archive name"))?;
    let wanted = o.patterns(rest);
    for path in archives(name)? {
        let a = open(o, &path, false)?;
        header(c, "Listing", &path, &a);
        let picked: Vec<&Entry> = a.entries.iter().filter(|x| o.picks(&wanted, &x.path)).collect();
        let attr = |x: &Entry| if x.is_dir { "D...." } else { "....A" };
        if o.slt {
            c.line("----------");
            for x in &picked {
                let opt = |v: Option<u64>| v.map(|v| v.to_string()).unwrap_or_default();
                c.line(format!("Path = {}\nSize = {}\nPacked Size = {}\nModified = {}\nAttributes = {}\nCRC = {}\nEncrypted = {}\n",
                    x.path.trim_end_matches('/'), x.size, opt(x.packed), show_time(a.format, x.mtime),
                    if x.is_dir { "D" } else { "A" },
                    x.crc.filter(|_| !x.is_dir).map(|v| format!("{v:08X}")).unwrap_or_default(),
                    if x.encrypted { "+" } else { "-" }));
            }
            continue;
        }
        c.line("   Date      Time    Attr         Size   Compressed  Name");
        let rule = "------------------- ----- ------------ ------------  ------------------------";
        c.line(rule);
        for x in &picked {
            c.line(format!("{:19} {} {:>12} {:>12}  {}", show_time(a.format, x.mtime), attr(x), x.size,
                x.packed.map(|v| v.to_string()).unwrap_or_default(), x.path.trim_end_matches('/')));
        }
        c.line(rule);
        let size: u64 = picked.iter().map(|x| x.size).sum();
        let packed = if picked.iter().any(|x| x.packed.is_some()) {
            picked.iter().filter_map(|x| x.packed).sum::<u64>().to_string()
        } else {
            String::new()
        };
        let dirs = picked.iter().filter(|x| x.is_dir).count();
        let newest = picked.iter().filter_map(|x| x.mtime).max();
        c.line(format!("{:19} {:5} {size:>12} {packed:>12}  {}", show_time(a.format, newest), "", counts(picked.len() - dirs, dirs)));
    }
    Ok(OK)
}

// ---------------------------------------------------------------- t / x / e

/// The entries named on the command line, or None for "all of them".
fn selection(o: &Opts, wanted: &[Pattern], a: &Opened) -> Option<HashSet<String>> {
    if wanted.is_empty() && o.exclude.is_empty() { return None; }
    Some(a.entries.iter().filter(|x| o.picks(wanted, &x.path)).map(|x| x.path.clone()).collect())
}

fn summary(c: &Console, a: &Opened, selected: Option<&HashSet<String>>) {
    let picked: Vec<&Entry> = a.entries.iter().filter(|x| selected.is_none_or(|s| s.contains(&x.path))).collect();
    let dirs = picked.iter().filter(|x| x.is_dir).count();
    let files = picked.len() - dirs;
    if dirs > 0 { c.line(format!("Folders: {dirs}")); }
    if files != 1 || dirs > 0 { c.line(format!("Files: {files}")); }
    c.line(format!("Size:       {}\nCompressed: {}", picked.iter().map(|x| x.size).sum::<u64>(), a.size));
}

fn test_cmd(o: &Opts, c: &Console, p: &Progress) -> Res<i32> {
    let (name, rest) = o.names.split_first().ok_or_else(|| usage("Cannot find archive name"))?;
    let wanted = o.patterns(rest);
    let mut code = OK;
    for path in archives(name)? {
        let a = open(o, &path, true)?;
        header(c, "Testing", &path, &a);
        let sel = selection(o, &wanted, &a);
        if sel.as_ref().is_some_and(|s| s.is_empty()) {
            c.line("No files to process\nEverything is Ok\n");
            continue;
        }
        match archive::test_selected(&a.path, &a.password, sel.as_ref(), p) {
            Ok(_) => {
                c.line("Everything is Ok\n");
                summary(c, &a, sel.as_ref());
            }
            Err(x) if p.cancelled() => return Err(Fail { code: STOPPED, msg: x }),
            Err(x) => {
                let _ = writeln!(io::stderr(), "ERROR: {x}");
                code = FATAL;
            }
        }
    }
    Ok(code)
}

/// The console's "replace this file?" question.
fn prompt(dst: &Path, old: &fs::Metadata, fresh: &fs::Metadata) -> Result<Answer, String> {
    let time = |m: &fs::Metadata| m.modified().map(|t| {
        let (y, mo, d, h, mi, s) = to_local(t);
        format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
    }).unwrap_or_default();
    let mut err = io::stderr();
    let _ = write!(err, "\nWould you like to replace the existing file:\n  Path:     {}\n  Size:     {} bytes\n  Modified: {}\nwith the file from archive:\n  Size:     {} bytes\n  Modified: {}\n",
        dst.display(), old.len(), time(old), fresh.len(), time(fresh));
    loop {
        let _ = write!(err, "? (Y)es / (N)o / (A)lways / (S)kip all / A(u)to rename all / (Q)uit? ");
        let _ = err.flush();
        let (mode, always) = match read_line().map_err(|f| f.msg)?.to_lowercase().as_str() {
            "y" => (Overwrite::All, false),
            "n" => (Overwrite::Skip, false),
            "a" => (Overwrite::All, true),
            "s" => (Overwrite::Skip, true),
            "u" => (Overwrite::RenameNew, true),
            "q" => return Err(BREAK.into()),
            _ => continue,
        };
        return Ok(Answer { mode, always });
    }
}

fn copy_to_stdout(dir: &Path) -> Res<()> {
    let mut kids: Vec<_> = fs::read_dir(dir).map_err(fatal)?.flatten().map(|k| k.path()).collect();
    kids.sort();
    for k in kids {
        let md = fs::symlink_metadata(&k).map_err(fatal)?;
        if md.is_dir() {
            copy_to_stdout(&k)?;
        } else if md.is_file() {
            io::copy(&mut File::open(&k).map_err(fatal)?, &mut io::stdout()).map_err(fatal)?;
        }
    }
    Ok(())
}

fn extract_cmd(o: &Opts, c: &Console, p: &Progress, flat: bool) -> Res<i32> {
    let (name, rest) = o.names.split_first().ok_or_else(|| usage("Cannot find archive name"))?;
    let wanted = o.patterns(rest);
    let mut code = OK;
    for path in archives(name)? {
        let a = open(o, &path, true)?;
        header(c, "Extracting", &path, &a);
        let sel = selection(o, &wanted, &a);
        if sel.as_ref().is_some_and(|s| s.is_empty()) {
            c.line("No files to process\nEverything is Ok\n");
            continue;
        }
        // -o* is replaced by the archive name, as in 7-Zip
        let dest = match &o.out_dir {
            Some(d) => {
                let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                PathBuf::from(d.to_string_lossy().replace('*', &stem))
            }
            None => PathBuf::from("."),
        };
        let result = if o.stdout {
            let stage = TempDir::new(&std::env::temp_dir()).map_err(fatal)?;
            match archive::extract(&a.path, stage.path(), &a.password, sel.as_ref(), true, false, p) {
                Ok(_) => { copy_to_stdout(stage.path())?; Ok(()) }
                Err(x) => Err(x),
            }
        } else {
            let mode = if o.yes && o.overwrite == Overwrite::Ask { Overwrite::All } else { o.overwrite };
            place::extract(&a.path, &dest, &a.password, sel.as_ref(), mode, flat, p, &mut prompt).map(|_| ())
        };
        match result {
            Ok(()) => {}
            Err(x) if p.cancelled() || x == BREAK => return Err(Fail { code: STOPPED, msg: x }),
            Err(x) => {
                let _ = writeln!(io::stderr(), "ERROR: {x}");
                code = FATAL;
                continue;
            }
        }
        c.line("Everything is Ok\n");
        summary(c, &a, sel.as_ref());
    }
    Ok(code)
}

// ---------------------------------------------------------------- a / u / d / rn

fn format_by_type(t: &str) -> Res<Format> {
    Ok(match t {
        "7z" => Format::SevenZ,
        "zip" => Format::Zip,
        "tar" => Format::Tar,
        "gzip" | "gz" => Format::Gz,
        "bzip2" | "bz2" => Format::Bz2,
        "xz" => Format::Xz,
        "zstd" | "zst" => Format::Zst,
        "lzma" => Format::Lzma,
        "tar.gz" | "tgz" => Format::TarGz,
        "tar.bz2" | "tbz2" => Format::TarBz2,
        "tar.xz" | "txz" => Format::TarXz,
        "tar.zst" | "tzst" => Format::TarZst,
        _ => return Err(usage(format!("Unsupported archive type: {t}"))),
    })
}

fn create_opts(o: &Opts, format: Format, password: String) -> Res<CreateOpts> {
    let method = o.method.unwrap_or(if format == Format::Zip { Method::Deflate } else { Method::Lzma2 });
    if !password.is_empty() && !format.supports_password() {
        return Err(usage(format!("{} archives cannot be encrypted", format.ext())));
    }
    if format == Format::Zip && !Method::ZIP.contains(&method) && method != Method::Copy {
        return Err(usage(format!("{} is not available for zip archives; use 7z", method.name())));
    }
    Ok(CreateOpts { format, level: o.level, password, method, filter: o.filter })
}

fn mtime_of(p: &Path) -> Option<std::time::SystemTime> { fs::metadata(p).ok()?.modified().ok() }

/// Seconds since the epoch of a listed entry.
fn entry_time(format: Format, t: i64) -> i64 {
    if format != Format::Zip { return t; }
    // zip holds local time: convert to an instant before comparing
    let s = fmt_time(t);
    let n = |r: std::ops::Range<usize>| s[r].parse::<u16>().unwrap_or(0);
    crate::util::from_local(n(0..4), n(5..7) as u8, n(8..10) as u8, n(11..13) as u8, n(14..16) as u8, n(17..19) as u8)
        .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn add_cmd(o: &Opts, c: &Console, p: &Progress, only_newer: bool) -> Res<i32> {
    let (name, rest) = o.names.split_first().ok_or_else(|| usage("Cannot find archive name"))?;
    let mut path = PathBuf::from(name);
    // like 7-Zip: a name without an extension gets the one of the chosen type
    if path.extension().is_none() {
        let t = o.type_name.as_deref().map(format_by_type).transpose()?.unwrap_or(Format::SevenZ);
        path.as_mut_os_string().push(format!(".{}", t.ext()));
    }
    let exists = path.exists();
    let format = match &o.type_name {
        Some(t) => format_by_type(t)?,
        None if exists => Format::detect(&path).ok_or_else(|| fatal("Unknown or unsupported archive format"))?,
        None => Format::detect(&path).unwrap_or(Format::SevenZ),
    };
    if !Format::CREATABLE.contains(&format) {
        return Err(fatal(format!("{} archives are read-only", format.ext())));
    }
    if exists && o.volume.is_some() {
        return Err(fatal("Volumes can only be made for a new archive"));
    }

    // -si: the data to add arrives on stdin
    let spool;
    let mut found = if let Some(entry) = &o.stdin_name {
        spool = TempDir::new(&std::env::temp_dir()).map_err(fatal)?;
        let entry = if entry.is_empty() {
            path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "data".into())
        } else {
            entry.clone()
        };
        let tmp = spool.path().join("stdin");
        io::copy(&mut io::stdin().lock(), &mut File::create(&tmp).map_err(fatal)?).map_err(fatal)?;
        Scan { items: vec![(tmp, entry, false)], seen: HashSet::new(), warnings: Vec::new() }
    } else {
        scan(o, rest)
    };
    // never put the archive inside itself
    if let Ok(own) = fs::canonicalize(&path) {
        found.items.retain(|i| fs::canonicalize(&i.0).ok() != Some(own.clone()));
    }
    for w in &found.warnings { let _ = writeln!(io::stderr(), "WARNING: {w}"); }

    let single = matches!(format, Format::Gz | Format::Bz2 | Format::Xz | Format::Zst | Format::Lzma);
    let mut password = o.password.clone().unwrap_or_default();
    if o.password.as_deref() == Some("") { password = ask_password()?; }

    let files: Vec<&(PathBuf, String, bool)> = found.items.iter().filter(|i| !i.2).collect();
    let dirs = found.items.len() - files.len();
    let bytes: u64 = files.iter().filter_map(|i| fs::metadata(&i.0).ok()).map(|m| m.len()).sum();
    c.line(format!("\n{} archive: {}\n\nAdd new data to archive: {}, {bytes} bytes\n",
        if exists { "Updating" } else { "Creating" }, path.display(), counts(files.len(), dirs)));
    let sources: Vec<PathBuf> = files.iter().map(|i| i.0.clone()).collect();
    let newest = files.iter().filter_map(|i| mtime_of(&i.0)).max();

    if !exists {
        let co = create_opts(o, format, password)?;
        archive::create_from(&found.items, &path, &co, o.encrypt_names, p).map_err(|x| stop_or_fatal(p, x))?;
    } else {
        if single { return Err(fatal(format!("{} holds one file and cannot be updated", format.ext()))); }
        let a = open(o, &path, false)?;
        if password.is_empty() { password = a.password.clone(); }
        let encrypted = a.entries.iter().any(|x| x.encrypted);
        if encrypted && password.is_empty() { password = ask_password()?; }
        // do not mix passwords inside one archive
        if encrypted { archive::test(&a.path, &password, p).map_err(|x| stop_or_fatal(p, x))?; }
        let old: HashMap<&str, &Entry> = a.entries.iter().map(|x| (x.path.trim_end_matches('/'), x)).collect();
        let add: Items = found.items.iter().filter(|(src, name, is_dir)| {
            let Some(e) = old.get(name.trim_end_matches('/')) else { return true };
            if *is_dir { return false; }
            if !only_newer { return true; }
            let disk = mtime_of(src).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
            match (disk, e.mtime) {
                // zip times have two second steps
                (Some(d), Some(t)) => d > entry_time(a.format, t) + if a.format == Format::Zip { 1 } else { 0 },
                _ => true,
            }
        }).cloned().collect();
        if add.is_empty() {
            c.line("Everything is Ok");
            return Ok(if found.warnings.is_empty() { OK } else { WARNING });
        }
        let co = create_opts(o, format, password)?;
        let ch = Changes { add, ..Default::default() };
        update::apply(&path, &ch, &co, o.encrypt_names, p).map_err(|x| stop_or_fatal(p, x))?;
    }

    if o.set_time && let Some(t) = newest {
        let _ = File::options().write(true).open(&path).and_then(|f| f.set_modified(t));
    }
    let size = fs::metadata(&path).map_err(fatal)?.len();
    c.line(format!("\nArchive size: {size} bytes"));
    if let Some(v) = o.volume {
        let n = place::split_volumes(&path, v).map_err(fatal)?;
        c.line(format!("Volumes: {n}"));
    }
    if o.delete_after && o.stdin_name.is_none() {
        for f in &sources { fs::remove_file(f).map_err(|x| fatal(format!("{}: {x}", f.display())))?; }
        // folders go too, deepest first, and only if nothing else is left in them
        for d in found.items.iter().rev().filter(|i| i.2) { let _ = fs::remove_dir(&d.0); }
    }
    c.line("Everything is Ok");
    Ok(if found.warnings.is_empty() { OK } else { WARNING })
}

fn stop_or_fatal(p: &Progress, msg: String) -> Fail {
    Fail { code: if p.cancelled() { STOPPED } else { FATAL }, msg }
}

fn change_cmd(o: &Opts, c: &Console, p: &Progress) -> Res<i32> {
    let (name, rest) = o.names.split_first().ok_or_else(|| usage("Cannot find archive name"))?;
    let path = PathBuf::from(name);
    let a = open(o, &path, false)?;
    if a.path != path { return Err(fatal("Split archives cannot be updated")); }
    let mut ch = Changes::default();
    if o.command == "d" {
        let wanted = o.patterns(rest);
        if wanted.is_empty() && o.exclude.is_empty() { return Err(usage("Name the files to delete")); }
        ch.delete = a.entries.iter().filter(|x| o.picks(&wanted, &x.path)).map(|x| x.path.clone()).collect();
    } else {
        if rest.is_empty() || rest.len() % 2 != 0 { return Err(usage("rn needs pairs of old and new names")); }
        for pair in rest.chunks(2) {
            ch.rename_tree(&a.entries, &pair[0], &pair[1]).map_err(usage)?;
        }
        ch.check_collisions(&a.entries).map_err(fatal)?;
    }
    header(c, "Updating", &path, &a);
    let n = if o.command == "d" { ch.delete.len() } else { ch.rename.len() };
    if n == 0 {
        c.line("No files to process\nEverything is Ok");
        return Ok(OK);
    }
    let mut password = a.password.clone();
    let encrypted = a.entries.iter().any(|x| x.encrypted);
    if encrypted && password.is_empty() { password = ask_password()?; }
    let co = create_opts(o, a.format, password).map_err(|x| if x.code == USAGE_ERROR && !Format::CREATABLE.contains(&a.format) { fatal("This archive type cannot be updated") } else { x })?;
    update::apply(&path, &ch, &co, o.encrypt_names, p).map_err(|x| stop_or_fatal(p, x))?;
    c.line(format!("{} {n} item{}\n\nArchive size: {} bytes\nEverything is Ok",
        if o.command == "d" { "Deleted" } else { "Renamed" }, if n == 1 { "" } else { "s" },
        fs::metadata(&path).map_err(fatal)?.len()));
    Ok(OK)
}

// ---------------------------------------------------------------- h

enum Hasher {
    Crc32(crc32fast::Hasher),
    Crc64(u64),
    Sha1(sha1::Sha1),
    Sha256(sha2::Sha256),
    Sha512(sha2::Sha512),
    Md5(md5::Md5),
}

impl Hasher {
    fn new(name: &str) -> Res<Hasher> {
        use sha2::Digest;
        Ok(match name {
            "CRC32" => Hasher::Crc32(crc32fast::Hasher::new()),
            "CRC64" => Hasher::Crc64(u64::MAX),
            "SHA1" => Hasher::Sha1(sha1::Sha1::new()),
            "SHA256" => Hasher::Sha256(sha2::Sha256::new()),
            "SHA512" => Hasher::Sha512(sha2::Sha512::new()),
            "MD5" => Hasher::Md5(md5::Md5::new()),
            _ => return Err(usage(format!("Unsupported hash method: {name}"))),
        })
    }
    fn update(&mut self, b: &[u8]) {
        use sha2::Digest;
        match self {
            Hasher::Crc32(h) => h.update(b),
            Hasher::Crc64(c) => {
                for &x in b {
                    *c ^= x as u64;
                    for _ in 0..8 { *c = (*c >> 1) ^ (0xC96C_5795_D787_0F42 & 0u64.wrapping_sub(*c & 1)); }
                }
            }
            Hasher::Sha1(h) => h.update(b),
            Hasher::Sha256(h) => h.update(b),
            Hasher::Sha512(h) => h.update(b),
            Hasher::Md5(h) => h.update(b),
        }
    }
    /// The digest in 7-Zip's byte order (CRCs little-endian).
    fn finish(self) -> Vec<u8> {
        use sha2::Digest;
        match self {
            Hasher::Crc32(h) => h.finalize().to_le_bytes().to_vec(),
            Hasher::Crc64(c) => (!c).to_le_bytes().to_vec(),
            Hasher::Sha1(h) => h.finalize().to_vec(),
            Hasher::Sha256(h) => h.finalize().to_vec(),
            Hasher::Sha512(h) => h.finalize().to_vec(),
            Hasher::Md5(h) => h.finalize().to_vec(),
        }
    }
}

/// Short digests print as numbers (most significant byte first), long ones as byte strings.
fn digest_hex(d: &[u8]) -> String {
    let hex = |i: &mut dyn Iterator<Item = &u8>| i.map(|b| format!("{b:02x}")).collect::<String>();
    if d.len() <= 8 { hex(&mut d.iter().rev()).to_uppercase() } else { hex(&mut d.iter()) }
}

/// A running sum of digests, with the carries kept, as 7-Zip computes "for data".
#[derive(Default)]
struct Sum {
    digest: Vec<u8>,
    extra: u64,
}

impl Sum {
    fn add(&mut self, d: &[u8]) {
        self.digest.resize(d.len(), 0);
        let mut carry = 0u32;
        for (a, b) in self.digest.iter_mut().zip(d) {
            carry += *a as u32 + *b as u32;
            *a = carry as u8;
            carry >>= 8;
        }
        self.extra += carry as u64;
    }
    fn text(&self, items: usize) -> String {
        let mut s = digest_hex(&self.digest);
        if items != 1 { s += &format!("-{:08x}", self.extra as u32).to_uppercase(); }
        s
    }
}

fn hash_cmd(o: &Opts, c: &Console, p: &Progress) -> Res<i32> {
    let mut algos: Vec<&str> = Vec::new();
    let requested: Vec<&str> = if o.hashes.is_empty() { vec!["CRC32"] } else { o.hashes.iter().map(String::as_str).collect() };
    for h in requested {
        if h == "*" { algos.extend(["CRC32", "CRC64", "MD5", "SHA1", "SHA256", "SHA512"]); } else { algos.push(h); }
    }
    let widths: Vec<usize> = algos.iter().map(|a| Ok::<_, Fail>(Hasher::new(a)?.finish().len() * 2)).collect::<Res<_>>()?;
    let found = scan(o, &o.names);
    for w in &found.warnings { let _ = writeln!(io::stderr(), "WARNING: {w}"); }

    let row = |cells: &[String], size: &str, name: &str| {
        let mut s = String::new();
        for (cell, w) in cells.iter().zip(&widths) { s += &format!("{cell:<w$} "); }
        format!("{s}{size:>13}  {name}")
    };
    c.line("");
    c.line(row(&algos.iter().map(|a| a.to_string()).collect::<Vec<_>>(), "Size", "Name"));
    let rule: Vec<String> = widths.iter().map(|w| "-".repeat(*w)).collect();
    c.line(row(&rule, "-------------", "------------"));

    let n_algos = algos.len();
    let mut data: Vec<Sum> = (0..n_algos).map(|_| Sum::default()).collect();
    let mut names: Vec<Sum> = (0..n_algos).map(|_| Sum::default()).collect();
    let (mut files, mut dirs, mut total) = (0usize, 0usize, 0u64);
    let mut buf = vec![0u8; 1 << 20];
    for (path, name, is_dir) in &found.items {
        let shown = name.clone();
        let mut size = 0u64;
        // folders count as an all-zero data digest
        let mut last: Vec<Vec<u8>> = widths.iter().map(|w| vec![0; w / 2]).collect();
        if !*is_dir {
            let mut hs: Vec<Hasher> = algos.iter().map(|a| Hasher::new(a)).collect::<Res<_>>()?;
            let mut f = File::open(path).map_err(|x| fatal(format!("{}: {x}", path.display())))?;
            loop {
                if p.cancelled() { return Err(stop_or_fatal(p, "Break signaled".into())); }
                let k = f.read(&mut buf).map_err(fatal)?;
                if k == 0 { break; }
                size += k as u64;
                for h in &mut hs { h.update(&buf[..k]); }
            }
            for (i, h) in hs.into_iter().enumerate() {
                last[i] = h.finish();
                data[i].add(&last[i]);
            }
            files += 1;
            total += size;
            c.line(row(&last.iter().map(|d| digest_hex(d)).collect::<Vec<_>>(), &size.to_string(), &shown));
        } else {
            dirs += 1;
            c.line(row(&vec![String::new(); n_algos], "", &shown));
        }
        // the "data and names" digest of one item covers a dir flag, the data digest and the path
        for (i, a) in algos.iter().enumerate() {
            let mut h = Hasher::new(a)?;
            let mut pre = [0u8; 16];
            pre[0] = *is_dir as u8;
            h.update(&pre);
            h.update(&last[i]);
            for u in name.trim_end_matches('/').encode_utf16() { h.update(&u.to_le_bytes()); }
            names[i].add(&h.finish());
        }
    }
    c.line(row(&rule, "-------------", "------------"));
    c.line(row(&data.iter().map(|s| s.text(files)).collect::<Vec<_>>(), &total.to_string(), ""));
    c.line("");
    if dirs > 0 { c.line(format!("Folders: {dirs}")); }
    if files != 1 || dirs > 0 { c.line(format!("Files: {files}")); }
    c.line(format!("Size: {total}\n"));
    for (i, a) in algos.iter().enumerate() {
        c.line(format!("{a:<6} for data:              {}", data[i].text(files)));
        if files != 1 || dirs > 0 { c.line(format!("{a:<6} for data and names:    {}", names[i].text(files + dirs))); }
    }
    c.line("\nEverything is Ok");
    Ok(if found.warnings.is_empty() { OK } else { WARNING })
}

// ---------------------------------------------------------------- b / i

fn bench_cmd(o: &Opts, c: &Console) -> Res<i32> {
    let mb = match o.names.first() {
        Some(s) => s.parse().ok().filter(|v| (1..=1024).contains(v)).ok_or_else(|| usage("b takes the data size in MiB"))?,
        None => 8,
    };
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    c.line(format!("\n{threads} threads, {mb} MiB of test data per thread\n"));
    let rows = crate::bench::run(mb, threads, |_| {});
    c.line("Method             Ratio   Compress MiB/s   Decompress MiB/s");
    for r in rows {
        c.line(format!("{:<16} {:>6.1}% {:>16.1} {:>18.1}", r.name, r.ratio, r.comp_mbs, r.decomp_mbs));
    }
    Ok(OK)
}

fn info_cmd(c: &Console) -> Res<i32> {
    c.line("\nFormats that can be created and updated:");
    c.line("  7z zip tar tar.gz tar.bz2 tar.xz tar.zst");
    c.line("Formats that can be created (one file): gzip bzip2 xz zstd lzma");
    c.line("\nFormats that can only be read:");
    c.line("  ar/deb arj base64 cab cpio cramfs elf ext2/3/4 fat gpt/mbr ihex iso lzh ntfs qcow2 rar rpm");
    c.line("  sparse-img split squashfs udf vdi vhd vhdx vmdk wim Z");
    c.line(format!("\n7z methods: {}", Method::SEVEN_Z.map(|m| m.name()).join(", ")));
    c.line(format!("7z filters: {}", Filter::ALL.map(|f| f.name()).join(", ")));
    c.line(format!("zip methods: {}", Method::ZIP.map(|m| m.name()).join(", ")));
    c.line("Hashes: CRC32 CRC64 MD5 SHA1 SHA256 SHA512");
    Ok(OK)
}

// ---------------------------------------------------------------- entry point

fn dispatch(o: &Opts, c: &Console, p: &Progress) -> Res<i32> {
    match o.command.as_str() {
        "l" => list_cmd(o, c),
        "t" => test_cmd(o, c, p),
        "x" => extract_cmd(o, c, p, false),
        "e" => extract_cmd(o, c, p, true),
        "a" => add_cmd(o, c, p, false),
        "u" => add_cmd(o, c, p, true),
        "d" | "rn" => change_cmd(o, c, p),
        "h" => hash_cmd(o, c, p),
        "b" => bench_cmd(o, c),
        "i" => info_cmd(c),
        other => Err(usage(format!("Unsupported command:\n{other}"))),
    }
}

pub fn run(args: Vec<String>) -> i32 {
    let version = concat!(env!("CARGO_PKG_VERSION_MAJOR"), ".", env!("CARGO_PKG_VERSION_MINOR"));
    let help = args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help" || a == "-?");
    let o = match parse(&args) {
        _ if help => {
            let _ = writeln!(io::stdout(), "\nLinRAR {version}\n\n{USAGE}");
            return OK;
        }
        Ok(o) => o,
        Err(f) => {
            let _ = writeln!(io::stderr(), "\nCommand Line Error:\n{}", f.msg);
            return f.code;
        }
    };
    let c = Console { quiet: o.quiet, to_stderr: o.stdout };
    c.line(format!("\nLinRAR {version}"));
    let p = Progress::default();
    // Ctrl+C asks the engine to stop, so temporary files get cleaned up
    let cancel = p.cancel.clone();
    let _ = ctrlc::set_handler(move || {
        if cancel.swap(true, Ordering::SeqCst) { std::process::exit(STOPPED); }
    });
    match dispatch(&o, &c, &p) {
        Ok(code) => code,
        Err(f) => {
            let kind = match f.code { USAGE_ERROR => "Command Line Error", _ => "ERROR" };
            let _ = writeln!(io::stderr(), "\n{kind}:\n{}", f.msg);
            f.code
        }
    }
}
