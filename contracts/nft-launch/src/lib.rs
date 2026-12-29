//! # bbc-nft-launch
//!
//! Reusable public / creator-only mint of native Layer-1 Module-2 unique NFTs.
//! One deployment creates one collection. The contract is the Module-2 creator,
//! mints sequential token ids, and never custodies user NFTs.
//!
//! Status: Beta · AI security-reviewed, not yet independently audited.
//!
//! ## Native Module-2 flow
//! 1. `init` calls `CREATE_COLLECTION` so this contract is the authorized creator.
//! 2. `mint` (public) or `creator_mint` / `airdrop` (creator-only) assigns the next
//!    sequential `token_id` and `MINT_TO`s it, then `SET_METADATA(..., freeze=1)`.
//! 3. Metadata hash is the host hash of `base_uri || decimal(token_id) || ".json"`.
//!
//! ## Limits
//! - `mint_price`, `max_supply`, `base_uri`, `collection_id`, `treasury`, `start_height`,
//!   and `mint_mode` are immutable after `init`. Pause only toggles `sale_active`.
//! - `block_timestamp` is never used. Optional start is a block height.
//! - Views reject non-zero `value`. Public mint requires exact `value == mint_price`.
//! - Unsolicited BBC transfers are never booked; only exact mint payments credit treasury.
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
/// Hard cap on collection supply for a single launch.
pub const MAX_SUPPLY_CAP: u64 = 10_000;
/// Marketplace-enforced royalty cap (25%).
pub const MAX_ROYALTY_BPS: u16 = 2_500;
/// Module-2 collection name cap.
pub const MAX_NAME: usize = 32;
/// Base metadata URI cap.
pub const MAX_URI: usize = 192;
/// Token metadata URI cap (`base_uri` + decimal id + `.json`).
pub const MAX_TOKEN_URI: usize = 224;
/// Max tokens a creator can mint in one `creator_mint` / `airdrop` call.
pub const MAX_BATCH: u64 = 25;
/// Public mint: anyone may pay `mint_price`.
pub const MODE_PUBLIC: u8 = 0;
/// Creator-only: only treasury may mint, with zero payment.
pub const MODE_CREATOR: u8 = 1;

const ZERO: Addr = [0u8; 32];

const M2_CREATE_COLLECTION: u32 = 3;
const M2_MINT_TO: u32 = 4;
const M2_SET_METADATA: u32 = 7;
const M2_COLLECTION: u32 = 15;

const K_CFG: &[u8] = b"CFG";
const K_URI: &[u8] = b"URI";
const K_NAME: &[u8] = b"NAM";
const K_NEXT: &[u8] = b"NXT";
const K_MINTED: &[u8] = b"MNT";
const K_SALE: &[u8] = b"SAL";
const P_WITHDRAW: u8 = b'W';

const CFG_LEN: usize = 32 + 32 + 16 + 8 + 2 + 8 + 1;

