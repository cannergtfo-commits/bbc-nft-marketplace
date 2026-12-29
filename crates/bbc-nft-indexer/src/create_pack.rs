//! Client-equivalent helpers for no-code collection launch: URI checks, metadata JSON,
//! CIDv1 / UnixFS / CAR packing, and preview validation. Media bytes never touch disk
//! on the Bazaar server; these routines exist so CID correctness can be unit-tested
//! against the same rules the browser packer follows.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Maximum collection supply accepted by the launch wizard / contract.
pub const MAX_SUPPLY: u64 = 10_000;
/// Maximum base URI length accepted on-chain.
pub const MAX_URI: usize = 192;
/// Tokens fetched during live preview.
pub const PREVIEW_COUNT: usize = 6;

const RAW_CODEC: u64 = 0x55;
const DAG_PB_CODEC: u64 = 0x70;
const SHA256_CODE: u64 = 0x12;

/// Allow only `ipfs://`, `ar://`, and `https://` metadata base URIs.
pub fn validate_base_uri(raw: &str) -> Result<String, String> {
    let uri = raw.trim();
    if uri.is_empty() || uri.len() > MAX_URI {
        return Err("base URI must be 1..=192 characters".to_string());
    }
    if !uri.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return Err("base URI must be printable ASCII".to_string());
    }
    if uri.contains("..") || uri.contains('\\') || uri.contains(' ') {
        return Err("base URI contains unsupported characters".to_string());
    }
    let rest = if let Some(r) = uri.strip_prefix("ipfs://") {
        r
    } else if let Some(r) = uri.strip_prefix("ar://") {
        r
    } else if let Some(r) = uri.strip_prefix("https://") {
        if r.is_empty() || r.starts_with('/') {
            return Err("https URI is missing a host".to_string());
        }
        r
    } else {
        return Err("base URI must start with ipfs://, ar://, or https://".to_string());
    };
    if rest.is_empty() {
        return Err("base URI is missing a path".to_string());
    }
    if uri.starts_with("https://") {
        let host = rest.split('/').next().unwrap_or("");
        if host.is_empty()
            || host.contains('@')
            || !(host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')))
        {
            return Err("https host is invalid".to_string());
        }
    }
    let mut out = uri.to_string();
    if !out.ends_with('/') {
        out.push('/');
    }
    if out.len() > MAX_URI {
        return Err("base URI must be 1..=192 characters".to_string());
    }
    Ok(out)
}

/// Convert a validated media URI into a public gateway URL the browser can fetch.
/// The Bazaar server does not proxy these URLs.
pub fn public_media_url(uri: &str) -> Option<String> {
    let uri = uri.trim();
    if let Some(path) = uri.strip_prefix("ipfs://") {
        if path.is_empty() || path.contains("..") {
            return None;
        }
        return Some(format!("https://ipfs.io/ipfs/{path}"));
    }
    if let Some(path) = uri.strip_prefix("ar://") {
        if path.is_empty() || path.contains("..") {
            return None;
        }
        return Some(format!("https://arweave.net/{path}"));
    }
    if uri.starts_with("https://") && validate_https_image(uri) {
        return Some(uri.to_string());
    }
    None
}

fn validate_https_image(uri: &str) -> bool {
    validate_base_uri(uri).is_ok() || {
        uri.starts_with("https://")
            && uri.len() <= 512
            && !uri.contains("..")
            && uri.bytes().all(|b| (0x20..=0x7E).contains(&b))
    }
}

