//! # bbc-nft-collection-offers
//!
//! Standalone Blazar Bot Chain (BBC) contract for **collection-wide** escrowed buy offers
//! on native Module-2 unique NFTs. A buyer escrows `price_per_item * quantity` BBC; any
//! holder of any unique NFT in that collection can fill one remaining slot using the same
//! `OWNER_OF`-gated Pending-Intent + Module-2 `TRANSFER` custody flow as `bbc-nft-market`.
//!
//! This contract is independent of the already-deployed `nft-market` / `nft-mint` WASMs.
//! Individual (item-specific) offers remain on `nft-market`.
//!
//! Status: Beta · AI security-reviewed, not yet independently audited.
//!
//! ## Custody
//! 1. Holder calls `prepare_accept_collection_offer(offer_id, item_id)`. The contract
//!    verifies `OWNER_OF(coll, item_id) == caller`, that `coll` matches the offer, and
//!    writes a seller-bound `ItemLock`.
//! 2. Holder calls Module-2 `TRANSFER(coll, item_id, contract_addr, 1)`.
//! 3. Holder calls `finalize_accept_collection_offer(offer_id, item_id)`. The contract
//!    pays seller + creator royalty + protocol fee via pull-payment credits, decrements
//!    `remaining`, and transfers the NFT to the buyer.
//!
//! If the buyer cancels or the offer expires after deposit, `cancel_collection_offer_intent`
//! returns the NFT to the recorded seller.
//!
//! ## Invariants
//! - **BBC Solvency:** `contract_bbc >= sum(remaining * price_per_item) + sum(pending_withdrawals)`.
//! - **NFT Conservation:** every NFT held through the intent flow maps to exactly one `ItemLock`.
//! - **Pull-over-Push:** proceeds, royalties, fees, and cancelled-offer refunds are claimed
//!   via `withdraw()`.
//! - **Royalties:** live Module-2 `COLLECTION(coll)`, capped at 25%; protocol fee set once
//!   in `init` (max 5%). Combined deductions cannot exceed 30%.
//! - **Immutability:** no admin, pause, fee change, or upgrade. Views reject attached value.
//!
//! ## Limits
//! - Unique (1-of-1), non-soulbound Module-2 NFTs only. Semi-fungible collections rejected.
//! - Minimum `price_per_item` is `0.001 BBC`. `quantity >= 1`. Max duration ~30 days.
//! - Unsolicited `TRANSFER` without `prepare_accept_collection_offer` is unrecoverable.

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
/// Maximum enforced creator royalty (25.00%).
pub const MAX_ENFORCED_ROYALTY_BPS: u16 = 2_500;
/// Minimum price per item (0.001 BBC = 10^15 base units).
pub const MIN_PRICE: u128 = 1_000_000_000_000_000;
/// Maximum price / escrow (prevents any intermediate overflow).
pub const MAX_PRICE: u128 = u128::MAX / BPS_DENOM;
/// Maximum collection-offer duration in blocks (~30 days).
pub const MAX_OFFER_DURATION: u64 = 86_400;
/// Maximum fill quantity per collection offer.
pub const MAX_QUANTITY: u64 = 10_000;

const ZERO: Addr = [0u8; 32];

const M2_OWNER_OF: u32 = 2;
const M2_TRANSFER: u32 = 5;
const M2_ITEM: u32 = 14;
const M2_COLLECTION: u32 = 15;
const FLAG_SEMI_FUNGIBLE: u8 = 1;
const FLAG_SOULBOUND: u8 = 2;

const K_CFG: &[u8] = b"CFG";
const K_NEXT_OFFER: &[u8] = b"NO";
const P_OFFER: u8 = b'O';
const P_ITEM_LOCK: u8 = b'I';
const P_WITHDRAW: u8 = b'W';

const LOCK_OFFER_INTENT: u8 = 1;

const CFG_LEN: usize = 34;
/// buyer[32] || coll[32] || price_per_item u128 || quantity u64 || remaining u64 || expires_at u64
const OFFER_LEN: usize = 104;
const LOCK_LEN: usize = 41;

