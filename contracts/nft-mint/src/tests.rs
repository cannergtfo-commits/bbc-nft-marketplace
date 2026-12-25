#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use super::*;
use std::collections::{BTreeMap, BTreeSet};

const CONTRACT: Addr = [0xCC; 32];
const TREASURY: Addr = [0x71; 32];
const ALICE: Addr = [0xA1; 32];
const BOB: Addr = [0xB1; 32];
const CAROL: Addr = [0xC1; 32];

const BASE_URI: &[u8] = b"ipfs://bafybeibs45fwmdgw5kef626obsw7bmcyhtnxzbnrwqa55gcm2ushwqivay/";
const NAME: &[u8] = b"Imperial Tesserae";
const PROVENANCE: [u8; 32] = [
    0xcb, 0xba, 0xaf, 0x4f, 0x4d, 0x96, 0x2b, 0xc0, 0xcc, 0x08, 0x7a, 0x02, 0x7f, 0xe4, 0x28, 0xb0,
    0xd1, 0x52, 0x0d, 0xa3, 0x64, 0x79, 0xac, 0x75, 0x9d, 0x5b, 0x78, 0xa7, 0xad, 0x6d, 0xcf, 0x61,
];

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
    supply: u128,
    metadata: [u8; 32],
    frozen: bool,
    owner: Addr,
}

