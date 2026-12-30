use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};
use std::sync::Arc;

// Bronce antiguo sobre piedra: verde de cobre para lo activo, ocre para revisar, vino para lo peligroso.
pub const PIEDRA: Color32 = Color32::from_rgb(0xE6, 0xEB, 0xEA);
pub const HOJA: Color32 = Color32::from_rgb(0xF8, 0xFA, 0xF9);
pub const TINTA: Color32 = Color32::from_rgb(0x17, 0x2A, 0x2E);
pub const TENUE: Color32 = Color32::from_rgb(0x55, 0x69, 0x6C);
pub const COBRE: Color32 = Color32::from_rgb(0x1F, 0x6B, 0x66);
pub const MAR: Color32 = Color32::from_rgb(0x1D, 0x3A, 0x40);
pub const OCRE: Color32 = Color32::from_rgb(0x94, 0x5C, 0x0B);
pub const VINO: Color32 = Color32::from_rgb(0x9B, 0x23, 0x35);
pub const LINEA: Color32 = Color32::from_rgb(0xCB, 0xD5, 0xD3);
pub const MARCA: Color32 = Color32::from_rgb(0xC6, 0xE0, 0xDB);

pub fn aplicar(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    let dir = std::path::PathBuf::from(kratos_core::util::dir_windows()).join("Fonts");
    let mut fam = |nombre: &str, archivo: &str, familia: FontFamily| {
        if let Ok(b) = std::fs::read(dir.join(archivo)) {
            f.font_data.insert(nombre.into(), Arc::new(FontData::from_owned(b)));
            let base = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
            let l = f.families.entry(familia).or_insert(base);
            l.insert(0, nombre.into());
        } else if !f.families.contains_key(&familia) {
            let base = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
            f.families.insert(familia, base);
        }
    };
    fam("normal", "segoeui.ttf", FontFamily::Proportional);
    fam("fuerte", "seguisb.ttf", FontFamily::Name("fuerte".into()));
    ctx.set_fonts(f);
    ctx.set_theme(egui::Theme::Light);
    ctx.style_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, FontId::new(23.0, FontFamily::Name("fuerte".into()))),
            (TextStyle::Name("sub".into()), FontId::new(15.5, FontFamily::Name("fuerte".into()))),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(12.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.scroll.floating_width = 6.0;
        s.spacing.scroll.bar_width = 6.0;
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.panel_fill = HOJA;
        v.window_fill = HOJA;
        v.extreme_bg_color = Color32::WHITE;
        v.faint_bg_color = Color32::from_rgb(0xF0, 0xF4, 0xF3);
        v.selection.bg_fill = MARCA;
        v.selection.stroke = Stroke::new(1.0_f32, COBRE);
        v.hyperlink_color = COBRE;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINEA);
        v.widgets.inactive.weak_bg_fill = PIEDRA;
        v.widgets.inactive.bg_fill = PIEDRA;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINEA);
        v.widgets.hovered.weak_bg_fill = MARCA;
        v.widgets.hovered.bg_fill = Color32::from_rgb(0xDF, 0xEC, 0xE9);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, COBRE);
        v.widgets.active.weak_bg_fill = MARCA;
        v.widgets.active.bg_stroke = Stroke::new(2.0_f32, COBRE);
        for w in
            [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive, &mut v.widgets.open]
        {
            w.corner_radius = egui::CornerRadius::same(3);
            w.fg_stroke.color = TINTA;
            w.expansion = 0.0; // nada cambia de tamaño al pasar el mouse
        }
    });
}
pub fn sub(t: impl Into<String>) -> egui::RichText {
    egui::RichText::new(t).text_style(TextStyle::Name("sub".into()))
}
pub fn tenue(t: impl Into<String>) -> egui::RichText {
    egui::RichText::new(t).color(TENUE)
}
