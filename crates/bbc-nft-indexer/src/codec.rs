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

/// `make_collection_offer`: `coll[32] || price_per_item u128 LE || quantity u64 LE || expires_at u64 LE`.
pub fn encode_make_collection_offer(
    coll: &[u8; 32],
    price_per_item: u128,
    quantity: u64,
    expires_at: u64,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(coll);
    out.extend_from_slice(&price_per_item.to_le_bytes());
    out.extend_from_slice(&quantity.to_le_bytes());
    out.extend_from_slice(&expires_at.to_le_bytes());
    out
}

/// `prepare_accept_collection_offer` / `finalize_accept_collection_offer`:
/// `offer_id u64 LE || item_id u64 LE`.
pub fn encode_offer_item(offer_id: u64, item_id: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(16);
    out.extend_from_slice(&offer_id.to_le_bytes());
    out.extend_from_slice(&item_id.to_le_bytes());
    out
}

/// `cancel_offer_intent` / `cancel_collection_offer_intent`: `coll[32] || item_id u64 LE`.
pub fn encode_coll_item(coll: &[u8; 32], item_id: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(40);
    out.extend_from_slice(coll);
    out.extend_from_slice(&item_id.to_le_bytes());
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
    OfferIntentSet {
        offer_id: u64,
        seller: String,
    },
    OfferIntentCancelled {
        coll_id: String,
        item_id: u64,
    },
    Withdrawn {
        addr: String,
        amount_base: String,
    },
}