#[derive(Clone, Debug)]
struct LedgerState {
    storage: BTreeMap<Vec<u8>, Vec<u8>>,
    balances: BTreeMap<Addr, u128>,
    collections: BTreeMap<Addr, MockCollection>,
    items: BTreeMap<(Addr, u64), MockItem>,
    events: Vec<(Topic, Vec<u8>)>,
    native_log: Vec<(u32, u32, Vec<u8>)>,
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
        for a in [ALICE, BOB, CAROL, TREASURY] {
            balances.insert(a, 1_000 * ONE_BBC);
        }
        balances.insert(CONTRACT, 0);
        Self {
            state: LedgerState {
                storage: BTreeMap::new(),
                balances,
                collections: BTreeMap::new(),
                items: BTreeMap::new(),
                events: Vec::new(),
                native_log: Vec::new(),
            },
            caller: ALICE,
            value: 0,
            height: 100,
            input: Vec::new(),
            return_data: Vec::new(),
            last_native_return: Vec::new(),
        }
    }

    fn bbc_of(&self, addr: Addr) -> u128 {
        *self.state.balances.get(&addr).unwrap_or(&0)
    }

    fn owner_of(&self, coll: Addr, id: u64) -> Option<Addr> {
        self.state.items.get(&(coll, id)).map(|i| i.owner)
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

    fn init_args() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&TREASURY);
        out.extend_from_slice(&[0x5E; 32]);
        out.extend_from_slice(&PROVENANCE);
        out.extend_from_slice(&ONE_BBC.to_le_bytes());
        out.extend_from_slice(&MAX_SUPPLY_CAP.to_le_bytes());
        out.extend_from_slice(&500u16.to_le_bytes());
        out.extend_from_slice(&[0x51; 32]);
        out.push(NAME.len() as u8);
        out.extend_from_slice(NAME);
        out.extend_from_slice(&(BASE_URI.len() as u16).to_le_bytes());
        out.extend_from_slice(BASE_URI);
        out
    }

    fn init_mint(&mut self) -> Addr {
        let ret = self.exec(ALICE, 0, &Self::init_args(), init).unwrap();
        let mut coll = [0u8; 32];
        coll.copy_from_slice(&ret);
        coll
    }

    fn mint_one(&mut self, who: Addr) -> u64 {
        self.height = self.height.saturating_add(1);
        let ret = self.exec(who, ONE_BBC, &[], mint).unwrap();
        u64::from_le_bytes(ret.try_into().unwrap())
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
        self.height * 30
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
        self.state.native_log.push((module, method, args.to_vec()));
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
                let mut metadata = [0u8; 32];
                metadata.copy_from_slice(&args[88..120]);
                let c = self.state.collections.get(&coll).ok_or(Error::Host(9))?;
                if c.creator != CONTRACT || amount != 1 {
                    return Err(Error::Host(9));
                }
                if self.state.items.contains_key(&(coll, id)) {
                    return Err(Error::Host(9));
                }
                self.state.items.insert(
                    (coll, id),
                    MockItem {
                        supply: amount,
                        metadata,
                        frozen: false,
                        owner: to,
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
                let mut metadata = [0u8; 32];
                metadata.copy_from_slice(&args[40..72]);
                let freeze = args[72] != 0;
                let c = self.state.collections.get(&coll).ok_or(Error::Host(9))?;
                if c.creator != CONTRACT {
                    return Err(Error::Host(9));
                }
                let it = self
                    .state
                    .items
                    .get_mut(&(coll, id))
                    .ok_or(Error::Host(9))?;
                if it.frozen {
                    return Err(Error::Host(9));
                }
                it.metadata = metadata;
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
fn init_creates_collection_and_emits_events() {
    let mut h = LedgerHost::new();
    let coll = h.init_mint();
    assert_ne!(coll, ZERO);
    assert!(h.state.collections.contains_key(&coll));
    let c = h.state.collections.get(&coll).unwrap();
    assert_eq!(c.creator, CONTRACT);
    assert_eq!(c.name, NAME);
    assert_eq!(c.flags, 0);
    assert!(
        h.state
            .native_log
            .iter()
            .any(|(_, m, _)| *m == M2_CREATE_COLLECTION)
    );
    let names: Vec<&str> = h.state.events.iter().map(|(t, _)| topic_name(t)).collect();
    assert!(names.contains(&"MintConfigured"));
    assert!(names.contains(&"CollectionCreated"));
    let status = h.exec(BOB, 0, &[], mint_status).unwrap();
    assert_eq!(u64::from_le_bytes(status[0..8].try_into().unwrap()), 0);
    assert_eq!(
        u64::from_le_bytes(status[8..16].try_into().unwrap()),
        MAX_SUPPLY_CAP
    );
    assert_eq!(status[24], 1);
    assert_eq!(
        h.exec(ALICE, 0, &LedgerHost::init_args(), init),
        Err(Error::AlreadyExists)
    );
}

#[test]
fn mint_pays_one_bbc_and_mints_native_nft() {
    let mut h = LedgerHost::new();
    let coll = h.init_mint();
    let id = h.mint_one(ALICE);
    assert!((1..=MAX_SUPPLY_CAP).contains(&id));
    assert_eq!(h.owner_of(coll, id), Some(ALICE));
    let item = h.state.items.get(&(coll, id)).unwrap();
    assert_eq!(item.supply, 1);
    assert!(item.frozen);
    assert_ne!(item.metadata, [0u8; 32]);
    assert!(
        h.state
            .native_log
            .iter()
            .any(|(_, m, args)| *m == M2_MINT_TO && args.len() == 120)
    );
    assert!(
        h.state
            .native_log
            .iter()
            .any(|(_, m, args)| *m == M2_SET_METADATA && args.len() == 73 && args[72] == 1)
    );
    let pending = h.exec(BOB, 0, &TREASURY, pending_balance).unwrap();
    assert_eq!(u128::from_le_bytes(pending.try_into().unwrap()), ONE_BBC);
    let minted_ev = h
        .state
        .events
        .iter()
        .find(|(t, _)| topic_name(t) == "Minted")
        .unwrap();
    assert!(minted_ev.1.len() > 96);
    assert_eq!(&minted_ev.1[..32], &coll);
}

#[test]
fn exact_payment_enforced() {
    let mut h = LedgerHost::new();
    h.init_mint();
    assert_eq!(
        h.exec(ALICE, ONE_BBC - 1, &[], mint),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(ALICE, ONE_BBC + 1, &[], mint),
        Err(Error::InvalidArgument)
    );
    assert_eq!(h.exec(ALICE, 0, &[], mint), Err(Error::InvalidArgument));
    assert!(h.state.items.is_empty());
}

#[test]
fn views_reject_nonzero_value() {
    let mut h = LedgerHost::new();
    h.init_mint();
    assert_eq!(h.exec(BOB, 1, &[], version), Err(Error::InvalidArgument));
    assert_eq!(h.exec(BOB, 1, &[], config), Err(Error::InvalidArgument));
    assert_eq!(
        h.exec(BOB, 1, &[], mint_status),
        Err(Error::InvalidArgument)
    );
    assert_eq!(h.exec(BOB, 1, &[], base_uri), Err(Error::InvalidArgument));
    assert_eq!(
        h.exec(BOB, 1, &1u64.to_le_bytes(), token_uri),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(BOB, 1, &[], collection_name),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(BOB, 1, &TREASURY, pending_balance),
        Err(Error::InvalidArgument)
    );
}

#[test]
fn pause_unpause_auth_and_mint_block() {
    let mut h = LedgerHost::new();
    h.init_mint();
    assert_eq!(h.exec(ALICE, 0, &[], pause), Err(Error::Unauthorized));
    h.exec(TREASURY, 0, &[], pause).unwrap();
    assert_eq!(h.exec(ALICE, ONE_BBC, &[], mint), Err(Error::InvalidState));
    assert_eq!(h.exec(TREASURY, 0, &[], pause), Err(Error::InvalidState));
    h.exec(TREASURY, 0, &[], unpause).unwrap();
    let id = h.mint_one(ALICE);
    assert!((1..=MAX_SUPPLY_CAP).contains(&id));
}

#[test]
fn treasury_pull_withdrawal_accounting() {
    let mut h = LedgerHost::new();
    h.init_mint();
    h.mint_one(ALICE);
    h.mint_one(BOB);
    assert_eq!(h.bbc_of(CONTRACT), 2 * ONE_BBC);
    assert_eq!(h.exec(ALICE, 0, &[], withdraw), Err(Error::Unauthorized));
    let before = h.bbc_of(TREASURY);
    let amt = h.exec(TREASURY, 0, &[], withdraw).unwrap();
    assert_eq!(u128::from_le_bytes(amt.try_into().unwrap()), 2 * ONE_BBC);
    assert_eq!(h.bbc_of(TREASURY), before + 2 * ONE_BBC);
    assert_eq!(h.bbc_of(CONTRACT), 0);
    assert_eq!(h.exec(TREASURY, 0, &[], withdraw), Err(Error::NotFound));
    assert!(
        h.state
            .events
            .iter()
            .any(|(t, _)| topic_name(t) == "Withdrawn")
    );
}

#[test]
fn randomized_order_is_not_sequential() {
    let mut h = LedgerHost::new();
    h.init_mint();
    let mut ids = Vec::new();
    for i in 0..12 {
        let who = if i % 2 == 0 { ALICE } else { BOB };
        ids.push(h.mint_one(who));
    }
    let sequential: Vec<u64> = (1..=12).collect();
    assert_ne!(ids, sequential);
    let unique: BTreeSet<u64> = ids.iter().copied().collect();
    assert_eq!(unique.len(), ids.len());
}

#[test]
fn full_333_mint_exhaustion_is_bijection() {
    let mut h = LedgerHost::new();
    let coll = h.init_mint();
    let mut seen = BTreeSet::new();
    let minters = [ALICE, BOB, CAROL];
    for i in 0..MAX_SUPPLY_CAP {
        let who = minters[(i as usize) % minters.len()];
        // Keep minters funded across 333 mints.
        *h.state.balances.entry(who).or_insert(0) += ONE_BBC;
        let id = h.mint_one(who);
        assert!(seen.insert(id), "duplicate token_id {id}");
        assert_eq!(h.owner_of(coll, id), Some(who));
        assert!((1..=MAX_SUPPLY_CAP).contains(&id));
    }
    assert_eq!(seen.len(), MAX_SUPPLY_CAP as usize);
    for id in 1..=MAX_SUPPLY_CAP {
        assert!(seen.contains(&id), "missing token_id {id}");
    }
    *h.state.balances.entry(ALICE).or_insert(0) += ONE_BBC;
    assert_eq!(h.exec(ALICE, ONE_BBC, &[], mint), Err(Error::InvalidState));
    let gods: Vec<u64> = seen.iter().copied().filter(|id| *id >= 322).collect();
    assert_eq!(gods.len(), 12);
}

#[test]
fn token_uri_matches_base_and_id() {
    let mut h = LedgerHost::new();
    h.init_mint();
    let uri = h.exec(BOB, 0, &7u64.to_le_bytes(), token_uri).unwrap();
    let mut expect = BASE_URI.to_vec();
    expect.extend_from_slice(b"7.json");
    assert_eq!(uri, expect);
    let base = h.exec(BOB, 0, &[], base_uri).unwrap();
    assert_eq!(base, BASE_URI);
    let name = h.exec(BOB, 0, &[], collection_name).unwrap();
    assert_eq!(name, NAME);
}

#[test]
fn init_rejects_wrong_price_and_supply() {
    let mut h = LedgerHost::new();
    let mut args = LedgerHost::init_args();
    // mint_price is at offset 96
    args[96..112].copy_from_slice(&(ONE_BBC - 1).to_le_bytes());
    assert_eq!(h.exec(ALICE, 0, &args, init), Err(Error::InvalidArgument));
    let mut args = LedgerHost::init_args();
    args[112..120].copy_from_slice(&334u64.to_le_bytes());
    assert_eq!(h.exec(ALICE, 0, &args, init), Err(Error::InvalidArgument));
}
