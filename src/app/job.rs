//! What the file manager's right-click menu asks for: do one thing, then close.
use super::{App, Dialog, default_folder};
use crate::archive::Format;
use crate::methods::{Filter, Method};
use crate::place::Overwrite;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// How the program was started.
#[derive(Debug, PartialEq)]
pub enum Launch {
    /// the ordinary window, perhaps with an archive or folder
    Window(Option<PathBuf>),
    /// the "Create Archive" window for these files
    Add(Vec<PathBuf>),
    /// pack these files next to where they are, asking nothing
    Compress(Format, Vec<PathBuf>),
    /// open an archive and ask where to extract it
    ExtractDialog(PathBuf),
    /// unpack beside each archive, or (`own_folder`) into a folder named after it
    Extract { archives: Vec<PathBuf>, own_folder: bool },
}

impl Launch {
    /// The command line, without the program's own name.
    pub fn parse(args: Vec<std::ffi::OsString>) -> Result<Self, String> {
        let mut args = args.into_iter();
        let Some(first) = args.next() else { return Ok(Launch::Window(None)) };
        let option = first.to_str().filter(|s| s.starts_with("--")).map(str::to_string);
        let Some(option) = option else { return Ok(Launch::Window(Some(first.into()))) };
        let paths: Vec<PathBuf> = args
            .skip_while(|a| a == "--")
            .map(|a| std::path::absolute(&a).map_err(|x| x.to_string()))
            .collect::<Result<_, _>>()?;
        let Some(one) = paths.first().cloned() else { return Err(format!("{option} needs at least one file")) };
        Ok(match option.as_str() {
            "--add" => Launch::Add(paths),
            "--add-7z" => Launch::Compress(Format::SevenZ, paths),
            "--add-zip" => Launch::Compress(Format::Zip, paths),
            "--extract" => Launch::ExtractDialog(one),
            "--extract-here" => Launch::Extract { archives: paths, own_folder: false },
            "--extract-to-folder" => Launch::Extract { archives: paths, own_folder: true },
            _ => return Err(format!("Unknown option {option}")),
        })
    }
}

/// The errand still being run.
pub(super) enum Job {
    /// the "Create Archive" window is the whole errand
    Add,
    Compress,
    ExtractDialog,
    Extract { left: VecDeque<PathBuf>, own_folder: bool },
}

/// What a new archive of `sources` is called, without folder or extension.
fn archive_name(sources: &[PathBuf]) -> String {
    let first = &sources[0];
    let name = if sources.len() > 1 {
        first.parent().and_then(Path::file_name)
    } else if first.is_dir() {
        first.file_name()
    } else {
        first.file_stem()
    };
    name.map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "archive".into())
}

/// Beside the sources, under a name nothing else has.
fn free_destination(sources: &[PathBuf], ext: &str) -> PathBuf {
    let dir = sources[0].parent().unwrap_or(Path::new("/"));
    let name = archive_name(sources);
    let mut dest = dir.join(format!("{name}.{ext}"));
    let mut n = 2;
    while dest.symlink_metadata().is_ok() {
        dest = dir.join(format!("{name} ({n}).{ext}"));
        n += 1;
    }
    dest
}

impl App {
    /// Start on whatever the program was launched for.
    pub(super) fn launch(&mut self, what: Launch) {
        match what {
            Launch::Window(None) => {}
            Launch::Window(Some(p)) => {
                if p.is_dir() { self.c_sources = vec![p]; self.dialog = Dialog::Create; } else { self.open_archive(p); }
            }
            Launch::Add(sources) => {
                self.c_dest = free_destination(&sources, self.c_format.ext()).display().to_string();
                self.c_sources = sources;
                self.dialog = Dialog::Create;
                self.job = Some(Job::Add);
            }
            Launch::Compress(format, sources) => {
                self.c_format = format;
                self.c_level = 5;
                self.c_method = if format == Format::Zip { Method::Deflate } else { Method::Lzma2 };
                self.c_filter = Filter::None;
                self.c_dest = free_destination(&sources, format.ext()).display().to_string();
                self.c_sources = sources;
                self.job = Some(Job::Compress);
                self.start_create();
            }
            Launch::ExtractDialog(archive) => {
                self.job = Some(Job::ExtractDialog);
                self.open_archive(archive);
            }
            Launch::Extract { archives, own_folder } => {
                let mut left: VecDeque<PathBuf> = archives.into();
                let Some(first) = left.pop_front() else { return };
                self.job = Some(Job::Extract { left, own_folder });
                self.open_archive(first);
            }
        }
    }

    /// The listing arrived: the errands that extract can go on.
    pub(super) fn job_listed(&mut self) {
        match &self.job {
            Some(Job::ExtractDialog) => self.dialog = Dialog::Extract,
            Some(Job::Extract { own_folder, .. }) => {
                let Some(archive) = self.source.clone() else { return };
                let dest = if *own_folder { default_folder(&archive) } else { archive.parent().unwrap_or(Path::new("/")).to_path_buf() };
                self.extract_to = dest.display().to_string();
                // nothing is ever replaced without having asked
                self.overwrite = Overwrite::RenameNew;
                self.start_extract();
            }
            _ => {}
        }
    }

    /// The work succeeded: go on to the next archive, or leave.
    pub(super) fn job_done(&mut self) {
        match &mut self.job {
            Some(Job::Extract { left, .. }) => match left.pop_front() {
                Some(next) => self.open_archive(next),
                None => self.quit = true,
            },
            Some(_) => self.quit = true,
            None => {}
        }
    }

    /// Leaving a window that was the whole errand ends the program.
    pub(super) fn job_abandoned(&mut self) {
        let waiting = matches!(self.job, Some(Job::Add | Job::ExtractDialog));
        if waiting && self.busy.is_none() && self.dialog == Dialog::None && (self.archive.is_none() || self.format.is_some()) {
            self.quit = true;
        }
    }

    /// Whether closing a message should bring the "Create Archive" window back.
    pub(super) fn job_is_add(&self) -> bool { matches!(self.job, Some(Job::Add)) }
}