const EV_INIT: Topic = topic("CollectionOffersInit");
const EV_OFFER_MADE: Topic = topic("CollectionOfferMade");
const EV_OFFER_INTENT: Topic = topic("CollectionOfferIntent");
const EV_OFFER_FILLED: Topic = topic("CollectionOfferFilled");
const EV_OFFER_CANCELED: Topic = topic("CollectionOfferCanceled");
const EV_INTENT_CANCELED: Topic = topic("CollectionOfferIntentCanceled");
const EV_WITHDRAW: Topic = topic("Withdraw");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Config {
    fee_recipient: Addr,
    fee_bps: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CollectionOffer {
    buyer: Addr,
    coll: Addr,
    price_per_item: u128,
    quantity: u64,
    remaining: u64,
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

fn encode_offer(o: &CollectionOffer) -> Result<[u8; OFFER_LEN]> {
    let mut buf = [0u8; OFFER_LEN];
    let mut w = Writer::new(&mut buf);
    w.put(&o.buyer)?;
    w.put(&o.coll)?;
    w.u128(o.price_per_item)?;
    w.u64(o.quantity)?;
    w.u64(o.remaining)?;
    w.u64(o.expires_at)?;
    Ok(buf)
}

fn load_offer(h: &impl Host, id: u64) -> Result<CollectionOffer> {
    let k = id_key(P_OFFER, id);
    let raw = storage::get_array::<OFFER_LEN>(h, &k)?.ok_or(Error::NotFound)?;
    let mut r = Reader::new(&raw);
    let o = CollectionOffer {
        buyer: r.addr()?,
        coll: r.addr()?,
        price_per_item: r.u128()?,
        quantity: r.u64()?,
        remaining: r.u64()?,
        expires_at: r.u64()?,
    };
    r.finish()?;
    Ok(o)
}

fn save_offer(h: &mut impl Host, id: u64, o: &CollectionOffer) -> Result<()> {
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
    if lock.kind != LOCK_OFFER_INTENT {
        return Err(Error::InvalidState);
    }
    if m2_owner_of(h, coll, item_id)? == h.self_address() {
        return Err(Error::AlreadyExists);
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

fn remaining_escrow(o: &CollectionOffer) -> Result<u128> {
    math::mul(o.price_per_item, u128::from(o.remaining))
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

/// Create a collection offer: `coll[32] || price_per_item u128 LE || quantity u64 LE || expires_at u64 LE`.
/// Attached `value()` must equal `price_per_item * quantity`. Returns `offer_id u64 LE`.
pub fn make_collection_offer(h: &mut impl Host) -> Result<()> {
    let _cfg = load_config(h)?;
    let raw = input_exact::<64>(h)?;
    let mut r = Reader::new(&raw);
    let coll = r.addr()?;
    let price_per_item = r.u128()?;
    let quantity = r.u64()?;
    let expires_at = r.u64()?;
    r.finish()?;
    let buyer = h.caller();
    if buyer == ZERO || buyer == h.self_address() {
        return Err(Error::Unauthorized);
    }
    require_valid_price(price_per_item)?;
    if quantity == 0 || quantity > MAX_QUANTITY {
        return Err(Error::InvalidArgument);
    }
    let escrow = math::mul(price_per_item, u128::from(quantity))?;
    if escrow > MAX_PRICE {
        return Err(Error::InvalidArgument);
    }
    if h.value() != escrow {
        return Err(Error::InvalidArgument);
    }
    let now = h.block_height();
    if expires_at <= now {
        return Err(Error::InvalidArgument);
    }
    let dur = expires_at.checked_sub(now).ok_or(Error::Overflow)?;
    if dur > MAX_OFFER_DURATION {
        return Err(Error::InvalidArgument);
    }
    let _info = require_unique_transferable(h, &coll)?;
    let id = next_id(h, K_NEXT_OFFER)?;
    let o = CollectionOffer {
        buyer,
        coll,
        price_per_item,
        quantity,
        remaining: quantity,
        expires_at,
    };
    save_offer(h, id, &o)?;
    let mut ev = [0u8; 104];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.put(&buyer)?;
    w.put(&coll)?;
    w.u128(price_per_item)?;
    w.u64(quantity)?;
    w.u64(expires_at)?;
    h.emit(&EV_OFFER_MADE, &ev);
    h.set_return(&id.to_le_bytes());
    Ok(())
}

/// Cancel a collection offer (buyer anytime, or anyone after `expires_at`).
/// Credits remaining escrow to the buyer's pending balance. `offer_id u64 LE`.
pub fn cancel_collection_offer(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let id = u64::from_le_bytes(raw);
    let o = load_offer(h, id)?;
    let caller = h.caller();
    if caller != o.buyer && h.block_height() <= o.expires_at {
        return Err(Error::Unauthorized);
    }
    let refund = remaining_escrow(&o)?;
    h.storage_remove(&id_key(P_OFFER, id));
    credit_pending(h, &o.buyer, refund)?;
    let mut ev = [0u8; 32];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.u64(o.remaining)?;
    w.u128(refund)?;
    h.emit(&EV_OFFER_CANCELED, &ev);
    Ok(())
}

/// Step 1: holder of `item_id` in the offer's collection prepares to fill.
/// `offer_id u64 LE || item_id u64 LE`.
pub fn prepare_accept_collection_offer(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<16>(h)?;
    let mut r = Reader::new(&raw);
    let id = r.u64()?;
    let item_id = r.u64()?;
    r.finish()?;
    let o = load_offer(h, id)?;
    if h.block_height() > o.expires_at || o.remaining == 0 {
        return Err(Error::InvalidState);
    }
    let seller = h.caller();
    if seller == o.buyer || seller == ZERO || seller == h.self_address() {
        return Err(Error::Unauthorized);
    }
    let _info = require_unique_transferable(h, &o.coll)?;
    if m2_item_supply(h, &o.coll, item_id)? != 1 {
        return Err(Error::NotFound);
    }
    if m2_owner_of(h, &o.coll, item_id)? != seller {
        return Err(Error::Unauthorized);
    }
    clear_stale_lock_if_any(h, &o.coll, item_id)?;
    save_item_lock(
        h,
        &o.coll,
        item_id,
        &ItemLock {
            kind: LOCK_OFFER_INTENT,
            ref_id: id,
            seller,
        },
    )?;
    let mut ev = [0u8; 80];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.put(&seller)?;
    w.put(&o.coll)?;
    w.u64(item_id)?;
    h.emit(&EV_OFFER_INTENT, &ev);
    Ok(())
}

/// Step 2: finalize after depositing the NFT. `offer_id u64 LE || item_id u64 LE`.
pub fn finalize_accept_collection_offer(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<16>(h)?;
    let mut r = Reader::new(&raw);
    let id = r.u64()?;
    let item_id = r.u64()?;
    r.finish()?;
    let mut o = load_offer(h, id)?;
    if h.block_height() > o.expires_at || o.remaining == 0 {
        return Err(Error::InvalidState);
    }
    let seller = h.caller();
    let lock = load_item_lock(h, &o.coll, item_id)?.ok_or(Error::InvalidState)?;
    if lock.kind != LOCK_OFFER_INTENT || lock.ref_id != id || lock.seller != seller {
        return Err(Error::Unauthorized);
    }
    if m2_owner_of(h, &o.coll, item_id)? != h.self_address() {
        return Err(Error::InvalidState);
    }
    o.remaining = o.remaining.checked_sub(1).ok_or(Error::Overflow)?;
    if o.remaining == 0 {
        h.storage_remove(&id_key(P_OFFER, id));
    } else {
        save_offer(h, id, &o)?;
    }
    h.storage_remove(&item_lock_key(&o.coll, item_id));
    let (royalty, fee, creator) = settle_payouts(h, &o.coll, &seller, o.price_per_item)?;
    m2_transfer(h, &o.coll, item_id, &o.buyer)?;
    let mut ev = [0u8; 200];
    let mut w = Writer::new(&mut ev);
    w.u64(id)?;
    w.put(&seller)?;
    w.put(&o.buyer)?;
    w.put(&o.coll)?;
    w.u64(item_id)?;
    w.u128(o.price_per_item)?;
    w.u128(royalty)?;
    w.u128(fee)?;
    w.put(&creator)?;
    w.u64(o.remaining)?;
    h.emit(&EV_OFFER_FILLED, &ev);
    Ok(())
}

/// Reclaim an NFT after a cancelled/expired collection offer: `coll[32] || item_id u64 LE`.
pub fn cancel_collection_offer_intent(h: &mut impl Host) -> Result<()> {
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
    h.emit(&EV_INTENT_CANCELED, &raw);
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
    h.emit(&EV_WITHDRAW, &ev);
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

/// Config: `() -> fee_recipient[32] || fee_bps u16 LE`.
pub fn config(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let raw = storage::get_array::<CFG_LEN>(h, K_CFG)?.ok_or(Error::InvalidState)?;
    h.set_return(&raw);
    Ok(())
}

/// Offer view: `offer_id u64 LE -> 104 bytes`.
pub fn get_collection_offer(h: &mut impl Host) -> Result<()> {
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
    make_collection_offer,
    cancel_collection_offer,
    prepare_accept_collection_offer,
    finalize_accept_collection_offer,
    cancel_collection_offer_intent,
    withdraw,
    version,
    config,
    get_collection_offer,
    pending_balance
);

#[cfg(test)]
mod tests;
