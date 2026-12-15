use crate::theme;
use eframe::egui::{self, Color32, RichText, Stroke};
use rdrive_core::{format_bytes, CloudCategory, CloudEntry};

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

struct Palette {
    bg: Color32,
    hover: Color32,
    active: Color32,
    border: Color32,
    border_hover: Color32,
    text: Color32,
}

fn palette(dark: bool, kind: BtnKind) -> Palette {
    match (kind, dark) {
        (BtnKind::Primary, _) => Palette {
            bg: Color32::from_rgb(58, 116, 226),
            hover: Color32::from_rgb(72, 132, 244),
            active: Color32::from_rgb(46, 98, 200),
            border: Color32::from_rgb(72, 132, 244),
            border_hover: Color32::from_rgb(110, 160, 250),
            text: Color32::WHITE,
        },
        (BtnKind::Secondary, true) => Palette {
            bg: Color32::from_rgb(42, 47, 58),
            hover: Color32::from_rgb(55, 62, 77),
            active: Color32::from_rgb(66, 75, 93),
            border: Color32::from_rgb(62, 69, 86),
            border_hover: Color32::from_rgb(86, 96, 118),
            text: Color32::from_rgb(228, 233, 243),
        },
        (BtnKind::Secondary, false) => Palette {
            bg: Color32::from_rgb(255, 255, 255),
            hover: Color32::from_rgb(240, 244, 251),
            active: Color32::from_rgb(226, 233, 247),
            border: Color32::from_rgb(204, 212, 226),
            border_hover: Color32::from_rgb(166, 182, 210),
            text: Color32::from_rgb(34, 40, 52),
        },
        (BtnKind::Ghost, true) => Palette {
            bg: Color32::TRANSPARENT,
            hover: Color32::from_rgb(44, 49, 61),
            active: Color32::from_rgb(56, 63, 79),
            border: Color32::TRANSPARENT,
            border_hover: Color32::from_rgb(60, 66, 82),
            text: Color32::from_rgb(214, 220, 234),
        },
        (BtnKind::Ghost, false) => Palette {
            bg: Color32::TRANSPARENT,
            hover: Color32::from_rgb(232, 237, 246),
            active: Color32::from_rgb(218, 226, 241),
            border: Color32::TRANSPARENT,
            border_hover: Color32::from_rgb(210, 218, 233),
            text: Color32::from_rgb(45, 52, 66),
        },
        (BtnKind::Danger, true) => Palette {
            bg: Color32::from_rgb(58, 32, 36),
            hover: Color32::from_rgb(82, 42, 48),
            active: Color32::from_rgb(100, 50, 56),
            border: Color32::from_rgb(108, 56, 63),
            border_hover: Color32::from_rgb(148, 72, 80),
            text: Color32::from_rgb(250, 170, 170),
        },
        (BtnKind::Danger, false) => Palette {
            bg: Color32::from_rgb(255, 242, 242),
            hover: Color32::from_rgb(255, 226, 226),
            active: Color32::from_rgb(250, 208, 208),
            border: Color32::from_rgb(238, 176, 176),
            border_hover: Color32::from_rgb(222, 136, 136),
            text: Color32::from_rgb(180, 38, 38),
        },
    }
}

fn apply_palette(ui: &mut egui::Ui, p: &Palette, enabled: bool) {
    let dark = ui.visuals().dark_mode;
    let text = if enabled {
        p.text
    } else if dark {
        Color32::from_rgb(112, 119, 135)
    } else {
        Color32::from_rgb(150, 156, 170)
    };
    let (bg, hov, act, border) = if enabled {
        (p.bg, p.hover, p.active, p.border)
    } else {
        let disabled = if dark {
            Color32::from_rgb(36, 40, 49)
        } else {
            Color32::from_rgb(236, 239, 245)
        };
        let disabled_border = if dark {
            Color32::from_rgb(50, 55, 67)
        } else {
            Color32::from_rgb(218, 223, 233)
        };
        (disabled, disabled, disabled, disabled_border)
    };
    let _ = p.border_hover;
    let w = &mut ui.visuals_mut().widgets;
    for (state, fill, stroke) in [
        (&mut w.inactive, bg, border),
        (&mut w.hovered, hov, if enabled { p.border_hover } else { border }),
        (&mut w.active, act, if enabled { p.border_hover } else { border }),
    ] {
        state.weak_bg_fill = fill;
        state.bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0_f32, stroke);
        state.fg_stroke = Stroke::new(1.0_f32, text);
        state.corner_radius = egui::CornerRadius::same(8);
        state.expansion = 0.0;
    }
}

