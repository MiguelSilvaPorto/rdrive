use eframe::egui;
use rdrive_core::ThemePreference;
use std::path::{Path, PathBuf};

/// One-time setup: fonts + spacing. Called once when the app starts.
pub fn init(ctx: &egui::Context) {
    setup_fonts(ctx);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 32.0;
        style.spacing.window_margin = egui::Margin::same(14);
        style.spacing.menu_margin = egui::Margin::same(8);
    });
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    // Prefer a native system font for crisp text, falling back to egui's
    // bundled fonts when unavailable (e.g. minimal Linux).
    load_system_fonts(&mut fonts);

    // Phosphor icon font as fallback for the proportional family: lets every
    // button/sidebar icon render consistently on Windows and Linux instead of
    // relying on platform emoji fonts.
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);

    ctx.set_fonts(fonts);
}

fn load_system_fonts(fonts: &mut egui::FontDefinitions) {
    let mut proportional: Vec<PathBuf> = Vec::new();
    let mut monospace: Vec<PathBuf> = Vec::new();

    #[cfg(windows)]
    {
        let windir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let dir = windir.join("Fonts");
        proportional.push(dir.join("segoeui.ttf"));
        monospace.push(dir.join("consola.ttf"));
    }
    #[cfg(target_os = "linux")]
    {
        proportional.push(PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"));
        proportional.push(PathBuf::from("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"));
        monospace.push(PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"));
    }
    #[cfg(target_os = "macos")]
    {
        proportional.push(PathBuf::from("/System/Library/Fonts/SFNS.ttf"));
        monospace.push(PathBuf::from("/System/Library/Fonts/Menlo.ttc"));
    }

    try_add_font(fonts, "rdrive-ui", &proportional, egui::FontFamily::Proportional);
    try_add_font(
        fonts,
        "rdrive-mono",
        &monospace,
        egui::FontFamily::Monospace,
    );
}

fn try_add_font(
    fonts: &mut egui::FontDefinitions,
    name: &str,
    candidates: &[PathBuf],
    family: egui::FontFamily,
) {
    for path in candidates {
        if let Some(bytes) = read_font(path) {
            fonts.font_data.insert(
                name.to_string(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            if let Some(list) = fonts.families.get_mut(&family) {
                list.insert(0, name.to_string());
            }
            return;
        }
    }
}

fn read_font(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

pub fn apply_theme(ctx: &egui::Context, pref: ThemePreference) {
    let system_dark = ctx
        .input(|i| i.raw.system_theme)
        .map(|t| t == egui::Theme::Dark)
        .unwrap_or_else(|| ctx.style().visuals.dark_mode);
    let dark = match pref {
        ThemePreference::Light => false,
        ThemePreference::Dark => true,
        ThemePreference::System => system_dark,
    };

    let corner = egui::CornerRadius::same(8);
    let mut visuals = if dark {
        let mut v = egui::Visuals::dark();
        v.panel_fill = egui::Color32::from_rgb(24, 26, 32);
        v.window_fill = egui::Color32::from_rgb(30, 33, 41);
        v.extreme_bg_color = egui::Color32::from_rgb(17, 19, 24);
        v.faint_bg_color = egui::Color32::from_rgb(34, 38, 47);
        v.selection.bg_fill = egui::Color32::from_rgb(56, 110, 205);
        v.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(130, 170, 245));
        v.hyperlink_color = egui::Color32::from_rgb(120, 170, 255);
        v.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(43, 48, 59);
        v.widgets.inactive.bg_fill = egui::Color32::from_rgb(43, 48, 59);
        v.widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(58, 65, 80));
        v.widgets.inactive.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(224, 229, 239));
        v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(53, 60, 74);
        v.widgets.hovered.bg_fill = egui::Color32::from_rgb(53, 60, 74);
        v.widgets.hovered.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(78, 88, 108));
        v.widgets.hovered.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(238, 242, 250));
        v.widgets.active.weak_bg_fill = egui::Color32::from_rgb(64, 73, 92);
        v.widgets.active.bg_fill = egui::Color32::from_rgb(64, 73, 92);
        v.widgets.active.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(96, 110, 138));
        v.widgets.active.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
        v.widgets.noninteractive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(48, 53, 66));
        v.widgets.noninteractive.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(210, 216, 228));
        v
    } else {
        let mut v = egui::Visuals::light();
        v.panel_fill = egui::Color32::from_rgb(246, 248, 252);
        v.window_fill = egui::Color32::from_rgb(255, 255, 255);
        v.extreme_bg_color = egui::Color32::from_rgb(255, 255, 255);
        v.faint_bg_color = egui::Color32::from_rgb(236, 240, 247);
        v.selection.bg_fill = egui::Color32::from_rgb(46, 110, 220);
        v.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(120, 165, 240));
        v.hyperlink_color = egui::Color32::from_rgb(30, 100, 210);
        v.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(234, 238, 246);
        v.widgets.inactive.bg_fill = egui::Color32::from_rgb(234, 238, 246);
        v.widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(206, 214, 228));
        v.widgets.inactive.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(35, 40, 52));
        v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(220, 228, 242);
        v.widgets.hovered.bg_fill = egui::Color32::from_rgb(220, 228, 242);
        v.widgets.hovered.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(176, 192, 218));
        v.widgets.hovered.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(20, 25, 35));
        v.widgets.active.weak_bg_fill = egui::Color32::from_rgb(204, 217, 240);
        v.widgets.active.bg_fill = egui::Color32::from_rgb(204, 217, 240);
        v.widgets.active.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(150, 175, 215));
        v.widgets.active.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(15, 20, 30));
        v.widgets.noninteractive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(222, 227, 237));
        v
    };
    visuals.widgets.inactive.corner_radius = corner;
    visuals.widgets.hovered.corner_radius = corner;
    visuals.widgets.active.corner_radius = corner;
    visuals.widgets.open.corner_radius = corner;
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(12);
    visuals.window_corner_radius = egui::CornerRadius::same(12);
    visuals.menu_corner_radius = egui::CornerRadius::same(10);
    visuals.window_stroke = egui::Stroke::new(
        1.0_f32,
        if dark {
            egui::Color32::from_rgb(55, 60, 74)
        } else {
            egui::Color32::from_rgb(210, 215, 225)
        },
    );
    ctx.set_visuals(visuals);
}

pub fn accent() -> egui::Color32 {
    egui::Color32::from_rgb(72, 138, 245)
}

pub fn success_color(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(96, 200, 130)
    } else {
        egui::Color32::from_rgb(30, 140, 75)
    }
}

pub fn danger_color(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(235, 110, 110)
    } else {
        egui::Color32::from_rgb(190, 45, 45)
    }
}

pub fn muted_color(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(150, 158, 175)
    } else {
        egui::Color32::from_rgb(105, 112, 128)
    }
}

pub fn warn_color(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(240, 190, 90)
    } else {
        egui::Color32::from_rgb(160, 110, 10)
    }
}

pub fn card_fill(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(29, 32, 39)
    } else {
        egui::Color32::WHITE
    }
}

pub fn card_border(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(47, 52, 64)
    } else {
        egui::Color32::from_rgb(223, 228, 238)
    }
}

pub fn header_fill(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(27, 30, 36)
    } else {
        egui::Color32::from_rgb(255, 255, 255)
    }
}
