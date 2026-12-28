//! Collection page customization: defaults, validation, and media checks.

use crate::codec::IMPERIAL_NAME;
use crate::ipfs::cid_path_ok;

/// Live Imperial Tesserae collection id.
pub const IMPERIAL_COLLECTION_ID: &str =
    "1aa54c873079ad8771293c30d86fa745cca49a054bc121f0bf085603660f4cfd";
/// Demo-mode Imperial Tesserae collection id.
pub const IMPERIAL_DEMO_COLLECTION_ID: &str =
    "5555555555555555555555555555555555555555555555555555555555555555";
/// Default Imperial Tesserae banner served from brand assets.
pub const IMPERIAL_BANNER_PATH: &str = "/brand/imperial-tesserae-banner.webp";
/// Default Imperial Tesserae gold-leaf accent.
pub const IMPERIAL_ACCENT: &str = "#c9a227";
/// Upgraded Imperial Tesserae bio shown until a creator saves a custom description.
pub const IMPERIAL_BIO: &str = "Imperial Tesserae is a 333-piece collection of Byzantine gold-leaf mosaics, set tile by tile in radiant gold, deep lapis, and imperial crimson. It holds 321 generative portraits of haloed emperors, empresses, and crowned animal courtiers, plus 12 Mythic 1-of-1 Roman Gods hidden in a randomized 1 BBC mint.";

/// Maximum uploaded image size (3 MiB).
pub const MAX_IMAGE_BYTES: usize = 3 * 1024 * 1024;
/// Maximum collection bio length.
pub const MAX_DESCRIPTION_CHARS: usize = 1000;
/// Challenge lifetime in seconds.
pub const CHALLENGE_TTL_SECS: u64 = 600;

const PRESET_COLORS: &[(&str, &str)] = &[
    ("default", "#2081e2"),
    ("gold", "#c9a227"),
    ("lapis", "#1b4f9c"),
    ("crimson", "#9b2335"),
    ("emerald", "#1b8f5a"),
    ("violet", "#6d4aff"),
];

/// True when this collection should receive Imperial Tesserae defaults.
pub fn is_imperial_tesserae(id: &str, name: &str) -> bool {
    id.eq_ignore_ascii_case(IMPERIAL_COLLECTION_ID)
        || id.eq_ignore_ascii_case(IMPERIAL_DEMO_COLLECTION_ID)
        || name == IMPERIAL_NAME
}

/// Canonical challenge message bound to collection, creator, nonce, and expiry.
pub fn challenge_message(coll_id: &str, creator: &str, nonce: &str, expires_at: u64) -> String {
    format!(
        "Blazar Bazaar collection profile\ncollection_id: {coll_id}\ncreator: {creator}\nnonce: {nonce}\nexpires_at: {expires_at}\n"
    )
}

/// Detect PNG / JPEG / WebP from magic bytes. Returns a safe Content-Type.
pub fn image_content_type(bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("image exceeds 3 MB size limit".to_string());
    }
    if bytes.len() >= 8 && bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Ok("image/png");
    }
    if bytes.len() >= 3 && bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Ok("image/jpeg");
    }
    if bytes.len() >= 12
        && bytes.starts_with(b"RIFF")
        && bytes.get(8..12) == Some(b"WEBP".as_slice())
    {
        return Ok("image/webp");
    }
    Err("image must be PNG, JPEG, or WebP".to_string())
}

/// Validate a collection bio. Empty is allowed (falls back to defaults).
pub fn validate_description(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err("description must be at most 1000 characters".to_string());
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err("description contains unsupported control characters".to_string());
    }
    Ok(trimmed.to_string())
}

/// Validate a preset name or `#RRGGBB` accent. Empty clears the accent.
pub fn validate_accent_color(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some((_, hex)) = PRESET_COLORS.iter().find(|(name, _)| *name == lower) {
        return Ok((*hex).to_string());
    }
    if is_hex_color(&lower) {
        return Ok(lower);
    }
    Err("accent_color must be a preset or #RRGGBB hex".to_string())
}

