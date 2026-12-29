#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use super::*;
use std::collections::BTreeMap;

const CONTRACT: Addr = [0xCC; 32];
const TREASURY: Addr = [0x71; 32];
const ALICE: Addr = [0xA1; 32];
const BOB: Addr = [0xB1; 32];

const BASE_URI: &[u8] = b"ipfs://bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi/";
const NAME: &[u8] = b"Demo Launch";
const PRICE: u128 = 2_000_000_000_000_000_000;
const SUPPLY: u64 = 8;

#[derive(Clone, Debug)]
struct MockCollection {
    creator: Addr,
    flags: u8,
    royalty_bps: u16,
    metadata: [u8; 32],
    name: Vec<u8>,
}

#[derive(Clone, Debug)]
struct MockItem {
    owner: Addr,
    frozen: bool,
}

#[derive(Clone, Debug)]
struct LedgerState {
    storage: BTreeMap<Vec<u8>, Vec<u8>>,
    balances: BTreeMap<Addr, u128>,
    collections: BTreeMap<Addr, MockCollection>,
    items: BTreeMap<(Addr, u64), MockItem>,
    events: Vec<(Topic, Vec<u8>)>,
}

struct LedgerHost {
    state: LedgerState,
    caller: Addr,
    value: u128,
    height: u64,
    input: Vec<u8>,
    return_data: Vec<u8>,
    last_native_return: Vec<u8>,
}

impl LedgerHost {
    fn new() -> Self {
        let mut balances = BTreeMap::new();
        for a in [ALICE, BOB, TREASURY] {
            balances.insert(a, 1_000 * 1_000_000_000_000_000_000);
        }
        balances.insert(CONTRACT, 0);
        Self {
            state: LedgerState {
                storage: BTreeMap::new(),
                balances,
                collections: BTreeMap::new(),
                items: BTreeMap::new(),
                events: Vec::new(),
            },
            caller: ALICE,
            value: 0,
            height: 100,
            input: Vec::new(),
            return_data: Vec::new(),
            last_native_return: Vec::new(),
        }
    }

    fn exec(
        &mut self,
        caller: Addr,
        value: u128,
        args: &[u8],
        f: fn(&mut Self) -> Result<()>,
    ) -> Result<Vec<u8>> {
        let snap = self.state.clone();
        self.caller = caller;
        self.value = value;
        self.input = args.to_vec();
        self.return_data.clear();
        self.last_native_return.clear();
        if value > 0 {
            let bal = self.state.balances.entry(caller).or_insert(0);
            if *bal < value {
                self.state = snap;
                return Err(Error::Insufficient);
            }
            *bal -= value;
            *self.state.balances.entry(CONTRACT).or_insert(0) += value;
        }
        match f(self) {
            Ok(()) => Ok(self.return_data.clone()),
            Err(e) => {
                self.state = snap;
                Err(e)
            }
        }
    }

    fn init_args(mode: u8, price: u128, start: u64) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&TREASURY);
        out.extend_from_slice(&price.to_le_bytes());
        out.extend_from_slice(&SUPPLY.to_le_bytes());
        out.extend_from_slice(&500u16.to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.push(mode);
        out.extend_from_slice(&[0x51; 32]);
        out.push(NAME.len() as u8);
        out.extend_from_slice(NAME);
        out.extend_from_slice(&(BASE_URI.len() as u16).to_le_bytes());
        out.extend_from_slice(BASE_URI);
        out
    }
}

fn derive_coll(creator: Addr, salt: [u8; 32]) -> Addr {
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = creator[i] ^ salt[i] ^ 0xC0;
    }
    out
}

