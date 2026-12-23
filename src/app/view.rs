//! The main window: menu, toolbar, file table, status bar and keyboard shortcuts.
use super::icons::{self, Glyph};
use super::i18n::{self, Lang, tr, trf};
use super::theme::{self, bold, regular};
use super::{App, Dialog, Sort};
use crate::place::Overwrite;
use crate::util::{fmt_time, human_size};
use eframe::egui::{self, Align2, Color32, CornerRadius, Key, Modifiers, Popup, Rect, Response, RichText, Sense, Stroke, StrokeKind, ViewportCommand, pos2, vec2};

#[derive(Clone, Copy)]
enum Act { Open, Extract, Test, Rename, Delete, Info, CopyName }

impl App {
    pub(super) fn ui_main(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let full = ctx.content_rect();
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false));
        paint_background(ui.painter(), full, maximized);
        self.ui_title_bar(ui, full, maximized);
        self.ui_menu(ui, full);
        self.ui_toolbar(ui, full);
        self.ui_extract_row(ui, full);
        self.ui_panel(ui, full);
        self.ui_status(ui, full);
        if !maximized { resize_edges(&ctx, full); }
    }

    fn pick_archive(&mut self) {
        if let Some(p) = rfd::FileDialog::new().pick_file() { self.open_archive(p); }
    }

    fn pick_and_add(&mut self, folder: bool) {
        let picked = if folder {
            rfd::FileDialog::new().pick_folder().map(|d| vec![d])
        } else {
            rfd::FileDialog::new().pick_files()
        };
        if let Some(p) = picked { self.add_files(p); }
    }

    fn act(&mut self, ctx: &egui::Context, a: Act) {
        match a {
            Act::Open => { if let Some(x) = self.only_selected() { self.view_entry(&x.path); } }
            Act::Extract => self.start_extract_dialog(),
            Act::Test => self.start_test(),
            Act::Rename => {
                if self.editable() && let Some(x) = self.only_selected() {
                    let path = x.path.trim_end_matches('/');
                    let name = path.rsplit('/').next().unwrap_or(path).to_string();
                    self.dialog = Dialog::Rename { from: x.path.clone(), to: name };
                }
            }
            Act::Delete => { if self.editable() && !self.selected.is_empty() { self.dialog = Dialog::ConfirmDelete; } }
            Act::Info => { if let Some(x) = self.only_selected() { self.dialog = Dialog::Info(x.path); } }
            Act::CopyName => {
                let mut names: Vec<&str> = self.selected.iter().map(|s| s.as_str()).collect();
                names.sort();
                ctx.copy_text(names.join("\n"));
            }
        }
    }

    fn start_extract_dialog(&mut self) {
        if self.archive.is_some() && self.busy.is_none() { self.dialog = Dialog::Extract; }
    }

    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        // while a dialog is up or a text box has the keyboard, keys belong to it
        if self.dialog != Dialog::None || ctx.egui_wants_keyboard_input() || Popup::is_any_open(ctx) { return; }
        let key = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if key(Modifiers::COMMAND, Key::F) { ctx.memory_mut(|m| m.request_focus(egui::Id::unique(SEARCH_ID))); }
        if key(Modifiers::COMMAND, Key::O) { self.pick_archive(); }
        if key(Modifiers::COMMAND, Key::N) { self.dialog = Dialog::Create; }
        if self.archive.is_none() { return; }
        if key(Modifiers::COMMAND, Key::A) {
            self.selected = self.visible_entries().into_iter().map(|i| self.entries[i].path.clone()).collect();
        }
        if key(Modifiers::NONE, Key::Escape) { self.selected.clear(); }
        if key(Modifiers::NONE, Key::Backspace) { self.go_up(); }
        if key(Modifiers::NONE, Key::Enter) || key(Modifiers::NONE, Key::F3) { self.act(ctx, Act::Open); }
        if key(Modifiers::NONE, Key::F2) { self.act(ctx, Act::Rename); }
        if key(Modifiers::NONE, Key::F5) { self.act(ctx, Act::Extract); }
        if key(Modifiers::NONE, Key::F7) && self.editable() { self.dialog = Dialog::NewFolder { name: String::new() }; }
        if key(Modifiers::NONE, Key::Delete) { self.act(ctx, Act::Delete); }
        if key(Modifiers::ALT, Key::Enter) { self.act(ctx, Act::Info); }
    }

    pub(super) fn visible_entries(&self) -> Vec<usize> {
        let f = self.filter.to_lowercase();
        let mut idx: Vec<usize> = (0..self.entries.len())
            .filter(|&i| {
                let e = &self.entries[i];
                if !f.is_empty() {
                    return (self.search_all || e.path.starts_with(&self.cwd)) && e.path.to_lowercase().contains(&f);
                }
                // folder view: only immediate children of cwd
                let rest = match e.path.strip_prefix(&self.cwd) { Some(r) => r, None => return false };
                let rest = rest.trim_end_matches('/');
                !rest.is_empty() && !rest.contains('/')
            })
            .collect();
        let ents = &self.entries;
        idx.sort_by(|&a, &b| {
            let (x, y) = (&ents[a], &ents[b]);
            // directories first
            y.is_dir.cmp(&x.is_dir).then_with(|| {
                let ord = match self.sort {
                    Sort::Name => x.path.to_lowercase().cmp(&y.path.to_lowercase()),
                    Sort::Size => x.size.cmp(&y.size),
                    Sort::Packed => x.packed.unwrap_or(0).cmp(&y.packed.unwrap_or(0)),
                    Sort::Mtime => x.mtime.unwrap_or(0).cmp(&y.mtime.unwrap_or(0)),
                };
                if self.sort_asc { ord } else { ord.reverse() }
            })
        });
        idx
    }

    fn ui_title_bar(&mut self, ui: &mut egui::Ui, full: Rect, maximized: bool) {
        let ctx = ui.ctx().clone();
        let bar = Rect::from_min_max(full.min, pos2(full.right(), 58.0));
        let drag = ui.interact(bar, egui::Id::unique("titlebar"), Sense::click_and_drag());
        if drag.double_clicked() { ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized)); }
        else if drag.drag_started_by(egui::PointerButton::Primary) { ctx.send_viewport_cmd(ViewportCommand::StartDrag); }
        icons::logo(ui, Rect::from_center_size(pos2(50.0, 29.0), vec2(48.0, 48.0)));
        let p = ui.painter();
        p.text(pos2(87.0, 30.0), Align2::LEFT_CENTER, "LinRAR", bold(25.0), theme::TEXT);
        hline(p, full, 58.5, theme::LINE);
        let w = full.right();
        for (x, g, label, size) in [
            (w - 196.0, Glyph::Minimize, tr("Minimize"), 16.0),
            (w - 129.0, Glyph::Maximize, tr("Maximize"), 19.0),
            (w - 63.0, Glyph::Close, tr("Close window"), 17.0),
        ] {
            let r = Rect::from_min_size(pos2(x, 10.0), vec2(50.0, 38.0));
            let resp = hit(ui, r, label, true);
            let fill = if !resp.hovered() { theme::WINBUTTON } else if g as u8 == Glyph::Close as u8 { Color32::from_rgb(0xb8, 0x33, 0x44) } else { theme::TILE_HOVER };
            ui.painter().rect_filled(r, CornerRadius::same(10), fill);
            icons::glyph(ui.painter(), g, r.center(), size, 2.0, theme::TEXT);
            if resp.clicked() {
                ctx.send_viewport_cmd(match g {
                    Glyph::Minimize => ViewportCommand::Minimized(true),
                    Glyph::Maximize => ViewportCommand::Maximized(!maximized),
                    _ => ViewportCommand::Close,
                });
            }
        }
    }

    fn ui_menu(&mut self, ui: &mut egui::Ui, full: Rect) {
        let ctx = ui.ctx().clone();
        ui.painter().rect_filled(Rect::from_min_max(pos2(full.left(), 59.0), pos2(full.right(), 101.0)), CornerRadius::ZERO, theme::BAR);
        hline(ui.painter(), full, 101.5, theme::LINE);
        let has = self.archive.is_some() && self.busy.is_none();
        let edit = self.editable();
        let one = self.selected.len() == 1;
        let some = !self.selected.is_empty();
        let item = |ui: &mut egui::Ui, on: bool, text: &str, key: &str| {
            let clicked = ui.add_enabled(on, egui::Button::new(text).shortcut_text(key).frame_when_inactive(false)).clicked();
            if clicked { ui.close(); }
            clicked
        };

        // where the text starts and where the arrow is centred
        let mut places = [(tr("File"), 31.0, 73.0), (tr("Edit"), 104.0, 149.0), (tr("Commands"), 191.0, 294.0), (tr("Help"), 338.0, 390.0)];
        if i18n::lang() != Lang::En {
            let mut next = 31.0;
            for (label, x, arrow) in &mut places {
                *x = next;
                *arrow = next + text_width(ui, label, 16.8) + 16.0;
                next = *arrow + 36.0;
            }
        }
        let buttons: Vec<Response> = places
            .into_iter()
            .map(|(label, x, arrow)| {
                let r = Rect::from_min_max(pos2(x - 10.0, 65.0), pos2(arrow + 14.0, 96.0));
                let resp = hit(ui, r, label, true);
                let open = Popup::is_id_open(&ctx, Popup::default_response_id(&resp));
                if resp.hovered() || open { ui.painter().rect_filled(r, CornerRadius::same(7), theme::TILE_HOVER); }
                ui.painter().text(pos2(x, 79.0), Align2::LEFT_CENTER, label, regular(16.8), theme::TEXT);
                icons::glyph(ui.painter(), Glyph::ChevronDown, pos2(arrow, 81.0), 16.0, 2.0, theme::TEXT);
                resp
            })
            .collect();
        // with one menu open, pointing at another switches to it
        let ids: Vec<egui::Id> = buttons.iter().map(Popup::default_response_id).collect();
        if ids.iter().any(|&id| Popup::is_id_open(&ctx, id))
            && let Some(i) = buttons.iter().position(|b| b.hovered())
            && !buttons[i].clicked()
            && !Popup::is_id_open(&ctx, ids[i]) {
            Popup::open_id(&ctx, ids[i]);
        }

        Popup::menu(&buttons[0]).show(|ui| {
            ui.set_min_width(230.0);
            if item(ui, true, tr("Open archive…"), "Ctrl+O") { self.pick_archive(); }
            if item(ui, true, tr("New archive…"), "Ctrl+N") { self.dialog = Dialog::Create; }
            if item(ui, has, tr("Close archive"), "") { self.close_archive(); }
            ui.separator();
            if item(ui, true, tr("Settings…"), "") { self.dialog = Dialog::Settings; }
            if item(ui, true, tr("Quit"), "") { ui.ctx().send_viewport_cmd(ViewportCommand::Close); }
        });
        Popup::menu(&buttons[1]).show(|ui| {
            ui.set_min_width(230.0);
            if item(ui, edit, tr("Add files…"), "") { self.pick_and_add(false); }
            if item(ui, edit, tr("Add folder…"), "") { self.pick_and_add(true); }
            if item(ui, edit, tr("New folder…"), "F7") { self.dialog = Dialog::NewFolder { name: String::new() }; }
            ui.separator();
            if item(ui, edit && one, tr("Rename…"), "F2") { self.act(ui.ctx(), Act::Rename); }
            if item(ui, edit && some, tr("Delete…"), "Del") { self.act(ui.ctx(), Act::Delete); }
            ui.separator();
            if item(ui, has, tr("Select all"), "Ctrl+A") {
                self.selected = self.visible_entries().into_iter().map(|i| self.entries[i].path.clone()).collect();
            }
            if item(ui, some, tr("Copy names"), "") { self.act(ui.ctx(), Act::CopyName); }
        });
        Popup::menu(&buttons[2]).show(|ui| {
            ui.set_min_width(230.0);
            if item(ui, has && one, tr("Open"), "Enter") { self.act(ui.ctx(), Act::Open); }
            if item(ui, has, tr("Extract…"), "F5") { self.start_extract_dialog(); }
            if item(ui, has, tr("Test"), "") { self.start_test(); }
            if item(ui, has && one, tr("Properties"), "Alt+Enter") { self.act(ui.ctx(), Act::Info); }
            ui.separator();
            if item(ui, true, tr("File hashes…"), "") { self.dialog = Dialog::Hashes; }
            if item(ui, true, tr("Benchmark…"), "") { self.dialog = Dialog::Bench; }
        });
        Popup::menu(&buttons[3]).show(|ui| {
            ui.set_min_width(160.0);
            if item(ui, true, tr("About"), "") { self.dialog = Dialog::About; }
            ui.menu_button(tr("Language"), |ui| {
                ui.set_min_width(180.0);
                let auto = trf("Automatic ({})", &[&i18n::detected().name()]);
                let choices = std::iter::once((None, auto)).chain(Lang::ALL.into_iter().map(|l| (Some(l), l.name().to_string())));
                for (choice, name) in choices {
                    if ui.radio(self.language == choice, name).clicked() {
                        self.set_language(ui.ctx(), choice);
                        ui.close();
                    }
                }
            });
        });
    }

    fn ui_toolbar(&mut self, ui: &mut egui::Ui, full: Rect) {
        let ctx = ui.ctx().clone();
        let open = self.archive.is_some();
        let has = open && self.busy.is_none();
        let edit = self.editable();
        let some = !self.selected.is_empty();
        let why = self.read_only().unwrap_or(tr("Another operation is running"));
        let need = tr("Open an archive first");
        // label, icon, left, right, usable, why not
        let tiles = [
            ("Open", Glyph::Folder, 30.0, 120.0, true, ""),
            ("New", Glyph::Plus, 130.0, 215.0, true, ""),
            ("Add", Glyph::AddBox, 226.0, 317.0, edit, why),
            ("Extract", Glyph::Download, 327.0, 409.0, has, need),
            ("Test", Glyph::Check, 419.0, 499.0, has, need),
            ("Delete", Glyph::Trash, 509.0, 589.0, edit && some, if edit { tr("Select something first") } else { why }),
        ];
        // longer words need wider tiles; `next` is where the following one may start
        let mut next: f32 = 30.0;
        for (label, g, left, right, usable, why) in tiles {
            let shown = tr(label);
            let (left, right) = if i18n::lang() == Lang::En {
                (left, right)
            } else {
                (next, next + (text_width(ui, shown, 15.0) + 18.0).max(right - left))
            };
            next = right + 10.0;
            let r = Rect::from_min_max(pos2(left, 121.0), pos2(right, 184.0));
            let resp = hit(ui, r, shown, usable);
            let primary = label == "Open";
            let fill = match (primary, resp.hovered() && usable) {
                (true, false) => theme::ACCENT,
                (true, true) => theme::ACCENT_HOVER,
                (false, false) => theme::TILE,
                (false, true) => theme::TILE_HOVER,
            };
            // before anything is open the toolbar looks its normal self; afterwards it shows what applies
            let color = if usable || !open { theme::TEXT } else { theme::TEXT.gamma_multiply(0.35) };
            let p = ui.painter();
            p.rect_filled(r, CornerRadius::same(10), fill);
            icons::glyph(p, g, pos2(r.center().x, 141.5), 25.0, 2.2, color);
            p.text(pos2(r.center().x, 167.0), Align2::CENTER_CENTER, shown, regular(15.0), color);
            let clicked = resp.clicked();
            if !usable {
                if clicked { self.status = if open { why } else { need }.into(); }
                if open { resp.on_hover_text(why); }
                continue;
            }
            if !clicked { continue; }
            match label {
                "Open" => self.pick_archive(),
                "New" => self.dialog = Dialog::Create,
                "Add" => self.pick_and_add(false),
                "Extract" => self.start_extract(),
                "Test" => self.start_test(),
                _ => self.act(&ctx, Act::Delete),
            }
        }

        // the right-hand group stays against the right edge; narrow windows shrink the two boxes
        let w = full.right();
        let short = (1317.0 - w).max(0.0);
        let search_cut = short.min(102.0);
        let password_cut = (short - search_cut).clamp(0.0, 72.0);
        // in the design the tiles end at 589 and the two captions are these wide
        let shift = next - 10.0 - 589.0;
        let caption = text_width(ui, tr("Search in:"), 17.5);
        let password = text_width(ui, tr("Password:"), 17.5).max(83.0);
        let extra = password - 83.0;
        let left = 634.0 + shift;
        let search = Rect::from_min_max(pos2(left, 126.0), pos2((w - 351.0 - password_cut - extra).max(left + 190.0), 172.0));
        let lock_x = w - 301.0 - extra + (password_cut - (short - search_cut - password_cut).max(0.0)).max(0.0);
        vline(ui.painter(), 612.5 + shift);
        vline(ui.painter(), lock_x - 31.0);

        ui.painter().rect(search, CornerRadius::same(10), theme::SEARCH, Stroke::new(1.0, theme::LINE_STRONG), StrokeKind::Inside);
        icons::glyph(ui.painter(), Glyph::Search, pos2(left + 24.0, 149.0), 24.0, 2.1, theme::TEXT);
        // a narrow window drops the caption so that the box keeps room for its text
        // room for the caption, the longer of the two choices and the arrow
        let choice = text_width(ui, tr("All folders"), 17.5).max(text_width(ui, tr("Current folder"), 17.5));
        let labelled = search.width() >= (46.0 + caption + 14.0 + choice + 26.0 + 44.0).max(217.0 + caption);
        if labelled { ui.painter().text(pos2(left + 46.0, 149.0), Align2::LEFT_CENTER, tr("Search in:"), regular(17.5), theme::TEXT_DIM); }
        let pill = Rect::from_min_max(pos2(left + if labelled { 46.0 + caption + 14.0 } else { 44.0 }, 132.0), pos2(search.right() - 44.0, 166.0));
        ui.painter().rect_filled(pill, CornerRadius::same(9), theme::PILL);
        let scope = if self.search_all { tr("All folders") } else { tr("Current folder") };
        text_field(ui, pill.shrink2(vec2(13.0, 0.0)), egui::Id::unique(SEARCH_ID), &mut self.filter, scope, false, theme::TEXT);
        let arrow = Rect::from_min_max(pos2(search.right() - 40.0, 132.0), pos2(search.right() - 4.0, 166.0));
        let arrow_resp = hit(ui, arrow, tr("Search scope"), true);
        if arrow_resp.hovered() { ui.painter().rect_filled(arrow, CornerRadius::same(8), theme::TILE_HOVER); }
        icons::glyph(ui.painter(), Glyph::ChevronDown, pos2(search.right() - 19.0, 150.0), 17.0, 2.1, theme::TEXT);
        Popup::menu(&arrow_resp).show(|ui| {
            ui.selectable_value(&mut self.search_all, true, tr("All folders"));
            ui.selectable_value(&mut self.search_all, false, tr("Current folder"));
        });

        icons::glyph(ui.painter(), Glyph::Lock, pos2(lock_x, 148.5), 25.0, 2.0, theme::TEXT);
        ui.painter().text(pos2(lock_x + 20.0, 149.0), Align2::LEFT_CENTER, tr("Password:"), regular(17.5), theme::TEXT);
        let pw = Rect::from_min_max(pos2(lock_x + 30.0 + password, 128.0), pos2(w - 26.0, 170.0));
        ui.painter().rect(pw, CornerRadius::same(10), theme::PASSWORD, Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
        text_field(ui, pw.shrink2(vec2(12.0, 0.0)), egui::Id::unique("password"), &mut self.password, "", true, theme::TEXT);

    }

    fn ui_extract_row(&mut self, ui: &mut egui::Ui, full: Rect) {
        let w = full.right();
        ui.painter().text(pos2(31.0, 229.0), Align2::LEFT_CENTER, tr("Extract to:"), regular(19.0), theme::TEXT);
        let start = (31.0 + text_width(ui, tr("Extract to:"), 19.0) + 18.0).max(140.0);
        let input = Rect::from_min_max(pos2(start, 209.0), pos2(w - 94.0, 249.0));
        ui.painter().rect(input, CornerRadius::same(10), theme::INPUT, Stroke::new(1.0, theme::INPUT_LINE), StrokeKind::Inside);
        let text = Rect::from_min_max(input.min + vec2(12.0, 0.0), input.max - vec2(56.0, 0.0));
        text_field(ui, text, egui::Id::unique("extract_to"), &mut self.extract_to, "", false, theme::TEXT);
        let browse = Rect::from_center_size(pos2(w - 126.0, 229.0), vec2(40.0, 34.0));
        let resp = hit(ui, browse, tr("Choose folder"), true);
        if resp.hovered() { ui.painter().rect_filled(browse, CornerRadius::same(8), theme::TILE_HOVER); }
        icons::glyph(ui.painter(), Glyph::Folder, browse.center(), 26.0, 2.0, theme::TEXT);
        if resp.clicked() && let Some(d) = rfd::FileDialog::new().pick_folder() { self.extract_to = d.display().to_string(); }

        let more = Rect::from_min_max(pos2(w - 80.0, 209.0), pos2(w - 27.0, 249.0));
        let resp = hit(ui, more, tr("Extraction options"), true);
        let fill = if resp.hovered() { theme::TILE_HOVER } else { theme::TILE };
        ui.painter().rect(more, CornerRadius::same(10), fill, Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
        icons::glyph(ui.painter(), Glyph::Dots, more.center(), 22.0, 2.0, theme::TEXT);
        Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_min_width(260.0);
            for m in [Overwrite::Ask, Overwrite::All, Overwrite::Skip, Overwrite::RenameNew, Overwrite::RenameOld] {
                ui.radio_value(&mut self.overwrite, m, super::dialogs::mode_name(m));
            }
            ui.separator();
            ui.checkbox(&mut self.flat, tr("No paths (all files into one folder)"));
            ui.separator();
            let has = self.archive.is_some() && self.busy.is_none();
            if ui.add_enabled(has, egui::Button::new(tr("Extract with options…"))).clicked() {
                self.start_extract_dialog();
                ui.close();
            }
        });
    }

    /// The rounded panel with the location bar and, below it, the files.
    fn ui_panel(&mut self, ui: &mut egui::Ui, full: Rect) {
        let panel = Rect::from_min_max(pos2(12.0, 269.0), pos2(full.right() - 12.0, full.bottom() - 63.0));
        ui.painter().rect_filled(panel, CornerRadius::same(14), theme::PANEL);
        let bar = Rect::from_min_max(panel.min, pos2(panel.right(), 323.0));
        ui.painter().rect(bar, CornerRadius::same(14), theme::PATHBAR, Stroke::new(1.0, theme::LINE), StrokeKind::Inside);

        let up = Rect::from_min_max(pos2(28.0, 279.0), pos2(77.0, 315.0));
        let can_up = !self.cwd.is_empty() || !self.parents.is_empty();
        let resp = hit(ui, up, tr("Up"), can_up);
        ui.painter().rect_filled(up, CornerRadius::same(9), if can_up && resp.hovered() { theme::TILE_HOVER } else { theme::UP });
        let color = if can_up || self.archive.is_none() { theme::TEXT } else { theme::TEXT.gamma_multiply(0.35) };
        icons::glyph(ui.painter(), Glyph::ArrowUp, up.center(), 20.0, 2.0, color);
        if can_up && resp.clicked() { self.go_up(); }

        let name = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut text = match &self.archive {
            None => tr("(no archive)").to_string(),
            Some(a) if self.parents.is_empty() => format!("{} / {}", a.display(), self.cwd),
            Some(a) => {
                let mut chain = vec![self.parents[0].archive.display().to_string()];
                chain.extend(self.parents.iter().skip(1).map(|p| name(&p.archive)));
                chain.push(name(a));
                format!("{} / {}", chain.join(" > "), self.cwd)
            }
        };
        if self.archive.is_some() && self.format.is_some() && self.read_only().is_some() { text = format!("{text}  {}", tr("(read-only)")); }
        ui.painter_at(bar.shrink(8.0)).text(pos2(96.0, 296.0), Align2::LEFT_CENTER, text, regular(19.0), theme::TEXT);

        let body = Rect::from_min_max(pos2(panel.left() + 8.0, 326.0), pos2(panel.right() - 8.0, panel.bottom() - 6.0));
        if self.archive.is_none() {
            // placed relative to the middle of the panel
            let c = pos2(full.center().x, (body.top() + body.bottom()) / 2.0 + 1.0);
            let c = pos2(c.x, c.y.max(body.top() + 140.0));
            let p = ui.painter_at(body);
            icons::open_box(&p, pos2(c.x + 0.4, c.y - 131.5));
            p.text(pos2(c.x + 1.0, c.y + 13.0), Align2::CENTER_CENTER, tr("Open an archive (File > Open) or drop one here."), bold(23.8), theme::TEXT);
            p.text(pos2(c.x, c.y + 53.0), Align2::CENTER_CENTER, tr("Drop other files here to create a new archive."), regular(22.5), theme::TEXT_DIM);
            return;
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            ui.set_clip_rect(body);
            self.ui_table(ui);
        });
    }

    /// Click selects one row, Ctrl+click toggles, Shift+click selects a range.
    fn click_row(&mut self, rows: &[usize], at: usize, mods: Modifiers) {
        let path = self.entries[rows[at]].path.clone();
        let anchor = self.anchor.as_ref().and_then(|a| rows.iter().position(|&i| &self.entries[i].path == a));
        if mods.shift && let Some(from) = anchor {
            if !mods.command { self.selected.clear(); }
            for &i in &rows[from.min(at)..=from.max(at)] { self.selected.insert(self.entries[i].path.clone()); }
            return;
        }
        if mods.command {
            if !self.selected.remove(&path) { self.selected.insert(path.clone()); }
        } else {
            self.selected.clear();
            self.selected.insert(path.clone());
        }
        self.anchor = Some(path);
    }

    fn ui_table(&mut self, ui: &mut egui::Ui) {
        let rows = self.visible_entries();
        let has = self.busy.is_none();
        let edit = self.editable();
        let mut clicked: Option<(usize, Modifiers)> = None;
        let mut open: Option<String> = None;
        let mut secondary: Option<usize> = None;
        let mut action: Option<Act> = None;
        let mut toggle: Option<(String, bool)> = None;
        let mut sort_click: Option<Sort> = None;

        egui_extras::TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .column(egui_extras::Column::exact(28.0))
            .column(egui_extras::Column::remainder().at_least(200.0).clip(true))
            .column(egui_extras::Column::initial(130.0).clip(true))
            .column(egui_extras::Column::initial(130.0).clip(true))
            .column(egui_extras::Column::initial(210.0).clip(true))
            .column(egui_extras::Column::exact(56.0))
            .header(32.0, |mut h| {
                h.col(|_| {});
                for (label, s) in [(tr("Name"), Sort::Name), (tr("Size"), Sort::Size), (tr("Packed"), Sort::Packed), (tr("Modified"), Sort::Mtime)] {
                    h.col(|ui| {
                        let txt = if self.sort == s { format!("{label} {}", if self.sort_asc { "^" } else { "v" }) } else { label.into() };
                        if ui.add(egui::Button::new(RichText::new(txt).strong()).frame(false)).clicked() { sort_click = Some(s); }
                    });
                }
                h.col(|ui| { ui.centered_and_justified(|ui| ui.strong(tr("Enc"))); });
            })
            .body(|body| {
                body.rows(28.0, rows.len(), |mut row| {
                    let at = row.index();
                    let e = &self.entries[rows[at]];
                    let is_sel = self.selected.contains(&e.path);
                    row.set_selected(is_sel);
                    row.col(|ui| {
                        let mut c = is_sel;
                        if ui.checkbox(&mut c, "").changed() { toggle = Some((e.path.clone(), c)); }
                    });
                    let shown = if self.filter.is_empty() { e.path.strip_prefix(&self.cwd).unwrap_or(&e.path) } else { &e.path };
                    row.col(|ui| {
                        ui.horizontal(|ui| {
                            icons::icon(ui, &e.path, e.is_dir);
                            ui.add(egui::Label::new(shown.trim_end_matches('/')).selectable(false).truncate());
                        });
                    });
                    let text = |ui: &mut egui::Ui, s: String| { ui.add(egui::Label::new(s).selectable(false).extend()); };
                    row.col(|ui| { if !e.is_dir { text(ui, human_size(e.size)); } });
                    row.col(|ui| { if let Some(p) = e.packed.filter(|_| !e.is_dir) { text(ui, human_size(p)); } });
                    row.col(|ui| { text(ui, e.mtime.map(fmt_time).unwrap_or_default()); });
                    row.col(|ui| { if e.encrypted { text(ui, tr("yes").into()); } });
                    let r = row.response();
                    if r.clicked() { clicked = Some((at, r.ctx.input(|i| i.modifiers))); }
                    if r.double_clicked() { open = Some(e.path.clone()); }
                    if r.secondary_clicked() { secondary = Some(at); }
                    r.context_menu(|ui| {
                        let one = self.selected.len() <= 1;
                        let mut item = |ui: &mut egui::Ui, on: bool, label: &str, a: Act| {
                            if ui.add_enabled(on, egui::Button::new(label)).clicked() { action = Some(a); ui.close(); }
                        };
                        item(ui, has && one, tr("Open"), Act::Open);
                        item(ui, has, tr("Extract…"), Act::Extract);
                        item(ui, has, tr("Test"), Act::Test);
                        ui.separator();
                        item(ui, edit && one, tr("Rename…"), Act::Rename);
                        item(ui, edit, tr("Delete…"), Act::Delete);
                        ui.separator();
                        item(ui, true, tr("Copy names"), Act::CopyName);
                        item(ui, one, tr("Properties"), Act::Info);
                    });
                });
            });

        if let Some(s) = sort_click {
            if self.sort == s { self.sort_asc = !self.sort_asc; } else { self.sort = s; self.sort_asc = true; }
        }
        if let Some((p, on)) = toggle {
            if on { self.selected.insert(p); } else { self.selected.remove(&p); }
        }
        if let Some((at, mods)) = clicked { self.click_row(&rows, at, mods); }
        // a right click on a row outside the selection selects just that row
        if let Some(at) = secondary && !self.selected.contains(&self.entries[rows[at]].path) {
            self.click_row(&rows, at, Modifiers::NONE);
        }
        if let Some(p) = open { self.view_entry(&p); }
        if let Some(a) = action { self.act(ui.ctx(), a); }
    }

    fn ui_status(&mut self, ui: &mut egui::Ui, full: Rect) {
        let h = full.bottom();
        hline(ui.painter(), full, h - 48.5, theme::LINE_STRONG);
        let y = h - 25.0;
        ui.painter().circle_filled(pos2(29.0, y), 7.5, theme::DOT);
        let area = Rect::from_min_max(pos2(48.0, h - 46.0), pos2(full.right() - 16.0, h - 4.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            let text = |ui: &mut egui::Ui, s: String| { ui.add(egui::Label::new(RichText::new(s).font(regular(18.0)).color(theme::TEXT)).truncate()); };
            if let Some(t) = self.busy.clone() {
                ui.spinner();
                let total = self.progress.total.load(std::sync::atomic::Ordering::Relaxed);
                if total > 0 {
                    ui.add(egui::ProgressBar::new(self.progress.fraction()).desired_width(260.0).show_percentage());
                }
                if ui.button(tr("Cancel")).clicked() {
                    self.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                let cur = self.progress.current.lock().unwrap().clone();
                text(ui, format!("{t}: {cur}"));
                return;
            }
            let mut parts = vec![self.status.clone()];
            if let Some(f) = self.format { parts.push(trf("Format: {}", &[&format!("{f:?}")])); }
            if !self.selected.is_empty() {
                let all = self.expanded();
                let size: u64 = self.entries.iter().filter(|e| all.contains(&e.path)).map(|e| e.size).sum();
                parts.push(trf("Selected {} ({})", &[&self.selected.len(), &human_size(size)]));
            }
            text(ui, parts.join("   |   "));
        });
    }
}

