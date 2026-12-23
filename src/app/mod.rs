//! The file manager window: state and actions. Drawing is in `view` and `dialogs`.
mod create;
mod dialogs;
mod i18n;
mod icons;
mod job;
#[cfg(test)]
mod tests;
mod strings;
mod theme;
mod view;
mod widgets;

pub use job::Launch;

/// The version as people say it: 1.0, not 1.0.0.
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION_MAJOR"), ".", env!("CARGO_PKG_VERSION_MINOR"));

/// Screen points per design pixel.
pub const ZOOM: f32 = 0.75;

use crate::archive::{self, CreateOpts, Entry, Format, Progress};
use crate::bench::BenchRow;
use crate::hash::FileHashes;
use crate::methods::{Filter, Method};
use crate::place::{self, Overwrite, TempDir};
use crate::update::{self, Changes, within};
use i18n::{Lang, tr, trf};
use eframe::egui;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

enum Msg {
    Listed(Result<(Format, Vec<Entry>), String>, PathBuf),
    Done { title: String, result: Result<String, String>, reload: bool },
    /// a file was unpacked so that it can be opened
    Unpacked(Result<(TempDir, PathBuf, String), String>),
    Hashes(Result<Vec<FileHashes>, String>),
    Bench(Vec<BenchRow>),
    Status(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Sort { Name, Size, Packed, Mtime }

#[derive(Clone, PartialEq, Debug)]
enum Dialog {
    None,
    Create,
    Password { purpose: Purpose },
    Hashes,
    Bench,
    Info(String),
    About,
    Settings,
    Message { title: String, text: String },
    Extract,
    Conflicts { count: usize },
    ConfirmDelete,
    Rename { from: String, to: String },
    NewFolder { name: String },
    /// files dropped on an open archive
    Dropped { paths: Vec<PathBuf> },
    /// a file opened from the archive was edited
    Changed { index: usize },
    /// opening this entry would run a program
    ConfirmOpen { entry: String },
}

/// What to do once the password has been typed.
#[derive(Clone, PartialEq, Debug)]
enum Purpose {
    Open,
    Extract,
    Test,
    View(String),
    Add(Vec<PathBuf>),
}

/// A file unpacked for viewing; if it is edited we offer to put it back.
struct Watched {
    _dir: TempDir,
    file: PathBuf,
    entry: String,
    archive: PathBuf,
    mtime: Option<SystemTime>,
}

/// The archive we came from when an archive inside an archive is opened.
struct Parent {
    archive: PathBuf,
    cwd: String,
    password: String,
    _dir: TempDir,
}

pub struct App {
    archive: Option<PathBuf>,
    /// the file the user chose; `archive` may be a joined copy of it in a temporary folder
    source: Option<PathBuf>,
    format: Option<Format>,
    entries: Vec<Entry>,
    selected: HashSet<String>,
    anchor: Option<String>,
    filter: String,
    search_all: bool,
    /// the language chosen in Settings; None follows the system
    language: Option<Lang>,
    themed: bool,
    sort: Sort,
    sort_asc: bool,
    cwd: String, // folder navigation prefix (ends with '/' or empty)
    parents: Vec<Parent>,
    /// keeps the joined copy of a split archive alive
    joined: Option<TempDir>,
    watched: Vec<Watched>,
    last_watch: Instant,

    password: String,
    dialog: Dialog,

    // create-dialog state
    c_sources: Vec<PathBuf>,
    c_format: Format,
    c_level: u32,
    c_password: String,
    c_password2: String,
    c_show_password: bool,
    c_encrypt_names: bool,
    c_method: Method,
    c_filter: Filter,
    c_dest: String,
    c_volume: String,
    c_delete_after: bool,

    // hashing / bench
    hash_files: Vec<PathBuf>,
    hash_result: Vec<FileHashes>,
    bench_mb: usize,
    bench_threads: usize,
    bench_result: Vec<BenchRow>,
    bench_running: bool,

    extract_to: String,
    overwrite: Overwrite,
    flat: bool,

    progress: Progress,
    busy: Option<String>,
    status: String,

    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    initial: Option<Launch>,
    job: Option<job::Job>,
    quit: bool,
    started: bool,
}

/// Archives can list files without listing the folders that hold them: add those.
fn add_missing_folders(entries: &mut Vec<Entry>) {
    let mut have: HashSet<String> = entries.iter().filter(|x| x.is_dir).map(|x| x.path.trim_end_matches('/').to_string()).collect();
    let mut extra = Vec::new();
    for x in entries.iter() {
        let path = x.path.trim_end_matches('/');
        for (i, _) in path.match_indices('/') {
            let dir = &path[..i];
            if !dir.is_empty() && have.insert(dir.to_string()) {
                extra.push(Entry { path: format!("{dir}/"), is_dir: true, ..Default::default() });
            }
        }
    }
    entries.extend(extra);
}

/// Where tr("Extract") goes unless told otherwise: the archive's name without its extensions.
fn default_folder(archive: &Path) -> PathBuf {
    let mut p = archive.with_extension("");
    if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("tar")) { p.set_extension(""); }
    // a name without an extension would be the archive itself
    if p == archive { p.as_mut_os_string().push("_files"); }
    p
}

fn is_program(name: &str) -> bool {
    let l = name.to_lowercase();
    [".exe", ".msi", ".bat", ".cmd", ".com", ".desktop", ".sh", ".run", ".appimage", ".jar", ".py", ".pl"].iter().any(|x| l.ends_with(x))
}

fn mtime(p: &Path) -> Option<SystemTime> { std::fs::metadata(p).ok()?.modified().ok() }

/// "100m", "4g", "1457664" -> bytes. Empty means no volumes.
fn parse_volume(s: &str) -> Result<Option<u64>, String> {
    let l = s.trim().to_lowercase();
    if l.is_empty() { return Ok(None); }
    let digits = l.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let mul: u64 = match l[digits.len()..].trim() {
        "" | "b" => 1,
        "k" | "kb" => 1 << 10,
        "m" | "mb" => 1 << 20,
        "g" | "gb" => 1 << 30,
        _ => return Err(trf("Bad volume size: {}", &[&s])),
    };
    digits.trim().parse::<u64>().ok().and_then(|n| n.checked_mul(mul)).filter(|n| *n > 0)
        .map(Some).ok_or_else(|| trf("Bad volume size: {}", &[&s]))
}

impl App {
    pub fn new(initial: Launch) -> Self {
        let (tx, rx) = channel();
        let language = i18n::saved();
        i18n::set(language.unwrap_or_else(i18n::detected));
        Self {
            language,
            archive: None, source: None, format: None, entries: vec![], selected: HashSet::new(), anchor: None,
            filter: String::new(), search_all: true, themed: false, sort: Sort::Name, sort_asc: true, cwd: String::new(),
            parents: vec![], joined: None, watched: vec![], last_watch: Instant::now(),
            password: String::new(), dialog: Dialog::None,
            c_sources: vec![], c_format: Format::SevenZ, c_level: 5, c_password: String::new(), c_password2: String::new(),
            c_show_password: false, c_encrypt_names: false, c_method: Method::Lzma2, c_filter: Filter::None,
            c_dest: String::new(), c_volume: String::new(), c_delete_after: false,
            hash_files: vec![], hash_result: vec![], bench_mb: 32, bench_threads: 4, bench_result: vec![], bench_running: false,
            extract_to: String::new(), overwrite: Overwrite::Ask, flat: false,
            progress: Progress::default(), busy: None, status: tr("Ready").into(),
            tx, rx, initial: Some(initial), job: None, quit: false, started: false,
        }
    }

