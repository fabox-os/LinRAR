//! The tr("Create Archive") window, laid out to the measurements of its design.
use super::icons::{self, Glyph};
use super::i18n::tr;
use super::theme::{self, bold, regular};
use super::widgets::{self, shell};
use super::{App, Dialog};
use crate::archive::Format;
use crate::methods::{Filter, Method};
use eframe::egui::{self, Align2, Color32, CornerRadius, Key, Popup, Rect, Response, Sense, Stroke, StrokeKind, pos2, vec2};

const fn rgb(x: u32) -> Color32 {
    Color32::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8)
}

const BACK: Color32 = rgb(0x131620);
const EDGE: Color32 = rgb(0x2e303d);
const FIELD: Color32 = rgb(0x0d1018);
const FIELD_EDGE: Color32 = rgb(0x393b4b);
const BUTTON: Color32 = rgb(0x1f212e);
const CARD: Color32 = rgb(0x1a1c2b);
const CARD_EDGE: Color32 = rgb(0x363a49);
const CHIP: Color32 = rgb(0x272938);
const PURPLE: Color32 = rgb(0x6740da);
const PURPLE_EDGE: Color32 = rgb(0x8862f0);
const TINT: Color32 = rgb(0x2e2b4c);
const TINT_EDGE: Color32 = rgb(0x4f4b73);
const ICON: Color32 = rgb(0xc9cbdc);
const LILAC: Color32 = rgb(0x9b7df0);
const DIM: Color32 = rgb(0x9395a3);

/// The design's size, and how much it is shrunk to sit in the main window.
const WIDTH: f32 = 1049.0;
const SCALE: f32 = 660.0 / WIDTH;
/// Where the design's three parts start, in its own pixels.
const BODY_TOP: f32 = 104.0;
const FOOT_TOP: f32 = 1279.0;
const FOOT_HEIGHT: f32 = 137.0;

/// The chips, in the order of `Format::CREATABLE`: left, right, row.
const CHIPS: [(f32, f32, usize); 12] = [
    (80.0, 182.0, 0), (199.0, 291.0, 0), (308.0, 401.0, 0), (418.0, 526.0, 0), (543.0, 662.0, 0), (678.0, 787.0, 0),
    (803.0, 913.0, 0), (929.0, 1022.0, 0), (80.0, 182.0, 1), (199.0, 291.0, 1), (308.0, 402.0, 1), (420.0, 527.0, 1),
];

fn filter_name(f: Filter) -> String {
    if f == Filter::None { tr("None").to_string() } else { f.name() }
}

/// Draws and hit-tests in the design's coordinates.
#[derive(Clone, Copy)]
struct Sheet {
    origin: egui::Pos2,
    top: f32,
    k: f32,
}

