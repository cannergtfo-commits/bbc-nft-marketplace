//! # bbc-nft-mint
//!
//! 1-BBC randomized mint of native Layer-1 Module-2 unique NFTs for the Imperial Tesserae
//! collection (333 tokens). The contract is the Module-2 collection creator, mints one NFT
//! per paid call directly to the minter, and never custodies user NFTs.
//!
//! Status: Beta · AI security-reviewed, not yet independently audited.
//!
//! ## Native Module-2 flow
//! 1. `init` calls `CREATE_COLLECTION` so this contract is the authorized creator.
//! 2. `mint` draws a unique `token_id` in `1..=max_supply` via sparse Fisher-Yates, then
//!    `MINT_TO(coll, minter, token_id, 1, metadata_hash)` and `SET_METADATA(..., freeze=1)`.
//! 3. Metadata hash is the host hash of `base_uri || decimal(token_id) || ".json"`.
//!
//! ## Limits
//! - Mint order mixes the deploy `shuffle_seed`, remaining supply, caller, block height,
//!   and a running entropy hash. **PoW miners can influence `block_height` and transaction
//!   inclusion order**, so they can bias which remaining token a given mint receives.
//!   This is not a commit-reveal beacon; treat rarity sniping as possible.
//! - `block_timestamp` is never used.
//! - Views reject non-zero `value`. Mint requires exact `value == mint_price`.
//! - `mint_price`, `max_supply`, `base_uri`, `collection_id`, and `treasury` are immutable
//!   after `init`. Pause only toggles `sale_active`. There is no admin free-mint.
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
/// One BBC in base units (18 decimals).
pub const ONE_BBC: u128 = 1_000_000_000_000_000_000;
/// Imperial Tesserae hard cap.
pub const MAX_SUPPLY_CAP: u64 = 333;
/// Module-2 collection name cap.
pub const MAX_NAME: usize = 32;
/// Base metadata URI cap.
pub const MAX_URI: usize = 128;
/// Token metadata URI cap (`base_uri` + decimal id + `.json`).
pub const MAX_TOKEN_URI: usize = 160;

const ZERO: Addr = [0u8; 32];

const M2_CREATE_COLLECTION: u32 = 3;
const M2_MINT_TO: u32 = 4;
const M2_SET_METADATA: u32 = 7;
const M2_COLLECTION: u32 = 15;

const K_CFG: &[u8] = b"CFG";
const K_URI: &[u8] = b"URI";
const K_NAME: &[u8] = b"NAM";
const K_REM: &[u8] = b"REM";
const K_MINTED: &[u8] = b"MNT";
const K_ENT: &[u8] = b"ENT";
const K_SALE: &[u8] = b"SAL";
const P_SWAP: u8 = b'S';
const P_WITHDRAW: u8 = b'W';

const CFG_LEN: usize = 186;