const EV_CONFIGURED: Topic = topic("LaunchConfigured");
const EV_COLLECTION: Topic = topic("LaunchCollectionCreated");
const EV_MINTED: Topic = topic("LaunchMinted");
const EV_WITHDRAWN: Topic = topic("LaunchWithdrawn");
const EV_PAUSED: Topic = topic("LaunchSalePaused");
const EV_UNPAUSED: Topic = topic("LaunchSaleUnpaused");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Config {
    treasury: Addr,
    collection_id: Addr,
    mint_price: u128,
    max_supply: u64,
    royalty_bps: u16,
    start_height: u64,
    mint_mode: u8,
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

fn read_u16(r: &mut Reader<'_>) -> Result<u16> {
    let b = r.take(2)?;
    let mut arr = [0u8; 2];
    arr.copy_from_slice(b);
    Ok(u16::from_le_bytes(arr))
}

fn write_u16(w: &mut Writer<'_>, v: u16) -> Result<()> {
    w.put(&v.to_le_bytes())
}

fn withdraw_key(addr: &Addr) -> [u8; 33] {
    let mut k = [0u8; 33];
    let mut w = Writer::new(&mut k);
    let _ = w.u8(P_WITHDRAW);
    let _ = w.put(addr);
    k
}

fn encode_config(cfg: &Config) -> Result<[u8; CFG_LEN]> {
    let mut buf = [0u8; CFG_LEN];
    let mut w = Writer::new(&mut buf);
    w.put(&cfg.treasury)?;
    w.put(&cfg.collection_id)?;
    w.u128(cfg.mint_price)?;
    w.u64(cfg.max_supply)?;
    write_u16(&mut w, cfg.royalty_bps)?;
    w.u64(cfg.start_height)?;
    w.u8(cfg.mint_mode)?;
    Ok(buf)
}

fn load_config(h: &impl Host) -> Result<Config> {
    let raw = storage::get_array::<CFG_LEN>(h, K_CFG)?.ok_or(Error::InvalidState)?;
    let mut r = Reader::new(&raw);
    let cfg = Config {
        treasury: r.addr()?,
        collection_id: r.addr()?,
        mint_price: r.u128()?,
        max_supply: r.u64()?,
        royalty_bps: read_u16(&mut r)?,
        start_height: r.u64()?,
        mint_mode: r.u8()?,
    };
    r.finish()?;
    Ok(cfg)
}

fn save_config(h: &mut impl Host, cfg: &Config) -> Result<()> {
    let buf = encode_config(cfg)?;
    h.storage_write(K_CFG, &buf);
    Ok(())
}

fn load_bytes<'a>(h: &impl Host, key: &[u8], out: &'a mut [u8]) -> Result<&'a [u8]> {
    match h.storage_read(key, out)? {
        Some(n) => out.get(..n).ok_or(Error::Decode),
        None => Err(Error::InvalidState),
    }
}

fn sale_active(h: &impl Host) -> Result<bool> {
    Ok(storage::get_u64(h, K_SALE)? != 0)
}

fn require_treasury(h: &impl Host, cfg: &Config) -> Result<()> {
    if h.caller() != cfg.treasury {
        return Err(Error::Unauthorized);
    }
    Ok(())
}

fn credit_pending(h: &mut impl Host, to: &Addr, amount: u128) -> Result<()> {
    if amount == 0 || *to == ZERO {
        return Ok(());
    }
    let k = withdraw_key(to);
    let cur = storage::get_u128(h, &k)?;
    storage::set_u128(h, &k, math::add(cur, amount)?);
    Ok(())
}

fn is_printable_ascii(bytes: &[u8]) -> bool {
    bytes.iter().all(|b| (0x20..=0x7E).contains(b))
}

fn uri_scheme_ok(uri: &[u8]) -> bool {
    uri.starts_with(b"ipfs://") || uri.starts_with(b"ar://") || uri.starts_with(b"https://")
}

fn write_u64_decimal(id: u64, out: &mut [u8]) -> Result<usize> {
    if id == 0 {
        let slot = out.get_mut(0).ok_or(Error::BufferTooSmall)?;
        *slot = b'0';
        return Ok(1);
    }
    let mut tmp = [0u8; 20];
    let mut n = id;
    let mut i = 20usize;
    while n > 0 {
        i = i.checked_sub(1).ok_or(Error::Overflow)?;
        let digit =
            u8::try_from(n.checked_rem(10).ok_or(Error::Overflow)?).map_err(|_| Error::Overflow)?;
        let slot = tmp.get_mut(i).ok_or(Error::Overflow)?;
        *slot = b'0'.checked_add(digit).ok_or(Error::Overflow)?;
        n = n.checked_div(10).ok_or(Error::Overflow)?;
    }
    let digits = tmp.get(i..).ok_or(Error::Overflow)?;
    out.get_mut(..digits.len())
        .ok_or(Error::BufferTooSmall)?
        .copy_from_slice(digits);
    Ok(digits.len())
}

