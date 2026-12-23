//! All pop-up windows.
use super::icons::Glyph;
use super::i18n::{self, Lang, tr, trf};
use super::theme::{self, bold, regular};
use super::widgets::{self, Kind, button, card, field, footer, row};
use super::{App, Dialog, Msg, Purpose};
use crate::archive::Progress;
use crate::bench;
use crate::hash;
use crate::place::Overwrite;
use crate::util::{fmt_time, human_size};
use eframe::egui::{self, Key, RichText};

pub(super) fn mode_name(m: Overwrite) -> &'static str {
    match m {
        Overwrite::Ask => tr("Ask before replacing"),
        Overwrite::All => tr("Replace existing files"),
        Overwrite::Skip => tr("Skip existing files"),
        Overwrite::RenameNew => tr("Keep both (rename new)"),
        Overwrite::RenameOld => tr("Keep both (rename existing)"),
    }
}

/// OK / Cancel with Enter. Returns Some(true) for OK. Escape is the dialog's own business.
fn ok_cancel(ui: &mut egui::Ui, ok: &str, kind: Kind, enabled: bool) -> Option<bool> {
    let mut r = None;
    footer(ui, |ui| {
        if button(ui, ok, kind, enabled).clicked() || (enabled && ui.input(|i| i.key_pressed(Key::Enter))) { r = Some(true); }
        if button(ui, tr("Cancel"), Kind::Secondary, true).clicked() { r = Some(false); }
    });
    r
}

/// A dialog that only has something to say.
fn notice(ctx: &egui::Context, title: &str, icon: Glyph, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let mut done = false;
    let left = widgets::dialog(ctx, title, icon, 520.0, |ui| {
        add(ui);
        footer(ui, |ui| {
            if button(ui, tr("Close"), Kind::Primary, true).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) { done = true; }
        });
    });
    left || done
}

