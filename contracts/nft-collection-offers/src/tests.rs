#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use super::*;
use num_bigint::BigUint;
use proptest::prelude::*;
use std::collections::BTreeMap;

const CONTRACT: Addr = [0xCC; 32];
const FEE_RECIP: Addr = [0xFF; 32];
const CREATOR: Addr = [0xA0; 32];
const ALICE: Addr = [0xA1; 32];
const BOB: Addr = [0xB1; 32];
const CAROL: Addr = [0xC1; 32];
const DAVE: Addr = [0xD1; 32];
const COLL_1: Addr = [0x11; 32];
const COLL_2: Addr = [0x12; 32];
const COLL_HIGH_ROY: Addr = [0x22; 32];
const COLL_SOULBOUND: Addr = [0x33; 32];
const COLL_SEMI: Addr = [0x44; 32];
const ONE_BBC: u128 = 1_000_000_000_000_000_000;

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
        for a in [ALICE, BOB, CAROL, DAVE, CREATOR, FEE_RECIP] {
            balances.insert(a, 1_000 * ONE_BBC);
        }
        balances.insert(CONTRACT, 0);

        let mut collections = BTreeMap::new();
        collections.insert(
            COLL_1,
            MockCollection {
                creator: CREATOR,
                flags: 0,
                royalty_bps: 500,
                metadata: [0x01; 32],
                name: b"Blazar Genesis".to_vec(),
            },
        );
        collections.insert(
            COLL_2,
            MockCollection {
                creator: CREATOR,
                flags: 0,
                royalty_bps: 250,
                metadata: [0x05; 32],
                name: b"Other Collection".to_vec(),
            },
        );
        collections.insert(
            COLL_HIGH_ROY,
            MockCollection {
                creator: CREATOR,
                flags: 0,
                royalty_bps: 10_000,
                metadata: [0x02; 32],
                name: b"Extreme Royalty".to_vec(),
            },
        );
        collections.insert(
            COLL_SOULBOUND,
            MockCollection {
                creator: CREATOR,
                flags: FLAG_SOULBOUND,
                royalty_bps: 0,
                metadata: [0x03; 32],
                name: b"Soulbound Badges".to_vec(),
            },
        );
        collections.insert(
            COLL_SEMI,
            MockCollection {
                creator: CREATOR,
                flags: FLAG_SEMI_FUNGIBLE,
                royalty_bps: 250,
                metadata: [0x04; 32],
                name: b"Semi-Fungible".to_vec(),
            },
        );

        Self {
            state: LedgerState {
                storage: BTreeMap::new(),
                balances,
                collections,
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

    fn mint_nft(&mut self, coll: Addr, id: u64, owner: Addr) {
        self.state.items.insert(
            (coll, id),
            MockItem {
                supply: 1,
                metadata: [0x55; 32],
                frozen: false,
                owner,
            },
        );
    }

    fn native_transfer_nft(&mut self, from: Addr, coll: Addr, id: u64, to: Addr) -> Result<()> {
        let c = self.state.collections.get(&coll).ok_or(Error::Host(9))?;
        if c.flags & FLAG_SOULBOUND != 0 {
            return Err(Error::Host(9));
        }
        let it = self
            .state
            .items
            .get_mut(&(coll, id))
            .ok_or(Error::Host(9))?;
        if it.owner != from {
            return Err(Error::Host(9));
        }
        it.owner = to;
        Ok(())
    }

    fn owner_of(&self, coll: Addr, id: u64) -> Option<Addr> {
        self.state.items.get(&(coll, id)).map(|i| i.owner)
    }

    fn bbc_of(&self, addr: Addr) -> u128 {
        *self.state.balances.get(&addr).unwrap_or(&0)
    }

    fn pending_of(&self, addr: Addr) -> u128 {
        let k = withdraw_key(&addr);
        self.state
            .storage
            .get(k.as_slice())
            .map(|v| {
                let mut b = [0u8; 16];
                b.copy_from_slice(v);
                u128::from_le_bytes(b)
            })
            .unwrap_or(0)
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

    fn init_offers(&mut self, fee_recipient: Addr, fee_bps: u16) {
        let mut args = [0u8; 34];
        args[..32].copy_from_slice(&fee_recipient);
        args[32..34].copy_from_slice(&fee_bps.to_le_bytes());
        self.exec(ALICE, 0, &args, init).unwrap();
    }

    fn assert_invariants(&self) {
        let mut locked_offers = 0u128;
        let mut locked_withdrawals = 0u128;
        let mut locked_nfts_in_contract = 0usize;

        for (k, v) in &self.state.storage {
            if k.len() == 9 && k[0] == P_OFFER && v.len() == OFFER_LEN {
                let mut price_bytes = [0u8; 16];
                price_bytes.copy_from_slice(&v[64..80]);
                let price = u128::from_le_bytes(price_bytes);
                let mut rem_bytes = [0u8; 8];
                rem_bytes.copy_from_slice(&v[88..96]);
                let remaining = u64::from_le_bytes(rem_bytes);
                locked_offers += price * u128::from(remaining);
            } else if k.len() == 33 && k[0] == P_WITHDRAW && v.len() == 16 {
                let mut amt_bytes = [0u8; 16];
                amt_bytes.copy_from_slice(v);
                locked_withdrawals += u128::from_le_bytes(amt_bytes);
            } else if k.len() == 41 && k[0] == P_ITEM_LOCK {
                let mut coll = [0u8; 32];
                coll.copy_from_slice(&k[1..33]);
                let mut id_b = [0u8; 8];
                id_b.copy_from_slice(&k[33..41]);
                let item_id = u64::from_be_bytes(id_b);
                if self.owner_of(coll, item_id) == Some(CONTRACT) {
                    locked_nfts_in_contract += 1;
                }
            }
        }

        let contract_bbc = self.bbc_of(CONTRACT);
        assert_eq!(
            contract_bbc,
            locked_offers + locked_withdrawals,
            "BBC solvency mismatch: contract={contract_bbc} offers={locked_offers} pending={locked_withdrawals}"
        );

        let actual_nfts = self
            .state
            .items
            .values()
            .filter(|i| i.owner == CONTRACT)
            .count();
        assert_eq!(
            actual_nfts, locked_nfts_in_contract,
            "NFT conservation mismatch: actual={actual_nfts} locked={locked_nfts_in_contract}"
        );
    }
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
        match method {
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
            M2_ITEM => {
                if args.len() != 40 {
                    return Err(Error::Host(9));
                }
                let mut coll = [0u8; 32];
                coll.copy_from_slice(&args[..32]);
                let id = u64::from_le_bytes(args[32..40].try_into().unwrap());
                let it = self.state.items.get(&(coll, id)).ok_or(Error::Host(9))?;
                let mut out = Vec::with_capacity(49);
                out.extend_from_slice(&it.supply.to_le_bytes());
                out.extend_from_slice(&it.metadata);
                out.push(u8::from(it.frozen));
                self.last_native_return = out;
                Ok(())
            }
            M2_OWNER_OF => {
                if args.len() != 40 {
                    return Err(Error::Host(9));
                }
                let mut coll = [0u8; 32];
                coll.copy_from_slice(&args[..32]);
                let id = u64::from_le_bytes(args[32..40].try_into().unwrap());
                let c = self.state.collections.get(&coll).ok_or(Error::Host(9))?;
                if c.flags & FLAG_SEMI_FUNGIBLE != 0 {
                    return Err(Error::Host(9));
                }
                let it = self.state.items.get(&(coll, id)).ok_or(Error::Host(9))?;
                self.last_native_return = it.owner.to_vec();
                Ok(())
            }
            M2_TRANSFER => {
                if args.len() != 88 {
                    return Err(Error::Host(9));
                }
                let mut coll = [0u8; 32];
                coll.copy_from_slice(&args[..32]);
                let id = u64::from_le_bytes(args[32..40].try_into().unwrap());
                let mut to = [0u8; 32];
                to.copy_from_slice(&args[40..72]);
                let amount = u128::from_le_bytes(args[72..88].try_into().unwrap());
                if amount != 1 {
                    return Err(Error::Host(9));
                }
                self.native_transfer_nft(CONTRACT, coll, id, to)?;
                self.last_native_return.clear();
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
        for (i, b) in data.iter().enumerate() {
            out[i % 32] ^= *b;
        }
        out
    }
}

fn enc_make(coll: Addr, price: u128, quantity: u64, expires_at: u64) -> [u8; 64] {
    let mut b = [0u8; 64];
    b[..32].copy_from_slice(&coll);
    b[32..48].copy_from_slice(&price.to_le_bytes());
    b[48..56].copy_from_slice(&quantity.to_le_bytes());
    b[56..64].copy_from_slice(&expires_at.to_le_bytes());
    b
}

fn enc_accept(offer_id: u64, item_id: u64) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&offer_id.to_le_bytes());
    b[8..].copy_from_slice(&item_id.to_le_bytes());
    b
}

fn enc_reclaim(coll: Addr, item_id: u64) -> [u8; 40] {
    let mut b = [0u8; 40];
    b[..32].copy_from_slice(&coll);
    b[32..].copy_from_slice(&item_id.to_le_bytes());
    b
}

fn make_offer(h: &mut LedgerHost, buyer: Addr, coll: Addr, price: u128, qty: u64, exp: u64) -> u64 {
    let escrow = price * u128::from(qty);
    u64::from_le_bytes(
        h.exec(
            buyer,
            escrow,
            &enc_make(coll, price, qty, exp),
            make_collection_offer,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    )
}

fn fill_offer(h: &mut LedgerHost, seller: Addr, coll: Addr, offer_id: u64, item_id: u64) {
    h.exec(
        seller,
        0,
        &enc_accept(offer_id, item_id),
        prepare_accept_collection_offer,
    )
    .unwrap();
    h.native_transfer_nft(seller, coll, item_id, CONTRACT)
        .unwrap();
    h.exec(
        seller,
        0,
        &enc_accept(offer_id, item_id),
        finalize_accept_collection_offer,
    )
    .unwrap();
}

#[test]
fn init_and_config_views() {
    let mut h = LedgerHost::new();
    let mut bad = [0u8; 34];
    bad[..32].copy_from_slice(&FEE_RECIP);
    bad[32..34].copy_from_slice(&501u16.to_le_bytes());
    assert_eq!(h.exec(ALICE, 0, &bad, init), Err(Error::InvalidArgument));
    h.init_offers(FEE_RECIP, 100);
    assert_eq!(
        h.exec(
            ALICE,
            0,
            &{
                let mut a = [0u8; 34];
                a[..32].copy_from_slice(&FEE_RECIP);
                a
            },
            init
        ),
        Err(Error::AlreadyExists)
    );
    let ver = h.exec(BOB, 0, &[], version).unwrap();
    assert_eq!(u32::from_le_bytes(ver.try_into().unwrap()), VERSION);
    h.assert_invariants();
}

#[test]
fn collection_offer_lifecycle_single_fill() {
    let mut h = LedgerHost::new();
    h.init_offers(ZERO, 0);
    h.mint_nft(COLL_1, 7, ALICE);
    let oid = make_offer(&mut h, BOB, COLL_1, 5 * ONE_BBC, 1, 200);
    fill_offer(&mut h, ALICE, COLL_1, oid, 7);
    assert_eq!(h.owner_of(COLL_1, 7), Some(BOB));
    assert_eq!(
        h.exec(ALICE, 0, &oid.to_le_bytes(), get_collection_offer),
        Err(Error::NotFound)
    );
    let seller_pending = h.pending_of(ALICE);
    let creator_pending = h.pending_of(CREATOR);
    assert_eq!(seller_pending + creator_pending, 5 * ONE_BBC);
    h.exec(ALICE, 0, &[], withdraw).unwrap();
    h.exec(CREATOR, 0, &[], withdraw).unwrap();
    h.assert_invariants();
}

#[test]
fn quantity_two_fills_then_closes() {
    let mut h = LedgerHost::new();
    h.init_offers(ZERO, 0);
    h.mint_nft(COLL_1, 1, ALICE);
    h.mint_nft(COLL_1, 2, CAROL);
    let oid = make_offer(&mut h, BOB, COLL_1, 2 * ONE_BBC, 2, 200);
    fill_offer(&mut h, ALICE, COLL_1, oid, 1);
    let raw = h
        .exec(DAVE, 0, &oid.to_le_bytes(), get_collection_offer)
        .unwrap();
    let remaining = u64::from_le_bytes(raw[88..96].try_into().unwrap());
    assert_eq!(remaining, 1);
    fill_offer(&mut h, CAROL, COLL_1, oid, 2);
    assert_eq!(h.owner_of(COLL_1, 1), Some(BOB));
    assert_eq!(h.owner_of(COLL_1, 2), Some(BOB));
    h.assert_invariants();
}

#[test]
fn buyer_cancel_mid_intent_seller_reclaims() {
    let mut h = LedgerHost::new();
    h.init_offers(ZERO, 0);
    h.mint_nft(COLL_1, 21, ALICE);
    let oid = make_offer(&mut h, BOB, COLL_1, 3 * ONE_BBC, 1, 200);
    h.exec(
        ALICE,
        0,
        &enc_accept(oid, 21),
        prepare_accept_collection_offer,
    )
    .unwrap();
    h.native_transfer_nft(ALICE, COLL_1, 21, CONTRACT).unwrap();
    h.exec(BOB, 0, &oid.to_le_bytes(), cancel_collection_offer)
        .unwrap();
    assert_eq!(
        h.exec(
            ALICE,
            0,
            &enc_accept(oid, 21),
            finalize_accept_collection_offer
        ),
        Err(Error::NotFound)
    );
    h.exec(
        ALICE,
        0,
        &enc_reclaim(COLL_1, 21),
        cancel_collection_offer_intent,
    )
    .unwrap();
    assert_eq!(h.owner_of(COLL_1, 21), Some(ALICE));
    assert_eq!(h.pending_of(BOB), 3 * ONE_BBC);
    h.assert_invariants();
}

#[test]
fn expired_offer_cannot_be_prepared_or_finalized() {
    let mut h = LedgerHost::new();
    h.init_offers(ZERO, 0);
    h.mint_nft(COLL_1, 1, ALICE);
    let oid = make_offer(&mut h, BOB, COLL_1, ONE_BBC, 1, 110);
    h.height = 111;
    assert_eq!(
        h.exec(
            ALICE,
            0,
            &enc_accept(oid, 1),
            prepare_accept_collection_offer
        ),
        Err(Error::InvalidState)
    );
    h.exec(DAVE, 0, &oid.to_le_bytes(), cancel_collection_offer)
        .unwrap();
    assert_eq!(h.pending_of(BOB), ONE_BBC);
    h.assert_invariants();
}

#[test]
fn wrong_collection_item_rejected() {
    let mut h = LedgerHost::new();
    h.init_offers(ZERO, 0);
    h.mint_nft(COLL_2, 1, ALICE);
    let oid = make_offer(&mut h, BOB, COLL_1, ONE_BBC, 1, 200);
    assert_eq!(
        h.exec(
            ALICE,
            0,
            &enc_accept(oid, 1),
            prepare_accept_collection_offer
        ),
        Err(Error::Host(9))
    );
    h.assert_invariants();
}

#[test]
fn semi_fungible_and_soulbound_rejected() {
    let mut h = LedgerHost::new();
    h.init_offers(ZERO, 0);
    assert_eq!(
        h.exec(
            BOB,
            ONE_BBC,
            &enc_make(COLL_SEMI, ONE_BBC, 1, 200),
            make_collection_offer
        ),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(
            BOB,
            ONE_BBC,
            &enc_make(COLL_SOULBOUND, ONE_BBC, 1, 200),
            make_collection_offer
        ),
        Err(Error::InvalidArgument)
    );
}

#[test]
fn double_fill_race_second_finalize_fails() {
    let mut h = LedgerHost::new();
    h.init_offers(ZERO, 0);
    h.mint_nft(COLL_1, 1, ALICE);
    h.mint_nft(COLL_1, 2, CAROL);
    let oid = make_offer(&mut h, BOB, COLL_1, ONE_BBC, 1, 200);
    h.exec(
        ALICE,
        0,
        &enc_accept(oid, 1),
        prepare_accept_collection_offer,
    )
    .unwrap();
    h.exec(
        CAROL,
        0,
        &enc_accept(oid, 2),
        prepare_accept_collection_offer,
    )
    .unwrap();
    h.native_transfer_nft(ALICE, COLL_1, 1, CONTRACT).unwrap();
    h.native_transfer_nft(CAROL, COLL_1, 2, CONTRACT).unwrap();
    h.exec(
        ALICE,
        0,
        &enc_accept(oid, 1),
        finalize_accept_collection_offer,
    )
    .unwrap();
    assert_eq!(
        h.exec(
            CAROL,
            0,
            &enc_accept(oid, 2),
            finalize_accept_collection_offer
        ),
        Err(Error::NotFound)
    );
    h.exec(
        CAROL,
        0,
        &enc_reclaim(COLL_1, 2),
        cancel_collection_offer_intent,
    )
    .unwrap();
    assert_eq!(h.owner_of(COLL_1, 1), Some(BOB));
    assert_eq!(h.owner_of(COLL_1, 2), Some(CAROL));
    h.assert_invariants();
}

#[test]
fn item_lock_prevents_double_prepare() {
    let mut h = LedgerHost::new();
    h.init_offers(ZERO, 0);
    h.mint_nft(COLL_1, 1, ALICE);
    let oid1 = make_offer(&mut h, BOB, COLL_1, ONE_BBC, 1, 200);
    let oid2 = make_offer(&mut h, CAROL, COLL_1, 2 * ONE_BBC, 1, 200);
    h.exec(
        ALICE,
        0,
        &enc_accept(oid1, 1),
        prepare_accept_collection_offer,
    )
    .unwrap();
    h.native_transfer_nft(ALICE, COLL_1, 1, CONTRACT).unwrap();
    // NFT is now in the contract, so a second prepare by Alice fails ownership.
    assert_eq!(
        h.exec(
            ALICE,
            0,
            &enc_accept(oid2, 1),
            prepare_accept_collection_offer
        ),
        Err(Error::Unauthorized)
    );
    h.assert_invariants();
}

#[test]
fn views_reject_attached_value() {
    let mut h = LedgerHost::new();
    h.init_offers(ZERO, 0);
    assert_eq!(h.exec(BOB, 1, &[], version), Err(Error::InvalidArgument));
    assert_eq!(h.exec(BOB, 1, &[], config), Err(Error::InvalidArgument));
    assert_eq!(
        h.exec(BOB, 1, &1u64.to_le_bytes(), get_collection_offer),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(BOB, 1, &BOB, pending_balance),
        Err(Error::InvalidArgument)
    );
}

#[test]
fn royalty_cap_at_100pct_signalled() {
    let mut h = LedgerHost::new();
    h.init_offers(FEE_RECIP, 100);
    h.mint_nft(COLL_HIGH_ROY, 1, ALICE);
    let oid = make_offer(&mut h, BOB, COLL_HIGH_ROY, 10 * ONE_BBC, 1, 200);
    fill_offer(&mut h, ALICE, COLL_HIGH_ROY, oid, 1);
    // 25% royalty + 1% fee
    assert_eq!(h.pending_of(CREATOR), 25 * ONE_BBC / 10);
    assert_eq!(h.pending_of(FEE_RECIP), ONE_BBC / 10);
    assert_eq!(
        h.pending_of(ALICE),
        10 * ONE_BBC - 25 * ONE_BBC / 10 - ONE_BBC / 10
    );
    h.assert_invariants();
}

#[test]
fn make_offer_rejects_dust_zero_qty_and_value_mismatch() {
    let mut h = LedgerHost::new();
    h.init_offers(ZERO, 0);
    assert_eq!(
        h.exec(
            BOB,
            MIN_PRICE - 1,
            &enc_make(COLL_1, MIN_PRICE - 1, 1, 200),
            make_collection_offer
        ),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(
            BOB,
            0,
            &enc_make(COLL_1, ONE_BBC, 0, 200),
            make_collection_offer
        ),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(
            BOB,
            ONE_BBC,
            &enc_make(COLL_1, ONE_BBC, 2, 200),
            make_collection_offer
        ),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(
            BOB,
            ONE_BBC,
            &enc_make(COLL_1, ONE_BBC, 1, 100),
            make_collection_offer
        ),
        Err(Error::InvalidArgument)
    );
}

#[test]
fn buyer_cannot_fill_own_offer() {
    let mut h = LedgerHost::new();
    h.init_offers(ZERO, 0);
    h.mint_nft(COLL_1, 1, BOB);
    let oid = make_offer(&mut h, BOB, COLL_1, ONE_BBC, 1, 200);
    assert_eq!(
        h.exec(BOB, 0, &enc_accept(oid, 1), prepare_accept_collection_offer),
        Err(Error::Unauthorized)
    );
}

#[test]
fn payout_split_matches_market_caps() {
    let (seller, roy, fee) = compute_payout_split(10_000, CREATOR, 10_000, FEE_RECIP, 500).unwrap();
    assert_eq!(roy, 2_500);
    assert_eq!(fee, 500);
    assert_eq!(seller, 7_000);
}

proptest! {
    #[test]
    fn solvency_holds_across_random_sequences(
        ops in prop::collection::vec((0u8..8, 0u8..4, 1u8..5, 1u64..4), 1..40)
    ) {
        let mut h = LedgerHost::new();
        h.init_offers(FEE_RECIP, 50);
        h.mint_nft(COLL_1, 1, ALICE);
        h.mint_nft(COLL_1, 2, CAROL);
        h.mint_nft(COLL_1, 3, DAVE);
        let actors = [ALICE, BOB, CAROL, DAVE];
        let mut next_oid = 0u64;
        for (op, actor_idx, bbc_mult, item_id) in ops {
            let actor = actors[usize::from(actor_idx)];
            let price = u128::from(bbc_mult) * ONE_BBC;
            match op {
                0 => {
                    if let Ok(ret) = h.exec(
                        actor,
                        price,
                        &enc_make(COLL_1, price, 1, h.height + 40),
                        make_collection_offer,
                    ) {
                        next_oid = u64::from_le_bytes(ret.try_into().unwrap());
                    }
                }
                1 if next_oid > 0 => {
                    let _ = h.exec(actor, 0, &next_oid.to_le_bytes(), cancel_collection_offer);
                }
                2 if next_oid > 0 => {
                    if h.exec(actor, 0, &enc_accept(next_oid, item_id), prepare_accept_collection_offer).is_ok() {
                        let _ = h.native_transfer_nft(actor, COLL_1, item_id, CONTRACT);
                    }
                }
                3 if next_oid > 0 => {
                    let _ = h.exec(actor, 0, &enc_accept(next_oid, item_id), finalize_accept_collection_offer);
                }
                4 => {
                    let _ = h.exec(actor, 0, &enc_reclaim(COLL_1, item_id), cancel_collection_offer_intent);
                }
                5 => {
                    let _ = h.exec(actor, 0, &[], withdraw);
                    let _ = h.exec(CREATOR, 0, &[], withdraw);
                    let _ = h.exec(FEE_RECIP, 0, &[], withdraw);
                }
                6 => {
                    h.height = h.height.saturating_add(20);
                }
                _ => {
                    if let Ok(ret) = h.exec(
                        actor,
                        price * 2,
                        &enc_make(COLL_1, price, 2, h.height + 40),
                        make_collection_offer,
                    ) {
                        next_oid = u64::from_le_bytes(ret.try_into().unwrap());
                    }
                }
            }
            h.assert_invariants();
        }
        let _ = BigUint::from(h.bbc_of(CONTRACT));
    }
}