/// Consistent rounded button with padding and hover states.
pub fn button(ui: &mut egui::Ui, label: impl Into<String>, kind: BtnKind) -> egui::Response {
    button_enabled(ui, label, kind, true)
}

/// Splits a label starting with a Phosphor icon glyph (Private Use Area)
/// from its visible text, so icon and text can be laid out and centred
/// separately with a consistent gap.
fn split_icon_label(label: &str) -> (Option<char>, &str) {
    let mut chars = label.chars();
    match chars.next() {
        Some(c) if ('\u{E000}'..='\u{F8FF}').contains(&c) => {
            (Some(c), chars.as_str().trim_start())
        }
        _ => (None, label),
    }
}

pub fn button_enabled(
    ui: &mut egui::Ui,
    label: impl Into<String>,
    kind: BtnKind,
    enabled: bool,
) -> egui::Response {
    let label = label.into();
    let dark = ui.visuals().dark_mode;
    let p = palette(dark, kind);
    let text_color = if enabled {
        p.text
    } else if dark {
        Color32::from_rgb(112, 119, 135)
    } else {
        Color32::from_rgb(150, 156, 170)
    };
    let (icon, text) = split_icon_label(&label);

    let font = egui::FontId::proportional(13.5);
    let icon_font = egui::FontId::proportional(15.0);
    let text_galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), text_color);
    let icon_galley = icon.map(|ic| {
        ui.painter()
            .layout_no_wrap(ic.to_string(), icon_font.clone(), text_color)
    });

    let gap = if icon_galley.is_some() && !text.is_empty() {
        6.0
    } else {
        0.0
    };
    let icon_w = icon_galley.as_ref().map_or(0.0, |g| g.size().x);
    let content_w = icon_w + gap + text_galley.size().x;
    let content_h = text_galley
        .size()
        .y
        .max(icon_galley.as_ref().map_or(0.0, |g| g.size().y));

    let pad_x = 12.0;
    let desired = egui::vec2(
        (content_w + 2.0 * pad_x).max(0.0),
        (content_h + 12.0).max(32.0),
    );
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(desired, sense);

    if ui.is_rect_visible(rect) {
        let (bg, border) = if !enabled {
            let bg = if dark {
                Color32::from_rgb(36, 40, 49)
            } else {
                Color32::from_rgb(236, 239, 245)
            };
            let border = if dark {
                Color32::from_rgb(50, 55, 67)
            } else {
                Color32::from_rgb(218, 223, 233)
            };
            (bg, border)
        } else if response.is_pointer_button_down_on() {
            (p.active, p.border_hover)
        } else if response.hovered() {
            (p.hover, p.border_hover)
        } else {
            (p.bg, p.border)
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            egui::CornerRadius::same(8),
            bg,
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );
        // Draw icon + text as one group, perfectly centred inside the button.
        let start_x = rect.center().x - content_w / 2.0;
        if let Some(icon_galley) = icon_galley {
            let pos = egui::pos2(
                start_x,
                rect.center().y - icon_galley.size().y / 2.0,
            );
            painter.galley(pos, icon_galley, text_color);
        }
        let text_pos = egui::pos2(
            start_x + icon_w + gap,
            rect.center().y - text_galley.size().y / 2.0,
        );
        painter.galley(text_pos, text_galley, text_color);
    }

    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Square icon-only button with a tooltip.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: &str,
    tooltip: &str,
    kind: BtnKind,
) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let p = palette(dark, kind);
    let text_color = p.text;
    let icon = icon.to_string();
    let resp = ui
        .scope(|ui| {
            apply_palette(ui, &p, true);
            let btn = egui::Button::new(RichText::new(icon).size(16.0).color(text_color))
                .corner_radius(egui::CornerRadius::same(8))
                .min_size(egui::vec2(34.0, 32.0));
            ui.add(btn)
        })
        .inner;
    resp.on_hover_text(tooltip)
}

