//! # bbc-nft-market
//!
//! Blazar Bot Chain (BBC) NFT Marketplace contract for native Module-2 unique NFTs:
//! fixed-price escrowed listings, timed English auctions with anti-sniping extensions,
//! escrowed buy offers, and protocol-enforced creator royalties.
//!
//! Status: Beta · AI security-reviewed, not yet independently audited.
//!
//! ## Custody & Escrow Design (Why Module-2 `ACCEPT_OFFER` Is NOT Used)
//!
//! BBC native Module 2 (`crates/bbc-runtime/src/native/nfts.rs`) has no `APPROVE` /
//! `TRANSFER_FROM` and no `GET_OFFER` read method, and the BBC VM exposes no
//! `self_balance()` host function. Calling `native(2, ACCEPT_OFFER, user_offer_id)` from
//! a contract that holds BBC or other users' NFTs would let an attacker supply an offer
//! whose `want` leg drains arbitrary BBC or escrowed NFTs from the contract.
//!
//! Instead, this contract uses an **`OWNER_OF`-gated Pending-Intent + Native `TRANSFER`**
//! custody flow for unique (1-of-1, non-soulbound) Module-2 NFTs:
//! 1. The current on-chain owner calls `create_listing`, `create_auction`, or
//!    `prepare_accept_offer`. The contract verifies `OWNER_OF(coll, id) == caller` and
//!    writes a seller-bound `ItemLock(coll, id)` record.
//! 2. The seller calls Module-2 `TRANSFER(coll, id, contract_addr, 1)` directly.
//! 3. Once `OWNER_OF(coll, id) == self_address`, nobody can overwrite `ItemLock(coll, id)`.
//!    `buy_listing` and `place_bid` auto-verify custody (so sellers only sign 2 txs, or
//!    can optionally call `activate_listing` / `activate_auction`). If a seller cancels
//!    or an offer is withdrawn before finalization, `cancel_listing`, `cancel_auction`,
//!    or `cancel_offer_intent` returns the NFT to the recorded seller.
//!
//! ## Threat Model & Invariants
//! - **BBC Solvency:** `contract_bbc >= sum(active_highest_bids) + sum(active_offers) + sum(pending_withdrawals)`.
//!   Plain unsolicited BBC transfers to the contract are never booked and cannot be skimmed.
//! - **NFT Conservation:** every NFT held by the contract through the intent flow maps to
//!   exactly one `ItemLock(coll, id)` (an active/pending listing, auction, or offer intent).
//! - **Pull-over-Push Payouts:** seller proceeds, creator royalties, protocol fees, outbid
//!   refunds, and cancelled offer refunds are credited to `W || addr` and claimed via
//!   `withdraw()`. No recipient can DoS bidding, buying, or settlement.
//! - **Enforced Creator Royalties:** read live from Module-2 `COLLECTION(coll)` at
//!   settlement time and capped at `MAX_ENFORCED_ROYALTY_BPS = 2500` (25%). Combined
//!   with `MAX_FEE_BPS = 500` (5%), `royalty + fee <= 3000 bps` (30%), so settlement
//!   can never underflow or brick. Zero-address creators receive 0 royalty.
//! - **Immutability:** `init` runs once; there is no admin key, no pause switch, no fee
//!   change, and no upgrade path. Reentrancy is denied by default (no opt-in section).
//! - **Strict Views:** every view rejects `value() != 0` so BBC cannot be stranded.
//!
//! ## Limits
//! - Supports **unique (1-of-1), non-soulbound** native Module-2 NFTs only. Semi-fungible
//!   (stackable) collections are rejected because Module-2 `TRANSFER` carries no sender
//!   callback or memo to distinguish simultaneous depositors of the same item id; use
//!   native Module-2 `OFFER` / `ACCEPT_OFFER` directly for semi-fungible items.
//! - Unsolicited direct `TRANSFER` of an NFT to this contract without first calling
//!   `create_listing`, `create_auction`, or `prepare_accept_offer` has no intent record
//!   and is unrecoverable. Always create the intent before transferring.
//! - Minimum price/bid/offer is `0.001 BBC` (`10^15` base units) to prevent dust griefing.
//! - Auction timings use block heights (30 s nominal block time); block timestamps are
//!   never used.
//!
//! ## Error Codes (4-byte LE revert payload)
//! - 1 Decode | 2 Overflow | 3 Unauthorized | 4 NotFound | 5 AlreadyExists
//! - 6 Insufficient | 7 InvalidState | 8 BufferTooSmall | 9 InvalidArgument
//! - 0x1000+s Host/Native failure

#![cfg_attr(target_arch = "wasm32", no_std)]

use bbc_contract_sdk::{
    Addr, Error, Host, Result, Topic,
    abi::native,
    codec::{Reader, Writer},
    math, storage, topic,
};

