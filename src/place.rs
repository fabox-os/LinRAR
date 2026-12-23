//! Extraction with overwrite rules, and split volumes. Shared by the GUI and the CLI.
//!
//! Files are unpacked into a private folder first and then moved into place one by one.
use crate::archive::{self, Entry, Progress, Result};
use crate::util::safe_join;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Overwrite { Ask, All, Skip, RenameNew, RenameOld }

/// The answer to "replace this file?".
#[derive(Clone, Copy, Debug)]
pub struct Answer {
    pub mode: Overwrite,
    /// apply the same to the files that follow
    pub always: bool,
}

/// Called for each file that already exists when the mode is [`Overwrite::Ask`].
pub type Resolve<'a> = dyn FnMut(&Path, &fs::Metadata, &fs::Metadata) -> Result<Answer> + 'a;

/// A resolver for callers that never use [`Overwrite::Ask`].
pub fn replace_all(_: &Path, _: &fs::Metadata, _: &fs::Metadata) -> Result<Answer> {
    Ok(Answer { mode: Overwrite::All, always: true })
}

/// A temporary folder, removed on drop.
pub struct TempDir(PathBuf);
impl TempDir {
    pub fn new(parent: &Path) -> Result<TempDir> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let d = parent.join(format!(".linrar-{}-{n}-{t}.tmp", std::process::id()));
        fs::create_dir(&d).map_err(|x| format!("{}: {x}", d.display()))?;
        // the contents may come from an encrypted archive
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&d, fs::Permissions::from_mode(0o700));
        }
        Ok(TempDir(d))
    }
    pub fn path(&self) -> &Path { &self.0 }
}
impl Drop for TempDir {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

/// `name` with `_1`, `_2`, ... before the extension, whichever is free.
fn free_name(path: &Path) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    (1..).map(|i| path.with_file_name(format!("{stem}_{i}{ext}"))).find(|p| fs::symlink_metadata(p).is_err()).unwrap()
}

struct Mover<'a, 'b> {
    mode: Overwrite,
    flat: bool,
    resolve: &'a mut Resolve<'b>,
    moved: usize,
}

impl Mover<'_, '_> {
    fn tree(&mut self, from: &Path, to: &Path) -> Result<()> {
        let mut kids: Vec<_> = fs::read_dir(from).map_err(e)?.collect::<io::Result<_>>().map_err(e)?;
        kids.sort_by_key(|k| k.file_name());
        for k in kids {
            let src = k.path();
            // symlink_metadata: a link from the archive is moved as a link, never followed
            let md = fs::symlink_metadata(&src).map_err(e)?;
            let dst = to.join(k.file_name());
            if !md.is_dir() {
                self.file(&src, dst)?;
            } else if self.flat {
                // 7-Zip's `e` still makes the folders, all side by side
                let _ = fs::create_dir(&dst);
                self.tree(&src, to)?;
            } else if fs::symlink_metadata(&dst).is_err() {
                self.moved += count_files(&src);
                fs::rename(&src, &dst).map_err(|x| format!("{}: {x}", dst.display()))?;
            } else if dst.is_dir() {
                self.tree(&src, &dst)?;
            } else {
                return Err(format!("{}: a file is in the way of a folder", dst.display()));
            }
        }
        Ok(())
    }

    fn file(&mut self, src: &Path, mut dst: PathBuf) -> Result<()> {
        if let Ok(old) = fs::symlink_metadata(&dst) {
            if old.is_dir() { return Err(format!("{}: a folder is in the way of a file", dst.display())); }
            let mut mode = self.mode;
            if mode == Overwrite::Ask {
                let a = (self.resolve)(&dst, &old, &fs::symlink_metadata(src).map_err(e)?)?;
                mode = a.mode;
                if a.always { self.mode = a.mode; }
            }
            match mode {
                Overwrite::Skip => return Ok(()),
                Overwrite::RenameNew => dst = free_name(&dst),
                Overwrite::RenameOld => fs::rename(&dst, free_name(&dst)).map_err(e)?,
                Overwrite::All | Overwrite::Ask => {}
            }
        }
        fs::rename(src, &dst).map_err(|x| format!("{}: {x}", dst.display()))?;
        self.moved += 1;
        Ok(())
    }
}

fn count_files(dir: &Path) -> usize {
    let Ok(rd) = fs::read_dir(dir) else { return 0 };
    rd.flatten().map(|k| if k.file_type().is_ok_and(|t| t.is_dir()) { count_files(&k.path()) } else { 1 }).sum()
}

/// Extract into `dest`, applying `mode` to files that exist. Returns the number of files written.
#[allow(clippy::too_many_arguments)]
pub fn extract(
    archive: &Path, dest: &Path, password: &str, selected: Option<&HashSet<String>>,
    mode: Overwrite, flat: bool, p: &Progress, resolve: &mut Resolve<'_>,
) -> Result<usize> {
    fs::create_dir_all(dest).map_err(|x| format!("{}: {x}", dest.display()))?;
    // inside `dest`, so the final moves are renames on the same filesystem
    let stage = TempDir::new(dest)?;
    archive::extract(archive, stage.path(), password, selected, true, false, p)?;
    let mut m = Mover { mode, flat, resolve, moved: 0 };
    m.tree(stage.path(), dest)?;
    Ok(m.moved)
}

/// How many of the files to be extracted already exist in `dest`.
pub fn conflicts(entries: &[Entry], selected: Option<&HashSet<String>>, dest: &Path, flat: bool) -> usize {
    entries.iter()
        .filter(|x| !x.is_dir && selected.is_none_or(|s| s.contains(&x.path)))
        .filter_map(|x| {
            if flat { safe_join(dest, Path::new(&x.path).file_name()?.to_str()?) } else { safe_join(dest, &x.path) }
        })
        .filter(|p| fs::symlink_metadata(p).is_ok_and(|m| !m.is_dir()))
        .count()
}

/// Cut `path` into `path.001`, `path.002`, ... of at most `size` bytes; returns how many.
pub fn split_volumes(path: &Path, size: u64) -> Result<usize> {
    if size == 0 { return Err("The volume size cannot be zero".into()); }
    let mut src = File::open(path).map_err(e)?;
    let n = src.metadata().map_err(e)?.len().div_ceil(size).max(1);
    if n > 999 { return Err("Too many volumes; use a larger volume size".into()); }
    for i in 1..=n {
        let mut name = path.as_os_str().to_os_string();
        name.push(format!(".{i:03}"));
        let mut out = File::create(&name).map_err(e)?;
        io::copy(&mut (&mut src).take(size), &mut out).map_err(e)?;
    }
    fs::remove_file(path).map_err(e)?;
    Ok(n as usize)
}

/// `name.7z.001`, `.002`, ... joined back into `name.7z` in a temporary folder.
/// None when `first` is not the first volume of an archive.
pub fn join_volumes(first: &Path) -> Result<Option<(TempDir, PathBuf)>> {
    let name = first.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(base) = name.strip_suffix(".001") else { return Ok(None) };
    // only when what is inside is an archive by name; a lone split file is extracted as is
    if !["7z", "zip"].iter().any(|x| base.to_lowercase().ends_with(&format!(".{x}"))) { return Ok(None); }
    let tmp = TempDir::new(&std::env::temp_dir())?;
    let joined = tmp.path().join(base);
    let mut out = File::create(&joined).map_err(e)?;
    for i in 1.. {
        let part = first.with_file_name(format!("{base}.{i:03}"));
        if !part.exists() { break; }
        io::copy(&mut File::open(&part).map_err(e)?, &mut out).map_err(e)?;
    }
    Ok(Some((tmp, joined)))
}
