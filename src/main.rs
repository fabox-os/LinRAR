mod app;
use linrar::{archive, bench, hash, methods, place, update, util};

fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.first().and_then(|a| a.to_str()) {
        Some("-h" | "--help") => {
            println!("Usage: linrar [archive or folder]
       linrar --add FILES...             choose how to pack them
       linrar --add-7z | --add-zip FILES...
       linrar --extract ARCHIVE          choose where to extract
       linrar --extract-here ARCHIVES...
       linrar --extract-to-folder ARCHIVES...
For scripting use linrar-cli.");
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("LinRAR {}", app::VERSION);
            return Ok(());
        }
        _ => {}
    }
    let launch = match app::Launch::parse(args) {
        Ok(l) => l,
        Err(x) => {
            eprintln!("linrar: {x}");
            std::process::exit(2);
        }
    };
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([1474.0 * app::ZOOM, 1067.0 * app::ZOOM]).with_title("LinRAR")
            .with_min_inner_size([1300.0 * app::ZOOM, 760.0 * app::ZOOM])
            // the window draws its own title bar and round corners
            .with_decorations(false).with_transparent(true)
            // matches linrar.desktop, so the desktop shows the right icon
            .with_app_id("linrar")
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../packaging/linrar.png")).unwrap_or_default()),
        ..Default::default()
    };
    eframe::run_native("LinRAR", opts, Box::new(move |cc| {
        cc.egui_ctx.set_zoom_factor(app::ZOOM);
        Ok(Box::new(app::App::new(launch)))
    }))
}