impl Sheet {
    fn at(&self, x: f32, y: f32) -> egui::Pos2 {
        self.origin + vec2(x - 21.0, y - self.top) * self.k
    }

    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(self.at(x0, y0), self.at(x1, y1))
    }

    fn round(&self, r: f32) -> CornerRadius {
        CornerRadius::same((r * self.k).round() as u8)
    }

    fn boxed(&self, ui: &egui::Ui, r: Rect, radius: f32, fill: Color32, edge: Color32) {
        ui.painter().rect(r, self.round(radius), fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    }

    /// Text that starts at `x` and is centred on `y`.
    fn text(&self, ui: &egui::Ui, x: f32, y: f32, text: &str, size: f32, color: Color32) {
        ui.painter().text(self.at(x, y - 1.0), Align2::LEFT_CENTER, text, regular(size * 0.975 * self.k), color);
    }

    /// How wide `text` is, in the design's pixels.
    fn width(&self, ui: &egui::Ui, text: &str) -> f32 {
        ui.painter().layout_no_wrap(text.to_string(), regular(25.5 * 0.975 * self.k), theme::TEXT).size().x / self.k
    }

    /// `text`, made smaller if it would be wider than `room`.
    fn label(&self, ui: &egui::Ui, x: f32, y: f32, text: &str, size: f32, color: Color32, room: f32) {
        let size = widgets::fitted(ui, text, size * self.k, room * self.k) / self.k;
        self.text(ui, x, y, text, size, color);
    }

    fn heading(&self, ui: &egui::Ui, x: f32, y: f32, text: &str, size: f32) {
        ui.painter().text(self.at(x, y - 1.0), Align2::LEFT_CENTER, text, bold(size * 0.975 * self.k), theme::TEXT);
    }

    fn icon(&self, ui: &egui::Ui, g: Glyph, x: f32, y: f32, size: f32, color: Color32) {
        icons::glyph(ui.painter(), g, self.at(x, y), size * self.k, 3.0 * self.k, color);
    }

    fn hit(&self, ui: &mut egui::Ui, r: Rect, role: egui::Role, label: &str, enabled: bool) -> Response {
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let resp = ui.interact(r, egui::Id::unique(("create", label)), sense);
        resp.widget_info(|| egui::WidgetInfo::labeled(role, enabled, label));
        if resp.has_focus() {
            ui.painter().rect_stroke(r.expand(2.0), self.round(16.0), Stroke::new(1.5, theme::DOT), StrokeKind::Outside);
        }
        resp
    }

    /// A bordered button with its caption in the middle, or after `icon`.
    fn button(&self, ui: &mut egui::Ui, r: Rect, label: &str, fill: Color32, edge: Color32) -> Response {
        let resp = self.hit(ui, r, egui::Role::Button, label, true);
        let fill = if resp.hovered() { fill.lerp_to_gamma(Color32::WHITE, 0.07) } else { fill };
        self.boxed(ui, r, 14.0, fill, edge);
        resp
    }

    fn centred(&self, ui: &egui::Ui, r: Rect, text: &str, heavy: bool, size: f32, color: Color32) {
        let size = widgets::fitted(ui, text, size * 0.975 * self.k, r.width() - 14.0 * self.k);
        let font = if heavy { bold(size) } else { regular(size) };
        ui.painter().text(r.center() - vec2(0.0, self.k), Align2::CENTER_CENTER, text, font, color);
    }

    fn field(&self, ui: &mut egui::Ui, r: Rect, id: &str, text: &mut String, hint: &str, password: bool) {
        self.boxed(ui, r, 14.0, FIELD, FIELD_EDGE);
        let inner = r.shrink2(vec2(24.0 * self.k, 0.0));
        let edit = egui::TextEdit::singleline(text)
            .id(egui::Id::unique(("create-field", id)))
            .password(password)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(regular(25.5 * self.k))
            .text_color(theme::TEXT)
            .hint_text(egui::RichText::new(hint).font(regular(25.5 * self.k)).color(DIM))
            .align(Align2::LEFT_CENTER)
            .desired_width(inner.width());
        ui.put(inner, edit);
    }

    /// A drop-down: the closed box; the caller shows the list.
    fn combo(&self, ui: &mut egui::Ui, r: Rect, name: &str, shown: &str, enabled: bool) -> Response {
        let resp = self.hit(ui, r, egui::Role::ComboBox, name, enabled);
        let color = if enabled { theme::TEXT } else { theme::TEXT.gamma_multiply(0.45) };
        self.boxed(ui, r, 14.0, if enabled && resp.hovered() { CHIP } else { rgb(0x1b1e2a) }, rgb(0x494b5a));
        ui.painter_at(r).text(pos2(r.left() + 26.0 * self.k, r.center().y), Align2::LEFT_CENTER, shown, regular(25.5 * self.k), color);
        icons::glyph(ui.painter(), Glyph::ChevronDown, pos2(r.right() - 33.0 * self.k, r.center().y), 30.0 * self.k, 3.0 * self.k, color);
        resp
    }

    fn check(&self, ui: &mut egui::Ui, x: f32, y: f32, label: &str, label_x: f32, on: &mut bool, enabled: bool) -> f32 {
        let width = ui.painter().layout_no_wrap(label.to_string(), regular(25.5 * self.k), theme::TEXT).size().x;
        let tick = Rect::from_center_size(self.at(x, y), vec2(31.0, 31.0) * self.k);
        let all = Rect::from_min_max(tick.min, pos2(self.at(label_x, y).x + width, tick.bottom()));
        let resp = self.hit(ui, all, egui::Role::CheckBox, label, enabled);
        if resp.clicked() { *on = !*on; }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *on, label));
        let dim = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
        let (fill, edge) = if *on { (PURPLE, PURPLE_EDGE) } else { (rgb(0x191b28), if resp.hovered() { LILAC } else { rgb(0x55576b) }) };
        self.boxed(ui, tick, 9.0, dim(fill), dim(edge));
        if *on { self.icon(ui, Glyph::Check, x, y, 20.0, Color32::WHITE); }
        self.text(ui, label_x, y, label, 25.5, dim(theme::TEXT));
        label_x + width / self.k
    }

    fn card(&self, ui: &egui::Ui, y0: f32, y1: f32) {
        self.boxed(ui, self.rect(58.0, y0, 1042.0, y1), 18.0, CARD, CARD_EDGE);
    }

    fn divider(&self, ui: &egui::Ui, x0: f32, x1: f32, y: f32) {
        ui.painter().line_segment([self.at(x0, y), self.at(x1, y)], Stroke::new(1.0, EDGE));
    }

    /// The level slider: drag, click, or use the arrow keys.
    fn slider(&self, ui: &mut egui::Ui, level: &mut u32) {
        let (x0, x1, y) = (290.0, 653.0, 477.0);
        let area = self.rect(x0, y - 22.0, x1, y + 22.0);
        let resp = ui.interact(area, egui::Id::unique("create-level"), Sense::click_and_drag());
        let ends = (self.at(x0 + 18.0, y).x, self.at(x1 - 18.0, y).x);
        if (resp.dragged() || resp.clicked())
            && let Some(p) = resp.interact_pointer_pos() {
            *level = (((p.x - ends.0) / (ends.1 - ends.0)).clamp(0.0, 1.0) * 9.0).round() as u32;
            resp.request_focus();
        }
        if resp.has_focus() {
            ui.input(|i| {
                if i.key_pressed(Key::ArrowLeft) { *level = level.saturating_sub(1); }
                if i.key_pressed(Key::ArrowRight) { *level = (*level + 1).min(9); }
            });
        }
        resp.widget_info(|| egui::WidgetInfo::slider(true, f64::from(*level), tr("Level")));
        // the design has the knob at 496 for level 5
        let knob = self.at(x0 + 18.0 + *level as f32 / 9.0 * (x1 - x0 - 36.0) + 7.0 * f32::from(*level > 0 && *level < 9), y);
        let bar = |to: f32| Rect::from_min_max(self.at(x0, y - 6.0), pos2(to, self.at(x0, y + 6.0).y));
        ui.painter().rect_filled(bar(self.at(x1, y).x), self.round(6.0), rgb(0x262837));
        ui.painter().rect_filled(bar(knob.x), self.round(6.0), rgb(0x6d44df));
        let ring = if resp.hovered() || resp.has_focus() { Color32::WHITE } else { rgb(0xd5d6ed) };
        ui.painter().circle(knob, 16.0 * self.k, rgb(0x232535), Stroke::new(3.4 * self.k, ring));
        let value = self.rect(676.0, 450.0, 743.0, 504.0);
        self.boxed(ui, value, 14.0, rgb(0x161924), FIELD_EDGE);
        self.centred(ui, value, &level.to_string(), false, 25.5, theme::TEXT);
    }
}