impl Host for LedgerHost {
    fn input_len(&self) -> usize {
        self.input.len()
    }
    fn input(&self, buf: &mut [u8]) -> Result<usize> {
        if buf.len() < self.input.len() {
            return Err(Error::BufferTooSmall);
        }
        buf[..self.input.len()].copy_from_slice(&self.input);
        Ok(self.input.len())
    }
    fn set_return(&mut self, data: &[u8]) {
        self.return_data = data.to_vec();
    }
    fn caller(&self) -> Addr {
        self.caller
    }
    fn self_address(&self) -> Addr {
        CONTRACT
    }
    fn value(&self) -> u128 {
        self.value
    }
    fn block_height(&self) -> u64 {
        self.height
    }
    fn block_timestamp(&self) -> u64 {
        0
    }
    fn storage_read(&self, key: &[u8], out: &mut [u8]) -> Result<Option<usize>> {
        let Some(v) = self.state.storage.get(key) else {
            return Ok(None);
        };
        if out.len() < v.len() {
            return Err(Error::BufferTooSmall);
        }
        out[..v.len()].copy_from_slice(v);
        Ok(Some(v.len()))
    }
    fn storage_write(&mut self, key: &[u8], value: &[u8]) {
        self.state.storage.insert(key.to_vec(), value.to_vec());
    }
    fn storage_remove(&mut self, key: &[u8]) {
        self.state.storage.remove(key);
    }
    fn emit(&mut self, topic: &Topic, data: &[u8]) {
        self.state.events.push((*topic, data.to_vec()));
    }
    fn transfer(&mut self, to: &Addr, amount: u128) -> Result<()> {
        let bal = self.state.balances.entry(CONTRACT).or_insert(0);
        if *bal < amount {
            return Err(Error::Host(7));
        }
        *bal -= amount;
        *self.state.balances.entry(*to).or_insert(0) += amount;
        Ok(())
    }
    fn call(&mut self, _to: &Addr, _v: u128, _e: &[u8], _a: &[u8], _g: u64) -> Result<()> {
        Err(Error::Host(8))
    }
    fn native(&mut self, module: u32, method: u32, args: &[u8]) -> Result<()> {
        if module != native::NFTS {
            return Err(Error::Host(8));
        }
        match method {
            M2_CREATE_COLLECTION => {
                if args.len() < 69 {
                    return Err(Error::Host(9));
                }
                let mut salt = [0u8; 32];
                salt.copy_from_slice(&args[..32]);
                let flags = args[32];
                let royalty_bps = u16::from_le_bytes(args[33..35].try_into().unwrap());
                let mut metadata = [0u8; 32];
                metadata.copy_from_slice(&args[35..67]);
                let nlen = args[67] as usize;
                if args.len() != 68 + nlen {
                    return Err(Error::Host(9));
                }
                let name = args[68..].to_vec();
                let coll = derive_coll(CONTRACT, salt);
                if self.state.collections.contains_key(&coll) {
                    return Err(Error::Host(9));
                }
                self.state.collections.insert(
                    coll,
                    MockCollection {
                        creator: CONTRACT,
                        flags,
                        royalty_bps,
                        metadata,
                        name,
                    },
                );
                self.last_native_return = coll.to_vec();
                Ok(())
            }
            M2_MINT_TO => {
                if args.len() != 120 {
                    return Err(Error::Host(9));
                }
                let mut coll = [0u8; 32];
                coll.copy_from_slice(&args[..32]);
                let mut to = [0u8; 32];
                to.copy_from_slice(&args[32..64]);
                let id = u64::from_le_bytes(args[64..72].try_into().unwrap());
                let amount = u128::from_le_bytes(args[72..88].try_into().unwrap());
                if !self.state.collections.contains_key(&coll) || amount != 1 {
                    return Err(Error::Host(9));
                }
                if self.state.items.contains_key(&(coll, id)) {
                    return Err(Error::Host(9));
                }
                self.state.items.insert(
                    (coll, id),
                    MockItem {
                        owner: to,
                        frozen: false,
                    },
                );
                self.last_native_return.clear();
                Ok(())
            }
            M2_SET_METADATA => {
                if args.len() != 73 {
                    return Err(Error::Host(9));
                }
                let mut coll = [0u8; 32];
                coll.copy_from_slice(&args[..32]);
                let id = u64::from_le_bytes(args[32..40].try_into().unwrap());
                let freeze = args[72] != 0;
                let it = self
                    .state
                    .items
                    .get_mut(&(coll, id))
                    .ok_or(Error::Host(9))?;
                if it.frozen {
                    return Err(Error::Host(9));
                }
                it.frozen = freeze;
                self.last_native_return.clear();
                Ok(())
            }
            M2_COLLECTION => {
                if args.len() != 32 {
                    return Err(Error::Host(9));
                }
                let mut coll = [0u8; 32];
                coll.copy_from_slice(args);
                let c = self.state.collections.get(&coll).ok_or(Error::Host(9))?;
                let mut out = Vec::new();
                out.extend_from_slice(&c.creator);
                out.push(c.flags);
                out.extend_from_slice(&c.royalty_bps.to_le_bytes());
                out.extend_from_slice(&c.metadata);
                out.push(c.name.len() as u8);
                out.extend_from_slice(&c.name);
                self.last_native_return = out;
                Ok(())
            }
            _ => Err(Error::Host(8)),
        }
    }
    fn return_data(&self, buf: &mut [u8]) -> Result<usize> {
        if buf.len() < self.last_native_return.len() {
            return Err(Error::BufferTooSmall);
        }
        buf[..self.last_native_return.len()].copy_from_slice(&self.last_native_return);
        Ok(self.last_native_return.len())
    }
    fn hash(&self, data: &[u8]) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (lane, chunk) in out.chunks_mut(8).enumerate() {
            let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ (lane as u64);
            for b in data {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            chunk.copy_from_slice(&h.to_le_bytes());
        }
        out
    }
}

