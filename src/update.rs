//! Changing an existing archive: add / replace, delete and rename entries.
//!
//! Zip entries and untouched 7z blocks are copied as they are (no recompression).
//! Tar archives are rewritten as a stream. The new archive is written next to the
//! old one and renamed over it only when it is complete.
use crate::archive::{self, CreateOpts, Entry, Format, Progress, Result};
use sevenz_rust2::{Archive, ArchiveEntry, ArchiveWriter, BlockDecoder, Password};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }

#[derive(Default)]
pub struct Changes {
    /// Entry names (as listed) to drop.
    pub delete: HashSet<String>,
    /// Entry name -> new name.
    pub rename: HashMap<String, String>,
    /// (source path, archive name, is_dir) to add, replacing entries of the same name.
    pub add: Vec<(PathBuf, String, bool)>,
}

fn key(name: &str) -> &str { name.trim_end_matches('/') }

/// True when `path` is `root` itself or lies inside the folder `root`.
pub fn within(path: &str, root: &str) -> bool {
    let (path, root) = (key(path), key(root));
    path.strip_prefix(root).is_some_and(|t| t.is_empty() || t.starts_with('/'))
}

impl Changes {
    /// Rename the entry `from`, or the folder `from` with everything in it.
    pub fn rename_tree(&mut self, entries: &[Entry], from: &str, to: &str) -> Result<()> {
        let (from, to) = (key(from), key(to));
        if to.is_empty() || to.starts_with('/') || to.split('/').any(|c| c == "..") {
            return Err(format!("Bad new name: {to}"));
        }
        for x in entries.iter().filter(|x| within(&x.path, from)) {
            let slash = if x.path.ends_with('/') { "/" } else { "" };
            self.rename.insert(x.path.clone(), format!("{to}{}{slash}", &key(&x.path)[from.len()..]));
        }
        Ok(())
    }

    /// Refuse renames that would give two entries one name.
    pub fn check_collisions(&self, entries: &[Entry]) -> Result<()> {
        let kept: HashSet<&str> = entries.iter().filter(|x| !self.rename.contains_key(&x.path)).map(|x| key(&x.path)).collect();
        match self.rename.values().find(|n| kept.contains(key(n))) {
            Some(n) => Err(format!("{n} already exists in the archive")),
            None => Ok(()),
        }
    }

    /// Can archives of this format be changed?
    pub fn supported(format: Format) -> bool {
        matches!(format, Format::Zip | Format::SevenZ | Format::Tar | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst)
    }

    fn replaced(&self) -> HashSet<&str> { self.add.iter().map(|a| key(&a.1)).collect() }
    fn drops(&self, replaced: &HashSet<&str>, name: &str) -> bool {
        self.delete.contains(name) || replaced.contains(key(name))
    }
    fn name_of(&self, name: &str) -> String {
        self.rename.get(name).cloned().unwrap_or_else(|| name.to_string())
    }
}

/// Apply `ch` to the archive at `path`. `o.password` opens (and re-encrypts) it.
pub fn apply(path: &Path, ch: &Changes, o: &CreateOpts, encrypt_names: bool, p: &Progress) -> Result<()> {
    let format = Format::detect(path).ok_or("Unknown archive format")?;
    let mut name = path.file_name().ok_or("bad archive name")?.to_os_string();
    name.push(format!(".tmp-{}", std::process::id()));
    let tmp = path.with_file_name(name);
    let done = match format {
        Format::Zip => zip(path, &tmp, ch, o, p),
        Format::SevenZ => sevenz(path, &tmp, ch, o, encrypt_names, p),
        Format::Tar | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst => tar(path, &tmp, format, ch, o, p),
        f => Err(format!("{} archives cannot be updated", f.ext())),
    };
    let done = done.and_then(|()| {
        if p.cancelled() { return Err("Cancelled".into()); }
        if let Ok(md) = fs::metadata(path) { let _ = fs::set_permissions(&tmp, md.permissions()); }
        fs::rename(&tmp, path).map_err(e)
    });
    if done.is_err() { let _ = fs::remove_file(&tmp); }
    done
}

fn check(p: &Progress) -> Result<()> { if p.cancelled() { Err("Cancelled".into()) } else { Ok(()) } }

fn zip(path: &Path, tmp: &Path, ch: &Changes, o: &CreateOpts, p: &Progress) -> Result<()> {
    let mut old = zip::ZipArchive::new(BufReader::new(File::open(path).map_err(e)?)).map_err(e)?;
    let mut new = zip::ZipWriter::new(BufWriter::new(File::create(tmp).map_err(e)?));
    let replaced = ch.replaced();
    for i in 0..old.len() {
        check(p)?;
        let f = old.by_index_raw(i).map_err(e)?;
        let name = f.name().map(|c| c.into_owned()).map_err(e)?;
        if ch.drops(&replaced, &name) { continue; }
        match ch.rename.get(&name) {
            Some(n) => new.raw_copy_file_rename(f, n.as_str()).map_err(e)?,
            None => new.raw_copy_file(f).map_err(e)?,
        }
    }
    for (src, name, is_dir) in &ch.add {
        check(p)?;
        p.set_current(name);
        let opts = archive::zip_options(o, src)?;
        if *is_dir {
            new.add_directory(name.as_str(), opts).map_err(e)?;
        } else {
            new.start_file(name.as_str(), opts).map_err(e)?;
            io::copy(&mut File::open(src).map_err(e)?, &mut new).map_err(e)?;
        }
    }
    new.finish().map_err(e)?.flush().map_err(e)
}

