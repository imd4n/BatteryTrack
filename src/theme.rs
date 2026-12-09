use std::{fs, path::PathBuf};

use eframe::egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId};

pub const BACKGROUND: Color32 = Color32::from_rgb(18, 18, 20);
pub const PANEL: Color32 = Color32::from_rgb(28, 28, 31);
pub const GRID: Color32 = Color32::from_rgb(55, 55, 60);
pub const TEXT: Color32 = Color32::from_rgb(220, 220, 224);
pub const SUBTLE: Color32 = Color32::from_rgb(150, 150, 158);
pub const BATTERY: Color32 = Color32::from_rgb(78, 201, 223);
pub const AC_POWER: Color32 = Color32::from_rgb(240, 140, 200);
pub const TEMPERATURE: Color32 = Color32::from_rgb(232, 212, 139);
pub const MARKER: Color32 = Color32::from_rgb(120, 230, 160);
pub const SELECTION: Color32 = Color32::from_rgba_unmultiplied_const(150, 90, 190, 45);

const BOLD: &str = "BatteryTrack Bold";

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let mut bold = fonts.families[&FontFamily::Proportional].clone();
    if let Some((regular, bold_face)) = system_fonts() {
        fonts.font_data.insert(
            "BatteryTrack Sans".into(),
            FontData::from_owned(regular).into(),
        );
        fonts
            .font_data
            .insert(BOLD.into(), FontData::from_owned(bold_face).into());
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "BatteryTrack Sans".into());
        bold.insert(0, BOLD.into());
    }
    fonts.families.insert(FontFamily::Name(BOLD.into()), bold);
    ctx.set_fonts(fonts);
}

pub fn header_font() -> FontId {
    FontId::new(19.0, FontFamily::Name(BOLD.into()))
}

fn system_fonts() -> Option<(Vec<u8>, Vec<u8>)> {
    #[cfg(windows)]
    let candidates = [(
        PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts"),
        "arial.ttf",
        "arialbd.ttf",
    )];
    #[cfg(target_os = "macos")]
    let candidates = [(
        PathBuf::from("/System/Library/Fonts/Supplemental"),
        "Arial.ttf",
        "Arial Bold.ttf",
    )];
    #[cfg(target_os = "linux")]
    let candidates = [
        (
            PathBuf::from("/usr/share/fonts/TTF"),
            "Arial.TTF",
            "Arialbd.TTF",
        ),
        (
            PathBuf::from("/usr/share/fonts/liberation"),
            "LiberationSans-Regular.ttf",
            "LiberationSans-Bold.ttf",
        ),
        (
            PathBuf::from("/usr/share/fonts/truetype/liberation2"),
            "LiberationSans-Regular.ttf",
            "LiberationSans-Bold.ttf",
        ),
        (
            PathBuf::from("/usr/share/fonts/truetype/liberation"),
            "LiberationSans-Regular.ttf",
            "LiberationSans-Bold.ttf",
        ),
    ];
    candidates.into_iter().find_map(|(dir, regular, bold)| {
        Some((
            fs::read(dir.join(regular)).ok()?,
            fs::read(dir.join(bold)).ok()?,
        ))
    })
}
