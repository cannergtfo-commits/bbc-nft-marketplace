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
                royalty_bps: 500, // 5%
                metadata: [0x01; 32],
                name: b"Blazar Genesis".to_vec(),
            },
        );
        collections.insert(
            COLL_HIGH_ROY,
            MockCollection {
                creator: CREATOR,
                flags: 0,
                royalty_bps: 10_000, // 100% signalled; contract caps at 25%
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

    /// Execute a contract entry point with atomic rollback on Err and value transfer on entry.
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

    fn init_market(&mut self, fee_recipient: Addr, fee_bps: u16) {
        let mut args = [0u8; 34];
        args[..32].copy_from_slice(&fee_recipient);
        args[32..34].copy_from_slice(&fee_bps.to_le_bytes());
        self.exec(ALICE, 0, &args, init).unwrap();
    }

    /// Assert global BBC solvency & NFT conservation invariants.
    fn assert_invariants(&self) {
        let mut locked_bids = 0u128;
        let mut locked_offers = 0u128;
        let mut locked_withdrawals = 0u128;
        let mut locked_nfts_in_contract = 0usize;

        for (k, v) in &self.state.storage {
            if k.len() == 9 && k[0] == P_AUCTION && v.len() == AUCTION_LEN {
                let mut bid_bytes = [0u8; 16];
                bid_bytes.copy_from_slice(&v[146..162]);
                locked_bids += u128::from_le_bytes(bid_bytes);
            } else if k.len() == 9 && k[0] == P_OFFER && v.len() == OFFER_LEN {
                let mut amt_bytes = [0u8; 16];
                amt_bytes.copy_from_slice(&v[72..88]);
                locked_offers += u128::from_le_bytes(amt_bytes);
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
            locked_bids + locked_offers + locked_withdrawals,
            "BBC solvency mismatch: contract={contract_bbc} bids={locked_bids} offers={locked_offers} pending={locked_withdrawals}"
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

fn enc_listing_args(coll: Addr, id: u64, price: u128) -> [u8; 56] {
    let mut b = [0u8; 56];
    b[..32].copy_from_slice(&coll);
    b[32..40].copy_from_slice(&id.to_le_bytes());
    b[40..56].copy_from_slice(&price.to_le_bytes());
    b
}

fn enc_auction_args(
    coll: Addr,
    id: u64,
    reserve: u128,
    min_inc_bps: u16,
    start: u64,
    end: u64,
) -> [u8; 74] {
    let mut b = [0u8; 74];
    b[..32].copy_from_slice(&coll);
    b[32..40].copy_from_slice(&id.to_le_bytes());
    b[40..56].copy_from_slice(&reserve.to_le_bytes());
    b[56..58].copy_from_slice(&min_inc_bps.to_le_bytes());
    b[58..66].copy_from_slice(&start.to_le_bytes());
    b[66..74].copy_from_slice(&end.to_le_bytes());
    b
}

fn enc_offer_args(coll: Addr, id: u64, expires_at: u64) -> [u8; 48] {
    let mut b = [0u8; 48];
    b[..32].copy_from_slice(&coll);
    b[32..40].copy_from_slice(&id.to_le_bytes());
    b[40..48].copy_from_slice(&expires_at.to_le_bytes());
    b
}

// ---------------------------------------------------------------------------
// Core lifecycle unit tests
// ---------------------------------------------------------------------------

#[test]
fn init_and_config_views() {
    let mut h = LedgerHost::new();
    // Fee > MAX_FEE_BPS rejected
    let mut bad = [0u8; 34];
    bad[..32].copy_from_slice(&FEE_RECIP);
    bad[32..34].copy_from_slice(&(MAX_FEE_BPS + 1).to_le_bytes());
    assert_eq!(h.exec(ALICE, 0, &bad, init), Err(Error::InvalidArgument));

    // Zero fee_recipient with fee_bps > 0 rejected
    let mut bad_zero = [0u8; 34];
    bad_zero[32..34].copy_from_slice(&100u16.to_le_bytes());
    assert_eq!(
        h.exec(ALICE, 0, &bad_zero, init),
        Err(Error::InvalidArgument)
    );

    // 0% fee with zero recipient succeeds
    h.init_market(ZERO, 0);
    // Double init rejected
    let zero_cfg = [0u8; 34];
    assert_eq!(h.exec(ALICE, 0, &zero_cfg, init), Err(Error::AlreadyExists));

    let ver = h.exec(BOB, 0, &[], version).unwrap();
    assert_eq!(u32::from_le_bytes(ver.try_into().unwrap()), VERSION);
    let cfg = h.exec(BOB, 0, &[], config).unwrap();
    assert_eq!(cfg, zero_cfg);
    h.assert_invariants();
}

#[test]
fn fixed_listing_full_lifecycle_with_royalty_and_fee() {
    let mut h = LedgerHost::new();
    h.init_market(FEE_RECIP, 200); // 2% protocol fee
    h.mint_nft(COLL_1, 1, ALICE);

    let price = 10 * ONE_BBC;
    let id_bytes = h
        .exec(
            ALICE,
            0,
            &enc_listing_args(COLL_1, 1, price),
            create_listing,
        )
        .unwrap();
    let lid = u64::from_le_bytes(id_bytes.try_into().unwrap());
    assert_eq!(lid, 1);

    // Cannot buy before NFT is deposited
    assert_eq!(
        h.exec(BOB, price, &lid.to_le_bytes(), buy_listing),
        Err(Error::InvalidState)
    );

    // Deposit NFT natively
    h.native_transfer_nft(ALICE, COLL_1, 1, CONTRACT).unwrap();
    h.exec(ALICE, 0, &lid.to_le_bytes(), activate_listing)
        .unwrap();

    // Wrong price rejected
    assert_eq!(
        h.exec(BOB, price - 1, &lid.to_le_bytes(), buy_listing),
        Err(Error::InvalidArgument)
    );

    // Buy at exact price
    h.exec(BOB, price, &lid.to_le_bytes(), buy_listing).unwrap();
    assert_eq!(h.owner_of(COLL_1, 1), Some(BOB));
    h.assert_invariants();

    // Check pull balances: 5% royalty (0.5 BBC), 2% fee (0.2 BBC), 93% seller (9.3 BBC)
    let roy = price * 500 / 10_000;
    let fee = price * 200 / 10_000;
    let seller_net = price - roy - fee;
    assert_eq!(
        u128::from_le_bytes(
            h.exec(ALICE, 0, &ALICE, pending_balance)
                .unwrap()
                .try_into()
                .unwrap()
        ),
        seller_net
    );
    assert_eq!(
        u128::from_le_bytes(
            h.exec(CREATOR, 0, &CREATOR, pending_balance)
                .unwrap()
                .try_into()
                .unwrap()
        ),
        roy
    );
    assert_eq!(
        u128::from_le_bytes(
            h.exec(FEE_RECIP, 0, &FEE_RECIP, pending_balance)
                .unwrap()
                .try_into()
                .unwrap()
        ),
        fee
    );

    // Withdraw all three
    let a_before = h.bbc_of(ALICE);
    h.exec(ALICE, 0, &[], withdraw).unwrap();
    assert_eq!(h.bbc_of(ALICE), a_before + seller_net);

    h.exec(CREATOR, 0, &[], withdraw).unwrap();
    h.exec(FEE_RECIP, 0, &[], withdraw).unwrap();
    assert_eq!(h.bbc_of(CONTRACT), 0);
    h.assert_invariants();
}

#[test]
fn listing_auto_activates_on_buy_and_cancel_returns_nft() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 7, ALICE);
    h.mint_nft(COLL_1, 8, ALICE);

    // 2-tx UX: create_listing -> TRANSFER -> buy_listing directly
    let lid = u64::from_le_bytes(
        h.exec(
            ALICE,
            0,
            &enc_listing_args(COLL_1, 7, 2 * ONE_BBC),
            create_listing,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(ALICE, COLL_1, 7, CONTRACT).unwrap();
    h.exec(BOB, 2 * ONE_BBC, &lid.to_le_bytes(), buy_listing)
        .unwrap();
    assert_eq!(h.owner_of(COLL_1, 7), Some(BOB));

    // Cancel after deposit returns NFT to seller
    let lid2 = u64::from_le_bytes(
        h.exec(
            ALICE,
            0,
            &enc_listing_args(COLL_1, 8, 2 * ONE_BBC),
            create_listing,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(ALICE, COLL_1, 8, CONTRACT).unwrap();
    h.exec(ALICE, 0, &lid2.to_le_bytes(), cancel_listing)
        .unwrap();
    assert_eq!(h.owner_of(COLL_1, 8), Some(ALICE));
    h.assert_invariants();
}

#[test]
fn auction_bidding_outbid_refund_snipe_and_settle() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 10, ALICE);

    let aid = u64::from_le_bytes(
        h.exec(
            ALICE,
            0,
            &enc_auction_args(COLL_1, 10, ONE_BBC, 500, 0, 120),
            create_auction,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(ALICE, COLL_1, 10, CONTRACT).unwrap();

    // First bid at reserve
    h.exec(BOB, ONE_BBC, &aid.to_le_bytes(), place_bid).unwrap();
    // Seller can no longer cancel once a bid exists
    assert_eq!(
        h.exec(ALICE, 0, &aid.to_le_bytes(), cancel_auction),
        Err(Error::InvalidState)
    );

    // Bid below 5% increment fails
    assert_eq!(
        h.exec(
            CAROL,
            ONE_BBC + ONE_BBC / 100,
            &aid.to_le_bytes(),
            place_bid
        ),
        Err(Error::Insufficient)
    );

    // Bid near end triggers anti-snipe extension (+10 blocks)
    h.height = 115;
    let bid2 = 2 * ONE_BBC;
    h.exec(CAROL, bid2, &aid.to_le_bytes(), place_bid).unwrap();
    let raw_a = h.exec(DAVE, 0, &aid.to_le_bytes(), get_auction).unwrap();
    let new_end = u64::from_le_bytes(raw_a[98..106].try_into().unwrap());
    assert_eq!(new_end, 130);

    // Bob's outbid refund is immediately withdrawable
    let bob_before = h.bbc_of(BOB);
    h.exec(BOB, 0, &[], withdraw).unwrap();
    assert_eq!(h.bbc_of(BOB), bob_before + ONE_BBC);

    // Settle permissionlessly by Dave at height 130
    h.height = 130;
    h.exec(DAVE, 0, &aid.to_le_bytes(), settle_auction).unwrap();
    assert_eq!(h.owner_of(COLL_1, 10), Some(CAROL));
    h.assert_invariants();
}

#[test]
fn auction_no_bids_returns_nft_to_seller() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 11, ALICE);

    let aid = u64::from_le_bytes(
        h.exec(
            ALICE,
            0,
            &enc_auction_args(COLL_1, 11, ONE_BBC, 500, 100, 120),
            create_auction,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(ALICE, COLL_1, 11, CONTRACT).unwrap();
    h.height = 120;
    h.exec(DAVE, 0, &aid.to_le_bytes(), settle_auction).unwrap();
    assert_eq!(h.owner_of(COLL_1, 11), Some(ALICE));
    h.assert_invariants();
}

#[test]
fn offer_lifecycle_and_reclaim_on_buyer_cancel() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 20, ALICE);
    h.mint_nft(COLL_1, 21, ALICE);

    // Happy path: make_offer -> prepare -> TRANSFER -> finalize
    let oid = u64::from_le_bytes(
        h.exec(
            BOB,
            5 * ONE_BBC,
            &enc_offer_args(COLL_1, 20, 200),
            make_offer,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.exec(ALICE, 0, &oid.to_le_bytes(), prepare_accept_offer)
        .unwrap();
    h.native_transfer_nft(ALICE, COLL_1, 20, CONTRACT).unwrap();
    h.exec(ALICE, 0, &oid.to_le_bytes(), finalize_accept_offer)
        .unwrap();
    assert_eq!(h.owner_of(COLL_1, 20), Some(BOB));
    h.assert_invariants();

    // Race-condition safety: buyer cancels after seller deposits -> seller reclaims NFT!
    let oid2 = u64::from_le_bytes(
        h.exec(
            BOB,
            3 * ONE_BBC,
            &enc_offer_args(COLL_1, 21, 200),
            make_offer,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.exec(ALICE, 0, &oid2.to_le_bytes(), prepare_accept_offer)
        .unwrap();
    h.native_transfer_nft(ALICE, COLL_1, 21, CONTRACT).unwrap();
    // Buyer cancels offer
    h.exec(BOB, 0, &oid2.to_le_bytes(), cancel_offer).unwrap();
    // Seller reclaims NFT cleanly
    let mut reclaim_args = [0u8; 40];
    reclaim_args[..32].copy_from_slice(&COLL_1);
    reclaim_args[32..40].copy_from_slice(&21u64.to_le_bytes());
    h.exec(ALICE, 0, &reclaim_args, cancel_offer_intent)
        .unwrap();
    assert_eq!(h.owner_of(COLL_1, 21), Some(ALICE));
    h.assert_invariants();
}

// ---------------------------------------------------------------------------
// Named adversarial tests
// ---------------------------------------------------------------------------

#[test]
fn adv_01_views_reject_attached_value() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    assert_eq!(h.exec(BOB, 1, &[], version), Err(Error::InvalidArgument));
    assert_eq!(h.exec(BOB, 1, &[], config), Err(Error::InvalidArgument));
    assert_eq!(
        h.exec(BOB, 1, &1u64.to_le_bytes(), get_listing),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(BOB, 1, &1u64.to_le_bytes(), get_auction),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(BOB, 1, &1u64.to_le_bytes(), get_offer),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(BOB, 1, &BOB, pending_balance),
        Err(Error::InvalidArgument)
    );
    assert_eq!(h.bbc_of(CONTRACT), 0);
}

#[test]
fn adv_02_royalty_cap_prevents_underflow_at_100pct() {
    let mut h = LedgerHost::new();
    h.init_market(FEE_RECIP, MAX_FEE_BPS); // 5% fee
    h.mint_nft(COLL_HIGH_ROY, 1, ALICE); // 100% signalled royalty

    let price = 10 * ONE_BBC;
    let lid = u64::from_le_bytes(
        h.exec(
            ALICE,
            0,
            &enc_listing_args(COLL_HIGH_ROY, 1, price),
            create_listing,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(ALICE, COLL_HIGH_ROY, 1, CONTRACT)
        .unwrap();
    h.exec(BOB, price, &lid.to_le_bytes(), buy_listing).unwrap();

    // Capped at 25% royalty + 5% fee = 30%, seller receives 70%
    let creator_bal = u128::from_le_bytes(
        h.exec(CREATOR, 0, &CREATOR, pending_balance)
            .unwrap()
            .try_into()
            .unwrap(),
    );
    let seller_bal = u128::from_le_bytes(
        h.exec(ALICE, 0, &ALICE, pending_balance)
            .unwrap()
            .try_into()
            .unwrap(),
    );
    assert_eq!(creator_bal, price * 2500 / 10_000);
    assert_eq!(seller_bal, price * 7000 / 10_000);
    h.assert_invariants();
}

#[test]
fn adv_03_dust_price_and_max_price_rejected() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 1, ALICE);
    assert_eq!(
        h.exec(ALICE, 0, &enc_listing_args(COLL_1, 1, 0), create_listing),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(
            ALICE,
            0,
            &enc_listing_args(COLL_1, 1, MIN_PRICE - 1),
            create_listing
        ),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(
            ALICE,
            0,
            &enc_listing_args(COLL_1, 1, MAX_PRICE + 1),
            create_listing
        ),
        Err(Error::InvalidArgument)
    );
}

#[test]
fn adv_04_self_buy_self_bid_self_outbid_rejected() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 1, ALICE);
    h.mint_nft(COLL_1, 2, ALICE);

    let lid = u64::from_le_bytes(
        h.exec(
            ALICE,
            0,
            &enc_listing_args(COLL_1, 1, ONE_BBC),
            create_listing,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(ALICE, COLL_1, 1, CONTRACT).unwrap();
    assert_eq!(
        h.exec(ALICE, ONE_BBC, &lid.to_le_bytes(), buy_listing),
        Err(Error::Unauthorized)
    );

    let aid = u64::from_le_bytes(
        h.exec(
            ALICE,
            0,
            &enc_auction_args(COLL_1, 2, ONE_BBC, 500, 100, 150),
            create_auction,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(ALICE, COLL_1, 2, CONTRACT).unwrap();
    assert_eq!(
        h.exec(ALICE, ONE_BBC, &aid.to_le_bytes(), place_bid),
        Err(Error::Unauthorized)
    );
    h.exec(BOB, ONE_BBC, &aid.to_le_bytes(), place_bid).unwrap();
    assert_eq!(
        h.exec(BOB, 2 * ONE_BBC, &aid.to_le_bytes(), place_bid),
        Err(Error::Unauthorized)
    );
}

#[test]
fn adv_05_snipe_extension_capped_at_120_blocks() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 1, ALICE);
    let aid = u64::from_le_bytes(
        h.exec(
            ALICE,
            0,
            &enc_auction_args(COLL_1, 1, ONE_BBC, 100, 100, 110),
            create_auction,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(ALICE, COLL_1, 1, CONTRACT).unwrap();

    let mut bid = ONE_BBC;
    for i in 0..20u64 {
        let bidder = if i % 2 == 0 { BOB } else { CAROL };
        let raw_a = h.exec(DAVE, 0, &aid.to_le_bytes(), get_auction).unwrap();
        let end_h = u64::from_le_bytes(raw_a[98..106].try_into().unwrap());
        h.height = end_h - 1;
        h.exec(bidder, bid, &aid.to_le_bytes(), place_bid).unwrap();
        bid += bid / 10;
    }
    let raw_a = h.exec(DAVE, 0, &aid.to_le_bytes(), get_auction).unwrap();
    let final_end = u64::from_le_bytes(raw_a[98..106].try_into().unwrap());
    let extended = u64::from_le_bytes(raw_a[106..114].try_into().unwrap());
    assert_eq!(extended, MAX_SNIPE_EXTENSION);
    assert_eq!(final_end, 110 + MAX_SNIPE_EXTENSION);
    h.assert_invariants();
}

#[test]
fn adv_06_double_settle_and_early_settle_rejected() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 1, ALICE);
    let aid = u64::from_le_bytes(
        h.exec(
            ALICE,
            0,
            &enc_auction_args(COLL_1, 1, ONE_BBC, 500, 100, 120),
            create_auction,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(ALICE, COLL_1, 1, CONTRACT).unwrap();
    assert_eq!(
        h.exec(DAVE, 0, &aid.to_le_bytes(), settle_auction),
        Err(Error::InvalidState)
    );
    h.height = 120;
    h.exec(DAVE, 0, &aid.to_le_bytes(), settle_auction).unwrap();
    assert_eq!(
        h.exec(DAVE, 0, &aid.to_le_bytes(), settle_auction),
        Err(Error::NotFound)
    );
}

#[test]
fn adv_07_expired_offer_cannot_be_prepared_or_finalized() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 1, ALICE);
    let oid = u64::from_le_bytes(
        h.exec(BOB, ONE_BBC, &enc_offer_args(COLL_1, 1, 110), make_offer)
            .unwrap()
            .try_into()
            .unwrap(),
    );
    h.height = 111;
    assert_eq!(
        h.exec(ALICE, 0, &oid.to_le_bytes(), prepare_accept_offer),
        Err(Error::InvalidState)
    );
    // Anyone can cancel expired offer to credit buyer
    h.exec(DAVE, 0, &oid.to_le_bytes(), cancel_offer).unwrap();
    assert_eq!(
        u128::from_le_bytes(
            h.exec(BOB, 0, &BOB, pending_balance)
                .unwrap()
                .try_into()
                .unwrap()
        ),
        ONE_BBC
    );
    h.assert_invariants();
}

#[test]
fn adv_08_unauthorized_cancel_and_hijack_prevented() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 1, ALICE);
    let lid = u64::from_le_bytes(
        h.exec(
            ALICE,
            0,
            &enc_listing_args(COLL_1, 1, ONE_BBC),
            create_listing,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(ALICE, COLL_1, 1, CONTRACT).unwrap();

    // Attacker cannot cancel Alice's listing
    assert_eq!(
        h.exec(BOB, 0, &lid.to_le_bytes(), cancel_listing),
        Err(Error::Unauthorized)
    );
    // Attacker cannot create a competing listing for Alice's deposited NFT
    assert_eq!(
        h.exec(
            BOB,
            0,
            &enc_listing_args(COLL_1, 1, ONE_BBC),
            create_listing
        ),
        Err(Error::Unauthorized)
    );
}

#[test]
fn adv_09_exact_input_length_enforced() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    assert_eq!(h.exec(BOB, 0, &[0u8; 1], version), Err(Error::Decode));
    assert_eq!(h.exec(BOB, 0, &[0u8; 9], get_listing), Err(Error::Decode));
    assert_eq!(h.exec(BOB, 0, &[0u8; 7], get_auction), Err(Error::Decode));
    assert_eq!(
        h.exec(BOB, 0, &[0u8; 31], pending_balance),
        Err(Error::Decode)
    );
}

#[test]
fn adv_10_soulbound_and_semi_fungible_rejected() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_SOULBOUND, 1, ALICE);
    h.mint_nft(COLL_SEMI, 1, ALICE);

    assert_eq!(
        h.exec(
            ALICE,
            0,
            &enc_listing_args(COLL_SOULBOUND, 1, ONE_BBC),
            create_listing
        ),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(
            ALICE,
            0,
            &enc_listing_args(COLL_SEMI, 1, ONE_BBC),
            create_listing
        ),
        Err(Error::InvalidArgument)
    );
    assert_eq!(
        h.exec(BOB, ONE_BBC, &enc_offer_args(COLL_SEMI, 1, 200), make_offer),
        Err(Error::InvalidArgument)
    );
}

#[test]
fn adv_11_seller_equals_creator_receives_both_proceeds_and_royalty() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 99, CREATOR);

    let price = 4 * ONE_BBC;
    let lid = u64::from_le_bytes(
        h.exec(
            CREATOR,
            0,
            &enc_listing_args(COLL_1, 99, price),
            create_listing,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(CREATOR, COLL_1, 99, CONTRACT)
        .unwrap();
    h.exec(BOB, price, &lid.to_le_bytes(), buy_listing).unwrap();

    let bal = u128::from_le_bytes(
        h.exec(CREATOR, 0, &CREATOR, pending_balance)
            .unwrap()
            .try_into()
            .unwrap(),
    );
    assert_eq!(bal, price);
    h.assert_invariants();
}

#[test]
fn adv_12_stale_pending_intent_overwritten_after_native_transfer() {
    let mut h = LedgerHost::new();
    h.init_market(ZERO, 0);
    h.mint_nft(COLL_1, 50, ALICE);

    // Alice creates a pending listing, never deposits, and transfers NFT natively to Carol
    let lid1 = u64::from_le_bytes(
        h.exec(
            ALICE,
            0,
            &enc_listing_args(COLL_1, 50, ONE_BBC),
            create_listing,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    h.native_transfer_nft(ALICE, COLL_1, 50, CAROL).unwrap();

    // Carol can cleanly list the NFT, overwriting Alice's stale pending listing
    let lid2 = u64::from_le_bytes(
        h.exec(
            CAROL,
            0,
            &enc_listing_args(COLL_1, 50, 2 * ONE_BBC),
            create_listing,
        )
        .unwrap()
        .try_into()
        .unwrap(),
    );
    assert_ne!(lid1, lid2);
    assert_eq!(
        h.exec(DAVE, 0, &lid1.to_le_bytes(), get_listing),
        Err(Error::NotFound)
    );
    h.native_transfer_nft(CAROL, COLL_1, 50, CONTRACT).unwrap();
    h.exec(BOB, 2 * ONE_BBC, &lid2.to_le_bytes(), buy_listing)
        .unwrap();
    assert_eq!(h.owner_of(COLL_1, 50), Some(BOB));
    h.assert_invariants();
}

// ---------------------------------------------------------------------------
// Proptest: exact bignum payout split + stateful solvency & NFT conservation
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn prop_payout_split_matches_bignum(
        price in MIN_PRICE..=(1_000_000 * ONE_BBC),
        raw_roy in 0u16..=10_000u16,
        fee_bps in 0u16..=MAX_FEE_BPS,
        zero_creator in any::<bool>(),
        zero_fee_recip in any::<bool>(),
    ) {
        let creator = if zero_creator { ZERO } else { CREATOR };
        let recip = if zero_fee_recip { ZERO } else { FEE_RECIP };
        let (seller, roy, fee) = compute_payout_split(price, creator, raw_roy, recip, fee_bps).unwrap();

        let p = BigUint::from(price);
        let denom = BigUint::from(BPS_DENOM);
        let eff_roy = if zero_creator { 0u16 } else { raw_roy.min(MAX_ENFORCED_ROYALTY_BPS) };
        let eff_fee = if zero_fee_recip { 0u16 } else { fee_bps.min(MAX_FEE_BPS) };
        let exp_roy = (&p * BigUint::from(eff_roy)) / &denom;
        let exp_fee = (&p * BigUint::from(eff_fee)) / &denom;
        let exp_seller = &p - &exp_roy - &exp_fee;

        prop_assert_eq!(BigUint::from(roy), exp_roy);
        prop_assert_eq!(BigUint::from(fee), exp_fee);
        prop_assert_eq!(BigUint::from(seller), exp_seller);
        prop_assert_eq!(seller + roy + fee, price);
    }

    #[test]
    fn prop_state_machine_solvency_and_nft_conservation(
        ops in prop::collection::vec((0u8..9u8, 0u8..4u8, 1u64..=3u64, 1u128..=5u128), 1..40)
    ) {
        let mut h = LedgerHost::new();
        h.init_market(FEE_RECIP, 150);
        let actors = [ALICE, BOB, CAROL, DAVE];
        for id in 1u64..=3u64 {
            h.mint_nft(COLL_1, id, ALICE);
        }
        let mut next_lid = 0u64;
        let mut next_aid = 0u64;
        let mut next_oid = 0u64;

        for (op, actor_idx, item_id, bbc_mult) in ops {
            let actor = actors[usize::from(actor_idx)];
            let amount = bbc_mult * ONE_BBC;
            match op {
                0 => {
                    // create_listing + deposit if owner
                    if let Ok(ret) = h.exec(actor, 0, &enc_listing_args(COLL_1, item_id, amount), create_listing) {
                        next_lid = u64::from_le_bytes(ret.try_into().unwrap());
                        let _ = h.native_transfer_nft(actor, COLL_1, item_id, CONTRACT);
                    }
                }
                1 if next_lid > 0 => {
                    let _ = h.exec(actor, amount, &next_lid.to_le_bytes(), buy_listing);
                }
                2 if next_lid > 0 => {
                    let _ = h.exec(actor, 0, &next_lid.to_le_bytes(), cancel_listing);
                }
                3 => {
                    // create_auction + deposit
                    if let Ok(ret) = h.exec(
                        actor,
                        0,
                        &enc_auction_args(COLL_1, item_id, amount, 500, 0, h.height + 15),
                        create_auction,
                    ) {
                        next_aid = u64::from_le_bytes(ret.try_into().unwrap());
                        let _ = h.native_transfer_nft(actor, COLL_1, item_id, CONTRACT);
                    }
                }
                4 if next_aid > 0 => {
                    let _ = h.exec(actor, amount, &next_aid.to_le_bytes(), place_bid);
                }
                5 if next_aid > 0 => {
                    h.height += 20;
                    let _ = h.exec(actor, 0, &next_aid.to_le_bytes(), settle_auction);
                }
                6 => {
                    if let Ok(ret) = h.exec(actor, amount, &enc_offer_args(COLL_1, item_id, h.height + 50), make_offer) {
                        next_oid = u64::from_le_bytes(ret.try_into().unwrap());
                    }
                }
                7 if next_oid > 0 => {
                    let _ = h.exec(actor, 0, &next_oid.to_le_bytes(), cancel_offer);
                }
                8 => {
                    let _ = h.exec(actor, 0, &[], withdraw);
                    let _ = h.exec(CREATOR, 0, &[], withdraw);
                    let _ = h.exec(FEE_RECIP, 0, &[], withdraw);
                }
                _ => {}
            }
            h.assert_invariants();
        }
    }
}
