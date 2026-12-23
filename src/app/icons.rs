//! Small file-type icons drawn with the painter, so they need no image files.
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

fn band(name: &str) -> Color32 {
    let ext = name.rsplit_once('.').map(|x| x.1.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "7z" | "zip" | "tar" | "gz" | "bz2" | "xz" | "zst" | "rar" | "cab" | "iso" | "wim" | "deb" | "rpm" => Color32::from_rgb(0xb0, 0x6a, 0xd0),
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "svg" | "webp" => Color32::from_rgb(0x2e, 0xa0, 0x6a),
        "mp3" | "flac" | "ogg" | "wav" | "mp4" | "mkv" | "avi" | "webm" => Color32::from_rgb(0xd9, 0x7a, 0x2b),
        "exe" | "so" | "dll" | "sh" | "run" | "bin" | "appimage" => Color32::from_rgb(0xc8, 0x46, 0x46),
        "txt" | "md" | "pdf" | "doc" | "docx" | "odt" | "html" | "xml" | "json" => Color32::from_rgb(0x3d, 0x7b, 0xd9),
        _ => Color32::GRAY,
    }
}

pub fn icon(ui: &mut egui::Ui, name: &str, is_dir: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
    let p = ui.painter();
    if is_dir {
        let fill = Color32::from_rgb(0x8f, 0x7b, 0xe8);
        let tab = egui::Rect::from_min_size(rect.min + vec2(1.0, 2.0), vec2(9.0, 5.0));
        p.rect_filled(tab, CornerRadius::same(2), fill);
        let body = egui::Rect::from_min_max(rect.min + vec2(1.0, 5.0), rect.max - vec2(1.0, 2.0));
        p.rect_filled(body, CornerRadius::same(3), fill);
    } else {
        let page = egui::Rect::from_min_max(rect.min + vec2(3.0, 1.0), rect.max - vec2(3.0, 1.0));
        p.rect(page, CornerRadius::same(2), Color32::from_gray(235), Stroke::new(1.0, Color32::from_gray(120)), StrokeKind::Inside);
        let y = page.bottom() - 8.0;
        p.rect_filled(egui::Rect::from_min_max(pos2(page.left(), y), pos2(page.right(), y + 5.0)), CornerRadius::ZERO, band(name));
    }
}

/// Line icons for the window's buttons, designed on a 24 x 24 grid.
#[derive(Clone, Copy)]
pub enum Glyph { Info, Alert, Layers, Bars, Gear, Funnel, Database, File, FilePlus, Key, Folder, Plus, AddBox, Download, Check, Trash, Search, Lock, Dots, ArrowUp, ChevronDown, Minimize, Maximize, Close }

