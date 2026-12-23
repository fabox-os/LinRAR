//! Colours, fonts and widget style. All sizes in the app are in "design pixels";
//! the program zooms them to a comfortable size when it starts.
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke};
use super::i18n;
use std::process::Command;
use std::sync::{Arc, Mutex};

const fn rgb(x: u32) -> Color32 {
    Color32::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8)
}

pub const WINDOW: Color32 = rgb(0x0f1016);
pub const BAR: Color32 = rgb(0x151823);
pub const PANEL: Color32 = rgb(0x13141f);
pub const PATHBAR: Color32 = rgb(0x151721);
pub const TILE: Color32 = rgb(0x1c2028);
pub const TILE_HOVER: Color32 = rgb(0x272c37);
pub const WINBUTTON: Color32 = rgb(0x1c1c25);
pub const UP: Color32 = rgb(0x2a2d35);
pub const INPUT: Color32 = rgb(0x191c26);
pub const PILL: Color32 = rgb(0x13141d);
pub const SEARCH: Color32 = rgb(0x1b1c26);
pub const PASSWORD: Color32 = rgb(0x0e0f15);
pub const LINE: Color32 = rgb(0x2b2e37);
pub const LINE_STRONG: Color32 = rgb(0x3b3d47);
pub const INPUT_LINE: Color32 = rgb(0x50525c);
pub const ACCENT: Color32 = rgb(0x6852d5);
pub const ACCENT_HOVER: Color32 = rgb(0x7762e2);
pub const DOT: Color32 = rgb(0x7960da);
pub const TEXT: Color32 = rgb(0xeef0f5);
pub const TEXT_DIM: Color32 = rgb(0xa9aab0);

pub const BOLD: &str = "bold";

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}

/// The system's font for a language, as fontconfig picks it. Each file is read once.
fn system_font(lang: &str, style: &str) -> Option<(&'static [u8], u32)> {
    static FILES: Mutex<Vec<(String, &'static [u8])>> = Mutex::new(Vec::new());
    let out = Command::new("fc-match").args(["-f", "%{file}\n%{index}", &format!("sans:lang={lang}:style={style}")]).output().ok()?;
    let out = String::from_utf8(out.stdout).ok()?;
    let (path, index) = out.split_once('\n')?;
    let index = index.trim().parse().unwrap_or(0);
    let mut files = FILES.lock().ok()?;
    if let Some((_, data)) = files.iter().find(|(p, _)| p == path) { return Some((*data, index)); }
    let data: &'static [u8] = Box::leak(std::fs::read(path).ok()?.into_boxed_slice());
    files.push((path.to_string(), data));
    Some((data, index))
}

/// Takes effect from the next frame on.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for (name, data) in [
        ("noto", &include_bytes!("../../packaging/fonts/NotoSans-Regular.ttf")[..]),
        ("noto-bold", &include_bytes!("../../packaging/fonts/NotoSans-Bold.ttf")[..]),
    ] {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(data)));
    }
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "noto".into());
    let mut heavy = proportional.clone();
    heavy[0] = "noto-bold".into();
    // Han characters are drawn differently in each: the language in use goes first
    let mut asian = ["zh-cn", "ja", "ko"];
    let mine = match i18n::lang() { i18n::Lang::Ja => 1, i18n::Lang::Ko => 2, _ => 0 };
    asian.swap(0, mine);
    for code in asian {
        for (family, style) in [(&mut *proportional, "regular"), (&mut heavy, "bold")] {
            if let Some((data, index)) = system_font(code, style) {
                let name = format!("{code}-{style}");
                let mut font = FontData::from_static(data);
                font.index = index;
                fonts.font_data.insert(name.clone(), Arc::new(font));
                family.push(name);
            }
        }
    }
    let names = proportional.clone();
    let mono = fonts.families.entry(FontFamily::Monospace).or_default();
    mono.extend(names.into_iter().filter(|n| n.ends_with("-regular")));
    fonts.families.insert(FontFamily::Name(BOLD.into()), heavy);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles.insert(Body, regular(17.0));
        s.text_styles.insert(Button, regular(17.0));
        s.text_styles.insert(Small, regular(13.0));
        s.text_styles.insert(Heading, bold(22.0));
        s.spacing.item_spacing = egui::vec2(10.0, 6.0);
        s.spacing.button_padding = egui::vec2(12.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.icon_width = 18.0;
        s.spacing.menu_margin = egui::Margin::same(8);
        s.spacing.window_margin = egui::Margin::same(18);

        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = BAR;
        v.window_stroke = Stroke::new(1.0, LINE_STRONG);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(10);
        v.extreme_bg_color = PASSWORD;
        v.faint_bg_color = Color32::from_rgb(0x17, 0x19, 0x25);
        v.selection.bg_fill = Color32::from_rgb(0x3d, 0x32, 0x78);
        v.selection.stroke = Stroke::new(1.0, Color32::from_rgb(0xc9, 0xbd, 0xff));
        v.hyperlink_color = DOT;
        for (w, fill) in [
            (&mut v.widgets.noninteractive, BAR),
            (&mut v.widgets.inactive, TILE),
            (&mut v.widgets.hovered, TILE_HOVER),
            (&mut v.widgets.active, ACCENT),
            (&mut v.widgets.open, TILE_HOVER),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.corner_radius = CornerRadius::same(8);
            w.fg_stroke.color = TEXT;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, LINE_STRONG);
    });
}