/// Contract ABI version.
pub const VERSION: u32 = 1;
/// Basis-points denominator (100% = 10,000 bps).
pub const BPS_DENOM: u128 = 10_000;
/// Maximum immutable protocol fee (5.00%).
pub const MAX_FEE_BPS: u16 = 500;
/// Maximum enforced creator royalty (25.00%). Together with MAX_FEE_BPS <= 30%.
pub const MAX_ENFORCED_ROYALTY_BPS: u16 = 2_500;
/// Minimum price / reserve / offer (0.001 BBC = 10^15 base units).
pub const MIN_PRICE: u128 = 1_000_000_000_000_000;
/// Maximum price / bid / offer (prevents any intermediate overflow).
pub const MAX_PRICE: u128 = u128::MAX / BPS_DENOM;
/// Minimum auction duration in blocks (~5 minutes at 30 s/block).
pub const MIN_AUCTION_DURATION: u64 = 10;
/// Maximum auction duration in blocks (~30 days at 30 s/block).
pub const MAX_AUCTION_DURATION: u64 = 86_400;
/// Minimum bid increment in basis points (1.00%).
pub const MIN_INCREMENT_BPS_MIN: u16 = 100;
/// Maximum bid increment in basis points (50.00%).
pub const MIN_INCREMENT_BPS_MAX: u16 = 5_000;
/// Anti-sniping window before end_height (10 blocks ~5 minutes).
pub const SNIPE_WINDOW: u64 = 10;
/// Maximum total anti-sniping extension per auction (120 blocks ~60 minutes).
pub const MAX_SNIPE_EXTENSION: u64 = 120;
/// Maximum offer duration in blocks (~30 days).
pub const MAX_OFFER_DURATION: u64 = 86_400;

const ZERO: Addr = [0u8; 32];

// Native Module-2 method ids (bbc-runtime/src/native/nfts.rs).
const M2_OWNER_OF: u32 = 2;
const M2_TRANSFER: u32 = 5;
const M2_ITEM: u32 = 14;
const M2_COLLECTION: u32 = 15;
const FLAG_SEMI_FUNGIBLE: u8 = 1;
const FLAG_SOULBOUND: u8 = 2;

// Storage prefixes.
const K_CFG: &[u8] = b"CFG";
const K_NEXT_LISTING: &[u8] = b"NL";
const K_NEXT_AUCTION: &[u8] = b"NA";
const K_NEXT_OFFER: &[u8] = b"NO";
const P_LISTING: u8 = b'L';
const P_AUCTION: u8 = b'A';
const P_OFFER: u8 = b'O';
const P_ITEM_LOCK: u8 = b'I';
const P_WITHDRAW: u8 = b'W';

// Record status / lock kinds.
const STATUS_PENDING: u8 = 0;
const STATUS_ACTIVE: u8 = 1;

const LOCK_LISTING: u8 = 1;
const LOCK_AUCTION: u8 = 2;
const LOCK_OFFER_INTENT: u8 = 3;

// Fixed record sizes.
const CFG_LEN: usize = 34;
const LISTING_LEN: usize = 89;
const AUCTION_LEN: usize = 163;
const OFFER_LEN: usize = 96;
const LOCK_LEN: usize = 41;