fn build_token_uri(base: &[u8], token_id: u64, out: &mut [u8]) -> Result<usize> {
    let mut pos = 0usize;
    let end = pos.checked_add(base.len()).ok_or(Error::Overflow)?;
    out.get_mut(pos..end)
        .ok_or(Error::BufferTooSmall)?
        .copy_from_slice(base);
    pos = end;
    let mut dec = [0u8; 20];
    let dn = write_u64_decimal(token_id, &mut dec)?;
    let digits = dec.get(..dn).ok_or(Error::Overflow)?;
    let end = pos.checked_add(dn).ok_or(Error::Overflow)?;
    out.get_mut(pos..end)
        .ok_or(Error::BufferTooSmall)?
        .copy_from_slice(digits);
    pos = end;
    let suffix = b".json";
    let end = pos.checked_add(suffix.len()).ok_or(Error::Overflow)?;
    out.get_mut(pos..end)
        .ok_or(Error::BufferTooSmall)?
        .copy_from_slice(suffix);
    Ok(end)
}

fn m2_create_collection(
    h: &mut impl Host,
    salt: &[u8; 32],
    royalty_bps: u16,
    metadata: &[u8; 32],
    name: &[u8],
) -> Result<Addr> {
    let nlen = u8::try_from(name.len()).map_err(|_| Error::InvalidArgument)?;
    let mut args = [0u8; 69 + MAX_NAME];
    let mut w = Writer::new(&mut args);
    w.put(salt)?;
    w.u8(0)?;
    write_u16(&mut w, royalty_bps)?;
    w.put(metadata)?;
    w.u8(nlen)?;
    w.put(name)?;
    let used = w.written().len();
    h.native(
        native::NFTS,
        M2_CREATE_COLLECTION,
        args.get(..used).ok_or(Error::BufferTooSmall)?,
    )?;
    let mut ret = [0u8; 32];
    let n = h.return_data(&mut ret)?;
    if n != 32 {
        return Err(Error::Decode);
    }
    Ok(ret)
}

fn m2_mint_to(
    h: &mut impl Host,
    coll: &Addr,
    to: &Addr,
    token_id: u64,
    metadata: &[u8; 32],
) -> Result<()> {
    let mut args = [0u8; 120];
    let mut w = Writer::new(&mut args);
    w.put(coll)?;
    w.put(to)?;
    w.u64(token_id)?;
    w.u128(1)?;
    w.put(metadata)?;
    h.native(native::NFTS, M2_MINT_TO, &args)
}

fn m2_set_metadata(
    h: &mut impl Host,
    coll: &Addr,
    token_id: u64,
    metadata: &[u8; 32],
    freeze: bool,
) -> Result<()> {
    let mut args = [0u8; 73];
    let mut w = Writer::new(&mut args);
    w.put(coll)?;
    w.u64(token_id)?;
    w.put(metadata)?;
    w.u8(u8::from(freeze))?;
    h.native(native::NFTS, M2_SET_METADATA, &args)
}

fn m2_collection_exists(h: &mut impl Host, coll: &Addr) -> Result<()> {
    h.native(native::NFTS, M2_COLLECTION, coll)?;
    let mut buf = [0u8; 104];
    let n = h.return_data(&mut buf)?;
    if n < 68 {
        return Err(Error::Decode);
    }
    Ok(())
}

struct InitArgs {
    cfg: Config,
    name: [u8; MAX_NAME],
    name_len: usize,
    uri: [u8; MAX_URI],
    uri_len: usize,
    salt: [u8; 32],
}