const SEARCH_ID: &str = "search";

fn text_width(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), regular(size), theme::TEXT).size().x
}

/// A clickable area that screen readers (and the tests) see as a button.
fn hit(ui: &mut egui::Ui, rect: Rect, label: &str, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::CLICK };
    let resp = ui.interact(rect, egui::Id::unique(("hit", label)), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), CornerRadius::same(11), Stroke::new(1.5, theme::DOT), StrokeKind::Outside);
    }
    resp
}

/// A frameless one-line text box inside a frame the caller has painted.
fn text_field(ui: &mut egui::Ui, rect: Rect, id: egui::Id, text: &mut String, hint: &str, password: bool, color: Color32) {
    let empty = text.is_empty();
    let edit = egui::TextEdit::singleline(&mut *text)
        .id(id)
        .password(password)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .font(regular(17.5))
        .text_color(color)
                .align(egui::Align2::LEFT_CENTER)
        .desired_width(rect.width());
    ui.put(rect, edit);
    // painted here, so that it reads as a value rather than as greyed-out help
    if empty && !hint.is_empty() {
        ui.painter_at(rect).text(rect.left_center(), Align2::LEFT_CENTER, hint, regular(17.5), color);
    }
}

fn hline(p: &egui::Painter, full: Rect, y: f32, color: Color32) {
    p.line_segment([pos2(full.left(), y), pos2(full.right(), y)], Stroke::new(1.0, color));
}

