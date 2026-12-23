//! The pieces every pop-up window is built from, so that they all look alike.
use super::icons::{self, Glyph};
use super::theme::{self, bold, regular};
use eframe::egui::{self, Align2, Color32, CornerRadius, Margin, Popup, Rect, Response, Sense, Stroke, StrokeKind, pos2, vec2};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind { Primary, Secondary, Danger }

const DANGER: Color32 = Color32::from_rgb(0xb8, 0x33, 0x44);
const DANGER_HOVER: Color32 = Color32::from_rgb(0xcc, 0x40, 0x52);
/// The width of the captions in front of input boxes.
const CAPTION: f32 = 128.0;
pub const HEIGHT: f32 = 38.0;

/// A centred window over a dimmed main window. Returns true on Escape.
pub fn shell(ctx: &egui::Context, title: &str, width: f32, fill: Color32, edge: Color32, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let full = ctx.content_rect();
    // the title bar stays usable, so that the window can still be moved
    let shade = Rect::from_min_max(pos2(full.left(), 59.0), full.max);
    egui::Area::new(egui::Id::unique("shade")).order(egui::Order::Middle).fixed_pos(shade.min).show(ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(shade.size(), Sense::click_and_drag());
        ui.painter().rect_filled(r, CornerRadius { nw: 0, ne: 0, sw: 14, se: 14 }, Color32::from_black_alpha(130));
    });

    let frame = egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, edge))
        .corner_radius(CornerRadius::same(16))
        .shadow(egui::Shadow { offset: [0, 10], blur: 36, spread: 0, color: Color32::from_black_alpha(140) });
    egui::Window::new(title.to_string())
        .title_bar(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, [0.0, 24.0])
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(width);
            add(ui);
        });
    // with a drop-down open, Escape belongs to it
    !Popup::is_any_open(ctx) && ctx.input(|i| i.key_pressed(egui::Key::Escape))
}

/// A shell with a heading and a close button. Returns true when the user asks to leave it.
pub fn dialog(ctx: &egui::Context, title: &str, icon: Glyph, width: f32, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let mut close = false;
    let width = width.min(ctx.content_rect().width() - 60.0);
    let escaped = shell(ctx, title, width, theme::BAR, theme::LINE_STRONG, |ui| {
        let (head, _) = ui.allocate_exact_size(vec2(width, 66.0), Sense::hover());
        let p = ui.painter();
        let badge = Rect::from_center_size(pos2(head.left() + 40.0, head.center().y), vec2(38.0, 38.0));
        p.rect_filled(badge, CornerRadius::same(10), theme::ACCENT);
        icons::glyph(p, icon, badge.center(), 21.0, 2.1, Color32::WHITE);
        p.text(pos2(head.left() + 72.0, head.center().y), Align2::LEFT_CENTER, title, bold(21.0), theme::TEXT);
        p.line_segment([head.left_bottom(), head.right_bottom()], Stroke::new(1.0, theme::LINE));

        let x = Rect::from_center_size(pos2(head.right() - 34.0, head.center().y), vec2(34.0, 34.0));
        let resp = ui.interact(x, egui::Id::unique(("close", title)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close dialog"));
        ui.painter().rect_filled(x, CornerRadius::same(9), if resp.hovered() { theme::TILE_HOVER } else { theme::TILE });
        icons::glyph(ui.painter(), Glyph::Close, x.center(), 14.0, 2.0, theme::TEXT);
        close = resp.clicked();

        egui::Frame::NONE.inner_margin(Margin::symmetric(22, 18)).show(ui, |ui| {
            ui.set_width(width - 44.0);
            let s = ui.style_mut();
            s.spacing.item_spacing = vec2(10.0, 10.0);
            s.spacing.interact_size.y = HEIGHT;
            s.spacing.button_padding = vec2(14.0, 7.0);
            s.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, theme::LINE_STRONG);
            add(ui);
        });
    });
    close || escaped
}

/// A filled button; dim and dead when not `enabled`.
pub fn button(ui: &mut egui::Ui, label: &str, kind: Kind, enabled: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), regular(16.5), theme::TEXT);
    let size = vec2((galley.size().x + 34.0).max(104.0), HEIGHT);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let hover = enabled && resp.hovered();
    let mut fill = match kind {
        Kind::Primary => if hover { theme::ACCENT_HOVER } else { theme::ACCENT },
        Kind::Danger => if hover { DANGER_HOVER } else { DANGER },
        Kind::Secondary => if hover { theme::TILE_HOVER } else { theme::TILE },
    };
    let mut text = theme::TEXT;
    if !enabled {
        fill = fill.gamma_multiply(0.4);
        text = text.gamma_multiply(0.4);
    }
    let edge = if resp.has_focus() { theme::DOT } else if kind == Kind::Secondary { theme::LINE_STRONG } else { fill };
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(10), fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, label, regular(16.5), text);
    resp
}

