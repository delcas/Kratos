#![windows_subsystem = "windows"]
mod datos;
mod tema;
mod vista;

use eframe::egui;

fn main() -> eframe::Result {
    let ic = image::load_from_memory(include_bytes!("../../../recursos/kratos.png")).ok().map(|i| {
        let i = i.into_rgba8();
        egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }
    });
    let mut v = egui::ViewportBuilder::default().with_inner_size([1280.0, 780.0]).with_min_inner_size([940.0, 560.0]).with_title("Kratos");
    if let Some(i) = ic {
        v = v.with_icon(i);
    }
    eframe::run_native(
        "Kratos",
        eframe::NativeOptions { viewport: v, centered: true, ..Default::default() },
        Box::new(|cc| {
            tema::aplicar(&cc.egui_ctx);
            Ok(Box::new(vista::App::nueva(cc.egui_ctx.clone())))
        }),
    )
}