/// Collection-offers contract code hash (`scripts/expected/nft_collection_offers.txt`).
pub const OFFERS_CODE_HASH: &str =
    "40fbb8865fa7ef181fc7b5986ede1547a8030a4e0dcbc12452d37b74d2d9c475";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum CollectionOfferEvent {
    Init {
        fee_recipient: String,
        fee_bps: u16,
    },
    Made {
        offer_id: u64,
        buyer: String,
        coll_id: String,
        price_base: String,
        quantity: u64,
        expires_at: u64,
    },
    Intent {
        offer_id: u64,
        seller: String,
        coll_id: String,
        item_id: u64,
    },
    Filled {
        offer_id: u64,
        seller: String,
        buyer: String,
        coll_id: String,
        item_id: u64,
        price_base: String,
        royalty_base: String,
        fee_base: String,
        creator: String,
        remaining: u64,
    },
    Canceled {
        offer_id: u64,
        remaining: u64,
        refund_base: String,
    },
    IntentCanceled {
        coll_id: String,
        item_id: u64,
    },
    Withdraw {
        addr: String,
        amount_base: String,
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

/// Imperial Tesserae defaults used by demo mode, encoders, and deploy docs.
pub const IMPERIAL_NAME: &str = "Imperial Tesserae";
pub const IMPERIAL_MAX_SUPPLY: u64 = 333;
pub const IMPERIAL_BASE_URI: &str =
    "ipfs://bafybeibs45fwmdgw5kef626obsw7bmcyhtnxzbnrwqa55gcm2ushwqivay/";
pub const IMPERIAL_IMAGE_BASE: &str =
    "ipfs://bafybeigrnbf44oq557mipq36ntzac3pb4wxok77isqigxmdkzoq2p24lk4/";
pub const IMPERIAL_PROVENANCE: &str =
    "cbbaaf4f4d962bc0cc087a027fe428b0d1520da36479ac759d5b78a7ad6dcf61";
pub const MINT_PRICE_BASE: u128 = ONE_BBC;
pub const MINT_CODE_HASH: &str = "b7ec3a90474ff1b57c28783fdce7e4be7f48ef8f4cf7e2054e3b4effbd770946";

/// `init` args: `treasury[32] || seed[32] || provenance[32] || price u128 || max_supply u64
/// || royalty_bps u16 || salt[32] || name_len u8 || name || uri_len u16 || uri`.
pub struct MintInitArgs<'a> {
    pub treasury: &'a [u8; 32],
    pub shuffle_seed: &'a [u8; 32],
    pub provenance: &'a [u8; 32],
    pub mint_price: u128,
    pub max_supply: u64,
    pub royalty_bps: u16,
    pub salt: &'a [u8; 32],
    pub name: &'a str,
    pub base_uri: &'a str,
}

pub fn encode_mint_init(args_in: &MintInitArgs<'_>) -> Result<Vec<u8>, String> {
    let treasury = args_in.treasury;
    let shuffle_seed = args_in.shuffle_seed;
    let provenance = args_in.provenance;
    let mint_price = args_in.mint_price;
    let max_supply = args_in.max_supply;
    let royalty_bps = args_in.royalty_bps;
    let salt = args_in.salt;
    let name = args_in.name;
    let base_uri = args_in.base_uri;
    let nb = name.as_bytes();
    let ub = base_uri.as_bytes();
    if nb.is_empty() || nb.len() > 32 {
        return Err("collection name must be 1..=32 ASCII bytes".to_string());
    }
    if ub.is_empty() || ub.len() > 128 {
        return Err("base_uri must be 1..=128 ASCII bytes".to_string());
    }
    if mint_price != ONE_BBC {
        return Err("mint_price must be exactly 1 BBC".to_string());
    }
    if max_supply == 0 || max_supply > IMPERIAL_MAX_SUPPLY {
        return Err("max_supply must be 1..=333".to_string());
    }
    let mut out = Vec::with_capacity(160usize.saturating_add(nb.len()).saturating_add(ub.len()));
    out.extend_from_slice(treasury);
    out.extend_from_slice(shuffle_seed);
    out.extend_from_slice(provenance);
    out.extend_from_slice(&mint_price.to_le_bytes());
    out.extend_from_slice(&max_supply.to_le_bytes());
    out.extend_from_slice(&royalty_bps.to_le_bytes());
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

pub fn token_metadata_uri(base_uri: &str, token_id: u64) -> String {
    format!("{base_uri}{token_id}.json")
}

/// Launch-contract events. Topic names are distinct from Imperial Tesserae mint events
/// so a shared raw-log replay cannot mix the two collections.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum LaunchEvent {
    Configured {
        treasury: String,
        coll_id: String,
        mint_price_base: String,
        max_supply: u64,
        royalty_bps: u16,
        start_height: u64,
        mint_mode: u8,
    },
    CollectionCreated {
        coll_id: String,
        name: String,
        base_uri: String,
    },
    Minted {
        coll_id: String,
        token_id: u64,
        minter: String,
        price_base: String,
        remaining: u64,
        metadata_uri: String,
    },
    SalePaused,
    SaleUnpaused,
    Withdrawn {
        addr: String,
        amount_base: String,
    },
}

/// Decode a raw contract log emitted by `bbc-nft-launch`.
pub fn decode_launch_event(topic: &[u8; 32], data: &[u8]) -> Option<LaunchEvent> {
    match topic_name(topic) {
        "LaunchConfigured" if data.len() == 99 => Some(LaunchEvent::Configured {
            treasury: read_hex32_at(data, 0)?,
            coll_id: read_hex32_at(data, 32)?,
            mint_price_base: read_u128_at(data, 64)?.to_string(),
            max_supply: read_u64_at(data, 80)?,
            royalty_bps: read_u16_at(data, 88)?,
            start_height: read_u64_at(data, 90)?,
            mint_mode: read_u8_at(data, 98)?,
        }),
        "LaunchCollectionCreated" if data.len() >= 35 => {
            let coll_id = read_hex32_at(data, 0)?;
            let name_len = usize::from(read_u8_at(data, 32)?);
            let name_end = 33usize.checked_add(name_len)?;
            let name = core::str::from_utf8(data.get(33..name_end)?)
                .ok()?
                .to_string();
            let uri_len = usize::from(read_u16_at(data, name_end)?);
            let uri_start = name_end.checked_add(2)?;
            let uri_end = uri_start.checked_add(uri_len)?;
            if uri_end != data.len() {
                return None;
            }
            let base_uri = core::str::from_utf8(data.get(uri_start..uri_end)?)
                .ok()?
                .to_string();
            Some(LaunchEvent::CollectionCreated {
                coll_id,
                name,
                base_uri,
            })
        }
        "LaunchMinted" if data.len() >= 98 => {
            let coll_id = read_hex32_at(data, 0)?;
            let token_id = read_u64_at(data, 32)?;
            let minter = read_hex32_at(data, 40)?;
            let price_base = read_u128_at(data, 72)?.to_string();
            let remaining = read_u64_at(data, 88)?;
            let uri_len = usize::from(read_u16_at(data, 96)?);
            let uri_end = 98usize.checked_add(uri_len)?;
            if uri_end != data.len() {
                return None;
            }
            let metadata_uri = core::str::from_utf8(data.get(98..uri_end)?)
                .ok()?
                .to_string();
            Some(LaunchEvent::Minted {
                coll_id,
                token_id,
                minter,
                price_base,
                remaining,
                metadata_uri,
            })
        }
        "LaunchSalePaused" => Some(LaunchEvent::SalePaused),
        "LaunchSaleUnpaused" => Some(LaunchEvent::SaleUnpaused),
        "LaunchWithdrawn" if data.len() == 48 => Some(LaunchEvent::Withdrawn {
            addr: read_hex32_at(data, 0)?,
            amount_base: read_u128_at(data, 32)?.to_string(),
        }),
        _ => None,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum MintEvent {
    MintConfigured {
        treasury: String,
        coll_id: String,
        mint_price_base: String,
        max_supply: u64,
        royalty_bps: u16,
    },
    CollectionCreated {
        coll_id: String,
        name: String,
        base_uri: String,
    },
    Minted {
        coll_id: String,
        token_id: u64,
        minter: String,
        price_base: String,
        remaining: u64,
        metadata_uri: String,
    },
    SalePaused,
    SaleUnpaused,
    Withdrawn {
        addr: String,
        amount_base: String,
    },
}

fn read_u8_at(b: &[u8], off: usize) -> Option<u8> {
    b.get(off).copied()
}

/// Decode a raw contract log emitted by `bbc-nft-mint`.
pub fn decode_mint_event(topic: &[u8; 32], data: &[u8]) -> Option<MintEvent> {
    match topic_name(topic) {
        "MintConfigured" if data.len() == 186 => Some(MintEvent::MintConfigured {
            treasury: read_hex32_at(data, 0)?,
            coll_id: read_hex32_at(data, 32)?,
            mint_price_base: read_u128_at(data, 64)?.to_string(),
            max_supply: read_u64_at(data, 80)?,
            royalty_bps: read_u16_at(data, 88)?,
        }),
        "CollectionCreated" if data.len() >= 35 => {
            let coll_id = read_hex32_at(data, 0)?;
            let name_len = usize::from(read_u8_at(data, 32)?);
            let name_end = 33usize.checked_add(name_len)?;
            let name = core::str::from_utf8(data.get(33..name_end)?)
                .ok()?
                .to_string();
            let uri_len = usize::from(read_u16_at(data, name_end)?);
            let uri_start = name_end.checked_add(2)?;
            let uri_end = uri_start.checked_add(uri_len)?;
            if uri_end != data.len() {
                return None;
            }
            let base_uri = core::str::from_utf8(data.get(uri_start..uri_end)?)
                .ok()?
                .to_string();
            Some(MintEvent::CollectionCreated {
                coll_id,
                name,
                base_uri,
            })
        }
        "Minted" if data.len() >= 98 => {
            let coll_id = read_hex32_at(data, 0)?;
            let token_id = read_u64_at(data, 32)?;
            let minter = read_hex32_at(data, 40)?;
            let price_base = read_u128_at(data, 72)?.to_string();
            let remaining = read_u64_at(data, 88)?;
            let uri_len = usize::from(read_u16_at(data, 96)?);
            let uri_end = 98usize.checked_add(uri_len)?;
            if uri_end != data.len() {
                return None;
            }
            let metadata_uri = core::str::from_utf8(data.get(98..uri_end)?)
                .ok()?
                .to_string();
            Some(MintEvent::Minted {
                coll_id,
                token_id,
                minter,
                price_base,
                remaining,
                metadata_uri,
            })
        }
        "SalePaused" => Some(MintEvent::SalePaused),
        "SaleUnpaused" => Some(MintEvent::SaleUnpaused),
        "Withdrawn" if data.len() == 48 => Some(MintEvent::Withdrawn {
            addr: read_hex32_at(data, 0)?,
            amount_base: read_u128_at(data, 32)?.to_string(),
        }),
        _ => None,
    }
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
        "OfferIntentSet" if data.len() == 40 => Some(MarketEvent::OfferIntentSet {
            offer_id: read_u64_at(data, 0)?,
            seller: read_hex32_at(data, 8)?,
        }),
        "OfferIntentCancelled" if data.len() == 40 => Some(MarketEvent::OfferIntentCancelled {
            coll_id: read_hex32_at(data, 0)?,
            item_id: read_u64_at(data, 32)?,
        }),
        "Withdrawn" if data.len() == 48 => Some(MarketEvent::Withdrawn {
            addr: read_hex32_at(data, 0)?,
            amount_base: read_u128_at(data, 32)?.to_string(),
        }),
        _ => None,
    }
}

/// Decode a raw contract log emitted by `bbc-nft-collection-offers`.
pub fn decode_collection_offer_event(
    topic: &[u8; 32],
    data: &[u8],
) -> Option<CollectionOfferEvent> {
    match topic_name(topic) {
        "CollectionOffersInit" if data.len() == 34 => Some(CollectionOfferEvent::Init {
            fee_recipient: read_hex32_at(data, 0)?,
            fee_bps: read_u16_at(data, 32)?,
        }),
        "CollectionOfferMade" if data.len() == 104 => Some(CollectionOfferEvent::Made {
            offer_id: read_u64_at(data, 0)?,
            buyer: read_hex32_at(data, 8)?,
            coll_id: read_hex32_at(data, 40)?,
            price_base: read_u128_at(data, 72)?.to_string(),
            quantity: read_u64_at(data, 88)?,
            expires_at: read_u64_at(data, 96)?,
        }),
        "CollectionOfferIntent" if data.len() == 80 => Some(CollectionOfferEvent::Intent {
            offer_id: read_u64_at(data, 0)?,
            seller: read_hex32_at(data, 8)?,
            coll_id: read_hex32_at(data, 40)?,
            item_id: read_u64_at(data, 72)?,
        }),
        "CollectionOfferFilled" if data.len() == 200 => Some(CollectionOfferEvent::Filled {
            offer_id: read_u64_at(data, 0)?,
            seller: read_hex32_at(data, 8)?,
            buyer: read_hex32_at(data, 40)?,
            coll_id: read_hex32_at(data, 72)?,
            item_id: read_u64_at(data, 104)?,
            price_base: read_u128_at(data, 112)?.to_string(),
            royalty_base: read_u128_at(data, 128)?.to_string(),
            fee_base: read_u128_at(data, 144)?.to_string(),
            creator: read_hex32_at(data, 160)?,
            remaining: read_u64_at(data, 192)?,
        }),
        "CollectionOfferCanceled" if data.len() == 32 => Some(CollectionOfferEvent::Canceled {
            offer_id: read_u64_at(data, 0)?,
            remaining: read_u64_at(data, 8)?,
            refund_base: read_u128_at(data, 16)?.to_string(),
        }),
        "CollectionOfferIntentCanceled" if data.len() == 40 => {
            Some(CollectionOfferEvent::IntentCanceled {
                coll_id: read_hex32_at(data, 0)?,
                item_id: read_u64_at(data, 32)?,
            })
        }
        "Withdraw" if data.len() == 48 => Some(CollectionOfferEvent::Withdraw {
            addr: read_hex32_at(data, 0)?,
            amount_base: read_u128_at(data, 32)?.to_string(),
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

    #[test]
    fn decode_minted_event_layout() {
        let mut topic = [0u8; 32];
        let name = b"Minted";
        if let Some(dst) = topic.get_mut(..name.len()) {
            dst.copy_from_slice(name);
        }
        let uri = b"ipfs://example/7.json";
        let mut data = Vec::new();
        data.extend_from_slice(&[0x11; 32]);
        data.extend_from_slice(&7u64.to_le_bytes());
        data.extend_from_slice(&[0x22; 32]);
        data.extend_from_slice(&ONE_BBC.to_le_bytes());
        data.extend_from_slice(&326u64.to_le_bytes());
        data.extend_from_slice(&(uri.len() as u16).to_le_bytes());
        data.extend_from_slice(uri);
        let ev = decode_mint_event(&topic, &data);
        assert!(matches!(
            ev,
            Some(MintEvent::Minted {
                token_id: 7,
                remaining: 326,
                ..
            })
        ));
    }

    #[test]
    fn decode_collection_offer_made_layout() {
        let mut topic = [0u8; 32];
        let name = b"CollectionOfferMade";
        if let Some(dst) = topic.get_mut(..name.len()) {
            dst.copy_from_slice(name);
        }
        let mut data = Vec::with_capacity(104);
        data.extend_from_slice(&9u64.to_le_bytes());
        data.extend_from_slice(&[0xB1; 32]);
        data.extend_from_slice(&[0x11; 32]);
        data.extend_from_slice(&(2u128.saturating_mul(ONE_BBC)).to_le_bytes());
        data.extend_from_slice(&3u64.to_le_bytes());
        data.extend_from_slice(&25000u64.to_le_bytes());
        let ev = decode_collection_offer_event(&topic, &data);
        assert!(matches!(
            ev,
            Some(CollectionOfferEvent::Made {
                offer_id: 9,
                quantity: 3,
                expires_at: 25000,
                ..
            })
        ));
        let args = encode_make_collection_offer(&[0x11; 32], ONE_BBC, 2, 99);
        assert_eq!(args.len(), 64);
        assert_eq!(encode_offer_item(4, 7).len(), 16);
    }
}
