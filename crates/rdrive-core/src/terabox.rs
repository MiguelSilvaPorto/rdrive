//! Pure helpers for TeraBox cookie interpretation and remote naming.
//!
//! The browser extension copies a full `Cookie:` header (`ndus=...; lang=en`).
//! Users may also paste only the `ndus` value, a `Cookie:` header with
//! attributes, multiline cookies, Netscape cookies.txt lines or exported JSON.
//! These helpers normalize all those forms to a single safe header containing
//! `ndus` first.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedTeraBoxCookie {
    pub header: String,
    pub ndus: String,
    pub cookies: Vec<(String, String)>,
}

fn strip_quotes(mut s: &str) -> &str {
    s = s.trim().trim_start_matches('\u{feff}').trim();
    loop {
        let bytes = s.as_bytes();
        if bytes.len() >= 2 {
            let first = bytes[0] as char;
            let last = bytes[bytes.len() - 1] as char;
            if (first == '"' && last == '"')
                || (first == '\'' && last == '\'')
                || (first == '`' && last == '`')
            {
                s = &s[1..s.len() - 1];
                continue;
            }
        }
        break;
    }
    s.trim()
}

fn strip_cookie_prefix(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim();
        if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("cookie:") {
            s = trimmed[7..].trim();
        } else if trimmed.len() >= 11 && trimmed[..11].eq_ignore_ascii_case("set-cookie:") {
            s = trimmed[11..].trim();
        } else {
            return trimmed;
        }
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn is_cookie_attribute(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "path"
            | "domain"
            | "expires"
            | "max-age"
            | "secure"
            | "httponly"
            | "samesite"
            | "priority"
            | "partitioned"
            | "version"
            | "comment"
            | "commenturl"
            | "discard"
            | "port"
    )
}

fn looks_like_raw_ndus_token(value: &str) -> bool {
    let len = value.len();
    (24..=512).contains(&len)
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_'))
}

fn add_cookie(cookies: &mut Vec<(String, String)>, name: &str, value: &str) {
    let name = name.trim();
    let value = value.trim().trim_matches('"');
    if name.is_empty() || is_cookie_attribute(name) {
        return;
    }
    let canonical = if name.eq_ignore_ascii_case("ndus") {
        "ndus".to_string()
    } else {
        name.to_string()
    };
    if let Some(existing) = cookies
        .iter_mut()
        .find(|(n, _)| n.eq_ignore_ascii_case(&canonical))
    {
        // Prefer the first non-empty value (e.g. the canonical .terabox.com
        // cookie over a duplicate/empty cookie from another subdomain).
        if existing.1.is_empty() && !value.is_empty() {
            existing.1 = value.to_string();
        }
        return;
    }
    cookies.push((canonical, value.to_string()));
}

fn parse_json_cookies(input: &str) -> Option<Vec<(String, String)>> {
    let value: serde_json::Value = serde_json::from_str(input).ok()?;
    let mut cookies = Vec::new();
    fn parse_array(
        value: &serde_json::Value,
        cookies: &mut Vec<(String, String)>,
    ) {
        if let Some(arr) = value.as_array() {
            for item in arr {
                if let Some(obj) = item.as_object() {
                    if let (Some(name), Some(val)) = (
                        obj.get("name").and_then(|v| v.as_str()),
                        obj.get("value").and_then(|v| v.as_str()),
                    ) {
                        add_cookie(cookies, name, val);
                    }
                }
            }
        }
    }
    if let Some(obj) = value.as_object() {
        if let Some(cookies_arr) = obj.get("cookies") {
            parse_array(cookies_arr, &mut cookies);
        } else if let (Some(name), Some(val)) = (
            obj.get("name").and_then(|v| v.as_str()),
            obj.get("value").and_then(|v| v.as_str()),
        ) {
            add_cookie(&mut cookies, name, val);
        } else {
            for (name, val) in obj {
                if let Some(s) = val.as_str() {
                    add_cookie(&mut cookies, name, s);
                }
            }
        }
    } else if value.is_array() {
        parse_array(&value, &mut cookies);
    }
    if cookies.is_empty() {
        None
    } else {
        Some(cookies)
    }
}

