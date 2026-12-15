use eframe::egui;
use rdrive_core::ThemePreference;
use std::path::{Path, PathBuf};

/// One-time setup: fonts + spacing. Called once when the app starts.
pub fn init(ctx: &egui::Context) {
    setup_fonts(ctx);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
        // Keep modal/window padding and title bars compact.
        style.spacing.window_margin = egui::Margin::symmetric(10, 8);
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

/// Duration of the dark <-> light cross-fade. Long enough to be easy on the
/// eyes (no white flash), short enough to still feel responsive.
const THEME_TRANSITION_SECS: f32 = 0.55;

struct ThemeAnim {
    /// 0.0 = fully dark, 1.0 = fully light.
    blend: f32,
    initialized: bool,
    applied: bool,
    last_applied_blend: f32,
    last: std::time::Instant,
}

thread_local! {
    static THEME_ANIM: std::cell::RefCell<ThemeAnim> = std::cell::RefCell::new(ThemeAnim {
        blend: 0.0,
        initialized: false,
        applied: false,
        last_applied_blend: f32::NAN,
        last: std::time::Instant::now(),
    });
}

/// Resolves the effective dark/light mode for the given preference, taking
/// the OS theme into account when `System` is selected.
pub fn effective_dark(ctx: &egui::Context, pref: ThemePreference) -> bool {
    let system_dark = ctx
        .input(|i| i.raw.system_theme)
        .map(|t| t == egui::Theme::Dark)
        .unwrap_or_else(|| ctx.style().visuals.dark_mode);
    match pref {
        ThemePreference::Light => false,
        ThemePreference::Dark => true,
        ThemePreference::System => system_dark,
    }
}

pub fn apply_theme(ctx: &egui::Context, pref: ThemePreference) {
    let target_dark = effective_dark(ctx, pref);
    let target = if target_dark { 0.0 } else { 1.0 };

    let (blend, needs_apply) = THEME_ANIM.with(|cell| {
        let mut anim = cell.borrow_mut();
        let now = std::time::Instant::now();
        if !anim.initialized {
            anim.initialized = true;
            anim.blend = target;
            anim.last = now;
        } else {
            let dt = now.duration_since(anim.last).as_secs_f32().clamp(0.0, 0.1);
            anim.last = now;
            let delta = target - anim.blend;
            if delta.abs() > 0.0001 {
                let step = dt / THEME_TRANSITION_SECS;
                anim.blend = (anim.blend + delta.clamp(-step, step)).clamp(0.0, 1.0);
                if (anim.blend - target).abs() <= 0.0001 {
                    anim.blend = target;
                } else {
                    // Keep animating even without user input.
                    ctx.request_repaint();
                }
            }
        }
        let needs_apply = !anim.applied
            || anim.last_applied_blend.is_nan()
            || (anim.blend - anim.last_applied_blend).abs() > 0.00001;
        if needs_apply {
            anim.applied = true;
            anim.last_applied_blend = anim.blend;
        }
        (anim.blend, needs_apply)
    });

    // Once the transition settles, stop rebuilding/reapplying the visuals
    // every frame (important for smooth window dragging and lower idle CPU).
    if !needs_apply {
        return;
    }
    let t = smoothstep(blend);
    let dark = build_visuals(true);
    let light = build_visuals(false);
    ctx.set_visuals(blend_visuals(&dark, &light, t));
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn srgb_to_linear(c: u8) -> f32 {
    let x = c as f32 / 255.0;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(x: f32) -> u8 {
    let x = x.clamp(0.0, 1.0);
    let v = if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Gamma-correct colour interpolation so the dark <-> light cross-fade looks
/// even and doesn't brighten too abruptly in the middle.
fn lerp_color(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    if a == b {
        return a;
    }
    let r = linear_to_srgb(lerp_f32(srgb_to_linear(a.r()), srgb_to_linear(b.r()), t));
    let g = linear_to_srgb(lerp_f32(srgb_to_linear(a.g()), srgb_to_linear(b.g()), t));
    let bl = linear_to_srgb(lerp_f32(srgb_to_linear(a.b()), srgb_to_linear(b.b()), t));
    let alpha = lerp_f32(a.a() as f32, b.a() as f32, t).round().clamp(0.0, 255.0) as u8;
    egui::Color32::from_rgba_unmultiplied(r, g, bl, alpha)
}

fn lerp_stroke(a: egui::Stroke, b: egui::Stroke, t: f32) -> egui::Stroke {
    egui::Stroke::new(lerp_f32(a.width, b.width, t), lerp_color(a.color, b.color, t))
}

fn blend_widget(
    dst: &mut egui::style::WidgetVisuals,
    dark: &egui::style::WidgetVisuals,
    light: &egui::style::WidgetVisuals,
    t: f32,
) {
    dst.bg_fill = lerp_color(dark.bg_fill, light.bg_fill, t);
    dst.weak_bg_fill = lerp_color(dark.weak_bg_fill, light.weak_bg_fill, t);
    dst.bg_stroke = lerp_stroke(dark.bg_stroke, light.bg_stroke, t);
    dst.fg_stroke = lerp_stroke(dark.fg_stroke, light.fg_stroke, t);
    dst.expansion = lerp_f32(dark.expansion, light.expansion, t);
}

fn blend_visuals(dark: &egui::Visuals, light: &egui::Visuals, t: f32) -> egui::Visuals {
    let mut v = if t < 0.5 {
        dark.clone()
    } else {
        light.clone()
    };
    v.dark_mode = t < 0.5;

    v.panel_fill = lerp_color(dark.panel_fill, light.panel_fill, t);
    v.window_fill = lerp_color(dark.window_fill, light.window_fill, t);
    v.extreme_bg_color = lerp_color(dark.extreme_bg_color, light.extreme_bg_color, t);
    v.faint_bg_color = lerp_color(dark.faint_bg_color, light.faint_bg_color, t);
    v.code_bg_color = lerp_color(dark.code_bg_color, light.code_bg_color, t);
    v.hyperlink_color = lerp_color(dark.hyperlink_color, light.hyperlink_color, t);
    v.warn_fg_color = lerp_color(dark.warn_fg_color, light.warn_fg_color, t);
    v.error_fg_color = lerp_color(dark.error_fg_color, light.error_fg_color, t);
    v.selection.bg_fill = lerp_color(dark.selection.bg_fill, light.selection.bg_fill, t);
    v.selection.stroke = lerp_stroke(dark.selection.stroke, light.selection.stroke, t);
    v.window_stroke = lerp_stroke(dark.window_stroke, light.window_stroke, t);

    blend_widget(
        &mut v.widgets.noninteractive,
        &dark.widgets.noninteractive,
        &light.widgets.noninteractive,
        t,
    );
    blend_widget(
        &mut v.widgets.inactive,
        &dark.widgets.inactive,
        &light.widgets.inactive,
        t,
    );
    blend_widget(
        &mut v.widgets.hovered,
        &dark.widgets.hovered,
        &light.widgets.hovered,
        t,
    );
    blend_widget(
        &mut v.widgets.active,
        &dark.widgets.active,
        &light.widgets.active,
        t,
    );
    blend_widget(
        &mut v.widgets.open,
        &dark.widgets.open,
        &light.widgets.open,
        t,
    );
    v
}

fn build_visuals(dark: bool) -> egui::Visuals {
    let corner = egui::CornerRadius::same(8);
    let mut visuals = if dark {
        let mut v = egui::Visuals::dark();
        v.panel_fill = egui::Color32::from_rgb(24, 26, 32);
        v.window_fill = egui::Color32::from_rgb(30, 33, 41);
        v.extreme_bg_color = egui::Color32::from_rgb(17, 19, 24);
        v.faint_bg_color = egui::Color32::from_rgb(34, 38, 47);
        v.selection.bg_fill = egui::Color32::from_rgb(56, 110, 205);
        v.selection.stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(130, 170, 245));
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
        v.selection.stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(120, 165, 240));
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
    visuals.widgets.open = visuals.widgets.active.clone();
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
    visuals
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
