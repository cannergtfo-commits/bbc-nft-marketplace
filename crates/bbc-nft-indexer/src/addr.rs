//! BBC bech32m addresses (`bbc1` / `tbbc1` / `rbbc1`) and 64-char hex identities.
//!
//! Encoding matches `bbc-crypto` `address.rs`: bech32m(HRP, version byte 0 || 32-byte id).
//! Legacy bech32 checksums, mixed case, wrong HRPs, and wrong lengths are rejected.

/// Address format version carried in the encoded string.
const ADDRESS_VERSION: u8 = 0;
const BECH32M_CONST: u32 = 0x2bc8_30a3;
const CHARSET: &[u8; 32] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";

/// Canonical 32-byte identity plus the HRP used to display it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalAddr {
    pub hex: String,
    pub hrp: String,
}

/// Normalize a profile/account query to lowercase 64-char hex.
/// Empty input stays empty. Hex is accepted as-is. Bech32m is decoded.
pub fn normalize_identity(raw: &str) -> Result<CanonicalAddr, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(CanonicalAddr {
            hex: String::new(),
            hrp: "bbc".to_string(),
        });
    }
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(CanonicalAddr {
            hex: trimmed.to_ascii_lowercase(),
            hrp: "bbc".to_string(),
        });
    }
    decode_bech32m(trimmed)
}