/// Draw `g` centred on `c`; `size` is the width of its grid.
pub fn glyph(p: &egui::Painter, g: Glyph, c: Pos2, size: f32, width: f32, color: Color32) {
    let at = |x: f32, y: f32| c + vec2(x - 12.0, y - 12.0) * (size / 24.0);
    let stroke = Stroke::new(width, color);
    // lines with round ends
    let line = |pts: &[(f32, f32)]| {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| at(x, y)).collect();
        for end in [v[0], v[v.len() - 1]] { p.circle_filled(end, width / 2.0, color); }
        p.add(Shape::line(v, stroke));
    };
    let ring = |pts: &[(f32, f32)]| { p.add(Shape::closed_line(pts.iter().map(|&(x, y)| at(x, y)).collect(), stroke)); };
    let frame = |x: f32, y: f32, w: f32, h: f32, r: u8| {
        p.rect_stroke(Rect::from_min_max(at(x, y), at(x + w, y + h)), CornerRadius::same(r), stroke, StrokeKind::Middle);
    };
    let circle = |x: f32, y: f32, r: f32| { p.circle_stroke(at(x, y), r * size / 24.0, stroke); };
    match g {
        Glyph::Folder => ring(&[(2.0, 5.5), (3.5, 4.0), (8.5, 4.0), (11.0, 6.5), (20.5, 6.5), (22.0, 8.0), (22.0, 18.5), (20.5, 20.0), (3.5, 20.0), (2.0, 18.5)]),
        Glyph::Plus => { line(&[(12.0, 2.0), (12.0, 22.0)]); line(&[(2.0, 12.0), (22.0, 12.0)]); }
        Glyph::AddBox => { frame(2.5, 2.5, 19.0, 19.0, 4); line(&[(12.0, 7.5), (12.0, 16.5)]); line(&[(7.5, 12.0), (16.5, 12.0)]); }
        Glyph::Download => {
            line(&[(12.0, 2.0), (12.0, 14.5)]);
            line(&[(6.5, 9.0), (12.0, 14.5), (17.5, 9.0)]);
            line(&[(2.5, 16.0), (2.5, 19.0), (4.5, 21.0), (19.5, 21.0), (21.5, 19.0), (21.5, 16.0)]);
        }
        Glyph::Check => line(&[(2.5, 13.0), (8.5, 19.0), (22.0, 5.0)]),
        Glyph::Trash => {
            line(&[(3.0, 5.5), (21.0, 5.5)]);
            line(&[(8.5, 5.5), (8.5, 2.5), (15.5, 2.5), (15.5, 5.5)]);
            line(&[(5.0, 5.5), (5.5, 20.0), (7.0, 21.5), (17.0, 21.5), (18.5, 20.0), (19.0, 5.5)]);
        }
        Glyph::Info => { circle(12.0, 12.0, 10.5); line(&[(12.0, 11.0), (12.0, 17.0)]); p.circle_filled(at(12.0, 7.3), width * 0.75, color); }
        Glyph::Alert => {
            ring(&[(12.0, 2.5), (22.5, 21.0), (1.5, 21.0)]);
            line(&[(12.0, 9.0), (12.0, 14.0)]);
            p.circle_filled(at(12.0, 17.6), width * 0.75, color);
        }
        Glyph::Layers => {
            ring(&[(12.0, 2.0), (22.0, 7.0), (12.0, 12.0), (2.0, 7.0)]);
            line(&[(2.0, 12.0), (12.0, 17.0), (22.0, 12.0)]);
            line(&[(2.0, 17.0), (12.0, 22.0), (22.0, 17.0)]);
        }
        Glyph::Bars => { line(&[(5.0, 21.0), (5.0, 14.0)]); line(&[(12.0, 21.0), (12.0, 8.0)]); line(&[(19.0, 21.0), (19.0, 3.0)]); }
        Glyph::Gear => {
            let pts: Vec<(f32, f32)> = (0..48).map(|i| {
                let a = i as f32 / 48.0 * std::f32::consts::TAU;
                // six teeth with flat tops
                let r = 9.0 + 2.0 * ((a * 6.0).cos() * 2.0).clamp(-1.0, 1.0);
                (12.0 + r * a.sin(), 12.0 - r * a.cos())
            }).collect();
            ring(&pts);
            circle(12.0, 12.0, 3.2);
        }
        Glyph::Funnel => ring(&[(2.5, 3.0), (21.5, 3.0), (14.5, 11.5), (14.5, 19.0), (9.5, 21.5), (9.5, 11.5)]),
        Glyph::Database => {
            let oval = |y: f32, from: f32, to: f32| -> Vec<(f32, f32)> {
                (0..=20).map(|i| {
                    let a = from + (to - from) * i as f32 / 20.0;
                    (12.0 + 9.0 * a.cos(), y + 3.2 * a.sin())
                }).collect()
            };
            let half = std::f32::consts::PI;
            line(&oval(5.0, 0.0, 2.0 * half));
            line(&oval(12.0, 0.0, half));
            line(&oval(19.0, 0.0, half));
            line(&[(3.0, 5.0), (3.0, 19.0)]);
            line(&[(21.0, 5.0), (21.0, 19.0)]);
        }
        Glyph::File | Glyph::FilePlus => {
            ring(&[(5.5, 2.0), (14.5, 2.0), (20.0, 7.5), (20.0, 20.5), (18.5, 22.0), (5.5, 22.0), (4.0, 20.5), (4.0, 3.5)]);
            line(&[(14.0, 2.5), (14.0, 8.0), (19.5, 8.0)]);
            if matches!(g, Glyph::FilePlus) { line(&[(12.0, 11.5), (12.0, 18.5)]); line(&[(8.5, 15.0), (15.5, 15.0)]); }
        }
        Glyph::Key => {
            circle(8.0, 16.0, 5.8);
            line(&[(12.3, 11.7), (21.0, 3.0)]);
            line(&[(16.5, 7.5), (19.8, 10.8), (22.0, 8.6)]);
            p.circle_filled(at(7.0, 17.0), width * 0.55, color);
        }
        Glyph::Search => { circle(10.5, 10.5, 8.0); line(&[(16.5, 16.5), (22.0, 22.0)]); }
        Glyph::Lock => {
            frame(3.5, 10.5, 17.0, 11.5, 3);
            line(&[(7.0, 10.5), (7.0, 7.0), (8.5, 3.8), (12.0, 2.3), (15.5, 3.8), (17.0, 7.0), (17.0, 10.5)]);
            p.circle_filled(at(12.0, 16.2), width * 0.7, color);
        }
        Glyph::Dots => { for x in [4.0, 12.0, 20.0] { p.circle_filled(at(x, 12.0), 2.1 * size / 24.0, color); } }
        Glyph::ArrowUp => { line(&[(12.0, 21.0), (12.0, 4.0)]); line(&[(5.5, 10.5), (12.0, 4.0), (18.5, 10.5)]); }
        Glyph::ChevronDown => line(&[(4.0, 8.0), (12.0, 16.0), (20.0, 8.0)]),
        Glyph::Minimize => line(&[(3.0, 18.0), (21.0, 18.0)]),
        Glyph::Maximize => frame(3.0, 3.0, 18.0, 18.0, 2),
        Glyph::Close => { line(&[(4.0, 4.0), (20.0, 20.0)]); line(&[(20.0, 4.0), (4.0, 20.0)]); }
    }
}