fn parse_init(h: &impl Host) -> Result<InitArgs> {
    let n = h.input_len();
    if n > 512 {
        return Err(Error::Decode);
    }
    let mut raw = [0u8; 512];
    let got = h.input(raw.get_mut(..n).ok_or(Error::BufferTooSmall)?)?;
    if got != n {
        return Err(Error::Decode);
    }
    let slice = raw.get(..n).ok_or(Error::Decode)?;
    let mut r = Reader::new(slice);
    let treasury = r.addr()?;
    let mint_price = r.u128()?;
    let max_supply = r.u64()?;
    let royalty_bps = read_u16(&mut r)?;
    let start_height = r.u64()?;
    let mint_mode = r.u8()?;
    let salt = r.addr()?;
    let name_len = usize::from(r.u8()?);
    if name_len == 0 || name_len > MAX_NAME {
        return Err(Error::InvalidArgument);
    }
    let name_src = r.take(name_len)?;
    if !is_printable_ascii(name_src) {
        return Err(Error::InvalidArgument);
    }
    let uri_len = usize::from(read_u16(&mut r)?);
    if uri_len == 0 || uri_len > MAX_URI {
        return Err(Error::InvalidArgument);
    }
    let uri_src = r.take(uri_len)?;
    if !is_printable_ascii(uri_src) || !uri_scheme_ok(uri_src) {
        return Err(Error::InvalidArgument);
    }
    r.finish()?;
    if treasury == ZERO || treasury == h.self_address() {
        return Err(Error::InvalidArgument);
    }
    if max_supply == 0 || max_supply > MAX_SUPPLY_CAP {
        return Err(Error::InvalidArgument);
    }
    if royalty_bps > MAX_ROYALTY_BPS {
        return Err(Error::InvalidArgument);
    }
    if mint_mode != MODE_PUBLIC && mint_mode != MODE_CREATOR {
        return Err(Error::InvalidArgument);
    }
    if mint_mode == MODE_CREATOR && mint_price != 0 {
        return Err(Error::InvalidArgument);
    }
    let mut name = [0u8; MAX_NAME];
    name.get_mut(..name_len)
        .ok_or(Error::BufferTooSmall)?
        .copy_from_slice(name_src);
    let mut uri = [0u8; MAX_URI];
    uri.get_mut(..uri_len)
        .ok_or(Error::BufferTooSmall)?
        .copy_from_slice(uri_src);
    let cfg = Config {
        treasury,
        collection_id: ZERO,
        mint_price,
        max_supply,
        royalty_bps,
        start_height,
        mint_mode,
    };
    Ok(InitArgs {
        cfg,
        name,
        name_len,
        uri,
        uri_len,
        salt,
    })
}

fn mint_one(h: &mut impl Host, cfg: &Config, to: &Addr) -> Result<u64> {
    if *to == ZERO || *to == h.self_address() {
        return Err(Error::Unauthorized);
    }
    m2_collection_exists(h, &cfg.collection_id)?;
    let next = storage::get_u64(h, K_NEXT)?;
    if next == 0 || next > cfg.max_supply {
        return Err(Error::InvalidState);
    }
    let token_id = next;
    let following = next.checked_add(1).ok_or(Error::Overflow)?;
    storage::set_u64(h, K_NEXT, following);
    let minted = storage::get_u64(h, K_MINTED)?;
    storage::set_u64(h, K_MINTED, minted.checked_add(1).ok_or(Error::Overflow)?);

    let mut uri_buf = [0u8; MAX_URI];
    let mut uri_tmp = [0u8; MAX_URI];
    let uri_len = {
        let uri = load_bytes(h, K_URI, &mut uri_tmp)?;
        let n = uri.len();
        uri_buf
            .get_mut(..n)
            .ok_or(Error::BufferTooSmall)?
            .copy_from_slice(uri);
        n
    };
    let base = uri_buf.get(..uri_len).ok_or(Error::Decode)?;
    let mut token_uri = [0u8; MAX_TOKEN_URI];
    let uri_n = build_token_uri(base, token_id, &mut token_uri)?;
    let uri_slice = token_uri.get(..uri_n).ok_or(Error::Decode)?;
    let metadata = h.hash(uri_slice);
    m2_mint_to(h, &cfg.collection_id, to, token_id, &metadata)?;
    m2_set_metadata(h, &cfg.collection_id, token_id, &metadata, true)?;

    let remaining = cfg
        .max_supply
        .checked_sub(token_id)
        .ok_or(Error::Overflow)?;
    let mut ev = [0u8; 32 + 8 + 32 + 16 + 8 + 2 + MAX_TOKEN_URI];
    let mut w = Writer::new(&mut ev);
    w.put(&cfg.collection_id)?;
    w.u64(token_id)?;
    w.put(to)?;
    w.u128(cfg.mint_price)?;
    w.u64(remaining)?;
    write_u16(&mut w, u16::try_from(uri_n).map_err(|_| Error::Overflow)?)?;
    w.put(uri_slice)?;
    h.emit(&EV_MINTED, w.written());
    Ok(token_id)
}