/// The row of buttons at the bottom; the closure adds them from right to left.
pub fn footer(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.0);
    ui.separator();
    ui.allocate_ui_with_layout(vec2(ui.available_width(), HEIGHT), egui::Layout::right_to_left(egui::Align::Center), add);
}

/// One choice out of a few, shown as a rounded tag.
pub fn chip(ui: &mut egui::Ui, selected: bool, label: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), regular(15.5), theme::TEXT);
    let (rect, resp) = ui.allocate_exact_size(vec2((galley.size().x + 26.0).max(58.0), 34.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, label));
    let fill = if selected { theme::ACCENT } else if resp.hovered() { theme::TILE_HOVER } else { theme::TILE };
    let edge = if selected || resp.has_focus() { theme::DOT } else { theme::LINE_STRONG };
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(9), fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, label, regular(15.5), theme::TEXT);
    resp
}

/// `size`, or what it takes for `text` to fit into `room`.
pub fn fitted(ui: &egui::Ui, text: &str, size: f32, room: f32) -> f32 {
    let width = ui.painter().layout_no_wrap(text.to_string(), regular(size), theme::TEXT).size().x;
    if width > room { size * room / width } else { size }
}

/// A tick box with its caption.
pub fn check(ui: &mut egui::Ui, on: &mut bool, label: &str, enabled: bool) {
    let color = if enabled { theme::TEXT } else { theme::TEXT.gamma_multiply(0.4) };
    let galley = ui.painter().layout_no_wrap(label.to_string(), regular(16.5), color);
    let size = vec2(galley.size().x + 32.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    if resp.clicked() { *on = !*on; }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *on, label));
    let tick = Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), vec2(20.0, 20.0));
    let fill = if *on { theme::ACCENT } else { theme::PASSWORD };
    let fill = if enabled { fill } else { fill.gamma_multiply(0.4) };
    let edge = if *on || resp.hovered() || resp.has_focus() { theme::DOT } else { theme::INPUT_LINE };
    let edge = if enabled { edge } else { edge.gamma_multiply(0.4) };
    let p = ui.painter();
    p.rect(tick, CornerRadius::same(6), fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    if *on { icons::glyph(p, Glyph::Check, tick.center(), 13.0, 2.0, Color32::WHITE); }
    p.galley(pos2(rect.left() + 30.0, rect.center().y - galley.size().y / 2.0), galley, color);
}

/// A line made of a caption and whatever `add` puts after it.
pub fn row(ui: &mut egui::Ui, caption: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(CAPTION, HEIGHT), Sense::hover());
        let size = fitted(ui, caption, 16.5, CAPTION);
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, caption, regular(size), theme::TEXT_DIM);
        add(ui);
    });
}

/// A box that groups related controls under a small heading.
pub fn card(ui: &mut egui::Ui, heading: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::NONE
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::LINE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !heading.is_empty() { ui.label(egui::RichText::new(heading).font(bold(14.0)).color(theme::TEXT_DIM)); }
            add(ui);
        });
}

/// A one-line input box, `width` wide in all.
pub fn field(text: &mut String, width: f32) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .margin(Margin::symmetric(12, 0))
        .min_size(vec2(width, HEIGHT))
        .desired_width(width - 24.0)
        .align(Align2::LEFT_CENTER)
}
