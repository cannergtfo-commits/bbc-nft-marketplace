//! Decode top-level BBC NativeCall transactions that change Module-2 NFT ownership.
//!
//! `bbc_getLogs` only returns contract events. Wallet-to-wallet `NFT_TRANSFER` is a
//! native Module-2 transaction, so ownership must be read from `bbc_getTransaction`.

/// One native Module-2 operation that changes item ownership.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeNftOp {
    pub height: u64,
    pub block_id: String,
    pub txid: String,
    pub tx_index: u32,
    pub kind: NativeNftKind,
    pub coll_id: String,
    pub item_id: u64,
    pub from_addr: String,
    pub to_addr: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeNftKind {
    Transfer,
    MintTo,
    Burn,
}

impl NativeNftKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Transfer => "transfer",
            Self::MintTo => "mint_to",
            Self::Burn => "burn",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "transfer" => Some(Self::Transfer),
            "mint_to" => Some(Self::MintTo),
            "burn" => Some(Self::Burn),
            _ => None,
        }
    }
}

const ACTION_NATIVE: u8 = 4;
const MODULE_NFTS: u32 = 2;
const METHOD_MINT_TO: u32 = 4;
const METHOD_TRANSFER: u32 = 5;
const METHOD_BURN: u32 = 6;

/// Parse a canonical signed transaction and return a Module-2 ownership change, if any.
pub fn decode_native_nft_op(raw_hex: &str) -> Option<(NativeNftKind, String, u64, String, String)> {
    let bytes = hex::decode(raw_hex.strip_prefix("0x").unwrap_or(raw_hex)).ok()?;
    let mut o = 0usize;
    let _chain_id = read_u32(&bytes, &mut o)?;
    let sender = read_hex32(&bytes, &mut o)?;
    let _nonce = read_u64(&bytes, &mut o)?;
    let _valid_until = read_u64(&bytes, &mut o)?;
    let _gas_limit = read_u64(&bytes, &mut o)?;
    let _max_fee = read_u128(&bytes, &mut o)?;
    let _max_tip = read_u128(&bytes, &mut o)?;
    let tag = *bytes.get(o)?;
    o = o.saturating_add(1);
    if tag != ACTION_NATIVE {
        return None;
    }
    let module = read_u32(&bytes, &mut o)?;
    let method = read_u32(&bytes, &mut o)?;
    if module != MODULE_NFTS {
        return None;
    }
    let args = read_len_bytes(&bytes, &mut o)?;
    match method {
        METHOD_TRANSFER => {
            let coll = hex32_at(args, 0)?;
            let item_id = u64_at(args, 32)?;
            let to = hex32_at(args, 40)?;
            Some((NativeNftKind::Transfer, coll, item_id, sender, to))
        }
        METHOD_MINT_TO => {
            let coll = hex32_at(args, 0)?;
            let to = hex32_at(args, 32)?;
            let item_id = u64_at(args, 64)?;
            Some((NativeNftKind::MintTo, coll, item_id, String::new(), to))
        }
        METHOD_BURN => {
            let coll = hex32_at(args, 0)?;
            let item_id = u64_at(args, 32)?;
            Some((NativeNftKind::Burn, coll, item_id, sender, String::new()))
        }
        _ => None,
    }
}

/// Build a minimal NativeCall body for tests (witness omitted; decoder ignores it).
#[cfg(test)]
pub fn encode_native_transfer_tx(
    sender: &[u8; 32],
    coll: &[u8; 32],
    item_id: u64,
    to: &[u8; 32],
) -> String {
    let mut args = Vec::with_capacity(88);
    args.extend_from_slice(coll);
    args.extend_from_slice(&item_id.to_le_bytes());
    args.extend_from_slice(to);
    args.extend_from_slice(&1u128.to_le_bytes());
    let mut body = Vec::new();
    body.extend_from_slice(&1u32.to_le_bytes());
    body.extend_from_slice(sender);
    body.extend_from_slice(&1u64.to_le_bytes());
    body.extend_from_slice(&0u64.to_le_bytes());
    body.extend_from_slice(&200_000u64.to_le_bytes());
    body.extend_from_slice(&1u128.to_le_bytes());
    body.extend_from_slice(&0u128.to_le_bytes());
    body.push(ACTION_NATIVE);
    body.extend_from_slice(&MODULE_NFTS.to_le_bytes());
    body.extend_from_slice(&METHOD_TRANSFER.to_le_bytes());
    body.extend_from_slice(&u32::try_from(args.len()).unwrap_or(u32::MAX).to_le_bytes());
    body.extend_from_slice(&args);
    body.extend_from_slice(&0u128.to_le_bytes());
    hex::encode(body)
}

fn read_u32(b: &[u8], o: &mut usize) -> Option<u32> {
    let end = o.checked_add(4)?;
    let s = b.get(*o..end)?;
    let mut arr = [0u8; 4];
    arr.copy_from_slice(s);
    *o = end;
    Some(u32::from_le_bytes(arr))
}

fn read_u64(b: &[u8], o: &mut usize) -> Option<u64> {
    let end = o.checked_add(8)?;
    let s = b.get(*o..end)?;
    let mut arr = [0u8; 8];
    arr.copy_from_slice(s);
    *o = end;
    Some(u64::from_le_bytes(arr))
}

fn read_u128(b: &[u8], o: &mut usize) -> Option<u128> {
    let end = o.checked_add(16)?;
    let s = b.get(*o..end)?;
    let mut arr = [0u8; 16];
    arr.copy_from_slice(s);
    *o = end;
    Some(u128::from_le_bytes(arr))
}

fn read_hex32(b: &[u8], o: &mut usize) -> Option<String> {
    let end = o.checked_add(32)?;
    let s = b.get(*o..end)?;
    *o = end;
    Some(hex::encode(s))
}

fn read_len_bytes<'a>(b: &'a [u8], o: &mut usize) -> Option<&'a [u8]> {
    let len = usize::try_from(read_u32(b, o)?).ok()?;
    let end = o.checked_add(len)?;
    let s = b.get(*o..end)?;
    *o = end;
    Some(s)
}

fn hex32_at(b: &[u8], off: usize) -> Option<String> {
    let end = off.checked_add(32)?;
    Some(hex::encode(b.get(off..end)?))
}

fn u64_at(b: &[u8], off: usize) -> Option<u64> {
    let end = off.checked_add(8)?;
    let s = b.get(off..end)?;
    let mut arr = [0u8; 8];
    arr.copy_from_slice(s);
    Some(u64::from_le_bytes(arr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_native_transfer_args() {
        let sender = [0xa1; 32];
        let coll = [0xc1; 32];
        let to = [0xb2; 32];
        let raw = encode_native_transfer_tx(&sender, &coll, 324, &to);
        let decoded = decode_native_nft_op(&raw);
        assert_eq!(
            decoded,
            Some((
                NativeNftKind::Transfer,
                hex::encode(coll),
                324,
                hex::encode(sender),
                hex::encode(to)
            ))
        );
    }
}