impl App {
    /// Draw the current dialog. A dialog stays unless its code closes or replaces it.
    pub(super) fn ui_dialogs(&mut self, ctx: &egui::Context) {
        match self.dialog.clone() {
            Dialog::None => {}
            Dialog::About => {
                let done = notice(ctx, tr("About"), Glyph::Info, |ui| {
                    ui.label(RichText::new(format!("LinRAR {}", super::VERSION)).font(bold(22.0)));
                    ui.label(tr("Native Linux archive manager."));
                    ui.label(RichText::new(tr("Creates and edits 7z, zip and tar; reads many more formats.")).color(theme::TEXT_DIM));
                });
                if done { self.dialog = Dialog::None; }
            }
            Dialog::Settings => self.ui_settings(ctx),
            Dialog::Message { title, text } => {
                let done = notice(ctx, &title, Glyph::Alert, |ui| {
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| { ui.label(text); });
                });
                if done { self.dialog = if self.job_is_add() { Dialog::Create } else { Dialog::None }; }
            }
            Dialog::Password { purpose } => {
                let mut pick = None;
                let left = widgets::dialog(ctx, tr("Password required"), Glyph::Lock, 480.0, |ui| {
                    ui.label(tr("This archive is encrypted. Enter the password:"));
                    let w = ui.available_width();
                    ui.add(field(&mut self.password, w).password(true)).request_focus();
                    pick = ok_cancel(ui, tr("OK"), Kind::Primary, !self.password.is_empty());
                });
                if left { pick = Some(false); }
                match pick {
                    Some(true) => { self.dialog = Dialog::None; self.resume(purpose); }
                    Some(false) => {
                        self.dialog = Dialog::None;
                        self.password.clear();
                        self.job = None;
                        if purpose == Purpose::Open { self.close_archive(); }
                    }
                    None => {}
                }
            }
            Dialog::Extract => {
                let mut pick = None;
                let n = self.selected.len();
                let left = widgets::dialog(ctx, tr("Extract"), Glyph::Download, 620.0, |ui| {
                    ui.label(if n == 0 { tr("Extract everything").to_string() } else { trf("Extract {} selected item(s)", &[&n]) });
                    row(ui, tr("Destination"), |ui| {
                        ui.add(field(&mut self.extract_to, ui.available_width() - 114.0));
                        if button(ui, tr("Browse…"), Kind::Secondary, true).clicked()
                            && let Some(d) = rfd::FileDialog::new().pick_folder() { self.extract_to = d.display().to_string(); }
                    });
                    row(ui, tr("Existing files"), |ui| {
                        egui::ComboBox::from_id_salt("existing").width(280.0).selected_text(mode_name(self.overwrite)).show_ui(ui, |ui| {
                            for m in [Overwrite::Ask, Overwrite::All, Overwrite::Skip, Overwrite::RenameNew, Overwrite::RenameOld] {
                                ui.selectable_value(&mut self.overwrite, m, mode_name(m));
                            }
                        });
                    });
                    widgets::check(ui, &mut self.flat, tr("No paths (all files into one folder)"), true);
                    pick = ok_cancel(ui, tr("Extract"), Kind::Primary, !self.extract_to.trim().is_empty());
                });
                if left { pick = Some(false); }
                match pick {
                    Some(true) => { self.dialog = Dialog::None; self.start_extract(); }
                    Some(false) => self.dialog = Dialog::None,
                    None => {}
                }
            }
            Dialog::Conflicts { count } => {
                let mut pick = None;
                let mut cancel = false;
                let left = widgets::dialog(ctx, tr("Files already exist"), Glyph::Alert, 560.0, |ui| {
                    ui.label(trf("{} file(s) already exist in\n{}", &[&count, &self.extract_to]));
                    footer(ui, |ui| {
                        if button(ui, tr("Keep both"), Kind::Primary, true).clicked() { pick = Some(Overwrite::RenameNew); }
                        if button(ui, tr("Skip"), Kind::Secondary, true).clicked() { pick = Some(Overwrite::Skip); }
                        if button(ui, tr("Replace"), Kind::Danger, true).clicked() { pick = Some(Overwrite::All); }
                        cancel = button(ui, tr("Cancel"), Kind::Secondary, true).clicked();
                    });
                });
                if left || cancel { self.dialog = Dialog::None; }
                if let Some(m) = pick { self.dialog = Dialog::None; self.run_extract(m); }
            }
            Dialog::ConfirmDelete => {
                let mut pick = None;
                let n = self.expanded().len();
                let left = widgets::dialog(ctx, tr("Delete from archive"), Glyph::Trash, 480.0, |ui| {
                    ui.label(trf("Delete {} item(s) from the archive?\nThis cannot be undone.", &[&n]));
                    pick = ok_cancel(ui, tr("Delete"), Kind::Danger, true);
                });
                if left { pick = Some(false); }
                match pick {
                    Some(true) => { self.dialog = Dialog::None; self.delete_selected(); }
                    Some(false) => self.dialog = Dialog::None,
                    None => {}
                }
            }
            Dialog::Rename { from, mut to } => {
                let mut pick = None;
                let left = widgets::dialog(ctx, tr("Rename"), Glyph::Folder, 500.0, |ui| {
                    ui.label(trf("New name for {}:", &[&from.trim_end_matches('/')]));
                    let w = ui.available_width();
                    ui.add(field(&mut to, w)).request_focus();
                    self.dialog = Dialog::Rename { from: from.clone(), to: to.clone() };
                    pick = ok_cancel(ui, tr("Rename"), Kind::Primary, !to.trim().is_empty());
                });
                if left { pick = Some(false); }
                match pick {
                    Some(true) => { self.dialog = Dialog::None; self.rename(&from, &to); }
                    Some(false) => self.dialog = Dialog::None,
                    None => {}
                }
            }
            Dialog::NewFolder { mut name } => {
                let mut pick = None;
                let left = widgets::dialog(ctx, tr("New folder"), Glyph::Folder, 480.0, |ui| {
                    ui.label(tr("Folder name:"));
                    let w = ui.available_width();
                    ui.add(field(&mut name, w)).request_focus();
                    self.dialog = Dialog::NewFolder { name: name.clone() };
                    pick = ok_cancel(ui, tr("Create folder"), Kind::Primary, !name.trim().is_empty());
                });
                if left { pick = Some(false); }
                match pick {
                    Some(true) => { self.dialog = Dialog::None; self.new_folder(&name); }
                    Some(false) => self.dialog = Dialog::None,
                    None => {}
                }
            }
            Dialog::Dropped { paths } => {
                let (mut add, mut open, mut cancel) = (false, false, false);
                let left = widgets::dialog(ctx, tr("Dropped files"), Glyph::AddBox, 540.0, |ui| {
                    ui.label(trf("{} item(s) dropped on the open archive.", &[&paths.len()]));
                    footer(ui, |ui| {
                        add = button(ui, tr("Add to archive"), Kind::Primary, true).clicked();
                        if paths.len() == 1 && paths[0].is_file() {
                            open = button(ui, tr("Open it instead"), Kind::Secondary, true).clicked();
                        }
                        cancel = button(ui, tr("Cancel"), Kind::Secondary, true).clicked();
                    });
                });
                if left || cancel || add || open { self.dialog = Dialog::None; }
                if add { self.add_files(paths); } else if open { self.open_archive(paths[0].clone()); }
            }
            Dialog::Changed { index } => {
                let mut pick = None;
                let name = self.watched.get(index).map(|w| w.entry.clone()).unwrap_or_default();
                let left = widgets::dialog(ctx, tr("File changed"), Glyph::Alert, 500.0, |ui| {
                    ui.label(trf("{} was changed.\nUpdate it in the archive?", &[&name]));
                    pick = ok_cancel(ui, tr("Update"), Kind::Primary, true);
                });
                if left { pick = Some(false); }
                match pick {
                    Some(true) => { self.dialog = Dialog::None; self.put_back(index); }
                    Some(false) => {
                        // remember this version so we do not ask again
                        if let Some(w) = self.watched.get_mut(index) { w.mtime = super::mtime(&w.file); }
                        self.dialog = Dialog::None;
                    }
                    None => {}
                }
            }
            Dialog::ConfirmOpen { entry } => {
                let (mut open, mut cancel) = (false, false);
                let left = widgets::dialog(ctx, tr("Open a program?"), Glyph::Alert, 540.0, |ui| {
                    ui.label(trf("{}\nis a program or script. Opening files from an untrusted archive can harm your computer.", &[&entry]));
                    footer(ui, |ui| {
                        open = button(ui, tr("Open anyway"), Kind::Danger, true).clicked();
                        cancel = button(ui, tr("Cancel"), Kind::Secondary, true).clicked();
                    });
                });
                if left || cancel || open { self.dialog = Dialog::None; }
                if open { self.unpack(&entry); }
            }
            Dialog::Info(path) => {
                let Some(e) = self.entry(&path).cloned() else { self.dialog = Dialog::None; return };
                let done = notice(ctx, tr("Properties"), Glyph::Info, |ui| {
                    card(ui, "", |ui| {
                        let line = |ui: &mut egui::Ui, k: &str, v: String| {
                            ui.horizontal_top(|ui| {
                                ui.add_sized([90.0, 20.0], egui::Label::new(RichText::new(k).color(theme::TEXT_DIM)).halign(egui::Align::Min));
                                ui.add(egui::Label::new(v).wrap());
                            });
                        };
                        line(ui, tr("Path"), e.path.clone());
                        if e.is_dir {
                            let inside: Vec<_> = self.entries.iter().filter(|x| !x.is_dir && crate::update::within(&x.path, &e.path)).collect();
                            line(ui, tr("Files"), inside.len().to_string());
                            line(ui, tr("Size"), human_size(inside.iter().map(|x| x.size).sum()));
                        } else {
                            line(ui, tr("Size"), trf("{} ({} bytes)", &[&human_size(e.size), &e.size]));
                        }
                        if let Some(p) = e.packed { line(ui, tr("Packed"), human_size(p)); }
                        if let Some(c) = e.crc.filter(|_| !e.is_dir) { line(ui, tr("CRC32"), format!("{c:08X}")); }
                        if let Some(m) = e.mtime { line(ui, tr("Modified"), fmt_time(m)); }
                        if let Some(m) = e.mode { line(ui, tr("Mode"), format!("{m:o}")); }
                        line(ui, tr("Encrypted"), if e.encrypted { tr("yes") } else { tr("no") }.into());
                    });
                });
                if done { self.dialog = Dialog::None; }
            }
            Dialog::Create => self.ui_create(ctx),
            Dialog::Hashes => self.ui_hashes(ctx),
            Dialog::Bench => self.ui_bench(ctx),
        }
    }

    fn ui_settings(&mut self, ctx: &egui::Context) {
        let mut done = false;
        let mut pick = None;
        let left = widgets::dialog(ctx, tr("Settings"), Glyph::Gear, 560.0, |ui| {
            card(ui, tr("Language"), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                    let auto = trf("Automatic ({})", &[&i18n::detected().name()]);
                    if widgets::chip(ui, self.language.is_none(), &auto).clicked() { pick = Some(None); }
                    for l in Lang::ALL {
                        if widgets::chip(ui, self.language == Some(l), l.name()).clicked() { pick = Some(Some(l)); }
                    }
                });
                ui.label(RichText::new(tr("Automatic follows the language of your desktop.")).font(regular(14.0)).color(theme::TEXT_DIM));
            });
            footer(ui, |ui| { done = button(ui, tr("Close"), Kind::Primary, true).clicked(); });
        });
        if let Some(choice) = pick { self.set_language(ctx, choice); }
        if left || done { self.dialog = Dialog::None; }
    }

    pub(super) fn set_language(&mut self, ctx: &egui::Context, choice: Option<Lang>) {
        self.language = choice;
        i18n::set(choice.unwrap_or_else(i18n::detected));
        // Chinese, Japanese and Korean share characters that each draws its own way
        theme::install(ctx);
        if self.busy.is_none() { self.status = tr("Ready").into(); }
        if let Err(x) = i18n::save(choice) { self.message(tr("Settings"), x); }
    }

    fn ui_hashes(&mut self, ctx: &egui::Context) {
        let mut done = false;
        let room = ctx.content_rect().height() - 320.0;
        let left = widgets::dialog(ctx, tr("File hashes"), Glyph::Check, 760.0, |ui| {
            ui.horizontal(|ui| {
                if button(ui, tr("Add files…"), Kind::Secondary, true).clicked()
                    && let Some(v) = rfd::FileDialog::new().pick_files() { self.hash_files.extend(v); }
                if button(ui, tr("Compute"), Kind::Primary, !self.hash_files.is_empty() && self.busy.is_none()).clicked() {
                    let files = self.hash_files.clone();
                    let tx = self.tx.clone();
                    let p = Progress::default();
                    self.progress = p.clone();
                    self.busy = Some(tr("Hashing").into());
                    std::thread::spawn(move || {
                        let r: Result<Vec<_>, String> = files.iter().map(|f| hash::hash_file(f, &p)).collect();
                        let _ = tx.send(Msg::Hashes(r));
                    });
                }
                if button(ui, tr("Clear"), Kind::Secondary, true).clicked() { self.hash_files.clear(); self.hash_result.clear(); }
            });
            egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
                if self.hash_result.is_empty() {
                    card(ui, tr("FILES"), |ui| {
                        if self.hash_files.is_empty() { ui.label(RichText::new(tr("No files chosen yet.")).color(theme::TEXT_DIM)); }
                        for f in &self.hash_files { ui.add(egui::Label::new(f.display().to_string()).truncate()); }
                    });
                }
                for h in &self.hash_result {
                    card(ui, "", |ui| {
                        ui.add(egui::Label::new(RichText::new(&h.path).font(bold(16.0))).wrap());
                        ui.label(RichText::new(trf("{} bytes", &[&h.size])).color(theme::TEXT_DIM));
                        for (k, v) in [(tr("CRC32"), &h.crc32), ("MD5", &h.md5), ("SHA-1", &h.sha1), ("SHA-256", &h.sha256), ("SHA-512", &h.sha512)] {
                            ui.horizontal_top(|ui| {
                                ui.add_sized([74.0, 18.0], egui::Label::new(RichText::new(k).color(theme::TEXT_DIM)).halign(egui::Align::Min));
                                ui.add(egui::Label::new(RichText::new(v).monospace().size(14.0)).wrap());
                            });
                        }
                    });
                }
            });
            footer(ui, |ui| { done = button(ui, tr("Close"), Kind::Secondary, true).clicked(); });
        });
        if left || done { self.dialog = Dialog::None; }
    }

    fn ui_bench(&mut self, ctx: &egui::Context) {
        let mut done = false;
        let room = ctx.content_rect().height() - 340.0;
        let left = widgets::dialog(ctx, tr("Benchmark"), Glyph::Download, 660.0, |ui| {
            row(ui, tr("Data per thread"), |ui| {
                ui.add(egui::DragValue::new(&mut self.bench_mb).range(1..=1024).suffix(" MiB"));
                ui.add_space(16.0);
                ui.label(RichText::new(tr("Threads")).color(theme::TEXT_DIM));
                ui.add(egui::DragValue::new(&mut self.bench_threads).range(1..=64));
            });
            if button(ui, tr("Run benchmark"), Kind::Primary, !self.bench_running && self.busy.is_none()).clicked() {
                self.bench_running = true;
                self.busy = Some(tr("Benchmark").into());
                let (mb, th) = (self.bench_mb, self.bench_threads);
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let rows = bench::run(mb, th, |s| { let _ = tx.send(Msg::Status(s.to_string())); });
                    let _ = tx.send(Msg::Bench(rows));
                });
            }
            // the main window's status line is shaded out behind this one
            if self.bench_running { ui.horizontal(|ui| { ui.spinner(); ui.label(&self.status); }); }
            if !self.bench_result.is_empty() {
                card(ui, tr("RESULTS"), |ui| {
                    egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
                        egui::Grid::new("bench").striped(true).min_col_width(130.0).show(ui, |ui| {
                            for h in [tr("Method"), tr("Ratio %"), tr("Compress MiB/s"), tr("Decompress MiB/s")] {
                                ui.label(RichText::new(h).font(regular(14.0)).color(theme::TEXT_DIM));
                            }
                            ui.end_row();
                            for r in &self.bench_result {
                                ui.label(r.name); ui.label(format!("{:.1}", r.ratio));
                                ui.label(format!("{:.1}", r.comp_mbs)); ui.label(format!("{:.1}", r.decomp_mbs)); ui.end_row();
                            }
                        });
                    });
                });
            }
            footer(ui, |ui| { done = button(ui, tr("Close"), Kind::Secondary, true).clicked(); });
        });
        if left || done { self.dialog = Dialog::None; }
    }
}