/// One-time immutable initialization. Creates the native Module-2 collection.
pub fn init(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    if storage::get_array::<CFG_LEN>(h, K_CFG)?.is_some() {
        return Err(Error::AlreadyExists);
    }
    let InitArgs {
        mut cfg,
        name,
        name_len,
        uri,
        uri_len,
        salt,
    } = parse_init(h)?;
    let name_bytes = name.get(..name_len).ok_or(Error::Decode)?;
    let uri_bytes = uri.get(..uri_len).ok_or(Error::Decode)?;
    let coll_meta = h.hash(uri_bytes);
    let coll = m2_create_collection(h, &salt, cfg.royalty_bps, &coll_meta, name_bytes)?;
    if coll == ZERO {
        return Err(Error::InvalidState);
    }
    cfg.collection_id = coll;
    save_config(h, &cfg)?;
    h.storage_write(K_NAME, name_bytes);
    h.storage_write(K_URI, uri_bytes);
    storage::set_u64(h, K_NEXT, 1);
    storage::set_u64(h, K_MINTED, 0);
    storage::set_u64(h, K_SALE, 1);

    let packed = encode_config(&cfg)?;
    h.emit(&EV_CONFIGURED, &packed);

    let mut cev = [0u8; 32 + 1 + MAX_NAME + 2 + MAX_URI];
    let mut w = Writer::new(&mut cev);
    w.put(&coll)?;
    w.u8(u8::try_from(name_len).map_err(|_| Error::Overflow)?)?;
    w.put(name_bytes)?;
    write_u16(&mut w, u16::try_from(uri_len).map_err(|_| Error::Overflow)?)?;
    w.put(uri_bytes)?;
    h.emit(&EV_COLLECTION, w.written());
    h.set_return(&coll);
    Ok(())
}

/// Public mint: pay exactly `mint_price` and receive the next sequential NFT.
pub fn mint(h: &mut impl Host) -> Result<()> {
    let _ = input_exact::<0>(h)?;
    let cfg = load_config(h)?;
    if cfg.mint_mode != MODE_PUBLIC {
        return Err(Error::InvalidState);
    }
    if !sale_active(h)? {
        return Err(Error::InvalidState);
    }
    if h.block_height() < cfg.start_height {
        return Err(Error::InvalidState);
    }
    if h.value() != cfg.mint_price {
        return Err(Error::InvalidArgument);
    }
    let minter = h.caller();
    credit_pending(h, &cfg.treasury, cfg.mint_price)?;
    let token_id = mint_one(h, &cfg, &minter)?;
    h.set_return(&token_id.to_le_bytes());
    Ok(())
}

/// Creator-only: treasury mints `count` sequential NFTs to itself. Args: `count u64 LE`.
pub fn creator_mint(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let count = u64::from_le_bytes(raw);
    let cfg = load_config(h)?;
    require_treasury(h, &cfg)?;
    if cfg.mint_mode != MODE_CREATOR {
        return Err(Error::InvalidState);
    }
    if !sale_active(h)? {
        return Err(Error::InvalidState);
    }
    if count == 0 || count > MAX_BATCH {
        return Err(Error::InvalidArgument);
    }
    let to = cfg.treasury;
    let mut last = 0u64;
    let mut i = 0u64;
    while i < count {
        last = mint_one(h, &cfg, &to)?;
        i = i.checked_add(1).ok_or(Error::Overflow)?;
    }
    h.set_return(&last.to_le_bytes());
    Ok(())
}

/// Creator airdrop: treasury mints `count` sequential NFTs to `to`.
/// Args: `to[32] || count u64 LE`.
pub fn airdrop(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<40>(h)?;
    let mut r = Reader::new(&raw);
    let to = r.addr()?;
    let count = r.u64()?;
    r.finish()?;
    let cfg = load_config(h)?;
    require_treasury(h, &cfg)?;
    if !sale_active(h)? {
        return Err(Error::InvalidState);
    }
    if count == 0 || count > MAX_BATCH {
        return Err(Error::InvalidArgument);
    }
    let mut last = 0u64;
    let mut i = 0u64;
    while i < count {
        last = mint_one(h, &cfg, &to)?;
        i = i.checked_add(1).ok_or(Error::Overflow)?;
    }
    h.set_return(&last.to_le_bytes());
    Ok(())
}