impl App {
    pub(super) fn ui_create(&mut self, ctx: &egui::Context) {
        let full = ctx.content_rect();
        let k = SCALE.min((full.width() - 60.0) / WIDTH);
        // what is left for the settings once the title bar, heading and buttons have their room
        let room = (full.height() - 59.0 - 30.0 - (BODY_TOP + FOOT_HEIGHT) * k).max(200.0);
        let secure = self.c_format.supports_password();
        let pw_ok = !secure || self.c_password.is_empty() || self.c_show_password || self.c_password == self.c_password2;
        let missing = if self.c_dest.trim().is_empty() { Some(tr("Choose a destination.")) }
            else if self.c_sources.is_empty() { Some(tr("Add something to pack.")) }
            else if !pw_ok { Some(tr("Passwords do not match.")) }
            else if self.busy.is_some() { Some(tr("Another operation is running.")) }
            else { None };
        let (mut create, mut cancel) = (false, false);

        let escaped = shell(ctx, tr("Create Archive"), WIDTH * k, BACK, EDGE, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            // heading
            let (head, _) = ui.allocate_exact_size(vec2(WIDTH * k, BODY_TOP * k), Sense::hover());
            let s = Sheet { origin: head.min, top: 2.0, k };
            s.boxed(ui, s.rect(57.0, 24.0, 116.0, 82.0), 13.0, rgb(0x6f47e6), rgb(0x6f47e6));
            s.icon(ui, Glyph::AddBox, 86.0, 53.0, 37.0, Color32::WHITE);
            s.heading(ui, 137.0, 52.0, tr("Create Archive"), 37.0);
            let x = s.rect(988.0, 26.0, 1043.0, 80.0);
            let resp = s.button(ui, x, tr("Close dialog"), rgb(0x1d202d), rgb(0x1d202d));
            s.icon(ui, Glyph::Close, 1015.0, 53.0, 24.0, theme::TEXT);
            cancel |= resp.clicked();
            s.divider(ui, 22.0, 1069.0, 103.5);

            egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
                self.create_settings(ui, k, secure, pw_ok);
            });