fn topic_name(t: &Topic) -> &str {
    let end = t.iter().position(|&b| b == 0).unwrap_or(t.len());
    core::str::from_utf8(&t[..end]).unwrap_or("")
}

#[test]
fn public_mint_is_sequential_and_paid() {
    let mut h = LedgerHost::new();
    let coll_ret = h
        .exec(
            ALICE,
            0,
            &LedgerHost::init_args(MODE_PUBLIC, PRICE, 0),
            init,
        )
        .unwrap();
    let mut coll = [0u8; 32];
    coll.copy_from_slice(&coll_ret);
    let names: Vec<&str> = h.state.events.iter().map(|(t, _)| topic_name(t)).collect();
    assert!(names.contains(&"LaunchConfigured"));
    assert!(names.contains(&"LaunchCollectionCreated"));

    assert_eq!(
        h.exec(BOB, PRICE - 1, &[], mint),
        Err(Error::InvalidArgument)
    );
    let id1 = h.exec(BOB, PRICE, &[], mint).unwrap();
    assert_eq!(u64::from_le_bytes(id1.try_into().unwrap()), 1);
    let id2 = h.exec(ALICE, PRICE, &[], mint).unwrap();
    assert_eq!(u64::from_le_bytes(id2.try_into().unwrap()), 2);
    assert_eq!(h.state.items.get(&(coll, 1)).unwrap().owner, BOB);
    assert_eq!(h.state.items.get(&(coll, 2)).unwrap().owner, ALICE);

    let pending = h.exec(TREASURY, 0, &TREASURY, pending_balance).unwrap();
    assert_eq!(u128::from_le_bytes(pending.try_into().unwrap()), PRICE * 2);
}

#[test]
fn start_height_and_creator_only_are_enforced() {
    let mut h = LedgerHost::new();
    h.exec(
        ALICE,
        0,
        &LedgerHost::init_args(MODE_PUBLIC, PRICE, 150),
        init,
    )
    .unwrap();
    assert_eq!(h.exec(BOB, PRICE, &[], mint), Err(Error::InvalidState));
    h.height = 150;
    assert!(h.exec(BOB, PRICE, &[], mint).is_ok());

    let mut h2 = LedgerHost::new();
    h2.exec(ALICE, 0, &LedgerHost::init_args(MODE_CREATOR, 0, 0), init)
        .unwrap();
    assert_eq!(h2.exec(BOB, 0, &[], mint), Err(Error::InvalidState));
    assert_eq!(
        h2.exec(BOB, 0, &3u64.to_le_bytes(), creator_mint),
        Err(Error::Unauthorized)
    );
    let last = h2
        .exec(TREASURY, 0, &3u64.to_le_bytes(), creator_mint)
        .unwrap();
    assert_eq!(u64::from_le_bytes(last.try_into().unwrap()), 3);

    let mut airdrop_args = Vec::new();
    airdrop_args.extend_from_slice(&BOB);
    airdrop_args.extend_from_slice(&2u64.to_le_bytes());
    let last = h2.exec(TREASURY, 0, &airdrop_args, airdrop).unwrap();
    assert_eq!(u64::from_le_bytes(last.try_into().unwrap()), 5);
}

#[test]
fn rejects_bad_uri_and_royalty() {
    let mut h = LedgerHost::new();
    let mut args = LedgerHost::init_args(MODE_PUBLIC, PRICE, 0);
    // overwrite royalty to 3000 bps (offset 32+16+8 = 56)
    args[56..58].copy_from_slice(&3000u16.to_le_bytes());
    assert_eq!(h.exec(ALICE, 0, &args, init), Err(Error::InvalidArgument));

    let mut bad = Vec::new();
    bad.extend_from_slice(&TREASURY);
    bad.extend_from_slice(&PRICE.to_le_bytes());
    bad.extend_from_slice(&SUPPLY.to_le_bytes());
    bad.extend_from_slice(&500u16.to_le_bytes());
    bad.extend_from_slice(&0u64.to_le_bytes());
    bad.push(MODE_PUBLIC);
    bad.extend_from_slice(&[0x51; 32]);
    bad.push(NAME.len() as u8);
    bad.extend_from_slice(NAME);
    let uri = b"javascript:alert(1)";
    bad.extend_from_slice(&(uri.len() as u16).to_le_bytes());
    bad.extend_from_slice(uri);
    assert_eq!(h.exec(ALICE, 0, &bad, init), Err(Error::InvalidArgument));
}