/// Full-width left-aligned sidebar navigation button.
pub fn nav_button(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let width = ui.available_width();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, 36.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if selected {
            if dark {
                Color32::from_rgb(34, 61, 104)
            } else {
                Color32::from_rgb(222, 235, 255)
            }
        } else if response.hovered() {
            if dark {
                Color32::from_rgb(38, 42, 52)
            } else {
                Color32::from_rgb(232, 236, 243)
            }
        } else {
            Color32::TRANSPARENT
        };
        let text_color = if selected {
            if dark {
                Color32::from_rgb(238, 244, 255)
            } else {
                Color32::from_rgb(24, 82, 178)
            }
        } else {
            ui.visuals().text_color()
        };
        let painter = ui.painter();
        painter.rect_filled(rect, egui::CornerRadius::same(8), bg);
        if selected {
            let border = if dark {
                Color32::from_rgb(58, 102, 172)
            } else {
                Color32::from_rgb(160, 196, 244)
            };
            painter.rect_stroke(
                rect,
                egui::CornerRadius::same(8),
                Stroke::new(1.0_f32, border),
                egui::StrokeKind::Inside,
            );
        }
        let center_y = rect.center().y;
        let icon_rect = painter.text(
            egui::pos2(rect.left() + 12.0, center_y),
            egui::Align2::LEFT_CENTER,
            icon,
            egui::FontId::proportional(16.0),
            text_color,
        );
        painter.text(
            egui::pos2(icon_rect.right() + 10.0, center_y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(14.0),
            text_color,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Grouped card container with consistent radius, border and padding.
pub fn card<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let dark = ui.visuals().dark_mode;
    egui::Frame::new()
        .fill(theme::card_fill(dark))
        .stroke(Stroke::new(1.0_f32, theme::card_border(dark)))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(14))
        .show(ui, add_contents)
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDrives() -> u32;
}

/// Free Windows drive letters (from Z down to D) that can be used as mount
/// points.
pub fn free_drive_letters() -> Vec<char> {
    #[cfg(windows)]
    {
        let mask = unsafe { GetLogicalDrives() };
        ('D'..='Z')
            .rev()
            .filter(|c| {
                let bit = *c as u8 - b'A';
                mask & (1u32 << bit) == 0
            })
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Small muted section label (e.g. sidebar headings).
pub fn section_label(ui: &mut egui::Ui, text: &str) {
    let dark = ui.visuals().dark_mode;
    ui.label(
        RichText::new(text)
            .size(11.0)
            .strong()
            .color(theme::muted_color(dark)),
    );
}

// ---------------------------------------------------------------------------
// Provider brand icons
// ---------------------------------------------------------------------------

/// Embedded 64x64 PNG icon for known rclone providers.
pub fn provider_icon_png(id: &str) -> Option<&'static [u8]> {
    let bytes: &'static [u8] = match id {
        "azureblob" => include_bytes!("../../../assets/providers/azureblob.png"),
        "azurefiles" => include_bytes!("../../../assets/providers/azurefiles.png"),
        "b2" => include_bytes!("../../../assets/providers/b2.png"),
        "box" => include_bytes!("../../../assets/providers/box.png"),
        "cloudinary" => include_bytes!("../../../assets/providers/cloudinary.png"),
        "drive" => include_bytes!("../../../assets/providers/drive.png"),
        "dropbox" => include_bytes!("../../../assets/providers/dropbox.png"),
        "fichier" => include_bytes!("../../../assets/providers/fichier.png"),
        "filen" => include_bytes!("../../../assets/providers/filen.png"),
        "filescom" => include_bytes!("../../../assets/providers/filescom.png"),
        "gofile" => include_bytes!("../../../assets/providers/gofile.png"),
        "google cloud storage" => {
            include_bytes!("../../../assets/providers/google-cloud-storage.png")
        }
        "google photos" => include_bytes!("../../../assets/providers/google-photos.png"),
        "hidrive" => include_bytes!("../../../assets/providers/hidrive.png"),
        "huaweidrive" => include_bytes!("../../../assets/providers/huaweidrive.png"),
        "imagekit" => include_bytes!("../../../assets/providers/imagekit.png"),
        "internetarchive" => {
            include_bytes!("../../../assets/providers/internetarchive.png")
        }
        "internxt" => include_bytes!("../../../assets/providers/internxt.png"),
        "jottacloud" => include_bytes!("../../../assets/providers/jottacloud.png"),
        "kdrive" => include_bytes!("../../../assets/providers/kdrive.png"),
        "koofr" => include_bytes!("../../../assets/providers/koofr.png"),
        "mailru" => include_bytes!("../../../assets/providers/mailru.png"),
        "mega" => include_bytes!("../../../assets/providers/mega.png"),
        "onedrive" => include_bytes!("../../../assets/providers/onedrive.png"),
        "pcloud" => include_bytes!("../../../assets/providers/pcloud.png"),
        "pikpak" => include_bytes!("../../../assets/providers/pikpak.png"),
        "pixeldrain" => include_bytes!("../../../assets/providers/pixeldrain.png"),
        "premiumizeme" => include_bytes!("../../../assets/providers/premiumizeme.png"),
        "protondrive" => include_bytes!("../../../assets/providers/protondrive.png"),
        "putio" => include_bytes!("../../../assets/providers/putio.png"),
        "s3" => include_bytes!("../../../assets/providers/s3.png"),
        "seafile" => include_bytes!("../../../assets/providers/seafile.png"),
        "sharefile" => include_bytes!("../../../assets/providers/sharefile.png"),
        "sharepoint" => include_bytes!("../../../assets/providers/sharepoint.png"),
        "sia" => include_bytes!("../../../assets/providers/sia.png"),
        "storj" => include_bytes!("../../../assets/providers/storj.png"),
        "swift" => include_bytes!("../../../assets/providers/swift.png"),
        "terabox" => include_bytes!("../../../assets/providers/terabox.png"),
        "ulozto" => include_bytes!("../../../assets/providers/ulozto.png"),
        "yandex" => include_bytes!("../../../assets/providers/yandex.png"),
        "zoho" => include_bytes!("../../../assets/providers/zoho.png"),
        _ => return None,
    };
    Some(bytes)
}

/// Phosphor fallback icon for providers without a bundled brand image.
pub fn provider_fallback_icon(id: &str) -> &'static str {
    use egui_phosphor::regular as ph;
    match id {
        "local" | "smb" => ph::HARD_DRIVES,
        "crypt" => ph::LOCK,
        "alias" => ph::LINK,
        "webdav" | "http" | "sftp" | "ftp" => ph::GLOBE,
        "union" | "compress" | "chunker" | "hasher" => ph::STACK,
        _ => ph::CLOUD,
    }
}