            // buttons
            let (foot, _) = ui.allocate_exact_size(vec2(WIDTH * k, FOOT_HEIGHT * k), Sense::hover());
            let s = Sheet { origin: foot.min, top: FOOT_TOP, k };
            s.divider(ui, 58.0, 1042.0, 1279.5);
            let r = s.rect(693.0, 1310.0, 857.0, 1378.0);
            cancel |= s.button(ui, r, tr("Cancel"), rgb(0x232535), rgb(0x434557)).clicked();
            s.centred(ui, r, tr("Cancel"), true, 26.0, theme::TEXT);
            let r = s.rect(878.0, 1310.0, 1042.0, 1378.0);
            let resp = s.button(ui, r, tr("Create"), rgb(0x6340d6), PURPLE_EDGE);
            s.centred(ui, r, tr("Create"), true, 26.0, theme::TEXT);
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            if resp.clicked() || enter {
                match missing {
                    None => create = true,
                    Some(why) => { ui.data_mut(|d| d.insert_temp(egui::Id::unique("create-why"), why)); }
                }
            }
            // once asked, keep saying what is still missing
            if ui.data(|d| d.get_temp::<&str>(egui::Id::unique("create-why"))).is_some()
                && let Some(why) = missing {
                s.text(ui, 58.0, 1344.0, why, 24.0, rgb(0xff8a96));
            }
        });

        if create || cancel || escaped { ctx.data_mut(|d| d.remove::<&str>(egui::Id::unique("create-why"))); }
        if create { self.start_create(); } else if cancel || escaped { self.dialog = Dialog::None; }
    }

    /// Everything between the heading and the buttons. It grows with the list of sources.
    fn create_settings(&mut self, ui: &mut egui::Ui, k: f32, secure: bool, pw_ok: bool) {
        // the lower cards move with the number of sources and with the password rows
        let listed = self.c_sources.len().min(3) as f32;
        let grow = if listed == 0.0 { 0.0 } else { (listed * 40.0 - 40.0).max(0.0) };
        let shorter = if self.c_show_password { 67.0 } else { 0.0 };
        let warning = if pw_ok { 0.0 } else { 40.0 };
        let end = if secure { 1236.0 + grow - shorter + warning } else { 939.0 + grow };
        let (body, _) = ui.allocate_exact_size(vec2(WIDTH * k, (end + 43.0 - BODY_TOP) * k), Sense::hover());
        let s = Sheet { origin: body.min, top: BODY_TOP, k };

        s.icon(ui, Glyph::Folder, 77.0, 166.0, 36.0, ICON);
        s.label(ui, 112.0, 165.0, tr("Destination"), 25.5, theme::TEXT, 178.0);
        let save = (s.width(ui, tr("Save as…")) + 44.0).clamp(166.0, 330.0);
        s.field(ui, s.rect(298.0, 140.0, 1021.0 - save, 194.0), "dest", &mut self.c_dest, "", false);
        let r = s.rect(1042.0 - save, 139.0, 1042.0, 195.0);
        if s.button(ui, r, tr("Save as…"), BUTTON, rgb(0x424455)).clicked()
            && let Some(p) = rfd::FileDialog::new().save_file() { self.c_dest = p.display().to_string(); }
        s.centred(ui, r, tr("Save as…"), false, 25.5, theme::TEXT);

        s.card(ui, 223.0, 429.0);
        s.icon(ui, Glyph::Layers, 104.0, 261.0, 40.0, LILAC);
        s.heading(ui, 142.0, 261.0, tr("Format"), 26.0);
        for (f, (x0, x1, line)) in Format::CREATABLE.into_iter().zip(CHIPS) {
            let y = 298.0 + 64.0 * line as f32;
            let r = s.rect(x0, y, x1, y + 49.0);
            let label = format!(".{}", f.ext());
            let on = self.c_format == f;
            let (fill, edge) = if on { (PURPLE, PURPLE_EDGE) } else { (CHIP, rgb(0x3d4152)) };
            if s.button(ui, r, &label, fill, edge).clicked() { self.c_format = f; }
            s.centred(ui, r, &label, false, 25.0, theme::TEXT);
        }

        s.icon(ui, Glyph::Bars, 74.0, 477.0, 34.0, ICON);
        s.label(ui, 111.0, 476.0, tr("Level"), 25.5, theme::TEXT, 170.0);
        s.slider(ui, &mut self.c_level);

        let methods: &[Method] = match self.c_format {
            Format::SevenZ => &Method::SEVEN_Z,
            Format::Zip => &Method::ZIP,
            _ => &[],
        };
        if !methods.is_empty() && !methods.contains(&self.c_method) { self.c_method = methods[0]; }
        s.icon(ui, Glyph::Gear, 75.0, 552.0, 34.0, ICON);
        s.label(ui, 111.0, 551.0, tr("Method"), 25.5, theme::TEXT, 170.0);
        let shown = if methods.is_empty() { tr("(fixed by format)") } else { self.c_method.name() };
        let resp = s.combo(ui, s.rect(290.0, 525.0, 582.0, 580.0), tr("Method"), shown, !methods.is_empty());
        Popup::menu(&resp).show(|ui| {
            ui.set_min_width(260.0 * k);
            for m in methods { ui.selectable_value(&mut self.c_method, *m, m.name()); }
        });
        if self.c_format == Format::SevenZ {
            let x = (751.0 - s.width(ui, tr("Filter"))).min(690.0);
            s.icon(ui, Glyph::Funnel, x - 32.0, 551.0, 36.0, ICON);
            s.text(ui, x, 551.0, tr("Filter"), 25.5, theme::TEXT);
            let resp = s.combo(ui, s.rect(765.0, 525.0, 984.0, 580.0), tr("Filter"), &filter_name(self.c_filter), true);
            Popup::menu(&resp).show(|ui| {
                ui.set_min_width(190.0 * k);
                for f in Filter::ALL { ui.selectable_value(&mut self.c_filter, f, filter_name(f)); }
            });
        }

        s.icon(ui, Glyph::Database, 74.0, 626.0, 36.0, ICON);
        s.label(ui, 116.0, 625.0, tr("Volume size"), 25.5, theme::TEXT, 166.0);
        s.field(ui, s.rect(290.0, 599.0, 582.0, 656.0), "volume", &mut self.c_volume, tr("e.g. 100m"), false);
        s.label(ui, 615.0, 625.0, tr("empty: one file"), 25.5, DIM, 410.0);

        s.card(ui, 686.0, 939.0 + grow);
        s.icon(ui, Glyph::FilePlus, 105.0, 721.0, 37.0, ICON);
        s.heading(ui, 144.0, 721.0, tr("Sources"), 26.0);
        if self.c_sources.is_empty() {
            s.label(ui, 87.0, 769.0, tr("Add files or folders, or drop them here."), 25.0, DIM, 920.0);
        } else {
            let area = s.rect(87.0, 750.0, 1020.0, 790.0 + grow);
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                egui::ScrollArea::vertical().id_salt("sources").max_height(area.height()).min_scrolled_height(area.height()).show(ui, |ui| {
                    let mut remove = None;
                    for (i, path) in self.c_sources.iter().enumerate() {
                        ui.allocate_ui_with_layout(vec2(area.width(), 40.0 * k), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 12.0 * k;
                            ui.spacing_mut().interact_size.y = 30.0 * k;
                            if ui.add(egui::Button::new(egui::RichText::new(tr("remove")).size(20.0 * k))).clicked() { remove = Some(i); }
                            ui.add(egui::Label::new(egui::RichText::new(path.display().to_string()).size(23.0 * k)).truncate());
                        });
                    }
                    if let Some(i) = remove { self.c_sources.remove(i); }
                });
            });
        }
        let first = (s.width(ui, tr("Add files…")) + 100.0).max(218.0);
        let r = s.rect(87.0, 807.0 + grow, 87.0 + first, 864.0 + grow);
        if s.button(ui, r, tr("Add files…"), TINT, TINT_EDGE).clicked()
            && let Some(v) = rfd::FileDialog::new().pick_files() { self.c_sources.extend(v); }
        s.icon(ui, Glyph::File, 131.0, 835.0 + grow, 33.0, LILAC);
        s.text(ui, 163.0, 835.0 + grow, tr("Add files…"), 25.5, theme::TEXT);
        let x = 87.0 + first + 21.0;
        let second = (s.width(ui, tr("Add folder…")) + 100.0).max(235.0);
        let r = s.rect(x, 807.0 + grow, x + second, 864.0 + grow);
        if s.button(ui, r, tr("Add folder…"), rgb(0x222433), rgb(0x424455)).clicked()
            && let Some(d) = rfd::FileDialog::new().pick_folder() { self.c_sources.push(d); }
        s.icon(ui, Glyph::Folder, x + 45.0, 835.0 + grow, 35.0, ICON);
        s.text(ui, x + 77.0, 835.0 + grow, tr("Add folder…"), 25.5, theme::TEXT);
        s.check(ui, 104.0, 902.0 + grow, tr("Delete the source files afterwards"), 140.0, &mut self.c_delete_after, true);

        if !secure { return; }
        let y = grow;
        s.card(ui, 963.0 + y, end);
        s.icon(ui, Glyph::Lock, 106.0, 998.0 + y, 40.0, ICON);
        s.heading(ui, 145.0, 998.0 + y, tr("Encryption (Optional)"), 26.0);
        let hide = !self.c_show_password;
        s.icon(ui, Glyph::Key, 101.0, 1060.0 + y, 33.0, ICON);
        s.label(ui, 135.0, 1060.0 + y, tr("Password"), 25.5, theme::TEXT, 172.0);
        s.field(ui, s.rect(316.0, 1034.0 + y, 1021.0, 1086.0 + y), "pw", &mut self.c_password, "", hide);
        if hide {
            s.icon(ui, Glyph::Key, 101.0, 1126.0 + y, 33.0, ICON);
            s.label(ui, 135.0, 1126.0 + y, tr("Repeat"), 25.5, theme::TEXT, 172.0);
            s.field(ui, s.rect(316.0, 1101.0 + y, 1021.0, 1154.0 + y), "pw2", &mut self.c_password2, "", true);
        }
        let y = y - shorter;
        if !pw_ok { s.text(ui, 316.0, 1178.0 + y, tr("Passwords do not match"), 23.0, rgb(0xff8a96)); }
        let y = y + warning;
        let end = s.check(ui, 102.0, 1193.0 + y, tr("Show password"), 136.0, &mut self.c_show_password, true);
        if self.c_format == Format::SevenZ {
            let on = !self.c_password.is_empty();
            let x = (end + 40.0).max(391.0);
            s.check(ui, x, 1193.0 + y, tr("Encrypt file names"), x + 35.0, &mut self.c_encrypt_names, on);
        }
    }
}