/// The app's own icon, next to the title, in `rect`.
pub fn logo(ui: &egui::Ui, rect: Rect) {
    let id = egui::Id::unique("logo");
    let ctx = ui.ctx();
    let texture = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
        let png = eframe::icon_data::from_png_bytes(include_bytes!("../../packaging/linrar.png")).unwrap_or_default();
        let image = egui::ColorImage::from_rgba_unmultiplied([png.width as usize, png.height as usize], &png.rgba);
        // mipmaps: it is drawn far smaller than it is stored
        let options = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
        let texture = ctx.load_texture("logo", image, options);
        ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, whole, Color32::WHITE);
}

/// The open box shown while there is no archive; `top` is the tip of the middle ray.
pub fn open_box(p: &egui::Painter, top: Pos2) {
    // measured on the design, whose box tip is at (737.4, 531.2)
    let at = |x: f32, y: f32| top + vec2(x - 737.4, y - 531.2);
    let pts = |v: &[(f32, f32)]| v.iter().map(|&(x, y)| at(x, y)).collect::<Vec<_>>();
    let line = Color32::from_rgb(0xb0, 0xa0, 0xf6);
    let stroke = Stroke::new(3.8, line);
    let fill = |v: &[(f32, f32)], c: Color32| { p.add(Shape::convex_polygon(pts(v), c, Stroke::NONE)); };
    let ring = |v: &[(f32, f32)]| { p.add(Shape::closed_line(pts(v), stroke)); };
    let body = Color32::from_rgb(0x50, 0x43, 0x91);
    let left = [(695.0, 597.0), (737.4, 592.0), (737.4, 642.4), (695.0, 628.0)];
    let right = [(737.4, 592.0), (779.8, 597.0), (779.8, 628.0), (737.4, 642.4)];
    for side in [left, right] {
        fill(&side, body);
        ring(&side);
    }
    let flap = Color32::from_rgb(0x62, 0x55, 0xae);
    let left = [(696.4, 576.6), (737.4, 589.4), (727.0, 610.0), (684.0, 597.0)];
    let right = [(779.0, 576.6), (791.4, 598.0), (747.8, 610.0), (737.4, 589.4)];
    for side in [left, right] {
        fill(&side, flap);
        ring(&side);
    }
    ring(&[(696.4, 576.6), (737.4, 563.4), (779.0, 576.6), (737.4, 589.4)]);
    for (a, b) in [((712.6, 542.4), (721.4, 552.6)), ((737.4, 531.8), (737.4, 548.4)), ((763.6, 542.0), (754.0, 552.6))] {
        let ends = pts(&[a, b]);
        for e in &ends { p.circle_filled(*e, 2.3, line); }
        p.line_segment([ends[0], ends[1]], Stroke::new(4.6, line));
    }
}