pub fn provider_icon_texture(
    ctx: &egui::Context,
    id: &str,
) -> Option<egui::TextureHandle> {
    let bytes = provider_icon_png(id)?;
    let key = format!("rdrive-provider-icon:{id}");
    let tex_id = egui::Id::new(&key);
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(tex_id)) {
        return Some(tex);
    }
    let decoded =
        image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?.to_rgba8();
    let (w, h) = decoded.dimensions();
    let color_image =
        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], decoded.as_raw());
    let tex = ctx.load_texture(key, color_image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(tex_id, tex.clone()));
    Some(tex)
}

/// Draws the provider's brand icon (or a themed fallback glyph).
pub fn provider_icon(ui: &mut egui::Ui, id: &str, size: f32) -> egui::Response {
    if let Some(tex) = provider_icon_texture(ui.ctx(), id) {
        ui.add(egui::Image::new((tex.id(), egui::vec2(size, size))))
    } else {
        ui.label(
            RichText::new(provider_fallback_icon(id))
                .size(size * 0.9)
                .color(theme::accent()),
        )
    }
}

// ---------------------------------------------------------------------------
// Icons / formatting helpers
// ---------------------------------------------------------------------------

pub fn provider_label(kind: &str) -> &'static str {
    match kind {
        "drive" => "Google Drive",
        "onedrive" => "Microsoft OneDrive",
        "dropbox" => "Dropbox",
        "box" => "Box",
        "pcloud" => "pCloud",
        "yandex" => "Yandex Disk",
        "google photos" => "Google Photos",
        "hidrive" => "HiDrive",
        "mega" => "Mega",
        "s3" => "Amazon S3",
        "webdav" => "WebDAV",
        "sftp" => "SFTP",
        "crypt" => "Crypt",
        "local" => "Local",
        _ => "Outro",
    }
}

pub fn category_supported_for_provider(category: CloudCategory, kind: &str) -> bool {
    match category {
        CloudCategory::MyDrive => true,
        _ => kind == "drive",
    }
}

pub fn entry_icon(entry: &CloudEntry) -> &'static str {
    use egui_phosphor::regular as ph;
    if entry.is_dir {
        ph::FOLDER
    } else {
        let lower = entry.name.to_lowercase();
        if lower.ends_with(".md") || lower.ends_with(".txt") {
            ph::FILE_TEXT
        } else {
            ph::FILE
        }
    }
}

pub fn format_size(entry: &CloudEntry) -> String {
    if entry.is_dir {
        "—".to_string()
    } else {
        format_bytes(entry.size.max(0) as u64)
    }
}

pub fn short_date(mod_time: &str) -> String {
    if mod_time.is_empty() {
        return "—".to_string();
    }
    let cleaned = mod_time.replace('T', " ");
    cleaned.chars().take(16).collect()
}

pub fn kind_display_name(remote_type: &str) -> String {
    provider_label(remote_type).to_string()
}

pub fn human_iso(iso: &str) -> String {
    if iso.is_empty() {
        return "—".to_string();
    }
    iso.replace('T', " ").chars().take(19).collect()
}