/// The dividers in the toolbar.
fn vline(p: &egui::Painter, x: f32) {
    p.line_segment([pos2(x, 123.0), pos2(x, 173.0)], Stroke::new(1.0, theme::LINE_STRONG));
}

/// The window draws its own background so that its corners can be round.
fn paint_background(p: &egui::Painter, full: Rect, maximized: bool) {
    let r = if maximized { 0 } else { 14 };
    let edge = if maximized { Stroke::NONE } else { Stroke::new(1.0, theme::LINE) };
    p.rect_filled(full, CornerRadius::same(r), theme::WINDOW);
    let status = Rect::from_min_max(pos2(full.left(), full.bottom() - 48.0), full.max);
    p.rect_filled(status, CornerRadius { nw: 0, ne: 0, sw: r, se: r }, theme::BAR);
    p.rect_stroke(full, CornerRadius::same(r), edge, StrokeKind::Inside);
}

/// Without the desktop's frame, resizing has to be started by the program.
fn resize_edges(ctx: &egui::Context, full: Rect) {
    use egui::{CursorIcon as C, ResizeDirection as D};
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    const EDGE: f32 = 7.0;
    let (w, e) = (pos.x < full.left() + EDGE, pos.x > full.right() - EDGE);
    let (n, s) = (pos.y < full.top() + EDGE, pos.y > full.bottom() - EDGE);
    let (dir, cursor) = match (n, s, w, e) {
        (true, _, true, _) => (D::NorthWest, C::ResizeNorthWest),
        (true, _, _, true) => (D::NorthEast, C::ResizeNorthEast),
        (_, true, true, _) => (D::SouthWest, C::ResizeSouthWest),
        (_, true, _, true) => (D::SouthEast, C::ResizeSouthEast),
        (true, ..) => (D::North, C::ResizeNorth),
        (_, true, ..) => (D::South, C::ResizeSouth),
        (_, _, true, _) => (D::West, C::ResizeWest),
        (_, _, _, true) => (D::East, C::ResizeEast),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) { ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir)); }
}