fn is_hex_color(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('#') else {
        return false;
    };
    rest.len() == 6 && rest.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Validate an optional `https://` or `ipfs://` image URL.
pub fn validate_image_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 512 {
        return Err("image URL is too long".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("image URL contains invalid characters".to_string());
    }
    if let Some(path) = trimmed.strip_prefix("ipfs://") {
        if cid_path_ok(path) {
            return Ok(format!("ipfs://{path}"));
        }
        return Err("invalid ipfs image URL".to_string());
    }
    validate_https_url(trimmed, false)
}

/// Validate an optional social / project URL. Only `https://` is accepted.
pub fn validate_social_url(raw: &str, kind: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    validate_https_url(trimmed, true).map_err(|e| format!("{kind}: {e}"))
}

fn validate_https_url(raw: &str, social: bool) -> Result<String, String> {
    if !raw.starts_with("https://") {
        return Err("URL must start with https://".to_string());
    }
    if raw.len() > 512 {
        return Err("URL is too long".to_string());
    }
    let rest = raw.get("https://".len()..).unwrap_or("");
    if rest.is_empty() || rest.starts_with('/') || rest.contains('@') || rest.contains('\\') {
        return Err("URL is malformed".to_string());
    }
    if rest.contains("://") {
        return Err("URL is malformed".to_string());
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        || !host.contains('.')
    {
        return Err("URL host is invalid".to_string());
    }
    if social {
        let allowed = rest.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'.' | b'-' | b'_' | b'/' | b'?' | b'#' | b'=' | b'&' | b'%' | b'+' | b':'
                )
        });
        if !allowed {
            return Err("URL contains unsupported characters".to_string());
        }
    }
    Ok(raw.to_string())
}

/// Decode a standard or URL-safe base64 image payload.
pub fn decode_image_b64(raw: &str) -> Result<Vec<u8>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty image upload".to_string());
    }
    let payload = trimmed.split(',').next_back().unwrap_or(trimmed).trim();
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, payload)
        .or_else(|_| base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE, payload))
        .or_else(|_| {
            base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, payload)
        })
        .map_err(|_| "invalid base64 image upload".to_string())?;
    image_content_type(&bytes)?;
    Ok(bytes)
}

/// Public media URL for a stored banner or avatar.
pub fn media_public_url(coll_id: &str, kind: &str, stored_url: &str, has_blob: bool) -> String {
    if has_blob {
        return format!("/api/v1/collections/{coll_id}/media/{kind}");
    }
    if let Some(path) = stored_url.strip_prefix("ipfs://") {
        return format!("/api/v1/ipfs/{path}");
    }
    if stored_url.starts_with("https://") {
        return format!("/api/v1/collections/{coll_id}/media/{kind}");
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imperial_defaults_match_live_and_demo_ids() {
        assert!(is_imperial_tesserae(IMPERIAL_COLLECTION_ID, "Other"));
        assert!(is_imperial_tesserae(IMPERIAL_DEMO_COLLECTION_ID, "Other"));
        assert!(is_imperial_tesserae("abcd", IMPERIAL_NAME));
        assert!(!is_imperial_tesserae("abcd", "Lattice Relics"));
        assert!(IMPERIAL_BIO.contains("333-piece"));
        assert!(IMPERIAL_BIO.contains("12 Mythic 1-of-1 Roman Gods"));
    }

    #[test]
    fn image_magic_bytes_and_size_limit() {
        let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 1];
        assert_eq!(image_content_type(&png).ok(), Some("image/png"));
        assert_eq!(
            image_content_type(&[0xFF, 0xD8, 0xFF, 0xE0]).ok(),
            Some("image/jpeg")
        );
        let mut webp = b"RIFF".to_vec();
        webp.extend_from_slice(&[0, 0, 0, 0]);
        webp.extend_from_slice(b"WEBP");
        webp.extend_from_slice(&[0; 8]);
        assert_eq!(image_content_type(&webp).ok(), Some("image/webp"));
        assert!(image_content_type(b"GIF89a").is_err());
        assert!(image_content_type(b"<svg></svg>").is_err());
        let too_big = vec![0xFF, 0xD8, 0xFF];
        let mut huge = too_big;
        huge.resize(MAX_IMAGE_BYTES.saturating_add(1), 0);
        assert!(image_content_type(&huge).is_err());
    }

    #[test]
    fn accent_url_and_description_validation() {
        assert_eq!(
            validate_accent_color("gold").ok().as_deref(),
            Some("#c9a227")
        );
        assert_eq!(
            validate_accent_color("#C9A227").ok().as_deref(),
            Some("#c9a227")
        );
        assert!(validate_accent_color("red; background:url(x)").is_err());
        assert!(validate_accent_color("#fff").is_err());
        assert!(validate_image_url("https://cdn.example.com/banner.webp").is_ok());
        assert!(validate_image_url("ipfs://bafybeigdyrzt5example/banner.png").is_ok());
        assert!(validate_image_url("http://cdn.example.com/x.png").is_err());
        assert!(validate_image_url("javascript:alert(1)").is_err());
        assert!(validate_social_url("https://x.com/imperial", "twitter_url").is_ok());
        assert!(validate_social_url("https://discord.gg/abcd", "discord_url").is_ok());
        assert!(validate_social_url("http://example.com", "website_url").is_err());
        assert!(validate_description("Hello mosaic").is_ok());
        assert!(validate_description(&"x".repeat(1001)).is_err());
        assert!(validate_description("bad\u{0007}bell").is_err());
    }
}