fn parse_netscape_cookies(input: &str) -> Option<Vec<(String, String)>> {
    let mut cookies = Vec::new();
    for line in input.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() >= 7 {
            add_cookie(&mut cookies, cols[5], cols[6]);
        }
    }
    if cookies.is_empty() {
        None
    } else {
        Some(cookies)
    }
}

fn parse_cookie_pairs(input: &str) -> Vec<(String, String)> {
    let mut cookies = Vec::new();
    let replaced = input.replace(['\r', '\n'], ";");
    for raw_part in replaced.split(';') {
        let mut part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        part = strip_cookie_prefix(part);
        if part.is_empty() || !part.contains('=') {
            continue;
        }
        let (name, value) = part.split_once('=').unwrap();
        add_cookie(&mut cookies, name, value);
    }
    cookies
}

/// Normalizes any supported TeraBox cookie representation into a clean
/// `Cookie:` header. Returns an error when no `ndus` cookie is found.
pub fn normalize_terabox_cookie(input: &str) -> Result<NormalizedTeraBoxCookie, String> {
    let original = strip_quotes(input);
    if original.is_empty() {
        return Err("O cookie do TeraBox está vazio.".to_string());
    }
    let cleaned = strip_cookie_prefix(original);
    let mut cookies: Vec<(String, String)> = Vec::new();

    let trimmed = cleaned.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Some(parsed) = parse_json_cookies(trimmed) {
            cookies = parsed;
        }
    }
    if cookies.is_empty() {
        if let Some(parsed) = parse_netscape_cookies(cleaned) {
            cookies = parsed;
        }
    }
    if cookies.is_empty() {
        // Some clipboard tools percent-encode the whole cookie header.
        let candidate = if !cleaned.contains('=')
            && (cleaned.contains("%3D") || cleaned.contains("%3d"))
        {
            percent_decode(cleaned)
        } else {
            cleaned.to_string()
        };
        let candidate_stripped = strip_cookie_prefix(&candidate).to_string();
        if !candidate_stripped.contains('=') && looks_like_raw_ndus_token(&candidate_stripped) {
            add_cookie(&mut cookies, "ndus", &candidate_stripped);
            add_cookie(&mut cookies, "lang", "en");
        } else {
            cookies = parse_cookie_pairs(&candidate_stripped);
        }
    }

    let ndus = cookies
        .iter()
        .find(|(name, value)| name.eq_ignore_ascii_case("ndus") && !value.is_empty())
        .map(|(_, value)| value.clone())
        .ok_or_else(|| {
            let names: Vec<String> = cookies
                .iter()
                .map(|(name, _)| name.clone())
                .filter(|n| !n.is_empty())
                .take(8)
                .collect();
            if names.is_empty() {
                "Cookie TeraBox inválido: não encontrei o cookie 'ndus'. Copia o cookie completo com a extensão Rdrive.".to_string()
            } else {
                format!(
                    "Cookie TeraBox inválido: falta o cookie 'ndus' (encontrados: {}).",
                    names.join(", ")
                )
            }
        })?;
    if ndus.chars().any(|c| c.is_whitespace() || c.is_control() || c == ';') {
        return Err("Cookie TeraBox inválido: o valor de 'ndus' contém caracteres inválidos.".to_string());
    }
    if !cookies.iter().any(|(name, _)| name.eq_ignore_ascii_case("lang")) {
        add_cookie(&mut cookies, "lang", "en");
    }

    // Canonical order: ndus first, then the remaining cookies.
    let mut ordered: Vec<(String, String)> = Vec::new();
    if let Some(pos) = cookies
        .iter()
        .position(|(name, _)| name.eq_ignore_ascii_case("ndus"))
    {
        ordered.push(cookies.remove(pos));
    }
    ordered.extend(cookies);
    let header = ordered
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("; ");
    let ndus_final = ordered
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("ndus"))
        .map(|(_, value)| value.clone())
        .unwrap_or(ndus);
    Ok(NormalizedTeraBoxCookie {
        header,
        ndus: ndus_final,
        cookies: ordered,
    })
}

