//! Exact binary encoders/decoders for BBC native Module-2 NFTs and the `bbc-nft-market`
//! WASM contract. All integers are little-endian unless noted (storage keys use big-endian).

use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_256};

/// One BBC in base units (10^18).
pub const ONE_BBC: u128 = 1_000_000_000_000_000_000;

/// Decode a 32-byte hex string (with or without `0x` prefix).
pub fn parse_hex32(s: &str) -> Result<[u8; 32], String> {
    let trimmed = s.trim().strip_prefix("0x").unwrap_or(s.trim());
    let bytes = hex::decode(trimmed).map_err(|e| format!("invalid hex: {e}"))?;
    if bytes.len() != 32 {
        return Err(format!(
            "expected 32 bytes (64 hex chars), got {}",
            bytes.len()
        ));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// Parse a decimal u128 base-unit string.
pub fn parse_u128(s: &str) -> Result<u128, String> {
    s.trim()
        .parse::<u128>()
        .map_err(|e| format!("invalid u128 amount: {e}"))
}

/// Format base units (10^18 = 1 BBC) into a clean decimal string without floats.
pub fn format_bbc(base_units: u128) -> String {
    let whole = base_units / ONE_BBC;
    let rem = base_units % ONE_BBC;
    if rem == 0 {
        return format!("{whole}");
    }
    let frac = format!("{rem:018}");
    let trimmed = frac.trim_end_matches('0');
    let shown = trimmed.get(..4).unwrap_or(trimmed).trim_end_matches('0');
    if shown.is_empty() {
        format!("{whole}")
    } else {
        format!("{whole}.{shown}")
    }
}

/// Domain-separated SHA3-256 matching `bbc_crypto::hash::tagged_hash`.
pub fn tagged_hash(tag: &str, parts: &[&[u8]]) -> [u8; 32] {
    let tb = tag.as_bytes();
    let tlen = u8::try_from(tb.len()).unwrap_or(u8::MAX);
    let mut h = Sha3_256::new();
    h.update([tlen]);
    h.update(tb.get(..usize::from(tlen)).unwrap_or(tb));
    for p in parts {
        h.update(p);
    }
    let out = h.finalize();
    let mut res = [0u8; 32];
    res.copy_from_slice(out.as_slice());
    res
}

/// Derive a Module-2 collection id: `H("BBC/v1/collection-id", creator || salt)`.
pub fn derive_collection_id(creator: &[u8; 32], salt: &[u8; 32]) -> [u8; 32] {
    tagged_hash("BBC/v1/collection-id", &[creator, salt])
}

/// Compute raw SHA3-256 hex of arbitrary metadata bytes.
pub fn sha3_256_hex(data: &[u8]) -> String {
    let mut h = Sha3_256::new();
    h.update(data);
    hex::encode(h.finalize())
}

// ---------------------------------------------------------------------------
// Native Module-2 Encoders
// ---------------------------------------------------------------------------

/// `CREATE_COLLECTION` (module 2, method 3):
/// `salt[32] || flags u8 || royalty_bps u16 LE || metadata[32] || name_len u8 || name`
pub fn encode_m2_create_collection(
    salt: &[u8; 32],
    flags: u8,
    royalty_bps: u16,
    metadata: &[u8; 32],
    name: &str,
) -> Result<Vec<u8>, String> {
    let nb = name.as_bytes();
    if nb.is_empty() || nb.len() > 32 {
        return Err("collection name must be 1..=32 ASCII bytes".to_string());
    }
    if !nb.iter().all(|b| (0x20..=0x7E).contains(b)) {
        return Err("collection name must be printable ASCII".to_string());
    }
    if royalty_bps > 10_000 {
        return Err("royalty_bps must be <= 10000".to_string());
    }
    if flags & !3 != 0 {
        return Err("invalid flags (only bits 0 and 1 allowed)".to_string());
    }
    let nlen = u8::try_from(nb.len()).map_err(|_| "name too long".to_string())?;
    let mut out = Vec::with_capacity(68usize.saturating_add(nb.len()));
    out.extend_from_slice(salt);
    out.push(flags);
    out.extend_from_slice(&royalty_bps.to_le_bytes());
    out.extend_from_slice(metadata);
    out.push(nlen);
    out.extend_from_slice(nb);
    Ok(out)
}

/// `MINT_TO` (module 2, method 4):
/// `coll[32] || to[32] || id u64 LE || amount u128 LE || metadata[32]`
pub fn encode_m2_mint_to(
    coll: &[u8; 32],
    to: &[u8; 32],
    item_id: u64,
    amount: u128,
    metadata: &[u8; 32],
) -> Result<Vec<u8>, String> {
    if amount == 0 {
        return Err("amount must be nonzero".to_string());
    }
    let mut out = Vec::with_capacity(120);
    out.extend_from_slice(coll);
    out.extend_from_slice(to);
    out.extend_from_slice(&item_id.to_le_bytes());
    out.extend_from_slice(&amount.to_le_bytes());
    out.extend_from_slice(metadata);
    Ok(out)
}

/// `TRANSFER` (module 2, method 5):
/// `coll[32] || id u64 LE || to[32] || amount u128 LE`
pub fn encode_m2_transfer(
    coll: &[u8; 32],
    item_id: u64,
    to: &[u8; 32],
    amount: u128,
) -> Result<Vec<u8>, String> {
    if amount == 0 {
        return Err("amount must be nonzero".to_string());
    }
    let mut out = Vec::with_capacity(88);
    out.extend_from_slice(coll);
    out.extend_from_slice(&item_id.to_le_bytes());
    out.extend_from_slice(to);
    out.extend_from_slice(&amount.to_le_bytes());
    Ok(out)
}

// ---------------------------------------------------------------------------
// nft-market Contract Call Encoders
// ---------------------------------------------------------------------------

pub fn encode_create_listing(coll: &[u8; 32], item_id: u64, price: u128) -> Vec<u8> {
    let mut out = Vec::with_capacity(56);
    out.extend_from_slice(coll);
    out.extend_from_slice(&item_id.to_le_bytes());
    out.extend_from_slice(&price.to_le_bytes());
    out
}

pub fn encode_u64_id(id: u64) -> Vec<u8> {
    id.to_le_bytes().to_vec()
}

pub fn encode_create_auction(
    coll: &[u8; 32],
    item_id: u64,
    reserve_price: u128,
    min_increment_bps: u16,
    start_height: u64,
    end_height: u64,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(74);
    out.extend_from_slice(coll);
    out.extend_from_slice(&item_id.to_le_bytes());
    out.extend_from_slice(&reserve_price.to_le_bytes());
    out.extend_from_slice(&min_increment_bps.to_le_bytes());
    out.extend_from_slice(&start_height.to_le_bytes());
    out.extend_from_slice(&end_height.to_le_bytes());
    out
}

pub fn encode_make_offer(coll: &[u8; 32], item_id: u64, expires_at: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(48);
    out.extend_from_slice(coll);
    out.extend_from_slice(&item_id.to_le_bytes());
    out.extend_from_slice(&expires_at.to_le_bytes());
    out
}

// ---------------------------------------------------------------------------
// nft-market Event Decoder (for bbc_getLogs)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum MarketEvent {
    ListingCreated {
        listing_id: u64,
        seller: String,
        coll_id: String,
        item_id: u64,
        price_base: String,
    },
    ListingActivated {
        listing_id: u64,
    },
    ListingCancelled {
        listing_id: u64,
    },
    ItemSold {
        listing_id: u64,
        seller: String,
        buyer: String,
        coll_id: String,
        item_id: u64,
        price_base: String,
        royalty_base: String,
        fee_base: String,
        creator: String,
    },
    AuctionCreated {
        auction_id: u64,
        seller: String,
        coll_id: String,
        item_id: u64,
        reserve_base: String,
        min_increment_bps: u16,
        start_height: u64,
        end_height: u64,
    },
    AuctionActivated {
        auction_id: u64,
    },
    BidPlaced {
        auction_id: u64,
        bidder: String,
        bid_base: String,
        new_end_height: u64,
    },
    AuctionCancelled {
        auction_id: u64,
    },
    AuctionSettled {
        auction_id: u64,
        seller: String,
        winner: String,
        coll_id: String,
        item_id: u64,
        price_base: String,
        royalty_base: String,
        fee_base: String,
        creator: String,
    },
    OfferMade {
        offer_id: u64,
        buyer: String,
        coll_id: String,
        item_id: u64,
        amount_base: String,
        expires_at: u64,
    },
    OfferCancelled {
        offer_id: u64,
    },
    OfferAccepted {
        offer_id: u64,
        seller: String,
        buyer: String,
        coll_id: String,
        item_id: u64,
        price_base: String,
        royalty_base: String,
        fee_base: String,
        creator: String,
    },
}

fn topic_name(topic_bytes: &[u8; 32]) -> &str {
    let end = topic_bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(topic_bytes.len());
    core::str::from_utf8(topic_bytes.get(..end).unwrap_or(&[])).unwrap_or("")
}

fn read_u64_at(b: &[u8], off: usize) -> Option<u64> {
    let end = off.checked_add(8)?;
    let s = b.get(off..end)?;
    let mut arr = [0u8; 8];
    arr.copy_from_slice(s);
    Some(u64::from_le_bytes(arr))
}

fn read_u16_at(b: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    let s = b.get(off..end)?;
    let mut arr = [0u8; 2];
    arr.copy_from_slice(s);
    Some(u16::from_le_bytes(arr))
}

fn read_u128_at(b: &[u8], off: usize) -> Option<u128> {
    let end = off.checked_add(16)?;
    let s = b.get(off..end)?;
    let mut arr = [0u8; 16];
    arr.copy_from_slice(s);
    Some(u128::from_le_bytes(arr))
}

fn read_hex32_at(b: &[u8], off: usize) -> Option<String> {
    let end = off.checked_add(32)?;
    Some(hex::encode(b.get(off..end)?))
}

/// Decode a raw contract log `(topic[32], data)` emitted by `bbc-nft-market`.
pub fn decode_market_event(topic: &[u8; 32], data: &[u8]) -> Option<MarketEvent> {
    match topic_name(topic) {
        "ListingCreated" if data.len() == 96 => Some(MarketEvent::ListingCreated {
            listing_id: read_u64_at(data, 0)?,
            seller: read_hex32_at(data, 8)?,
            coll_id: read_hex32_at(data, 40)?,
            item_id: read_u64_at(data, 72)?,
            price_base: read_u128_at(data, 80)?.to_string(),
        }),
        "ListingActivated" if data.len() == 8 => Some(MarketEvent::ListingActivated {
            listing_id: read_u64_at(data, 0)?,
        }),
        "ListingCancelled" if data.len() == 8 => Some(MarketEvent::ListingCancelled {
            listing_id: read_u64_at(data, 0)?,
        }),
        "ItemSold" if data.len() == 192 => Some(MarketEvent::ItemSold {
            listing_id: read_u64_at(data, 0)?,
            seller: read_hex32_at(data, 8)?,
            buyer: read_hex32_at(data, 40)?,
            coll_id: read_hex32_at(data, 72)?,
            item_id: read_u64_at(data, 104)?,
            price_base: read_u128_at(data, 112)?.to_string(),
            royalty_base: read_u128_at(data, 128)?.to_string(),
            fee_base: read_u128_at(data, 144)?.to_string(),
            creator: read_hex32_at(data, 160)?,
        }),
        "AuctionCreated" if data.len() == 114 => Some(MarketEvent::AuctionCreated {
            auction_id: read_u64_at(data, 0)?,
            seller: read_hex32_at(data, 8)?,
            coll_id: read_hex32_at(data, 40)?,
            item_id: read_u64_at(data, 72)?,
            reserve_base: read_u128_at(data, 80)?.to_string(),
            min_increment_bps: read_u16_at(data, 96)?,
            start_height: read_u64_at(data, 98)?,
            end_height: read_u64_at(data, 106)?,
        }),
        "AuctionActivated" if data.len() == 8 => Some(MarketEvent::AuctionActivated {
            auction_id: read_u64_at(data, 0)?,
        }),
        "BidPlaced" if data.len() == 64 => Some(MarketEvent::BidPlaced {
            auction_id: read_u64_at(data, 0)?,
            bidder: read_hex32_at(data, 8)?,
            bid_base: read_u128_at(data, 40)?.to_string(),
            new_end_height: read_u64_at(data, 56)?,
        }),
        "AuctionCancelled" if data.len() == 8 => Some(MarketEvent::AuctionCancelled {
            auction_id: read_u64_at(data, 0)?,
        }),
        "AuctionSettled" if data.len() == 192 => Some(MarketEvent::AuctionSettled {
            auction_id: read_u64_at(data, 0)?,
            seller: read_hex32_at(data, 8)?,
            winner: read_hex32_at(data, 40)?,
            coll_id: read_hex32_at(data, 72)?,
            item_id: read_u64_at(data, 104)?,
            price_base: read_u128_at(data, 112)?.to_string(),
            royalty_base: read_u128_at(data, 128)?.to_string(),
            fee_base: read_u128_at(data, 144)?.to_string(),
            creator: read_hex32_at(data, 160)?,
        }),
        "OfferMade" if data.len() == 104 => Some(MarketEvent::OfferMade {
            offer_id: read_u64_at(data, 0)?,
            buyer: read_hex32_at(data, 8)?,
            coll_id: read_hex32_at(data, 40)?,
            item_id: read_u64_at(data, 72)?,
            amount_base: read_u128_at(data, 80)?.to_string(),
            expires_at: read_u64_at(data, 96)?,
        }),
        "OfferCancelled" if data.len() == 8 => Some(MarketEvent::OfferCancelled {
            offer_id: read_u64_at(data, 0)?,
        }),
        "OfferAccepted" if data.len() == 192 => Some(MarketEvent::OfferAccepted {
            offer_id: read_u64_at(data, 0)?,
            seller: read_hex32_at(data, 8)?,
            buyer: read_hex32_at(data, 40)?,
            coll_id: read_hex32_at(data, 72)?,
            item_id: read_u64_at(data, 104)?,
            price_base: read_u128_at(data, 112)?.to_string(),
            royalty_base: read_u128_at(data, 128)?.to_string(),
            fee_base: read_u128_at(data, 144)?.to_string(),
            creator: read_hex32_at(data, 160)?,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bbc_integer_precision() {
        assert_eq!(format_bbc(0), "0");
        assert_eq!(format_bbc(ONE_BBC), "1");
        assert_eq!(format_bbc(25 * ONE_BBC / 10), "2.5");
        assert_eq!(format_bbc(1_234_500_000_000_000_000), "1.2345");
    }

    #[test]
    fn encode_and_decode_listing_event() {
        let mut topic = [0u8; 32];
        let name = b"ListingCreated";
        if let Some(dst) = topic.get_mut(..name.len()) {
            dst.copy_from_slice(name);
        }
        let mut data = Vec::with_capacity(96);
        data.extend_from_slice(&42u64.to_le_bytes());
        data.extend_from_slice(&[0x11; 32]);
        data.extend_from_slice(&[0x22; 32]);
        data.extend_from_slice(&7u64.to_le_bytes());
        data.extend_from_slice(&(3u128.saturating_mul(ONE_BBC)).to_le_bytes());
        let ev = decode_market_event(&topic, &data);
        assert!(matches!(
            ev,
            Some(MarketEvent::ListingCreated {
                listing_id: 42,
                item_id: 7,
                ..
            })
        ));
    }

    #[test]
    fn encode_m2_create_collection_layout() {
        let args = encode_m2_create_collection(&[0xAA; 32], 0, 500, &[0xBB; 32], "Genesis");
        assert!(args.is_ok());
        assert_eq!(args.map(|v| v.len()), Ok(68 + 7));
    }
}