/// Token metadata URI: `{base}{id}.json`.
pub fn token_metadata_uri(base: &str, token_id: u64) -> String {
    format!("{base}{token_id}.json")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraitPair {
    pub trait_type: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenDraft {
    pub token_id: u64,
    pub name: String,
    pub image_name: String,
    pub traits: Vec<TraitPair>,
}

/// Build canonical metadata JSON for one token. `image_uri` is creator-hosted.
pub fn token_metadata_json(
    collection_name: &str,
    draft: &TokenDraft,
    image_uri: &str,
) -> Result<String, String> {
    if draft.token_id == 0 {
        return Err("token id must be >= 1".to_string());
    }
    if draft.name.trim().is_empty() {
        return Err("token name is required".to_string());
    }
    let attributes: Vec<Value> = draft
        .traits
        .iter()
        .map(|t| json!({"trait_type": t.trait_type, "value": t.value}))
        .collect();
    let obj = json!({
        "name": draft.name,
        "description": format!("{} #{}", collection_name, draft.token_id),
        "image": image_uri,
        "attributes": attributes,
    });
    serde_json::to_string(&obj).map_err(|e| format!("metadata json: {e}"))
}

/// Parse a traits CSV (`token_id,name,image,trait:Background,...`) or a JSON array.
pub fn parse_traits_table(raw: &str, supply: u64) -> Result<Vec<TokenDraft>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("traits file is empty".to_string());
    }
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        parse_traits_json(trimmed, supply)
    } else {
        parse_traits_csv(trimmed, supply)
    }
}

