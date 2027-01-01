//! IPFS metadata resolution with gateway allowlisting, size/timeout caps, and SQLite cache.

use serde_json::Value;
use std::time::Duration;

/// Maximum metadata JSON body.
pub const MAX_METADATA_BYTES: usize = 64 * 1024;
/// Fetch timeout.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(8);

/// Convert `ipfs://CID/path` to a gateway URL. Rejects non-IPFS URIs.
pub fn ipfs_to_http(gateway: &str, uri: &str) -> Result<String, String> {
    let cid_path = uri
        .strip_prefix("ipfs://")
        .ok_or_else(|| "metadata uri must start with ipfs://".to_string())?;
    if cid_path.is_empty()
        || cid_path.contains("..")
        || cid_path.contains('\\')
        || cid_path.starts_with('/')
    {
        return Err("invalid ipfs path".to_string());
    }
    if !cid_path
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '/' || c == '.' || c == '-' || c == '_')
    {
        return Err("ipfs path contains unsupported characters".to_string());
    }
    let gw = gateway.trim_end_matches('/');
    if !(gw.starts_with("https://")
        || gw.starts_with("http://127.0.0.1")
        || gw.starts_with("http://localhost"))
    {
        return Err("ipfs gateway must be https or localhost".to_string());
    }
    Ok(format!("{gw}/{cid_path}"))
}

/// Same-origin media URL so the marketplace CSP can keep `img-src 'self'`.
pub fn media_proxy_url(uri: &str) -> Option<String> {
    let cid_path = uri.strip_prefix("ipfs://")?;
    if cid_path.is_empty() || cid_path.contains("..") {
        return None;
    }
    Some(format!("/api/v1/ipfs/{cid_path}"))
}

pub fn cid_path_ok(path: &str) -> bool {
    !path.is_empty()
        && !path.contains("..")
        && path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '/' || c == '.' || c == '-' || c == '_')
}

#[derive(Clone, Debug, Default)]
pub struct ResolvedMetadata {
    pub name: String,
    pub image_uri: String,
    pub preview_uri: String,
    pub traits: Value,
}

/// Strict-enough JSON parse for NFT metadata. Unknown fields are ignored.
pub fn parse_metadata_json(bytes: &[u8]) -> Result<ResolvedMetadata, String> {
    if bytes.len() > MAX_METADATA_BYTES {
        return Err("metadata exceeds size cap".to_string());
    }
    let v: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid metadata json: {e}"))?;
    let obj = v
        .as_object()
        .ok_or_else(|| "metadata json must be an object".to_string())?;
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(128)
        .collect::<String>();
    let image_uri = obj
        .get("image")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if !image_uri.is_empty() && !image_uri.starts_with("ipfs://") {
        return Err("image must be an ipfs:// URI".to_string());
    }
    let preview_uri = ["preview", "thumbnail", "image_preview", "preview_image"]
        .iter()
        .find_map(|key| obj.get(*key).and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    if !preview_uri.is_empty() && !preview_uri.starts_with("ipfs://") {
        return Err("preview must be an ipfs:// URI".to_string());
    }
    let traits = obj
        .get("attributes")
        .cloned()
        .or_else(|| obj.get("traits").cloned())
        .unwrap_or_else(|| Value::Array(Vec::new()));
    if !traits.is_array() {
        return Err("attributes must be an array".to_string());
    }
    Ok(ResolvedMetadata {
        name,
        image_uri,
        preview_uri,
        traits,
    })
}

pub async fn fetch_bytes(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let client = reqwest::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
        .map_err(|e| format!("http client: {e}"))?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("ipfs fetch: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("ipfs gateway status {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| format!("ipfs body: {e}"))?;
    if bytes.len() > max_bytes {
        return Err("ipfs body exceeds size cap".to_string());
    }
    Ok(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gateway_and_parser_reject_unsafe_input() {
        assert!(ipfs_to_http("https://ipfs.io/ipfs", "ipfs://bafyabc/1.json").is_ok());
        assert!(ipfs_to_http("https://ipfs.io/ipfs", "https://evil.example/x").is_err());
        assert!(ipfs_to_http("https://ipfs.io/ipfs", "ipfs://../etc/passwd").is_err());
        assert!(parse_metadata_json(br#"{"name":"Zeus","image":"ipfs://bafyimg/322.jpg","attributes":[{"trait_type":"Rank","value":"Mythic"}]}"#).is_ok());
        assert!(parse_metadata_json(br#"{"name":"x","image":"https://evil"}"#).is_err());
        assert!(parse_metadata_json(br#"[]"#).is_err());
    }
}