/// Decode a BBC bech32m address to its 32-byte identity.
pub fn decode_bech32m(raw: &str) -> Result<CanonicalAddr, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 90 {
        return Err("malformed address".to_string());
    }
    if trimmed.bytes().any(|b| b.is_ascii_uppercase())
        && trimmed.bytes().any(|b| b.is_ascii_lowercase())
    {
        return Err("malformed address".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    let sep = lower
        .rfind('1')
        .ok_or_else(|| "malformed address".to_string())?;
    let hrp = lower.get(..sep).unwrap_or("");
    if !matches!(hrp, "bbc" | "tbbc" | "rbbc") {
        return Err("malformed address".to_string());
    }
    let rest = lower.get(sep.saturating_add(1)..).unwrap_or("");
    if rest.len() < 6 {
        return Err("malformed address".to_string());
    }
    let mut values = Vec::with_capacity(rest.len());
    for b in rest.bytes() {
        let Some(v) = charset_index(b) else {
            return Err("malformed address".to_string());
        };
        values.push(v);
    }
    if polymod(&hrp_expand(hrp), &values) != BECH32M_CONST {
        return Err("malformed address".to_string());
    }
    let payload = values
        .get(..values.len().saturating_sub(6))
        .ok_or_else(|| "malformed address".to_string())?;
    let bytes = convertbits(payload, 5, 8, false).ok_or_else(|| "malformed address".to_string())?;
    let (version, id) = bytes
        .split_first()
        .ok_or_else(|| "malformed address".to_string())?;
    if *version != ADDRESS_VERSION || id.len() != 32 {
        return Err("malformed address".to_string());
    }
    Ok(CanonicalAddr {
        hex: hex::encode(id),
        hrp: hrp.to_string(),
    })
}

/// Encode a 64-char hex identity as a bech32m address for `hrp`.
pub fn encode_bech32m(hrp: &str, hex_id: &str) -> Option<String> {
    if !matches!(hrp, "bbc" | "tbbc" | "rbbc") {
        return None;
    }
    let id = hex::decode(hex_id).ok()?;
    if id.len() != 32 {
        return None;
    }
    let mut raw = Vec::with_capacity(33);
    raw.push(ADDRESS_VERSION);
    raw.extend_from_slice(&id);
    let data = convertbits_bytes(&raw, 8, 5, true)?;
    let mut values = hrp_expand(hrp);
    values.extend_from_slice(&data);
    values.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    let pm = polymod_values(&values) ^ BECH32M_CONST;
    let cap = hrp
        .len()
        .saturating_add(1)
        .saturating_add(data.len())
        .saturating_add(6);
    let mut out = String::with_capacity(cap);
    out.push_str(hrp);
    out.push('1');
    for v in data {
        out.push(char::from(*CHARSET.get(usize::from(v))?));
    }
    for i in 0..6 {
        let shift = 5u32.saturating_mul(5u32.saturating_sub(i));
        let idx = ((pm >> shift) & 31) as usize;
        out.push(char::from(*CHARSET.get(idx)?));
    }
    Some(out)
}

fn charset_index(b: u8) -> Option<u8> {
    CHARSET
        .iter()
        .position(|c| *c == b)
        .and_then(|i| u8::try_from(i).ok())
}

fn hrp_expand(hrp: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(hrp.len().saturating_mul(2).saturating_add(1));
    for b in hrp.bytes() {
        out.push(b >> 5);
    }
    out.push(0);
    for b in hrp.bytes() {
        out.push(b & 31);
    }
    out
}

fn polymod(hrp: &[u8], data: &[u8]) -> u32 {
    let mut values = hrp.to_vec();
    values.extend_from_slice(data);
    polymod_values(&values)
}

fn polymod_values(values: &[u8]) -> u32 {
    const GEN: [u32; 5] = [
        0x3b6a_57b2,
        0x2650_8e6d,
        0x1ea1_19fa,
        0x3d42_33dd,
        0x2a14_62b3,
    ];
    let mut chk: u32 = 1;
    for v in values {
        let b = chk >> 25;
        chk = ((chk & 0x1ff_ffff) << 5) ^ u32::from(*v);
        for (i, g) in GEN.iter().enumerate() {
            if (b >> i) & 1 == 1 {
                chk ^= *g;
            }
        }
    }
    chk
}

fn convertbits(data: &[u8], frombits: u32, tobits: u32, pad: bool) -> Option<Vec<u8>> {
    convertbits_bytes(data, frombits, tobits, pad)
}

fn convertbits_bytes(data: &[u8], frombits: u32, tobits: u32, pad: bool) -> Option<Vec<u8>> {
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    let mut ret = Vec::new();
    let maxv = (1u32 << tobits).saturating_sub(1);
    let max_acc = (1u32 << frombits.saturating_add(tobits).saturating_sub(1)).saturating_sub(1);
    for value in data {
        let v = u32::from(*value);
        if (v >> frombits) != 0 {
            return None;
        }
        acc = ((acc << frombits) | v) & max_acc;
        bits = bits.saturating_add(frombits);
        while bits >= tobits {
            bits = bits.saturating_sub(tobits);
            ret.push(((acc >> bits) & maxv) as u8);
        }
    }
    if pad {
        if bits > 0 {
            ret.push(((acc << tobits.saturating_sub(bits)) & maxv) as u8);
        }
    } else if bits >= frombits || ((acc << tobits.saturating_sub(bits)) & maxv) != 0 {
        return None;
    }
    Some(ret)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINTER_HEX: &str = "f087753585b6bbe2512069c8847b1157b2117a1576f15d439943b3ff5de21958";
    const MINTER_BECH32M: &str = "bbc1qrcgwaf4skmthcj3yp5u3prmz9tmyyt6z4m0zh2rn9pm8l6augv4suhrq46";
    const RECIPIENT_HEX: &str = "75282bce85c21098aafed50b56735201fbff12584e899013cd1c64a33ea844d8";
    const RECIPIENT_BECH32M: &str =
        "bbc1qp6js27wshpppx92lm2sk4nn2gqlhlcjtp8gnyqne5wxfge74pzds5hv8lv";

    #[test]
    fn mainnet_addresses_round_trip() {
        assert_eq!(
            encode_bech32m("bbc", MINTER_HEX).as_deref(),
            Some(MINTER_BECH32M)
        );
        assert_eq!(
            decode_bech32m(MINTER_BECH32M).ok().map(|a| a.hex),
            Some(MINTER_HEX.to_string())
        );
        assert_eq!(
            decode_bech32m(RECIPIENT_BECH32M).ok().map(|a| a.hex),
            Some(RECIPIENT_HEX.to_string())
        );
        assert_eq!(
            normalize_identity(MINTER_HEX).ok().map(|a| a.hex),
            normalize_identity(MINTER_BECH32M).ok().map(|a| a.hex)
        );
    }

    #[test]
    fn rejects_legacy_bech32_and_bad_checksum() {
        // SegWit-style encoding of the minter hex with a legacy bech32 checksum.
        assert!(
            decode_bech32m("bbc1q7zrh2dv9k6a7y5fqd8ygg7c327epz7s4wmc46suegwel7h0zr9vq0pafll")
                .is_err()
        );
        assert!(decode_bech32m("bbc1qxy2kgdygjrsqtzq2n0yrf2493p83kkfjhx0wlh").is_err());
        assert!(normalize_identity("not-an-address").is_err());
        assert!(normalize_identity("bbc1").is_err());
    }

    #[test]
    fn hex_identities_normalize() {
        let got =
            normalize_identity("B100000000000000000000000000000000000000000000000000000000000001")
                .ok();
        assert_eq!(
            got.as_ref().map(|a| a.hex.as_str()),
            Some("b100000000000000000000000000000000000000000000000000000000000001")
        );
    }
}
