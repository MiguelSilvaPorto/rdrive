use rdrive_core::{format_bytes, CloudCategory, CloudEntry};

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
    if entry.is_dir {
        "📁"
    } else {
        let lower = entry.name.to_lowercase();
        if lower.ends_with(".md") || lower.ends_with(".txt") {
            "📝"
        } else if lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".gif")
        {
            "🖼"
        } else if lower.ends_with(".mp4") || lower.ends_with(".mkv") || lower.ends_with(".mp3") {
            "🎵"
        } else if lower.ends_with(".zip") || lower.ends_with(".rar") || lower.ends_with(".7z") {
            "🗜"
        } else {
            "📄"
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

