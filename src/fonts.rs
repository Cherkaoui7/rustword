use crate::document::FontFamily;
use eframe::egui::{self, FontData, FontDefinitions};
use std::path::Path;
use std::sync::Arc;

pub fn load_fonts() -> FontDefinitions {
    let mut definitions = FontDefinitions::default();
    let fallback = definitions
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut first_ui_font = None;
    let mut first_mono_font = None;

    for font in FontFamily::ALL {
        let files = match font {
            FontFamily::SegoeUI => [
                "segoeui.ttf",
                "segoeuib.ttf",
                "segoeuii.ttf",
                "segoeuiz.ttf",
            ],
            FontFamily::Arial => ["arial.ttf", "arialbd.ttf", "ariali.ttf", "arialbi.ttf"],
            FontFamily::TimesNewRoman => ["times.ttf", "timesbd.ttf", "timesi.ttf", "timesbi.ttf"],
            FontFamily::Georgia => [
                "georgia.ttf",
                "georgiab.ttf",
                "georgiai.ttf",
                "georgiaz.ttf",
            ],
            FontFamily::CourierNew => ["cour.ttf", "courbd.ttf", "couri.ttf", "courbi.ttf"],
        };
        for (index, variant) in ["Regular", "Bold", "Italic", "BoldItalic"]
            .iter()
            .enumerate()
        {
            let family_name = format!("{}-{variant}", font.name());
            let family = egui::FontFamily::Name(Arc::from(family_name.clone()));
            let path = Path::new("C:\\Windows\\Fonts").join(files[index]);
            if let Ok(bytes) = std::fs::read(path) {
                let data_name = format!("font-{family_name}");
                definitions
                    .font_data
                    .insert(data_name.clone(), Arc::new(FontData::from_owned(bytes)));
                definitions.families.insert(family, vec![data_name.clone()]);
                if font == FontFamily::SegoeUI && index == 0 {
                    first_ui_font = Some(data_name.clone());
                }
                if font == FontFamily::CourierNew && index == 0 {
                    first_mono_font = Some(data_name);
                }
            } else {
                definitions.families.insert(family, fallback.clone());
            }
        }
    }
    if let Some(ui_font) = first_ui_font {
        definitions
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, ui_font);
    }
    if let Some(mono_font) = first_mono_font {
        definitions
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, mono_font);
    }
    definitions
}