/// Pause minting (treasury only).
pub fn pause(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let cfg = load_config(h)?;
    require_treasury(h, &cfg)?;
    if !sale_active(h)? {
        return Err(Error::InvalidState);
    }
    storage::set_u64(h, K_SALE, 0);
    h.emit(&EV_PAUSED, &[0]);
    Ok(())
}

/// Resume minting (treasury only).
pub fn unpause(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let cfg = load_config(h)?;
    require_treasury(h, &cfg)?;
    if sale_active(h)? {
        return Err(Error::InvalidState);
    }
    storage::set_u64(h, K_SALE, 1);
    h.emit(&EV_UNPAUSED, &[1]);
    Ok(())
}

/// Pull-over-push BBC withdrawal of the caller's pending balance (treasury proceeds).
pub fn withdraw(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let cfg = load_config(h)?;
    let caller = h.caller();
    if caller != cfg.treasury || caller == ZERO || caller == h.self_address() {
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

/// Packed config.
pub fn config(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let raw = storage::get_array::<CFG_LEN>(h, K_CFG)?.ok_or(Error::InvalidState)?;
    h.set_return(&raw);
    Ok(())
}

/// Mint status: `minted u64 || remaining u64 || max_supply u64 || sale_active u8 || price u128 || coll[32] || mode u8 || start u64`.
pub fn mint_status(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let cfg = load_config(h)?;
    let minted = storage::get_u64(h, K_MINTED)?;
    let remaining = cfg.max_supply.saturating_sub(minted);
    let active = u8::from(sale_active(h)?);
    let mut out = [0u8; 82];
    let mut w = Writer::new(&mut out);
    w.u64(minted)?;
    w.u64(remaining)?;
    w.u64(cfg.max_supply)?;
    w.u8(active)?;
    w.u128(cfg.mint_price)?;
    w.put(&cfg.collection_id)?;
    w.u8(cfg.mint_mode)?;
    w.u64(cfg.start_height)?;
    h.set_return(&out);
    Ok(())
}

/// Base metadata URI bytes.
pub fn base_uri(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let _cfg = load_config(h)?;
    let mut buf = [0u8; MAX_URI];
    let uri = load_bytes(h, K_URI, &mut buf)?;
    h.set_return(uri);
    Ok(())
}

/// Token metadata URI: `token_id u64 LE -> uri bytes`.
pub fn token_uri(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let raw = input_exact::<8>(h)?;
    let token_id = u64::from_le_bytes(raw);
    let cfg = load_config(h)?;
    if token_id == 0 || token_id > cfg.max_supply {
        return Err(Error::InvalidArgument);
    }
    let mut uri_tmp = [0u8; MAX_URI];
    let mut uri_buf = [0u8; MAX_URI];
    let uri_len = {
        let uri = load_bytes(h, K_URI, &mut uri_tmp)?;
        let n = uri.len();
        uri_buf
            .get_mut(..n)
            .ok_or(Error::BufferTooSmall)?
            .copy_from_slice(uri);
        n
    };
    let base = uri_buf.get(..uri_len).ok_or(Error::Decode)?;
    let mut token_uri_buf = [0u8; MAX_TOKEN_URI];
    let n = build_token_uri(base, token_id, &mut token_uri_buf)?;
    h.set_return(token_uri_buf.get(..n).ok_or(Error::Decode)?);
    Ok(())
}

/// Collection name bytes.
pub fn collection_name(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let _cfg = load_config(h)?;
    let mut buf = [0u8; MAX_NAME];
    let name = load_bytes(h, K_NAME, &mut buf)?;
    h.set_return(name);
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
    mint,
    creator_mint,
    airdrop,
    pause,
    unpause,
    withdraw,
    version,
    config,
    mint_status,
    base_uri,
    token_uri,
    collection_name,
    pending_balance
);

#[cfg(test)]
mod tests;