/// True when the input looks like a TeraBox cookie (full header or raw ndus
/// token) and parses successfully.
pub fn looks_like_terabox_cookie(input: &str) -> bool {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() && trimmed.len() < 80) {
        // Allow whitespace inside a pasted header, but short random strings
        // with spaces are just names.
        if !trimmed.contains('=') && !trimmed.contains(';') {
            return false;
        }
    }
    normalize_terabox_cookie(trimmed).is_ok()
}

pub fn is_valid_remote_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// Turns a user-typed remote name into a valid rclone/repository remote name.
pub fn sanitize_remote_name(input: &str, fallback: &str) -> String {
    let mut out = String::new();
    let mut last_sep = false;
    for ch in input.trim().chars() {
        if ch.is_alphanumeric() || ch == '-' {
            out.push(ch);
            last_sep = false;
        } else if ch == '_' {
            if !last_sep && !out.is_empty() {
                out.push('_');
                last_sep = true;
            }
        } else if !out.is_empty() && !last_sep {
            out.push('_');
            last_sep = true;
        }
    }
    let mut result = out
        .trim_matches(|c| c == '_' || c == '-')
        .chars()
        .take(64)
        .collect::<String>();
    while result.ends_with('_') {
        result.pop();
    }
    if result.is_empty() {
        fallback.to_string()
    } else {
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_raw_ndus_value() {
        let raw = "YSgDvhTteHuioIeyZRTsUSJSQRFy8oQJBvgswR9w";
        let parsed = normalize_terabox_cookie(raw).unwrap();
        assert_eq!(parsed.ndus, raw);
        assert_eq!(parsed.header, format!("ndus={raw}; lang=en"));
    }

    #[test]
    fn parses_full_cookie_header_with_prefix_and_attributes() {
        let input = "Cookie: ndus=abc123456789012345678901234567890123; lang=pt; Path=/; HttpOnly; Secure";
        let parsed = normalize_terabox_cookie(input).unwrap();
        assert_eq!(parsed.ndus, "abc123456789012345678901234567890123");
        assert_eq!(
            parsed.header,
            "ndus=abc123456789012345678901234567890123; lang=pt"
        );
    }

    #[test]
    fn parses_multiline_and_duplicates() {
        let input = "ndus=firstvalue12345678901234567890123456\nlang=en\nndus=secondvalue";
        let parsed = normalize_terabox_cookie(input).unwrap();
        assert_eq!(parsed.ndus, "firstvalue12345678901234567890123456");
    }

    #[test]
    fn parses_json_exports() {
        let input = r#"{"cookies":[{"name":"lang","value":"en"},{"name":"ndus","value":"jsonndus1234567890123456789012345678"}]}"#;
        let parsed = normalize_terabox_cookie(input).unwrap();
        assert_eq!(parsed.cookies[0].0, "ndus");
        assert_eq!(parsed.cookies[0].1, "jsonndus1234567890123456789012345678");
    }

    #[test]
    fn parses_netscape_cookies_txt() {
        let input = ".terabox.com\tTRUE\t/\tTRUE\t0\tndus\tnetscapendus123456789012345678901234\n";
        let parsed = normalize_terabox_cookie(input).unwrap();
        assert_eq!(parsed.ndus, "netscapendus123456789012345678901234");
    }

    #[test]
    fn rejects_missing_ndus_with_clear_error() {
        let err = normalize_terabox_cookie("lang=en; foo=bar").unwrap_err();
        assert!(err.contains("ndus"), "{err}");
        assert!(err.contains("lang"), "{err}");
    }

    #[test]
    fn sanitizes_remote_names() {
        assert_eq!(sanitize_remote_name("Meu Projeto 2026", "terabox"), "Meu_Projeto_2026");
        assert_eq!(sanitize_remote_name("...", "terabox"), "terabox");
        assert!(is_valid_remote_name("meu_projeto-1"));
        assert!(!is_valid_remote_name("meu projeto"));
    }
}