const EV_CONFIGURED: Topic = topic("MintConfigured");
const EV_COLLECTION: Topic = topic("CollectionCreated");
const EV_MINTED: Topic = topic("Minted");
const EV_WITHDRAWN: Topic = topic("Withdrawn");
const EV_PAUSED: Topic = topic("SalePaused");
const EV_UNPAUSED: Topic = topic("SaleUnpaused");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Config {
    treasury: Addr,
    collection_id: Addr,
    mint_price: u128,
    max_supply: u64,
    royalty_bps: u16,
    shuffle_seed: [u8; 32],
    provenance: [u8; 32],
    salt: [u8; 32],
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

fn swap_key(idx: u64) -> [u8; 9] {
    let mut k = [0u8; 9];
    let mut w = Writer::new(&mut k);
    let _ = w.u8(P_SWAP);
    let _ = w.put(&idx.to_be_bytes());
    k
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
    w.put(&cfg.shuffle_seed)?;
    w.put(&cfg.provenance)?;
    w.put(&cfg.salt)?;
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
        shuffle_seed: r.addr()?,
        provenance: r.addr()?,
        salt: r.addr()?,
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

fn swap_get(h: &impl Host, idx: u64) -> Result<u64> {
    let stored = storage::get_u64(h, &swap_key(idx))?;
    if stored == 0 {
        idx.checked_add(1).ok_or(Error::Overflow)
    } else {
        Ok(stored)
    }
}

fn swap_set(h: &mut impl Host, idx: u64, token_id: u64) {
    storage::set_u64(h, &swap_key(idx), token_id);
}

fn hash_u64_mod(h: &impl Host, data: &[u8], remaining: u64) -> Result<(u64, [u8; 32])> {
    if remaining == 0 {
        return Err(Error::InvalidState);
    }
    let digest = h.hash(data);
    let mut first = [0u8; 8];
    first.copy_from_slice(digest.get(..8).ok_or(Error::Decode)?);
    let raw = u64::from_le_bytes(first);
    let k = raw.checked_rem(remaining).ok_or(Error::Overflow)?;
    Ok((k, digest))
}

fn draw_token_id(h: &mut impl Host, cfg: &Config, remaining: u64) -> Result<u64> {
    let caller = h.caller();
    let height = h.block_height();
    let entropy = storage::get_array::<32>(h, K_ENT)?.unwrap_or(cfg.shuffle_seed);
    let mut mix = [0u8; 32 + 32 + 8 + 32 + 8 + 32];
    let mut w = Writer::new(&mut mix);
    w.put(&cfg.shuffle_seed)?;
    w.put(&entropy)?;
    w.u64(remaining)?;
    w.put(&caller)?;
    w.u64(height)?;
    w.put(&h.self_address())?;
    let (k, digest) = hash_u64_mod(h, w.written(), remaining)?;
    let token_id = swap_get(h, k)?;
    let last_idx = remaining.checked_sub(1).ok_or(Error::Overflow)?;
    let last_id = swap_get(h, last_idx)?;
    swap_set(h, k, last_id);
    let mut next_ent = [0u8; 40];
    let mut ew = Writer::new(&mut next_ent);
    ew.put(&digest)?;
    ew.u64(token_id)?;
    h.storage_write(K_ENT, &h.hash(ew.written()));
    if token_id == 0 || token_id > cfg.max_supply {
        return Err(Error::InvalidState);
    }
    Ok(token_id)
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
    let shuffle_seed = r.addr()?;
    let provenance = r.addr()?;
    let mint_price = r.u128()?;
    let max_supply = r.u64()?;
    let royalty_bps = read_u16(&mut r)?;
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
    if !is_printable_ascii(uri_src) {
        return Err(Error::InvalidArgument);
    }
    r.finish()?;
    if treasury == ZERO || treasury == h.self_address() {
        return Err(Error::InvalidArgument);
    }
    if mint_price != ONE_BBC {
        return Err(Error::InvalidArgument);
    }
    if max_supply == 0 || max_supply > MAX_SUPPLY_CAP {
        return Err(Error::InvalidArgument);
    }
    if royalty_bps > 10_000 {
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
        shuffle_seed,
        provenance,
        salt,
    };
    Ok(InitArgs {
        cfg,
        name,
        name_len,
        uri,
        uri_len,
    })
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
    } = parse_init(h)?;
    let name_bytes = name.get(..name_len).ok_or(Error::Decode)?;
    let uri_bytes = uri.get(..uri_len).ok_or(Error::Decode)?;
    let coll_meta = h.hash(uri_bytes);
    let coll = m2_create_collection(h, &cfg.salt, cfg.royalty_bps, &coll_meta, name_bytes)?;
    if coll == ZERO {
        return Err(Error::InvalidState);
    }
    cfg.collection_id = coll;
    save_config(h, &cfg)?;
    h.storage_write(K_NAME, name_bytes);
    h.storage_write(K_URI, uri_bytes);
    storage::set_u64(h, K_REM, cfg.max_supply);
    storage::set_u64(h, K_SALE, 1);
    h.storage_write(K_ENT, &cfg.shuffle_seed);

    let mut ev = [0u8; 186];
    let packed = encode_config(&cfg)?;
    ev.copy_from_slice(&packed);
    h.emit(&EV_CONFIGURED, &ev);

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

/// Pay exactly `mint_price` and receive one randomized native Module-2 NFT.
pub fn mint(h: &mut impl Host) -> Result<()> {
    let _ = input_exact::<0>(h)?;
    let cfg = load_config(h)?;
    if !sale_active(h)? {
        return Err(Error::InvalidState);
    }
    let remaining = storage::get_u64(h, K_REM)?;
    if remaining == 0 {
        return Err(Error::InvalidState);
    }
    if h.value() != cfg.mint_price {
        return Err(Error::InvalidArgument);
    }
    let minter = h.caller();
    if minter == ZERO || minter == h.self_address() {
        return Err(Error::Unauthorized);
    }
    m2_collection_exists(h, &cfg.collection_id)?;

    let token_id = draw_token_id(h, &cfg, remaining)?;
    let next_remaining = remaining.checked_sub(1).ok_or(Error::Overflow)?;
    storage::set_u64(h, K_REM, next_remaining);
    let minted = storage::get_u64(h, K_MINTED)?;
    storage::set_u64(h, K_MINTED, minted.checked_add(1).ok_or(Error::Overflow)?);
    credit_pending(h, &cfg.treasury, cfg.mint_price)?;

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
    m2_mint_to(h, &cfg.collection_id, &minter, token_id, &metadata)?;
    m2_set_metadata(h, &cfg.collection_id, token_id, &metadata, true)?;

    let mut ev = [0u8; 32 + 8 + 32 + 16 + 8 + 2 + MAX_TOKEN_URI];
    let mut w = Writer::new(&mut ev);
    w.put(&cfg.collection_id)?;
    w.u64(token_id)?;
    w.put(&minter)?;
    w.u128(cfg.mint_price)?;
    w.u64(next_remaining)?;
    write_u16(&mut w, u16::try_from(uri_n).map_err(|_| Error::Overflow)?)?;
    w.put(uri_slice)?;
    h.emit(&EV_MINTED, w.written());
    h.set_return(&token_id.to_le_bytes());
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

/// Packed config: treasury, collection_id, mint_price, max_supply, royalty, seed, provenance, salt.
pub fn config(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let raw = storage::get_array::<CFG_LEN>(h, K_CFG)?.ok_or(Error::InvalidState)?;
    h.set_return(&raw);
    Ok(())
}

/// Mint status: `minted u64 || remaining u64 || max_supply u64 || sale_active u8 || price u128 || coll[32]`.
pub fn mint_status(h: &mut impl Host) -> Result<()> {
    require_zero_value(h)?;
    let _ = input_exact::<0>(h)?;
    let cfg = load_config(h)?;
    let minted = storage::get_u64(h, K_MINTED)?;
    let remaining = storage::get_u64(h, K_REM)?;
    let active = u8::from(sale_active(h)?);
    let mut out = [0u8; 73];
    let mut w = Writer::new(&mut out);
    w.u64(minted)?;
    w.u64(remaining)?;
    w.u64(cfg.max_supply)?;
    w.u8(active)?;
    w.u128(cfg.mint_price)?;
    w.put(&cfg.collection_id)?;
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