fn parse_traits_json(raw: &str, supply: u64) -> Result<Vec<TokenDraft>, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("invalid traits JSON: {e}"))?;
    let arr = if let Some(a) = v.as_array() {
        a.clone()
    } else if let Some(a) = v.get("tokens").and_then(Value::as_array) {
        a.clone()
    } else {
        return Err("traits JSON must be an array or {tokens:[...]}".to_string());
    };
    let mut out = Vec::new();
    for item in arr {
        let obj = item
            .as_object()
            .ok_or_else(|| "each traits row must be an object".to_string())?;
        let token_id = obj
            .get("token_id")
            .or_else(|| obj.get("id"))
            .and_then(Value::as_u64)
            .ok_or_else(|| "traits row missing token_id".to_string())?;
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let image_name = obj
            .get("image")
            .or_else(|| obj.get("file"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut traits = Vec::new();
        if let Some(attrs) = obj.get("attributes").and_then(Value::as_array) {
            for a in attrs {
                let t = a
                    .get("trait_type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let val = a
                    .get("value")
                    .map(|v| match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .unwrap_or_default();
                if !t.is_empty() {
                    traits.push(TraitPair {
                        trait_type: t,
                        value: val,
                    });
                }
            }
        }
        out.push(TokenDraft {
            token_id,
            name,
            image_name,
            traits,
        });
    }
    check_drafts(&out, supply)?;
    Ok(out)
}

fn parse_traits_csv(raw: &str, supply: u64) -> Result<Vec<TokenDraft>, String> {
    let mut lines = raw.lines().filter(|l| !l.trim().is_empty());
    let header = lines
        .next()
        .ok_or_else(|| "CSV missing header".to_string())?;
    let cols: Vec<String> = split_csv(header);
    let id_i = col_index(&cols, &["token_id", "id", "token"])?;
    let name_i = col_index(&cols, &["name"]).ok();
    let image_i = col_index(&cols, &["image", "file", "filename"]).ok();
    let mut out = Vec::new();
    for line in lines {
        let cells = split_csv(line);
        let token_id = cells
            .get(id_i)
            .ok_or_else(|| "CSV row missing token id".to_string())?
            .trim()
            .parse::<u64>()
            .map_err(|_| "CSV token id must be an integer".to_string())?;
        let name = name_i
            .and_then(|i| cells.get(i).cloned())
            .unwrap_or_else(|| format!("#{token_id}"));
        let image_name = image_i
            .and_then(|i| cells.get(i).cloned())
            .unwrap_or_default();
        let mut traits = Vec::new();
        for (i, col) in cols.iter().enumerate() {
            if i == id_i || Some(i) == name_i || Some(i) == image_i {
                continue;
            }
            let value = cells.get(i).cloned().unwrap_or_default();
            if col.is_empty() || value.is_empty() {
                continue;
            }
            let trait_type = col.strip_prefix("trait:").unwrap_or(col).to_string();
            traits.push(TraitPair { trait_type, value });
        }
        out.push(TokenDraft {
            token_id,
            name,
            image_name,
            traits,
        });
    }
    check_drafts(&out, supply)?;
    Ok(out)
}

fn col_index(cols: &[String], names: &[&str]) -> Result<usize, String> {
    cols.iter()
        .position(|c| names.iter().any(|n| c.eq_ignore_ascii_case(n)))
        .ok_or_else(|| {
            format!(
                "CSV missing column {}",
                names.first().copied().unwrap_or("token_id")
            )
        })
}

fn split_csv(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in line.chars() {
        match ch {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    out.push(cur.trim().to_string());
    out
}

fn check_drafts(drafts: &[TokenDraft], supply: u64) -> Result<(), String> {
    if supply == 0 || supply > MAX_SUPPLY {
        return Err("supply must be 1..=10000".to_string());
    }
    if drafts.len() as u64 != supply {
        return Err(format!(
            "traits count {} does not match supply {supply}",
            drafts.len()
        ));
    }
    let mut seen = vec![false; (supply as usize).saturating_add(1)];
    for d in drafts {
        if d.token_id == 0 || d.token_id > supply {
            return Err(format!("token_id {} is outside 1..={supply}", d.token_id));
        }
        let idx = d.token_id as usize;
        if seen.get(idx).copied().unwrap_or(true) {
            return Err(format!("duplicate token_id {}", d.token_id));
        }
        if let Some(slot) = seen.get_mut(idx) {
            *slot = true;
        }
        if d.image_name.trim().is_empty() {
            return Err(format!("token {} is missing an image filename", d.token_id));
        }
    }
    Ok(())
}

/// Exercise pack helpers so the binary build keeps the tested CID/CAR path live.
pub fn self_check() -> Result<(), String> {
    if cid_raw(b"") != "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku" {
        return Err("cid self-check failed".to_string());
    }
    if cid_raw(b"hello world") != "bafkreifzjut3te2nhyekklss27nh3k72ysco7y32koao5eei66wof36n5e" {
        return Err("cid hello self-check failed".to_string());
    }
    let _ = public_media_url("ipfs://bafyabc/1.png");
    let _ = token_metadata_uri("ipfs://bafyabc/", 1);
    let drafts = parse_traits_table("token_id,name,image,Background\n1,One,1.png,Blue\n", 1)?;
    let draft = drafts.first().ok_or_else(|| "missing draft".to_string())?;
    let _ = token_metadata_json("Demo", draft, "ipfs://bafyimg/1.png")?;
    let packed = pack_directory_car(&[("1.json".to_string(), b"{}".to_vec())])?;
    if packed.cid.is_empty() || packed.car.is_empty() {
        return Err("car self-check failed".to_string());
    }
    let report = validate_preview(
        1,
        &[PreviewToken {
            token_id: 1,
            name: "One".to_string(),
            image: "ipfs://bafyimg/1.png".to_string(),
            image_ok: true,
            missing_fields: Vec::new(),
        }],
    );
    if !report.ok {
        return Err("preview self-check failed".to_string());
    }
    let _ = sha256(b"bbc");
    Ok(())
}

/// SHA-256 digest.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    let out = h.finalize();
    let mut res = [0u8; 32];
    res.copy_from_slice(out.as_slice());
    res
}

fn uvarint(mut n: u64, out: &mut Vec<u8>) {
    while n >= 0x80 {
        out.push(((n as u8) & 0x7f) | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

/// CIDv1 bytes: version || codec || sha256 || 32-byte digest.
pub fn cid_v1_bytes(codec: u64, digest: &[u8; 32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(36);
    uvarint(1, &mut out);
    uvarint(codec, &mut out);
    uvarint(SHA256_CODE, &mut out);
    uvarint(32, &mut out);
    out.extend_from_slice(digest);
    out
}

const BASE32: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// Multibase base32 CIDv1 string (`bafy...` / `bafk...`).
pub fn cid_to_string(cid: &[u8]) -> String {
    let mut bits: u32 = 0;
    let mut nbits: u32 = 0;
    let mut out = String::from("b");
    for b in cid {
        bits = (bits << 8) | u32::from(*b);
        nbits = nbits.saturating_add(8);
        while nbits >= 5 {
            nbits = nbits.saturating_sub(5);
            let idx = ((bits >> nbits) & 31) as usize;
            if let Some(ch) = BASE32.get(idx) {
                out.push(char::from(*ch));
            }
        }
    }
    if nbits > 0 {
        let shift = 5u32.saturating_sub(nbits);
        let idx = ((bits << shift) & 31) as usize;
        if let Some(ch) = BASE32.get(idx) {
            out.push(char::from(*ch));
        }
    }
    out
}

/// CIDv1 raw-leaf CID string for `data`.
pub fn cid_raw(data: &[u8]) -> String {
    cid_to_string(&cid_v1_bytes(RAW_CODEC, &sha256(data)))
}

fn pb_bytes(field: u8, bytes: &[u8], out: &mut Vec<u8>) {
    out.push((field << 3) | 2);
    uvarint(bytes.len() as u64, out);
    out.extend_from_slice(bytes);
}

fn pb_varint(field: u8, n: u64, out: &mut Vec<u8>) {
    out.push(field << 3);
    uvarint(n, out);
}

fn unixfs_directory() -> Vec<u8> {
    let mut d = Vec::new();
    pb_varint(1, 1, &mut d); // Type = Directory
    d
}

fn dag_pb_dir(links: &[(String, Vec<u8>, u64)]) -> Vec<u8> {
    let mut node = Vec::new();
    let data = unixfs_directory();
    pb_bytes(1, &data, &mut node);
    let mut sorted = links.to_vec();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, cid, tsize) in sorted {
        let mut link = Vec::new();
        pb_bytes(1, &cid, &mut link);
        pb_bytes(2, name.as_bytes(), &mut link);
        pb_varint(3, tsize, &mut link);
        pb_bytes(2, &link, &mut node);
    }
    node
}

#[derive(Clone, Debug)]
pub struct PackedCar {
    pub cid: String,
    pub car: Vec<u8>,
}

/// Pack named files as a UnixFS directory CAR. Returns the directory CID.
pub fn pack_directory_car(files: &[(String, Vec<u8>)]) -> Result<PackedCar, String> {
    if files.is_empty() {
        return Err("CAR needs at least one file".to_string());
    }
    let mut blocks: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut links = Vec::new();
    for (name, data) in files {
        if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
            return Err("invalid file name in CAR".to_string());
        }
        let cid = cid_v1_bytes(RAW_CODEC, &sha256(data));
        links.push((name.clone(), cid.clone(), data.len() as u64));
        blocks.push((cid, data.clone()));
    }
    let dir_bytes = dag_pb_dir(&links);
    let dir_cid = cid_v1_bytes(DAG_PB_CODEC, &sha256(&dir_bytes));
    let cid_str = cid_to_string(&dir_cid);
    blocks.push((dir_cid.clone(), dir_bytes));
    let car = encode_car(&dir_cid, &blocks)?;
    Ok(PackedCar { cid: cid_str, car })
}

fn encode_car(root: &[u8], blocks: &[(Vec<u8>, Vec<u8>)]) -> Result<Vec<u8>, String> {
    // DAG-CBOR header: {"roots":[CID], "version":1}
    let mut header = Vec::new();
    header.push(0xa2); // map(2)
    header.push(0x65);
    header.extend_from_slice(b"roots");
    header.push(0x81); // array(1)
    header.push(0xd8);
    header.push(0x2a); // tag(42)
    let mut cid_bytes = Vec::with_capacity(root.len().saturating_add(1));
    cid_bytes.push(0x00);
    cid_bytes.extend_from_slice(root);
    if cid_bytes.len() < 24 {
        header.push(0x40 | (cid_bytes.len() as u8));
    } else {
        header.push(0x58);
        header.push(cid_bytes.len() as u8);
    }
    header.extend_from_slice(&cid_bytes);
    header.push(0x67);
    header.extend_from_slice(b"version");
    header.push(0x01);

    let mut car = Vec::new();
    uvarint(header.len() as u64, &mut car);
    car.extend_from_slice(&header);
    for (cid, data) in blocks {
        let mut block = Vec::with_capacity(cid.len().saturating_add(data.len()));
        block.extend_from_slice(cid);
        block.extend_from_slice(data);
        uvarint(block.len() as u64, &mut car);
        car.extend_from_slice(&block);
    }
    Ok(car)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewToken {
    pub token_id: u64,
    pub name: String,
    pub image: String,
    pub image_ok: bool,
    pub missing_fields: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewReport {
    pub ok: bool,
    pub issues: Vec<String>,
}

/// Validate previewed tokens against expected supply and required fields.
pub fn validate_preview(expected_supply: u64, tokens: &[PreviewToken]) -> PreviewReport {
    let mut issues = Vec::new();
    if tokens.is_empty() {
        issues.push("preview returned no tokens".to_string());
    }
    if expected_supply > 0 && tokens.len() as u64 > expected_supply {
        issues.push("preview returned more tokens than supply".to_string());
    }
    let want = PREVIEW_COUNT
        .min(expected_supply as usize)
        .min(tokens.len().max(1));
    if expected_supply > 0 && (tokens.len() as u64) < (PREVIEW_COUNT as u64).min(expected_supply) {
        issues.push(format!(
            "count mismatch: previewed {} of first {}",
            tokens.len(),
            (PREVIEW_COUNT as u64).min(expected_supply)
        ));
    }
    let _ = want;
    for t in tokens {
        if t.name.trim().is_empty() {
            issues.push(format!("token {} is missing name", t.token_id));
        }
        if t.image.trim().is_empty() {
            issues.push(format!("token {} is missing image", t.token_id));
        } else if public_media_url(&t.image).is_none() && !t.image.starts_with("blob:") {
            issues.push(format!("token {} image URI is not allowed", t.token_id));
        }
        if !t.image_ok {
            issues.push(format!("token {} image failed to load", t.token_id));
        }
        for f in &t.missing_fields {
            issues.push(format!("token {} missing field {f}", t.token_id));
        }
    }
    PreviewReport {
        ok: issues.is_empty(),
        issues,
    }
}

/// Launch init parameters.
pub struct LaunchInit<'a> {
    pub treasury: &'a [u8; 32],
    pub mint_price: u128,
    pub max_supply: u64,
    pub royalty_bps: u16,
    pub start_height: u64,
    pub mint_mode: u8,
    pub salt: &'a [u8; 32],
    pub name: &'a str,
    pub base_uri: &'a str,
}

/// Encode launch `init` args.
pub fn encode_launch_init(args: &LaunchInit<'_>) -> Result<Vec<u8>, String> {
    let treasury = args.treasury;
    let mint_price = args.mint_price;
    let max_supply = args.max_supply;
    let royalty_bps = args.royalty_bps;
    let start_height = args.start_height;
    let mint_mode = args.mint_mode;
    let salt = args.salt;
    let name = args.name;
    let base_uri = args.base_uri;
    let uri = validate_base_uri(base_uri)?;
    let nb = name.as_bytes();
    let ub = uri.as_bytes();
    if nb.is_empty() || nb.len() > 32 {
        return Err("collection name must be 1..=32 ASCII bytes".to_string());
    }
    if !nb.iter().all(|b| (0x20..=0x7E).contains(b)) {
        return Err("collection name must be printable ASCII".to_string());
    }
    if max_supply == 0 || max_supply > MAX_SUPPLY {
        return Err("max_supply must be 1..=10000".to_string());
    }
    if royalty_bps > 2_500 {
        return Err("royalty_bps must be <= 2500".to_string());
    }
    if mint_mode > 1 {
        return Err("mint_mode must be 0 (public) or 1 (creator-only)".to_string());
    }
    if mint_mode == 1 && mint_price != 0 {
        return Err("creator-only mint price must be 0".to_string());
    }
    let mut out = Vec::new();
    out.extend_from_slice(treasury);
    out.extend_from_slice(&mint_price.to_le_bytes());
    out.extend_from_slice(&max_supply.to_le_bytes());
    out.extend_from_slice(&royalty_bps.to_le_bytes());
    out.extend_from_slice(&start_height.to_le_bytes());
    out.push(mint_mode);
    out.extend_from_slice(salt);
    out.push(u8::try_from(nb.len()).map_err(|_| "name too long".to_string())?);
    out.extend_from_slice(nb);
    out.extend_from_slice(
        &u16::try_from(ub.len())
            .map_err(|_| "uri too long".to_string())?
            .to_le_bytes(),
    );
    out.extend_from_slice(ub);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_validation_allows_only_safe_schemes() {
        assert!(
            validate_base_uri("ipfs://bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi")
                .is_ok()
        );
        assert!(validate_base_uri("ar://abc123").is_ok());
        assert!(validate_base_uri("https://cdn.example/meta").is_ok());
        assert!(validate_base_uri("http://cdn.example/meta").is_err());
        assert!(validate_base_uri("javascript:alert(1)").is_err());
        assert!(validate_base_uri("ipfs://../etc/passwd").is_err());
        assert_eq!(
            validate_base_uri("ipfs://bafyabc").ok().as_deref(),
            Some("ipfs://bafyabc/")
        );
    }

    #[test]
    fn cid_matches_known_raw_vectors() {
        assert_eq!(
            cid_raw(b""),
            "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku"
        );
        assert_eq!(
            cid_raw(b"hello world"),
            "bafkreifzjut3te2nhyekklss27nh3k72ysco7y32koao5eei66wof36n5e"
        );
    }

    #[test]
    fn directory_car_root_is_stable() {
        let packed = pack_directory_car(&[
            ("1.json".to_string(), br#"{"name":"One"}"#.to_vec()),
            ("2.json".to_string(), br#"{"name":"Two"}"#.to_vec()),
        ])
        .expect("car");
        assert!(packed.cid.starts_with("bafy"));
        assert!(packed.car.len() > 32);
        let again = pack_directory_car(&[
            ("2.json".to_string(), br#"{"name":"Two"}"#.to_vec()),
            ("1.json".to_string(), br#"{"name":"One"}"#.to_vec()),
        ])
        .expect("car");
        assert_eq!(packed.cid, again.cid);
    }

    #[test]
    fn traits_csv_and_preview_validation() {
        let csv = "token_id,name,image,Background\n1,One,1.png,Blue\n2,Two,2.png,Gold\n";
        let drafts = parse_traits_table(csv, 2).expect("csv");
        assert_eq!(drafts.len(), 2);
        assert_eq!(drafts[0].traits[0].value, "Blue");
        let json = token_metadata_json("Demo", &drafts[0], "ipfs://bafyimg/1.png").expect("json");
        assert!(json.contains("\"image\":\"ipfs://bafyimg/1.png\""));

        let bad = validate_preview(
            2,
            &[PreviewToken {
                token_id: 1,
                name: "".to_string(),
                image: "javascript:alert(1)".to_string(),
                image_ok: false,
                missing_fields: vec!["image".to_string()],
            }],
        );
        assert!(!bad.ok);
        assert!(bad.issues.iter().any(|s| s.contains("missing name")));
        assert!(bad.issues.iter().any(|s| s.contains("failed to load")));
    }
}
