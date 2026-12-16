//! Catalog of safe single-file upload limits per cloud provider.
//!
//! Limits are deliberately conservative: exceeding a provider's real limit
//! can cause failed uploads or account restrictions (especially TeraBox, whose
//! unofficial web API is sensitive to oversized uploads). Larger files are
//! split automatically by the transfer manager into safe parts plus a manifest.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CloudLimitInfo {
    /// rclone backend/provider id (e.g. "terabox", "onedrive", "drive").
    pub provider: String,
    pub label: String,
    /// Maximum bytes for a single uploaded file, or None when unknown/unlimited.
    pub max_file_bytes: Option<u64>,
    /// Human-readable limit, e.g. "2 GiB".
    pub max_file_label: String,
    pub notes: String,
}

const GIB: u64 = 1024 * 1024 * 1024;
const TIB: u64 = 1024 * GIB;

/// Safe limit per provider. Unknown providers return no enforced limit.
pub fn cloud_limit(provider: &str) -> CloudLimitInfo {
    let id = provider.trim().to_ascii_lowercase();
    let (label, bytes, notes) = match id.as_str() {
        "terabox" => (
            "TeraBox",
            Some(2 * GIB),
            "Limite seguro de 2 GiB por ficheiro para evitar bloqueios da conta (API web não oficial). Ficheiros maiores são divididos automaticamente em partes + manifesto.",
        ),
        "onedrive" => (
            "Microsoft OneDrive",
            Some(250 * GIB),
            "Limite de 250 GiB por ficheiro no OneDrive/SharePoint.",
        ),
        "drive" | "google drive" => (
            "Google Drive",
            Some(5 * TIB),
            "Limite de 5 TiB por ficheiro no Google Drive.",
        ),
        "google photos" | "googlephotos" => (
            "Google Photos",
            Some(200 * 1024 * 1024),
            "Limite prático de 200 MiB por item para manter a qualidade original.",
        ),
        "dropbox" => (
            "Dropbox",
            Some(2 * TIB),
            "Limite de 2 TiB por ficheiro em planos pagos.",
        ),
        "box" => (
            "Box",
            Some(5 * GIB),
            "Limite típico de 5 GiB por ficheiro (depende do plano).",
        ),
        "s3" | "azureblob" | "azurefiles" | "b2" => (
            if id == "s3" {
                "Amazon S3"
            } else if id == "azureblob" {
                "Azure Blob Storage"
            } else if id == "azurefiles" {
                "Azure Files"
            } else {
                "Backblaze B2"
            },
            Some(5 * TIB),
            "Limite típico de 5 TiB por objeto neste armazenamento.",
        ),
        "mega" => (
            "MEGA",
            Some(20 * GIB),
            "Limite de 20 GiB por ficheiro em planos pagos.",
        ),
        _ => (
            "Outro / desconhecido",
            None,
            "Sem limite conhecido no catálogo; aplica-se o limite do próprio backend.",
        ),
    };
    CloudLimitInfo {
        provider: id,
        label: label.to_string(),
        max_file_bytes: bytes,
        max_file_label: bytes
            .map(format_limit_bytes)
            .unwrap_or_else(|| "sem limite conhecido".to_string()),
        notes: notes.to_string(),
    }
}

pub fn format_limit_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    if bytes >= TIB && bytes % TIB == 0 {
        format!("{} TiB", bytes / TIB)
    } else if bytes >= GIB && bytes % GIB == 0 {
        format!("{} GiB", bytes / GIB)
    } else if bytes >= MIB && bytes % MIB == 0 {
        format!("{} MiB", bytes / MIB)
    } else if bytes >= KIB && bytes % KIB == 0 {
        format!("{} KiB", bytes / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Full catalog shown in the UI.
pub fn cloud_limits_catalog() -> Vec<CloudLimitInfo> {
    [
        "terabox",
        "onedrive",
        "drive",
        "google photos",
        "dropbox",
        "box",
        "mega",
        "s3",
        "azureblob",
        "b2",
    ]
    .iter()
    .map(|p| cloud_limit(p))
    .collect()
}

/// Part size used when automatically splitting an oversized upload.
pub fn split_part_bytes(info: &CloudLimitInfo) -> Option<u64> {
    info.max_file_bytes.map(|limit| {
        // Keep a 10% safety margin below the provider limit and cap at 2 GiB
        // so intermediary parts are easy to resume/retry.
        (limit / 10 * 9).min(2 * GIB).max(1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terabox_limit_is_two_gib() {
        let info = cloud_limit("terabox");
        assert_eq!(info.max_file_bytes, Some(2 * GIB));
        assert_eq!(info.max_file_label, "2 GiB");
        let part = split_part_bytes(&info).unwrap();
        assert!(part < 2 * GIB);
        assert!(part > GIB);
    }

    #[test]
    fn unknown_provider_has_no_forced_limit() {
        let info = cloud_limit("something-new");
        assert!(info.max_file_bytes.is_none());
        assert!(split_part_bytes(&info).is_none());
    }

    #[test]
    fn catalog_contains_terabox() {
        assert!(cloud_limits_catalog()
            .iter()
            .any(|c| c.provider == "terabox"));
    }
}