// Event topics.
const EV_INIT: Topic = topic("MarketInit");
const EV_LISTING_CREATED: Topic = topic("ListingCreated");
const EV_LISTING_ACTIVATED: Topic = topic("ListingActivated");
const EV_LISTING_CANCELLED: Topic = topic("ListingCancelled");
const EV_ITEM_SOLD: Topic = topic("ItemSold");
const EV_AUCTION_CREATED: Topic = topic("AuctionCreated");
const EV_AUCTION_ACTIVATED: Topic = topic("AuctionActivated");
const EV_BID_PLACED: Topic = topic("BidPlaced");
const EV_AUCTION_CANCELLED: Topic = topic("AuctionCancelled");
const EV_AUCTION_SETTLED: Topic = topic("AuctionSettled");
const EV_OFFER_MADE: Topic = topic("OfferMade");
const EV_OFFER_CANCELLED: Topic = topic("OfferCancelled");
const EV_OFFER_INTENT_SET: Topic = topic("OfferIntentSet");
const EV_OFFER_INTENT_CANCELLED: Topic = topic("OfferIntentCancelled");
const EV_OFFER_ACCEPTED: Topic = topic("OfferAccepted");
const EV_WITHDRAWN: Topic = topic("Withdrawn");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Config {
    fee_recipient: Addr,
    fee_bps: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Listing {
    seller: Addr,
    coll: Addr,
    item_id: u64,
    price: u128,
    status: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Auction {
    seller: Addr,
    coll: Addr,
    item_id: u64,
    reserve_price: u128,
    min_increment_bps: u16,
    start_height: u64,
    end_height: u64,
    extended_blocks: u64,
    highest_bidder: Addr,
    highest_bid: u128,
    status: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Offer {
    buyer: Addr,
    coll: Addr,
    item_id: u64,
    amount: u128,
    expires_at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ItemLock {
    kind: u8,
    ref_id: u64,
    seller: Addr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CollectionInfo {
    creator: Addr,
    flags: u8,
    royalty_bps: u16,
}

fn id_key(prefix: u8, id: u64) -> [u8; 9] {
    let mut k = [0u8; 9];
    let be = id.to_be_bytes();
    let mut w = Writer::new(&mut k);
    let _ = w.u8(prefix);
    let _ = w.put(&be);
    k
}

fn item_lock_key(coll: &Addr, item_id: u64) -> [u8; 41] {
    let mut k = [0u8; 41];
    let be = item_id.to_be_bytes();
    let mut w = Writer::new(&mut k);
    let _ = w.u8(P_ITEM_LOCK);
    let _ = w.put(coll);
    let _ = w.put(&be);
    k
}

fn withdraw_key(addr: &Addr) -> [u8; 33] {
    let mut k = [0u8; 33];
    let mut w = Writer::new(&mut k);
    let _ = w.u8(P_WITHDRAW);
    let _ = w.put(addr);
    k
}

fn read_u16(r: &mut Reader<'_>) -> Result<u16> {
    let b = r.take(2)?;
    let mut arr = [0u8; 2];
    arr.copy_from_slice(b);
    Ok(u16::from_le_bytes(arr))
}

fn write_u16(w: &mut Writer<'_>, v: u16) -> Result<()> {
    w.put(&v.to_le_bytes())
}

fn input_exact<const N: usize>(h: &impl Host) -> Result<[u8; N]> {
    if h.input_len() != N {
        return Err(Error::Decode);
    }
    let mut buf = [0u8; N];
    let got = h.input(&mut buf)?;
    if got != N {
        return Err(Error::Decode);
    }
    Ok(buf)
}

fn require_zero_value(h: &impl Host) -> Result<()> {
    if h.value() != 0 {
        return Err(Error::InvalidArgument);
    }
    Ok(())
}

fn require_valid_price(amount: u128) -> Result<()> {
    if !(MIN_PRICE..=MAX_PRICE).contains(&amount) {
        return Err(Error::InvalidArgument);
    }
    Ok(())
}

fn next_id(h: &mut impl Host, key: &[u8]) -> Result<u64> {
    let cur = storage::get_u64(h, key)?;
    let id = cur.checked_add(1).ok_or(Error::Overflow)?;
    storage::set_u64(h, key, id);
    Ok(id)
}

fn load_config(h: &impl Host) -> Result<Config> {
    let raw = storage::get_array::<CFG_LEN>(h, K_CFG)?.ok_or(Error::InvalidState)?;
    let mut r = Reader::new(&raw);
    let fee_recipient = r.addr()?;
    let fee_bps = read_u16(&mut r)?;
    r.finish()?;
    Ok(Config {
        fee_recipient,
        fee_bps,
    })
}

fn save_config(h: &mut impl Host, cfg: &Config) -> Result<()> {
    let mut buf = [0u8; CFG_LEN];
    let mut w = Writer::new(&mut buf);
    w.put(&cfg.fee_recipient)?;
    write_u16(&mut w, cfg.fee_bps)?;
    h.storage_write(K_CFG, &buf);
    Ok(())
}

fn encode_listing(l: &Listing) -> Result<[u8; LISTING_LEN]> {
    let mut buf = [0u8; LISTING_LEN];
    let mut w = Writer::new(&mut buf);
    w.put(&l.seller)?;
    w.put(&l.coll)?;
    w.u64(l.item_id)?;
    w.u128(l.price)?;
    w.u8(l.status)?;
    Ok(buf)
}

fn load_listing(h: &impl Host, id: u64) -> Result<Listing> {
    let k = id_key(P_LISTING, id);
    let raw = storage::get_array::<LISTING_LEN>(h, &k)?.ok_or(Error::NotFound)?;
    let mut r = Reader::new(&raw);
    let l = Listing {
        seller: r.addr()?,
        coll: r.addr()?,
        item_id: r.u64()?,
        price: r.u128()?,
        status: r.u8()?,
    };
    r.finish()?;
    Ok(l)
}

fn save_listing(h: &mut impl Host, id: u64, l: &Listing) -> Result<()> {
    let k = id_key(P_LISTING, id);
    let buf = encode_listing(l)?;
    h.storage_write(&k, &buf);
    Ok(())
}

fn encode_auction(a: &Auction) -> Result<[u8; AUCTION_LEN]> {
    let mut buf = [0u8; AUCTION_LEN];
    let mut w = Writer::new(&mut buf);
    w.put(&a.seller)?;
    w.put(&a.coll)?;
    w.u64(a.item_id)?;
    w.u128(a.reserve_price)?;
    write_u16(&mut w, a.min_increment_bps)?;
    w.u64(a.start_height)?;
    w.u64(a.end_height)?;
    w.u64(a.extended_blocks)?;
    w.put(&a.highest_bidder)?;
    w.u128(a.highest_bid)?;
    w.u8(a.status)?;
    Ok(buf)
}

fn load_auction(h: &impl Host, id: u64) -> Result<Auction> {
    let k = id_key(P_AUCTION, id);
    let raw = storage::get_array::<AUCTION_LEN>(h, &k)?.ok_or(Error::NotFound)?;
    let mut r = Reader::new(&raw);
    let a = Auction {
        seller: r.addr()?,
        coll: r.addr()?,
        item_id: r.u64()?,
        reserve_price: r.u128()?,
        min_increment_bps: read_u16(&mut r)?,
        start_height: r.u64()?,
        end_height: r.u64()?,
        extended_blocks: r.u64()?,
        highest_bidder: r.addr()?,
        highest_bid: r.u128()?,
        status: r.u8()?,
    };
    r.finish()?;
    Ok(a)
}

fn save_auction(h: &mut impl Host, id: u64, a: &Auction) -> Result<()> {
    let k = id_key(P_AUCTION, id);
    let buf = encode_auction(a)?;
    h.storage_write(&k, &buf);
    Ok(())
}

fn encode_offer(o: &Offer) -> Result<[u8; OFFER_LEN]> {
    let mut buf = [0u8; OFFER_LEN];
    let mut w = Writer::new(&mut buf);
    w.put(&o.buyer)?;
    w.put(&o.coll)?;
    w.u64(o.item_id)?;
    w.u128(o.amount)?;
    w.u64(o.expires_at)?;
    Ok(buf)
}

fn load_offer(h: &impl Host, id: u64) -> Result<Offer> {
    let k = id_key(P_OFFER, id);
    let raw = storage::get_array::<OFFER_LEN>(h, &k)?.ok_or(Error::NotFound)?;
    let mut r = Reader::new(&raw);
    let o = Offer {
        buyer: r.addr()?,
        coll: r.addr()?,
        item_id: r.u64()?,
        amount: r.u128()?,
        expires_at: r.u64()?,
    };
    r.finish()?;
    Ok(o)
}

fn save_offer(h: &mut impl Host, id: u64, o: &Offer) -> Result<()> {
    let k = id_key(P_OFFER, id);
    let buf = encode_offer(o)?;
    h.storage_write(&k, &buf);
    Ok(())
}

fn load_item_lock(h: &impl Host, coll: &Addr, item_id: u64) -> Result<Option<ItemLock>> {
    let k = item_lock_key(coll, item_id);
    let Some(raw) = storage::get_array::<LOCK_LEN>(h, &k)? else {
        return Ok(None);
    };
    let mut r = Reader::new(&raw);
    let lock = ItemLock {
        kind: r.u8()?,
        ref_id: r.u64()?,
        seller: r.addr()?,
    };
    r.finish()?;
    Ok(Some(lock))
}

fn save_item_lock(h: &mut impl Host, coll: &Addr, item_id: u64, lock: &ItemLock) -> Result<()> {
    let k = item_lock_key(coll, item_id);
    let mut buf = [0u8; LOCK_LEN];
    let mut w = Writer::new(&mut buf);
    w.u8(lock.kind)?;
    w.u64(lock.ref_id)?;
    w.put(&lock.seller)?;
    h.storage_write(&k, &buf);
    Ok(())
}

fn clear_stale_lock_if_any(h: &mut impl Host, coll: &Addr, item_id: u64) -> Result<()> {
    let Some(lock) = load_item_lock(h, coll, item_id)? else {
        return Ok(());
    };
    match lock.kind {
        LOCK_LISTING => h.storage_remove(&id_key(P_LISTING, lock.ref_id)),
        LOCK_AUCTION => h.storage_remove(&id_key(P_AUCTION, lock.ref_id)),
        LOCK_OFFER_INTENT => {}
        _ => return Err(Error::InvalidState),
    }
    h.storage_remove(&item_lock_key(coll, item_id));
    Ok(())
}

fn credit_pending(h: &mut impl Host, to: &Addr, amount: u128) -> Result<()> {
    if amount == 0 || *to == ZERO {
        return Ok(());
    }
    let k = withdraw_key(to);
    let cur = storage::get_u128(h, &k)?;
    let next = math::add(cur, amount)?;
    storage::set_u128(h, &k, next);
    Ok(())
}

fn m2_collection(h: &mut impl Host, coll: &Addr) -> Result<CollectionInfo> {
    h.native(native::NFTS, M2_COLLECTION, coll)?;
    let mut buf = [0u8; 104];
    let n = h.return_data(&mut buf)?;
    let slice = buf.get(..n).ok_or(Error::Decode)?;
    let mut r = Reader::new(slice);
    let creator = r.addr()?;
    let flags = r.u8()?;
    let royalty_bps = read_u16(&mut r)?;
    let _metadata = r.addr()?;
    let name_len = usize::from(r.u8()?);
    let _name = r.take(name_len)?;
    r.finish()?;
    Ok(CollectionInfo {
        creator,
        flags,
        royalty_bps,
    })
}

fn require_unique_transferable(h: &mut impl Host, coll: &Addr) -> Result<CollectionInfo> {
    let info = m2_collection(h, coll)?;
    if info.flags & FLAG_SOULBOUND != 0 || info.flags & FLAG_SEMI_FUNGIBLE != 0 {
        return Err(Error::InvalidArgument);
    }
    Ok(info)
}

fn m2_item_supply(h: &mut impl Host, coll: &Addr, item_id: u64) -> Result<u128> {
    let mut args = [0u8; 40];
    let mut w = Writer::new(&mut args);
    w.put(coll)?;
    w.u64(item_id)?;
    h.native(native::NFTS, M2_ITEM, &args)?;
    let mut buf = [0u8; 49];
    let n = h.return_data(&mut buf)?;
    if n != 49 {
        return Err(Error::Decode);
    }
    let mut r = Reader::new(&buf);
    let supply = r.u128()?;
    let _metadata = r.addr()?;
    let _frozen = r.u8()?;
    r.finish()?;
    Ok(supply)
}

fn m2_owner_of(h: &mut impl Host, coll: &Addr, item_id: u64) -> Result<Addr> {
    let mut args = [0u8; 40];
    let mut w = Writer::new(&mut args);
    w.put(coll)?;
    w.u64(item_id)?;
    h.native(native::NFTS, M2_OWNER_OF, &args)?;
    let mut buf = [0u8; 32];
    let n = h.return_data(&mut buf)?;
    if n != 32 {
        return Err(Error::Decode);
    }
    Ok(buf)
}

fn m2_transfer(h: &mut impl Host, coll: &Addr, item_id: u64, to: &Addr) -> Result<()> {
    if *to == ZERO || *to == h.self_address() {
        return Err(Error::InvalidArgument);
    }
    let mut args = [0u8; 88];
    let mut w = Writer::new(&mut args);
    w.put(coll)?;
    w.u64(item_id)?;
    w.put(to)?;
    w.u128(1)?;
    h.native(native::NFTS, M2_TRANSFER, &args)
}

/// Compute (seller_proceeds, royalty, protocol_fee) for a sale of `price`.
/// Enforces `royalty_bps <= MAX_ENFORCED_ROYALTY_BPS` (25%) and `fee_bps <= MAX_FEE_BPS` (5%).
pub fn compute_payout_split(
    price: u128,
    creator: Addr,
    raw_royalty_bps: u16,
    fee_recipient: Addr,
    fee_bps: u16,
) -> Result<(u128, u128, u128)> {
    let eff_royalty_bps = if creator == ZERO {
        0u16
    } else {
        raw_royalty_bps.min(MAX_ENFORCED_ROYALTY_BPS)
    };
    let eff_fee_bps = if fee_recipient == ZERO {
        0u16
    } else {
        fee_bps.min(MAX_FEE_BPS)
    };
    let royalty = math::mul_div(price, u128::from(eff_royalty_bps), BPS_DENOM)?;
    let fee = math::mul_div(price, u128::from(eff_fee_bps), BPS_DENOM)?;
    let deductions = math::add(royalty, fee)?;
    let seller_proceeds = math::sub(price, deductions)?;
    Ok((seller_proceeds, royalty, fee))
}

fn settle_payouts(
    h: &mut impl Host,
    coll: &Addr,
    seller: &Addr,
    price: u128,
) -> Result<(u128, u128, Addr)> {
    let cfg = load_config(h)?;
    let info = m2_collection(h, coll)?;
    let (seller_proceeds, royalty, fee) = compute_payout_split(
        price,
        info.creator,
        info.royalty_bps,
        cfg.fee_recipient,
        cfg.fee_bps,
    )?;
    credit_pending(h, seller, seller_proceeds)?;
    credit_pending(h, &info.creator, royalty)?;
    credit_pending(h, &cfg.fee_recipient, fee)?;
    Ok((royalty, fee, info.creator))
}

/// One-time immutable initialization: `fee_recipient[32] || fee_bps u16 LE`.
pub fn init(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    if storage::get_array::<CFG_LEN>(h, K_CFG)?.is_some() {
        return Err(Error::AlreadyExists);
    }
    let raw = input_exact::<CFG_LEN>(h)?;
    let mut r = Reader::new(&raw);
    let fee_recipient = r.addr()?;
    let fee_bps = read_u16(&mut r)?;
    r.finish()?;
    if fee_bps > MAX_FEE_BPS {
        return Err(Error::InvalidArgument);
    }
    if fee_bps > 0 && (fee_recipient == ZERO || fee_recipient == h.self_address()) {
        return Err(Error::InvalidArgument);
    }
    let cfg = Config {
        fee_recipient,
        fee_bps,
    };
    save_config(h, &cfg)?;
    h.emit(&EV_INIT, &raw);
    Ok(())
}

/// Create a fixed-price listing intent: `coll[32] || item_id u64 LE || price u128 LE` -> `listing_id u64 LE`.
pub fn create_listing(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _cfg = load_config(h)?;
    let raw = input_exact::<56>(h)?;
    let mut r = Reader::new(&raw);
    let coll = r.addr()?;
    let item_id = r.u64()?;
    let price = r.u128()?;
    r.finish()?;
    require_valid_price(price)?;
    let _info = require_unique_transferable(h, &coll)?;
    let caller = h.caller();
    if m2_owner_of(h, &coll, item_id)? != caller {
        return Err(Error::Unauthorized);
    }
    clear_stale_lock_if_any(h, &coll, item_id)?;
    let id = next_id(h, K_NEXT_LISTING)?;
    let l = Listing {
        seller: caller,
        coll,
        item_id,
        price,
        status: STATUS_PENDING,
    };
    save_listing(h, id, &l)?;
    save_item_lock(
        h,
        &coll,
        item_id,
        &ItemLock {
            kind: LOCK_LISTING,
            ref_id: id,
            seller: caller,
        },
    )?;
    let mut ev = [0u8; 96];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.put(&caller)?;
    w.put(&coll)?;
    w.u64(item_id)?;
    w.u128(price)?;
    h.emit(&EV_LISTING_CREATED, &ev);
    h.set_return(&id.to_le_bytes());
    Ok(())
}

/// Optional explicit activation after depositing the NFT: `listing_id u64 LE`.
pub fn activate_listing(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let mut l = load_listing(h, id)?;
    if l.status != STATUS_PENDING {
        return Err(Error::InvalidState);
    }
    if m2_owner_of(h, &l.coll, l.item_id)? != h.self_address() {
        return Err(Error::InvalidState);
    }
    l.status = STATUS_ACTIVE;
    save_listing(h, id, &l)?;
    h.emit(&EV_LISTING_ACTIVATED, &raw);
    Ok(())
}

/// Cancel a listing (seller only): `listing_id u64 LE`. Returns NFT if already deposited.
pub fn cancel_listing(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let l = load_listing(h, id)?;
    if h.caller() != l.seller {
        return Err(Error::Unauthorized);
    }
    h.storage_remove(&id_key(P_LISTING, id));
    h.storage_remove(&item_lock_key(&l.coll, l.item_id));
    if m2_owner_of(h, &l.coll, l.item_id)? == h.self_address() {
        m2_transfer(h, &l.coll, l.item_id, &l.seller)?;
    }
    h.emit(&EV_LISTING_CANCELLED, &raw);
    Ok(())
}

/// Buy an escrowed listing: `listing_id u64 LE` with attached `value() == listing.price`.
pub fn buy_listing(h: &mut impl Host) -> Result<()> {
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let l = load_listing(h, id)?;
    let buyer = h.caller();
    if buyer == l.seller || buyer == ZERO || buyer == h.self_address() {
        return Err(Error::Unauthorized);
    }
    if h.value() != l.price {
        return Err(Error::InvalidArgument);
    }
    if m2_owner_of(h, &l.coll, l.item_id)? != h.self_address() {
        return Err(Error::InvalidState);
    }
    h.storage_remove(&id_key(P_LISTING, id));
    h.storage_remove(&item_lock_key(&l.coll, l.item_id));
    let (royalty, fee, creator) = settle_payouts(h, &l.coll, &l.seller, l.price)?;
    m2_transfer(h, &l.coll, l.item_id, &buyer)?;
    let mut ev = [0u8; 192];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.put(&l.seller)?;
    w.put(&buyer)?;
    w.put(&l.coll)?;
    w.u64(l.item_id)?;
    w.u128(l.price)?;
    w.u128(royalty)?;
    w.u128(fee)?;
    w.put(&creator)?;
    h.emit(&EV_ITEM_SOLD, &ev);
    Ok(())
}

/// Create a timed English auction intent -> `auction_id u64 LE`.
pub fn create_auction(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _cfg = load_config(h)?;
    let raw = input_exact::<74>(h)?;
    let mut r = Reader::new(&raw);
    let coll = r.addr()?;
    let item_id = r.u64()?;
    let reserve_price = r.u128()?;
    let min_increment_bps = read_u16(&mut r)?;
    let raw_start = r.u64()?;
    let end_height = r.u64()?;
    r.finish()?;
    require_valid_price(reserve_price)?;
    if !(MIN_INCREMENT_BPS_MIN..=MIN_INCREMENT_BPS_MAX).contains(&min_increment_bps) {
        return Err(Error::InvalidArgument);
    }
    let now = h.block_height();
    let start_height = if raw_start == 0 { now } else { raw_start };
    if start_height < now || end_height <= start_height {
        return Err(Error::InvalidArgument);
    }
    let duration = end_height
        .checked_sub(start_height)
        .ok_or(Error::Overflow)?;
    if !(MIN_AUCTION_DURATION..=MAX_AUCTION_DURATION).contains(&duration) {
        return Err(Error::InvalidArgument);
    }
    let _info = require_unique_transferable(h, &coll)?;
    let caller = h.caller();
    if m2_owner_of(h, &coll, item_id)? != caller {
        return Err(Error::Unauthorized);
    }
    clear_stale_lock_if_any(h, &coll, item_id)?;
    let id = next_id(h, K_NEXT_AUCTION)?;
    let a = Auction {
        seller: caller,
        coll,
        item_id,
        reserve_price,
        min_increment_bps,
        start_height,
        end_height,
        extended_blocks: 0,
        highest_bidder: ZERO,
        highest_bid: 0,
        status: STATUS_PENDING,
    };
    save_auction(h, id, &a)?;
    save_item_lock(
        h,
        &coll,
        item_id,
        &ItemLock {
            kind: LOCK_AUCTION,
            ref_id: id,
            seller: caller,
        },
    )?;
    let mut ev = [0u8; 114];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.put(&caller)?;
    w.put(&coll)?;
    w.u64(item_id)?;
    w.u128(reserve_price)?;
    write_u16(&mut w, min_increment_bps)?;
    w.u64(start_height)?;
    w.u64(end_height)?;
    h.emit(&EV_AUCTION_CREATED, &ev);
    h.set_return(&id.to_le_bytes());
    Ok(())
}

/// Optional explicit activation after depositing the NFT: `auction_id u64 LE`.
pub fn activate_auction(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let mut a = load_auction(h, id)?;
    if a.status != STATUS_PENDING {
        return Err(Error::InvalidState);
    }
    if m2_owner_of(h, &a.coll, a.item_id)? != h.self_address() {
        return Err(Error::InvalidState);
    }
    a.status = STATUS_ACTIVE;
    save_auction(h, id, &a)?;
    h.emit(&EV_AUCTION_ACTIVATED, &raw);
    Ok(())
}

/// Place a bid on a live English auction: `auction_id u64 LE` with BBC attached.
pub fn place_bid(h: &mut impl Host) -> Result<()> {
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let mut a = load_auction(h, id)?;
    let bidder = h.caller();
    if bidder == a.seller
        || bidder == a.highest_bidder
        || bidder == ZERO
        || bidder == h.self_address()
    {
        return Err(Error::Unauthorized);
    }
    let now = h.block_height();
    if now < a.start_height || now >= a.end_height {
        return Err(Error::InvalidState);
    }
    if m2_owner_of(h, &a.coll, a.item_id)? != h.self_address() {
        return Err(Error::InvalidState);
    }
    let bid = h.value();
    require_valid_price(bid)?;
    if a.highest_bid == 0 {
        if bid < a.reserve_price {
            return Err(Error::Insufficient);
        }
    } else {
        let step = math::mul_div(a.highest_bid, u128::from(a.min_increment_bps), BPS_DENOM)?.max(1);
        let min_next = math::add(a.highest_bid, step)?;
        if bid < min_next {
            return Err(Error::Insufficient);
        }
    }
    if a.highest_bid > 0 {
        credit_pending(h, &a.highest_bidder, a.highest_bid)?;
    }
    let remaining = a.end_height.saturating_sub(now);
    if remaining < SNIPE_WINDOW && a.extended_blocks < MAX_SNIPE_EXTENSION {
        let budget = MAX_SNIPE_EXTENSION.saturating_sub(a.extended_blocks);
        let add_blocks = SNIPE_WINDOW.min(budget);
        a.end_height = a
            .end_height
            .checked_add(add_blocks)
            .ok_or(Error::Overflow)?;
        a.extended_blocks = a
            .extended_blocks
            .checked_add(add_blocks)
            .ok_or(Error::Overflow)?;
    }
    a.highest_bidder = bidder;
    a.highest_bid = bid;
    a.status = STATUS_ACTIVE;
    save_auction(h, id, &a)?;
    let mut ev = [0u8; 64];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.put(&bidder)?;
    w.u128(bid)?;
    w.u64(a.end_height)?;
    h.emit(&EV_BID_PLACED, &ev);
    Ok(())
}

/// Cancel an auction before any bid is placed (seller only): `auction_id u64 LE`.
pub fn cancel_auction(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let a = load_auction(h, id)?;
    if h.caller() != a.seller {
        return Err(Error::Unauthorized);
    }
    if a.highest_bid > 0 {
        return Err(Error::InvalidState);
    }
    h.storage_remove(&id_key(P_AUCTION, id));
    h.storage_remove(&item_lock_key(&a.coll, a.item_id));
    if m2_owner_of(h, &a.coll, a.item_id)? == h.self_address() {
        m2_transfer(h, &a.coll, a.item_id, &a.seller)?;
    }
    h.emit(&EV_AUCTION_CANCELLED, &raw);
    Ok(())
}

/// Permissionless settlement after `end_height`: `auction_id u64 LE`.
pub fn settle_auction(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let a = load_auction(h, id)?;
    if h.block_height() < a.end_height {
        return Err(Error::InvalidState);
    }
    h.storage_remove(&id_key(P_AUCTION, id));
    h.storage_remove(&item_lock_key(&a.coll, a.item_id));
    let (winner, price, royalty, fee, creator) = if a.highest_bid == 0 {
        if m2_owner_of(h, &a.coll, a.item_id)? == h.self_address() {
            m2_transfer(h, &a.coll, a.item_id, &a.seller)?;
        }
        (ZERO, 0u128, 0u128, 0u128, ZERO)
    } else {
        let (roy, fee, creator) = settle_payouts(h, &a.coll, &a.seller, a.highest_bid)?;
        m2_transfer(h, &a.coll, a.item_id, &a.highest_bidder)?;
        (a.highest_bidder, a.highest_bid, roy, fee, creator)
    };
    let mut ev = [0u8; 192];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.put(&a.seller)?;
    w.put(&winner)?;
    w.put(&a.coll)?;
    w.u64(a.item_id)?;
    w.u128(price)?;
    w.u128(royalty)?;
    w.u128(fee)?;
    w.put(&creator)?;
    h.emit(&EV_AUCTION_SETTLED, &ev);
    Ok(())
}

/// Create an escrowed BBC buy offer: `coll[32] || item_id u64 LE || expires_at u64 LE` -> `offer_id u64 LE`.
pub fn make_offer(h: &mut impl Host) -> Result<()> {
    let _cfg = load_config(h)?;
    let raw = input_exact::<48>(h)?;
    let mut r = Reader::new(&raw);
    let coll = r.addr()?;
    let item_id = r.u64()?;
    let expires_at = r.u64()?;
    r.finish()?;
    let buyer = h.caller();
    if buyer == ZERO || buyer == h.self_address() {
        return Err(Error::Unauthorized);
    }
    let amount = h.value();
    require_valid_price(amount)?;
    let now = h.block_height();
    if expires_at <= now {
        return Err(Error::InvalidArgument);
    }
    let dur = expires_at.checked_sub(now).ok_or(Error::Overflow)?;
    if dur > MAX_OFFER_DURATION {
        return Err(Error::InvalidArgument);
    }
    let _info = require_unique_transferable(h, &coll)?;
    if m2_item_supply(h, &coll, item_id)? != 1 {
        return Err(Error::NotFound);
    }
    let id = next_id(h, K_NEXT_OFFER)?;
    let o = Offer {
        buyer,
        coll,
        item_id,
        amount,
        expires_at,
    };
    save_offer(h, id, &o)?;
    let mut ev = [0u8; 104];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.put(&buyer)?;
    w.put(&coll)?;
    w.u64(item_id)?;
    w.u128(amount)?;
    w.u64(expires_at)?;
    h.emit(&EV_OFFER_MADE, &ev);
    h.set_return(&id.to_le_bytes());
    Ok(())
}

/// Cancel an offer (buyer anytime, or anyone after `expires_at`). Credits buyer's pending balance.
pub fn cancel_offer(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let o = load_offer(h, id)?;
    let caller = h.caller();
    if caller != o.buyer && h.block_height() <= o.expires_at {
        return Err(Error::Unauthorized);
    }
    h.storage_remove(&id_key(P_OFFER, id));
    credit_pending(h, &o.buyer, o.amount)?;
    h.emit(&EV_OFFER_CANCELLED, &raw);
    Ok(())
}

/// Step 1 for a seller to accept an offer: `offer_id u64 LE`.
pub fn prepare_accept_offer(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let o = load_offer(h, id)?;
    if h.block_height() > o.expires_at {
        return Err(Error::InvalidState);
    }
    let seller = h.caller();
    if seller == o.buyer || seller == ZERO || seller == h.self_address() {
        return Err(Error::Unauthorized);
    }
    if m2_owner_of(h, &o.coll, o.item_id)? != seller {
        return Err(Error::Unauthorized);
    }
    clear_stale_lock_if_any(h, &o.coll, o.item_id)?;
    save_item_lock(
        h,
        &o.coll,
        o.item_id,
        &ItemLock {
            kind: LOCK_OFFER_INTENT,
            ref_id: id,
            seller,
        },
    )?;
    let mut ev = [0u8; 40];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.put(&seller)?;
    h.emit(&EV_OFFER_INTENT_SET, &ev);
    Ok(())
}

/// Step 2 for a seller to finalize an offer after depositing the NFT: `offer_id u64 LE`.
pub fn finalize_accept_offer(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let o = load_offer(h, id)?;
    if h.block_height() > o.expires_at {
        return Err(Error::InvalidState);
    }
    let seller = h.caller();
    let lock = load_item_lock(h, &o.coll, o.item_id)?.ok_or(Error::InvalidState)?;
    if lock.kind != LOCK_OFFER_INTENT || lock.ref_id != id || lock.seller != seller {
        return Err(Error::Unauthorized);
    }
    if m2_owner_of(h, &o.coll, o.item_id)? != h.self_address() {
        return Err(Error::InvalidState);
    }
    h.storage_remove(&id_key(P_OFFER, id));
    h.storage_remove(&item_lock_key(&o.coll, o.item_id));
    let (royalty, fee, creator) = settle_payouts(h, &o.coll, &seller, o.amount)?;
    m2_transfer(h, &o.coll, o.item_id, &o.buyer)?;
    let mut ev = [0u8; 192];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.put(&seller)?;
    w.put(&o.buyer)?;
    w.put(&o.coll)?;
    w.u64(o.item_id)?;
    w.u128(o.amount)?;
    w.u128(royalty)?;
    w.u128(fee)?;
    w.put(&creator)?;
    h.emit(&EV_OFFER_ACCEPTED, &ev);
    Ok(())
}

/// Reclaim an NFT if an offer was cancelled or expired after deposit: `coll[32] || item_id u64 LE`.
pub fn cancel_offer_intent(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<40>(h)?;
    let mut r = Reader::new(&raw);
    let coll = r.addr()?;
    let item_id = r.u64()?;
    r.finish()?;
    let lock = load_item_lock(h, &coll, item_id)?.ok_or(Error::NotFound)?;
    if lock.kind != LOCK_OFFER_INTENT || lock.seller != h.caller() {
        return Err(Error::Unauthorized);
    }
    h.storage_remove(&item_lock_key(&coll, item_id));
    if m2_owner_of(h, &coll, item_id)? == h.self_address() {
        m2_transfer(h, &coll, item_id, &lock.seller)?;
    }
    h.emit(&EV_OFFER_INTENT_CANCELLED, &raw);
    Ok(())
}

/// Pull-over-push BBC withdrawal.
pub fn withdraw(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let caller = h.caller();
    if caller == ZERO || caller == h.self_address() {
        return Err(Error::Unauthorized);
    }
    let k = withdraw_key(&caller);
    let amount = storage::get_u128(h, &k)?;
    if amount == 0 {
        return Err(Error::NotFound);
    }
    h.storage_remove(&k);
    h.transfer(&caller, amount)?;
    let mut ev = [0u8; 48];
    let mut w = Writer::new(&mut ev);
    w.put(&caller)?;
    w.u128(amount)?;
    h.emit(&EV_WITHDRAWN, &ev);
    h.set_return(&amount.to_le_bytes());
    Ok(())
}

/// Contract version: `() -> u32 LE`.
pub fn version(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    h.set_return(&VERSION.to_le_bytes());
    Ok(())
}

/// Market config: `() -> fee_recipient[32] || fee_bps u16 LE`.
pub fn config(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let raw = storage::get_array::<CFG_LEN>(h, K_CFG)?.ok_or(Error::InvalidState)?;
    h.set_return(&raw);
    Ok(())
}

/// Listing view: `listing_id u64 LE -> 89 bytes`.
pub fn get_listing(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let l = load_listing(h, id)?;
    let out = encode_listing(&l)?;
    h.set_return(&out);
    Ok(())
}

/// Auction view: `auction_id u64 LE -> 163 bytes`.
pub fn get_auction(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let a = load_auction(h, id)?;
    let out = encode_auction(&a)?;
    h.set_return(&out);
    Ok(())
}

/// Offer view: `offer_id u64 LE -> 96 bytes`.
pub fn get_offer(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let o = load_offer(h, id)?;
    let out = encode_offer(&o)?;
    h.set_return(&out);
    Ok(())
}

/// Pending pull-withdrawal balance: `addr[32] -> u128 LE`.
pub fn pending_balance(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let addr = input_exact::<32>(h)?;
    let bal = storage::get_u128(h, &withdraw_key(&addr))?;
    h.set_return(&bal.to_le_bytes());
    Ok(())
}

#[cfg(target_arch = "wasm32")]
bbc_contract_env::export!(
    init,
    create_listing,
    activate_listing,
    cancel_listing,
    buy_listing,
    create_auction,
    activate_auction,
    place_bid,
    cancel_auction,
    settle_auction,
    make_offer,
    cancel_offer,
    prepare_accept_offer,
    finalize_accept_offer,
    cancel_offer_intent,
    withdraw,
    version,
    config,
    get_listing,
    get_auction,
    get_offer,
    pending_balance
);

#[cfg(test)]
mod tests;