    fn spawn<F>(&mut self, title: &str, reload: bool, f: F)
    where F: FnOnce(&Progress) -> Result<String, String> + Send + 'static {
        if self.busy.is_some() { self.status = tr("Another operation is running").into(); return; }
        let p = Progress::default();
        self.progress = p.clone();
        self.busy = Some(title.to_string());
        let tx = self.tx.clone();
        let title = title.to_string();
        std::thread::spawn(move || {
            let result = f(&p);
            let _ = tx.send(Msg::Done { title, result, reload });
        });
    }

    fn message(&mut self, title: &str, text: impl ToString) {
        self.dialog = Dialog::Message { title: title.into(), text: text.to_string() };
    }

    // ------------------------------------------------------------ opening

    /// Open an archive chosen by the user.
    fn open_archive(&mut self, path: PathBuf) {
        if self.busy.is_some() { self.status = tr("Another operation is running").into(); return; }
        self.parents.clear();
        // a password belongs to one archive
        if self.archive.is_some() && self.archive.as_ref() != Some(&path) { self.password.clear(); }
        if self.archive.as_ref() != Some(&path) { self.extract_to.clear(); }
        self.cwd.clear();
        self.source = Some(path.clone());
        self.load(path);
    }

    /// (Re)read `path`, keeping the current folder.
    fn load(&mut self, path: PathBuf) {
        self.archive = Some(path.clone());
        self.entries.clear();
        self.selected.clear();
        self.anchor = None;
        self.format = None;
        self.status = trf("Opening {}…", &[&path.display()]);
        match place::join_volumes(&path) {
            Ok(j) => self.joined = j.map(|(dir, real)| {
                self.archive = Some(real);
                dir
            }).or_else(|| self.joined.take().filter(|d| path.starts_with(d.path()))),
            Err(x) => { self.message(tr("Cannot open"), x); self.archive = None; return; }
        }
        let path = self.archive.clone().unwrap_or(path);
        let pw = self.password.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = archive::list(&path, &pw);
            let _ = tx.send(Msg::Listed(r, path));
        });
    }

    fn listed(&mut self, r: Result<(Format, Vec<Entry>), String>, path: PathBuf) {
        // the user may have opened something else meanwhile
        if self.archive.as_ref() != Some(&path) { return; }
        match r {
            Ok((fmt, mut entries)) => {
                let n = entries.len();
                let enc = entries.iter().any(|e| e.encrypted);
                add_missing_folders(&mut entries);
                self.format = Some(fmt);
                self.entries = entries;
                if !self.cwd.is_empty() && !self.entries.iter().any(|x| within(&x.path, &self.cwd)) { self.cwd.clear(); }
                // an archive inside another lives in a temporary folder: show only its name
                let shown = if self.parents.is_empty() { path.display().to_string() } else { path.file_name().unwrap_or_default().to_string_lossy().into_owned() };
                self.status = trf("{} — {} entries", &[&shown, &n]) + &if enc { format!(" {}", tr("(encrypted)")) } else { String::new() };
                if self.extract_to.is_empty() {
                    let base = self.source.as_ref().unwrap_or(&path);
                    self.extract_to = default_folder(base).display().to_string();
                }
                self.job_listed();
            }
            Err(x) => {
                self.status = trf("Error: {}", &[&x]);
                if archive::is_password_error(&x) {
                    self.dialog = Dialog::Password { purpose: Purpose::Open };
                } else {
                    self.message(tr("Cannot open"), format!("{}: {x}", path.display()));
                    self.close_archive();
                    self.job = None;
                }
            }
        }
    }

    fn close_archive(&mut self) {
        self.archive = None;
        self.format = None;
        self.entries.clear();
        self.selected.clear();
        self.cwd.clear();
        self.parents.clear();
        self.joined = None;
    }

    /// Up one folder, or out of an archive that was opened inside another.
    fn go_up(&mut self) {
        if !self.cwd.is_empty() {
            let t = self.cwd.trim_end_matches('/');
            self.cwd = match t.rfind('/') { Some(i) => t[..=i].to_string(), None => String::new() };
            self.selected.clear();
        } else if self.busy.is_none() && let Some(p) = self.parents.pop() {
            self.password = p.password;
            self.cwd = p.cwd;
            self.load(p.archive);
        }
    }

    fn enter(&mut self, dir: &str) {
        self.cwd = format!("{}/", dir.trim_end_matches('/'));
        self.selected.clear();
        self.filter.clear();
    }

    // ------------------------------------------------------------ selection

    /// The selected entries and, for folders, everything inside them.
    fn expanded(&self) -> HashSet<String> {
        let dirs: Vec<&str> = self.entries.iter().filter(|x| x.is_dir && self.selected.contains(&x.path)).map(|x| x.path.as_str()).collect();
        self.entries.iter()
            .filter(|x| self.selected.contains(&x.path) || dirs.iter().any(|d| within(&x.path, d)))
            .map(|x| x.path.clone())
            .collect()
    }

    fn selection_or_all(&self) -> Option<HashSet<String>> {
        if self.selected.is_empty() { None } else { Some(self.expanded()) }
    }

    fn entry(&self, path: &str) -> Option<&Entry> { self.entries.iter().find(|x| x.path == path) }

    fn only_selected(&self) -> Option<Entry> {
        if self.selected.len() != 1 { return None; }
        self.entry(self.selected.iter().next()?).cloned()
    }

    // ------------------------------------------------------------ extract / test

    fn encrypted(&self) -> bool { self.entries.iter().any(|e| e.encrypted) }

    /// Ask for the password first when the archive needs one.
    fn need_password(&mut self, purpose: Purpose) -> bool {
        let need = self.encrypted() && self.password.is_empty();
        if need { self.dialog = Dialog::Password { purpose }; }
        need
    }

    fn resume(&mut self, purpose: Purpose) {
        match purpose {
            Purpose::Open => { if let Some(p) = self.archive.clone() { self.load(p); } }
            Purpose::Extract => self.start_extract(),
            Purpose::Test => self.start_test(),
            Purpose::View(entry) => self.view_entry(&entry),
            Purpose::Add(paths) => self.add_files(paths),
        }
    }

    fn start_extract(&mut self) {
        if self.archive.is_none() || self.need_password(Purpose::Extract) { return; }
        if self.extract_to.trim().is_empty() { self.message(tr("Extract"), tr("Choose a destination folder.")); return; }
        if self.overwrite == Overwrite::Ask {
            let sel = self.selection_or_all();
            let count = place::conflicts(&self.entries, sel.as_ref(), Path::new(&self.extract_to), self.flat);
            if count > 0 { self.dialog = Dialog::Conflicts { count }; return; }
        }
        self.run_extract(self.overwrite);
    }

    fn run_extract(&mut self, mode: Overwrite) {
        let Some(path) = self.archive.clone() else { return };
        // nothing was in the way when we looked, so Ask only matters for a file that appeared since
        let mode = if mode == Overwrite::Ask { Overwrite::Skip } else { mode };
        let dest = PathBuf::from(&self.extract_to);
        let sel = self.selection_or_all();
        let (pw, flat) = (self.password.clone(), self.flat);
        self.spawn(tr("Extracting"), false, move |p| {
            place::extract(&path, &dest, &pw, sel.as_ref(), mode, flat, p, &mut place::replace_all)
                .map(|n| trf("Extracted {} file(s) to {}", &[&n, &dest.display()]))
        });
    }

    fn start_test(&mut self) {
        if self.need_password(Purpose::Test) { return; }
        let Some(path) = self.archive.clone() else { return };
        let pw = self.password.clone();
        let sel = self.selection_or_all();
        self.spawn(tr("Testing"), false, move |p| {
            archive::test_selected(&path, &pw, sel.as_ref(), p).map(|n| trf("Test OK: {} entries verified", &[&n]))
        });
    }

    // ------------------------------------------------------------ changing the archive

    /// Why the open archive cannot be changed, if it cannot.
    fn read_only(&self) -> Option<&'static str> {
        if self.archive.is_none() || self.format.is_none() { return Some(tr("No archive is open")); }
        if !self.parents.is_empty() { return Some(tr("An archive inside another archive cannot be changed")); }
        if self.joined.is_some() { return Some(tr("Split archives cannot be changed")); }
        if !self.format.is_some_and(Changes::supported) { return Some(tr("This format is read-only")); }
        None
    }

    fn editable(&self) -> bool { self.read_only().is_none() && self.busy.is_none() }

    fn apply(&mut self, title: &str, changes: Changes, done: String) {
        let (Some(path), Some(format)) = (self.archive.clone(), self.format) else { return };
        if let Some(why) = self.read_only() { self.message(title, why); return; }
        let password = if self.encrypted() { self.password.clone() } else { String::new() };
        // zip has to decrypt nothing to drop or rename, but new files must use the same password
        let method = if format == Format::Zip { Method::Deflate } else { Method::Lzma2 };
        let verify = !password.is_empty() && !changes.add.is_empty();
        let o = CreateOpts { format, level: 5, password, method, filter: Filter::None };
        self.spawn(title, true, move |p| {
            // never mix two passwords in one archive
            if verify { archive::test(&path, &o.password, p)?; }
            update::apply(&path, &changes, &o, false, p).map(|()| done)
        });
    }

    /// Add files and folders into the folder being shown.
    fn add_files(&mut self, paths: Vec<PathBuf>) {
        if let Some(why) = self.read_only() { self.message(tr("Add"), why); return; }
        if self.need_password(Purpose::Add(paths.clone())) { return; }
        let own = self.archive.as_ref().and_then(|a| std::fs::canonicalize(a).ok());
        let mut items = match archive::collect(&paths) {
            Ok(v) => v,
            Err(x) => { self.message(tr("Add"), x); return; }
        };
        items.retain(|i| std::fs::canonicalize(&i.0).ok() != own);
        for i in &mut items { i.1 = format!("{}{}", self.cwd, i.1); }
        if items.is_empty() { return; }
        let n = items.iter().filter(|i| !i.2).count();
        self.apply(tr("Adding"), Changes { add: items, ..Default::default() }, trf("Added {} file(s)", &[&n]));
    }

    fn delete_selected(&mut self) {
        let delete = self.expanded();
        if delete.is_empty() { return; }
        let n = delete.len();
        self.apply(tr("Deleting"), Changes { delete, ..Default::default() }, trf("Deleted {} item(s)", &[&n]));
    }

    /// `from` is an entry path; `to` is the new name within the same folder, or a path with '/'.
    fn rename(&mut self, from: &str, to: &str) {
        let from = from.trim_end_matches('/');
        let to = to.trim().trim_end_matches('/');
        let parent = from.rfind('/').map(|i| &from[..=i]).unwrap_or("");
        let full = if to.contains('/') { to.to_string() } else { format!("{parent}{to}") };
        if to.is_empty() || full == from { return; }
        let mut ch = Changes::default();
        // folders that exist only in the view have no entry of their own to rename
        if let Err(x) = ch.rename_tree(&self.entries, from, &full).and_then(|()| ch.check_collisions(&self.entries)) {
            self.message(tr("Rename"), x);
            return;
        }
        self.apply(tr("Renaming"), ch, trf("Renamed to {}", &[&full]));
    }

    fn new_folder(&mut self, name: &str) {
        let name = name.trim().trim_matches('/');
        if name.is_empty() || name.split('/').any(|c| c == "..") { return; }
        let full = format!("{}{name}", self.cwd);
        if self.entries.iter().any(|x| x.path.trim_end_matches('/') == full) {
            self.message(tr("New folder"), trf("{} already exists", &[&full]));
            return;
        }
        // the writers take the folder's time and mode from a real one
        let dir = match TempDir::new(&std::env::temp_dir()) { Ok(d) => d, Err(x) => { self.message(tr("New folder"), x); return; } };
        let real = dir.path().join("new");
        if let Err(x) = std::fs::create_dir(&real) { self.message(tr("New folder"), x); return; }
        let (Some(path), Some(format)) = (self.archive.clone(), self.format) else { return };
        if self.read_only().is_some() { return; }
        let password = if self.encrypted() { self.password.clone() } else { String::new() };
        let method = if format == Format::Zip { Method::Deflate } else { Method::Lzma2 };
        let o = CreateOpts { format, level: 5, password, method, filter: Filter::None };
        let ch = Changes { add: vec![(real, format!("{full}/"), true)], ..Default::default() };
        let done = trf("Created folder {}", &[&full]);
        self.spawn(tr("Creating folder"), true, move |p| {
            let _keep = dir;
            update::apply(&path, &ch, &o, false, p).map(|()| done)
        });
    }

    // ------------------------------------------------------------ viewing

    fn view_entry(&mut self, path: &str) {
        let Some(x) = self.entry(path) else { return };
        if x.is_dir { let p = x.path.clone(); self.enter(&p); return; }
        if x.encrypted && self.password.is_empty() {
            self.dialog = Dialog::Password { purpose: Purpose::View(path.to_string()) };
            return;
        }
        if is_program(path) { self.dialog = Dialog::ConfirmOpen { entry: path.to_string() }; return; }
        self.unpack(path);
    }

    /// Unpack one entry into a private folder; `Msg::Unpacked` opens it.
    fn unpack(&mut self, entry: &str) {
        let Some(path) = self.archive.clone() else { return };
        if self.busy.is_some() { self.status = tr("Another operation is running").into(); return; }
        let pw = self.password.clone();
        let entry = entry.to_string();
        let p = Progress::default();
        self.progress = p.clone();
        self.busy = Some(tr("Opening").into());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = TempDir::new(&std::env::temp_dir()).and_then(|dir| {
                let one = HashSet::from([entry.clone()]);
                archive::extract(&path, dir.path(), &pw, Some(&one), true, true, &p)?;
                let name = entry.rsplit('/').find(|c| !c.is_empty()).ok_or("bad name")?;
                let file = dir.path().join(name);
                let md = std::fs::symlink_metadata(&file).map_err(|x| format!("{name}: {x}"))?;
                if !md.is_file() { return Err(format!("{name} is not a regular file")); }
                // never hand out something that can be run
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
                }
                Ok((dir, file, entry.clone()))
            });
            let _ = tx.send(Msg::Unpacked(r));
        });
    }

    fn unpacked(&mut self, dir: TempDir, file: PathBuf, entry: String) {
        let Some(archive) = self.archive.clone() else { return };
        // an archive inside an archive is browsed here
        if Format::detect(&file).is_some_and(|f| !matches!(f, Format::Gz | Format::Elf | Format::Base64 | Format::Ihex)) {
            self.parents.push(Parent { archive, cwd: std::mem::take(&mut self.cwd), password: std::mem::take(&mut self.password), _dir: dir });
            self.load(file);
            return;
        }
        if let Err(x) = open_with_desktop(&file) {
            self.message(tr("Open"), trf("Could not open {}: {}", &[&entry, &x]));
            return;
        }
        self.status = trf("Opened {}", &[&entry]);
        self.watched.push(Watched { mtime: mtime(&file), _dir: dir, file, entry, archive });
    }

    /// Notice edits made to files opened from the archive.
    fn check_watched(&mut self) {
        if self.dialog != Dialog::None || self.busy.is_some() || self.last_watch.elapsed() < Duration::from_millis(500) { return; }
        self.last_watch = Instant::now();
        if self.read_only().is_some() { return; }
        let current = self.archive.clone();
        let changed = self.watched.iter().position(|w| Some(&w.archive) == current.as_ref() && mtime(&w.file).is_some_and(|t| Some(t) != w.mtime));
        if let Some(index) = changed { self.dialog = Dialog::Changed { index }; }
    }

    fn put_back(&mut self, index: usize) {
        let Some(w) = self.watched.get_mut(index) else { return };
        w.mtime = mtime(&w.file);
        let ch = Changes { add: vec![(w.file.clone(), w.entry.clone(), false)], ..Default::default() };
        let done = trf("Updated {}", &[&w.entry]);
        self.apply(tr("Updating"), ch, done);
    }

    // ------------------------------------------------------------ creating

    fn start_create(&mut self) {
        let mut dest = PathBuf::from(self.c_dest.trim());
        if dest.extension().is_none() { dest.set_extension(self.c_format.ext()); }
        let volume = match parse_volume(&self.c_volume) { Ok(v) => v, Err(x) => { self.message(tr("Create archive"), x); return; } };
        if dest.exists() { self.message(tr("Create archive"), trf("{} already exists.\nChoose another name, or open it and use Add.", &[&dest.display()])); return; }
        let secure = self.c_format.supports_password();
        let opts = CreateOpts {
            format: self.c_format,
            level: self.c_level,
            password: if secure { self.c_password.clone() } else { String::new() },
            method: self.c_method,
            filter: if self.c_format == Format::SevenZ { self.c_filter } else { Filter::None },
        };
        let encrypt_names = self.c_encrypt_names;
        let delete_after = self.c_delete_after;
        let sources = self.c_sources.clone();
        self.dialog = Dialog::None;
        self.spawn(tr("Creating archive"), false, move |p| {
            let items = archive::collect(&sources)?;
            let n = archive::create_from(&items, &dest, &opts, encrypt_names, p)?;
            if delete_after {
                // only after checking that the new archive reads back
                archive::test(&dest, &opts.password, p).map_err(|x| trf("Files kept, the archive failed its test: {}", &[&x]))?;
                for i in items.iter().filter(|i| !i.2) { std::fs::remove_file(&i.0).map_err(|x| format!("{}: {x}", i.0.display()))?; }
                for i in items.iter().rev().filter(|i| i.2) { let _ = std::fs::remove_dir(&i.0); }
            }
            let mut text = trf("Created {} with {} file(s)", &[&dest.display(), &n]);
            if let Some(v) = volume { text += &format!(" {}", trf("in {} volume(s)", &[&place::split_volumes(&dest, v)?])); }
            Ok(text)
        });
    }

    fn drain(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Listed(r, path) => self.listed(r, path),
                Msg::Done { title, result, reload } => {
                    self.busy = None;
                    let ok = result.is_ok();
                    match result {
                        Ok(s) => self.status = s,
                        Err(x) => {
                            self.status = trf("{} failed: {}", &[&title, &x]);
                            // a wrong password must be asked for again
                            if archive::is_password_error(&x) { self.password.clear(); }
                            if x != "Cancelled" { self.message(&trf("{} failed", &[&title]), x); }
                        }
                    }
                    // an errand that fails stays on screen to say why
                    if ok { self.job_done(); } else { self.job = None; }
                    if reload && let Some(p) = self.archive.clone() {
                        let status = std::mem::take(&mut self.status);
                        self.load(p);
                        self.status = status;
                    }
                }
                Msg::Unpacked(r) => {
                    self.busy = None;
                    match r {
                        Ok((dir, file, entry)) => self.unpacked(dir, file, entry),
                        Err(x) => self.message(tr("Cannot open"), x),
                    }
                }
                Msg::Hashes(r) => match r {
                    Ok(v) => { self.hash_result = v; self.busy = None; self.status = tr("Hashing complete").into(); }
                    Err(e) => { self.busy = None; self.status = trf("Hash failed: {}", &[&e]); }
                },
                Msg::Bench(rows) => { self.bench_result = rows; self.bench_running = false; self.busy = None; self.status = tr("Benchmark complete").into(); }
                Msg::Status(s) => self.status = s,
            }
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() { self.dropped(dropped); }
    }

    fn dropped(&mut self, paths: Vec<PathBuf>) {
        if self.dialog == Dialog::Create {
            self.c_sources.extend(paths);
        } else if self.archive.is_some() && self.read_only().is_none() {
            self.dialog = Dialog::Dropped { paths };
        } else if paths.len() == 1 && paths[0].is_file() && Format::detect(&paths[0]).is_some() {
            self.open_archive(paths[0].clone());
        } else {
            // not an archive: offer to make one
            self.c_sources = paths;
            self.dialog = Dialog::Create;
        }
    }

    fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // the fonts are only there from the frame after they are installed
        if !self.themed {
            self.themed = true;
            theme::install(&ctx);
            ctx.request_repaint();
            return;
        }
        if !self.started {
            self.started = true;
            if let Some(what) = self.initial.take() { self.launch(what); }
        }
        self.drain();
        self.handle_drops(&ctx);
        self.check_watched();
        if self.busy.is_some() || self.bench_running { ctx.request_repaint_after(Duration::from_millis(100)); }
        else if !self.watched.is_empty() { ctx.request_repaint_after(Duration::from_secs(1)); }
        self.shortcuts(&ctx);
        self.ui_main(ui);
        self.ui_dialogs(&ctx);
        self.job_abandoned();
        if self.quit { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
    }
}

/// Hand a file to the desktop's default program.
fn open_with_desktop(file: &Path) -> std::io::Result<()> {
    // tests must not start real programs
    if cfg!(test) { return Ok(()); }
    let mut child = std::process::Command::new("xdg-open").arg(file).spawn()?;
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) { self.frame(ui); }

    // the window's corners are round: nothing behind them
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] { [0.0; 4] }
}