fn sevenz(path: &Path, tmp: &Path, ch: &Changes, o: &CreateOpts, encrypt_names: bool, p: &Progress) -> Result<()> {
    let pw = Password::from(o.password.as_str());
    let mut src = File::open(path).map_err(e)?;
    let old = Archive::read(&mut src, &pw).map_err(e)?;
    // a header that cannot be read without the password was encrypted: keep it that way
    let hidden = !o.password.is_empty()
        && Archive::read(&mut File::open(path).map_err(e)?, &Password::empty()).is_err();
    let mut w = ArchiveWriter::create(tmp).map_err(e)?;
    w.set_content_methods(archive::sevenz_methods(o)?);
    w.set_encrypt_header((encrypt_names || hidden) && !o.password.is_empty());

    let replaced = ch.replaced();
    let keep = |f: &ArchiveEntry| !ch.drops(&replaced, f.name());
    let renamed = |f: &ArchiveEntry| ArchiveEntry { name: ch.name_of(f.name()), ..f.clone() };

    for block in 0..old.blocks.len() {
        check(p)?;
        let members: Vec<&ArchiveEntry> = old.files.iter().zip(&old.stream_map.file_block_index)
            .filter(|(f, b)| f.has_stream && **b == Some(block))
            .map(|(f, _)| f)
            .collect();
        let kept = members.iter().filter(|f| keep(f)).count();
        if kept == 0 { continue; }
        if kept == members.len() && members.iter().all(|f| f.has_crc) {
            w.push_raw_block(&old, block, &mut src, |f| ch.name_of(f.name())).map_err(e)?;
            continue;
        }
        // part of a solid block goes away: decode it and compress the survivors again
        let mut fail = None;
        BlockDecoder::new(1, block, &old, &pw, &mut src)
            .for_each_entries(&mut |f, rd| {
                if !f.has_stream || !keep(f) {
                    io::copy(rd, &mut io::sink())?;
                    return Ok(true);
                }
                p.set_current(f.name());
                if let Err(x) = w.push_archive_entry(renamed(f), Some(rd)) {
                    fail = Some(e(x));
                    return Ok(false);
                }
                Ok(true)
            })
            .map_err(e)?;
        if let Some(x) = fail { return Err(x); }
    }
    for f in old.files.iter().filter(|f| !f.has_stream && keep(f)) {
        w.push_archive_entry::<File>(renamed(f), None).map_err(e)?;
    }
    for (path, name, is_dir) in &ch.add {
        check(p)?;
        p.set_current(name);
        let ent = archive::sevenz_entry(path, name);
        if *is_dir {
            w.push_archive_entry::<File>(ent, None).map_err(e)?;
        } else {
            w.push_archive_entry(ent, Some(BufReader::new(File::open(path).map_err(e)?))).map_err(e)?;
        }
    }
    w.finish().map_err(e)?;
    Ok(())
}

fn tar(path: &Path, tmp: &Path, format: Format, ch: &Changes, o: &CreateOpts, p: &Progress) -> Result<()> {
    let mut old = tar::Archive::new(archive::tar_source(path, format)?);
    let sink = archive::tar_sink(format, File::create(tmp).map_err(e)?, o.level.min(9))?;
    let mut new = tar::Builder::new(sink);
    new.follow_symlinks(false);
    let replaced = ch.replaced();
    for ent in old.entries().map_err(e)? {
        check(p)?;
        let mut ent = ent.map_err(e)?;
        let name = ent.path().map_err(e)?.to_string_lossy().into_owned();
        if ch.drops(&replaced, &name) { continue; }
        let target = ch.name_of(&name);
        let mut h = ent.header().clone();
        let link = ent.link_name().map_err(e)?.map(|l| l.into_owned());
        match link {
            Some(l) if h.entry_type().is_symlink() || h.entry_type().is_hard_link() => {
                // a hard link follows its target when the target is renamed
                let l = match ch.rename.get(l.to_string_lossy().as_ref()) {
                    Some(n) if h.entry_type().is_hard_link() => PathBuf::from(n),
                    _ => l,
                };
                new.append_link(&mut h, &target, l).map_err(e)?;
            }
            _ => new.append_data(&mut h, &target, &mut ent).map_err(e)?,
        }
    }
    for (src, name, is_dir) in &ch.add {
        check(p)?;
        p.set_current(name);
        if *is_dir {
            new.append_dir(key(name), src).map_err(e)?;
        } else {
            let mut h = tar::Header::new_gnu();
            h.set_metadata(&fs::metadata(src).map_err(e)?);
            new.append_data(&mut h, name, File::open(src).map_err(e)?).map_err(e)?;
        }
    }
    let mut inner = new.into_inner().map_err(e)?;
    inner.flush().map_err(e)?;
    Ok(())
}
