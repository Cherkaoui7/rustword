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
    let mut symbol_fonts: Vec<String> = Vec::new();
    for (name, file) in [
        ("rustword-segoe-ui-symbol", "seguisym.ttf"),
        ("rustword-segoe-ui-emoji", "seguiemj.ttf"),
        ("rustword-consolas", "consola.ttf"),
    ] {
        let path = Path::new("C:\\Windows\\Fonts").join(file);
        if let Ok(bytes) = std::fs::read(path) {
            definitions
                .font_data
                .insert(name.to_string(), Arc::new(FontData::from_owned(bytes)));
            symbol_fonts.push(name.to_string());
        }
    }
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
                let mut family_fonts = vec![data_name.clone()];
                family_fonts.extend(symbol_fonts.iter().cloned());
                family_fonts.extend(fallback.iter().cloned());
                definitions.families.insert(family, family_fonts);
                if font == FontFamily::SegoeUI && index == 0 {
                    first_ui_font = Some(data_name.clone());
                }
                if font == FontFamily::CourierNew && index == 0 {
                    first_mono_font = Some(data_name);
                }
            } else {
                let mut family_fonts = symbol_fonts.clone();
                family_fonts.extend(fallback.iter().cloned());
                definitions.families.insert(family, family_fonts);
            }
        }
    }
    if let Some(ui_font) = first_ui_font {
        let family = definitions
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default();
        family.insert(0, ui_font);
        family.extend(symbol_fonts.iter().cloned());
    }
    if let Some(mono_font) = first_mono_font {
        let family = definitions
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default();
        family.insert(0, mono_font);
        family.extend(symbol_fonts.iter().cloned());
    }
    definitions
}
