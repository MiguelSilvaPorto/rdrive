use eframe::egui;
use rdrive_core::ThemePreference;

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

    let mut visuals = if dark {
        let mut v = egui::Visuals::dark();
        v.panel_fill = egui::Color32::from_rgb(24, 26, 32);
        v.window_fill = egui::Color32::from_rgb(30, 33, 41);
        v.extreme_bg_color = egui::Color32::from_rgb(18, 20, 25);
        v.faint_bg_color = egui::Color32::from_rgb(34, 38, 47);
        v.selection.bg_fill = egui::Color32::from_rgb(56, 120, 220);
        v.widgets.inactive.bg_fill = egui::Color32::from_rgb(45, 50, 62);
        v.widgets.hovered.bg_fill = egui::Color32::from_rgb(60, 68, 86);
        v.widgets.active.bg_fill = egui::Color32::from_rgb(72, 110, 190);
        v
    } else {
        let mut v = egui::Visuals::light();
        v.panel_fill = egui::Color32::from_rgb(245, 247, 251);
        v.window_fill = egui::Color32::from_rgb(255, 255, 255);
        v.extreme_bg_color = egui::Color32::from_rgb(255, 255, 255);
        v.faint_bg_color = egui::Color32::from_rgb(235, 238, 245);
        v.selection.bg_fill = egui::Color32::from_rgb(46, 110, 220);
        v.widgets.inactive.bg_fill = egui::Color32::from_rgb(232, 236, 244);
        v.widgets.hovered.bg_fill = egui::Color32::from_rgb(214, 224, 240);
        v.widgets.active.bg_fill = egui::Color32::from_rgb(190, 210, 245);
        v
    };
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
    egui::Color32::from_rgb(66, 133, 244)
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
