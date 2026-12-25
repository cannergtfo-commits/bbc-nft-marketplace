//! Offline validator and gas bench for bbc-nft-market on the real bbc-vm (wasmi 2.0.5).
use bbc_types::{Address, Amount, Hash32};
use bbc_vm::memory_host::MemoryHost;
use bbc_vm::{
    CallContext, CallRequest, Checkpoint, GasMeter, HostApi, Vm, VmError, VmLimits, WasmiVm,
};
use std::collections::BTreeMap;

struct NftHost {
    inner: MemoryHost,
    owners: BTreeMap<([u8; 32], u64), [u8; 32]>,
    snaps: Vec<(u64, BTreeMap<([u8; 32], u64), [u8; 32]>)>,
    creator: [u8; 32],
    royalty_bps: u16,
    reads: u64,
    writes: u64,
}

impl HostApi for NftHost {
    fn storage_get(&mut self, g: &mut GasMeter, c: &Address, k: &[u8]) -> Result<Option<Vec<u8>>, VmError> {
        self.reads += 1;
        self.inner.storage_get(g, c, k)
    }
    fn storage_set(&mut self, g: &mut GasMeter, c: &Address, k: &[u8], v: Option<&[u8]>) -> Result<(), VmError> {
        self.writes += 1;
        self.inner.storage_set(g, c, k, v)
    }
    fn transfer(&mut self, g: &mut GasMeter, f: &Address, t: &Address, a: Amount) -> Result<(), VmError> {
        self.inner.transfer(g, f, t, a)
    }
    fn emit(&mut self, g: &mut GasMeter, c: &Address, t: &Hash32, d: &[u8]) -> Result<(), VmError> {
        self.inner.emit(g, c, t, d)
    }
    fn verify_signature(&mut self, g: &mut GasMeter, s: u8, pk: &[u8], m: &[u8], c: &[u8], sig: &[u8]) -> Result<bool, VmError> {
        self.inner.verify_signature(g, s, pk, m, c, sig)
    }
    fn native_call(&mut self, _g: &mut GasMeter, caller: &Address, module: u32, method: u32, args: &[u8]) -> Result<Vec<u8>, VmError> {
        if module != 2 {
            return Err(VmError::NativeFailed);
        }
        match method {
            2 => {
                let mut coll = [0u8; 32];
                coll.copy_from_slice(&args[..32]);
                let id = u64::from_le_bytes(args[32..40].try_into().unwrap());
                let owner = *self.owners.get(&(coll, id)).ok_or(VmError::NativeFailed)?;
                Ok(owner.to_vec())
            }
            5 => {
                let mut coll = [0u8; 32];
                coll.copy_from_slice(&args[..32]);
                let id = u64::from_le_bytes(args[32..40].try_into().unwrap());
                let mut to = [0u8; 32];
                to.copy_from_slice(&args[40..72]);
                let cur = self.owners.get_mut(&(coll, id)).ok_or(VmError::NativeFailed)?;
                if *cur != caller.0 {
                    return Err(VmError::NativeFailed);
                }
                *cur = to;
                Ok(Vec::new())
            }
            14 => {
                let mut out = Vec::with_capacity(49);
                out.extend_from_slice(&1u128.to_le_bytes());
                out.extend_from_slice(&[0x55; 32]);
                out.push(0);
                Ok(out)
            }
            15 => {
                let mut out = Vec::new();
                out.extend_from_slice(&self.creator);
                out.push(0);
                out.extend_from_slice(&self.royalty_bps.to_le_bytes());
                out.extend_from_slice(&[0x01; 32]);
                out.push(6);
                out.extend_from_slice(b"Blazar");
                Ok(out)
            }
            _ => Err(VmError::NativeFailed),
        }
    }
    fn contract_code(&mut self, g: &mut GasMeter, a: &Address) -> Result<Option<Vec<u8>>, VmError> {
        self.inner.contract_code(g, a)
    }
    fn checkpoint(&mut self) -> Checkpoint {
        let cp = self.inner.checkpoint();
        self.snaps.push((cp.0, self.owners.clone()));
        cp
    }
    fn rollback(&mut self, cp: Checkpoint) {
        while let Some((id, o)) = self.snaps.pop() {
            if id == cp.0 {
                self.owners = o;
                break;
            }
        }
        self.inner.rollback(cp);
    }
    fn commit(&mut self, cp: Checkpoint) {
        while let Some((id, _)) = self.snaps.pop() {
            if id == cp.0 {
                break;
            }
        }
        self.inner.commit(cp);
    }
}

const MARKET: Address = Address([0xCC; 32]);
const ALICE: Address = Address([0xA1; 32]);
const BOB: Address = Address([0xB1; 32]);
const CAROL: Address = Address([0xC1; 32]);
const CREATOR: [u8; 32] = [0xA0; 32];
const COLL: [u8; 32] = [0x11; 32];
const ONE_BBC: u128 = 1_000_000_000_000_000_000;

fn main() {
    let path = std::env::args().nth(1).expect("usage: nft-gas <wasm>");
    let code = std::fs::read(&path).expect("read wasm");
    let limits = VmLimits::default();
    let info = bbc_vm::validate(&code, &limits).expect("bbc-vm validate FAILED");
    println!(
        "bbc-vm validate: OK (bytes={}, code_hash={}, initial_pages={}, reentrancy={:?}, entries={})",
        code.len(),
        info.code_hash.to_hex(),
        info.initial_pages,
        info.reentrancy,
        info.entries.len()
    );

    let vm = WasmiVm::new(VmLimits::default()).expect("WasmiVm::new");
    let mut inner = MemoryHost::new();
    inner.deploy(MARKET, code.clone());
    for a in [ALICE, BOB, CAROL] {
        inner.set_balance(a, 100 * ONE_BBC);
    }
    let mut owners = BTreeMap::new();
    owners.insert((COLL, 1), ALICE.0);
    owners.insert((COLL, 2), ALICE.0);
    owners.insert((COLL, 3), ALICE.0);

    let mut host = NftHost {
        inner,
        owners,
        snaps: Vec::new(),
        creator: CREATOR,
        royalty_bps: 500,
        reads: 0,
        writes: 0,
    };

    let run = |host: &mut NftHost, label: &str, caller: Address, value: u128, height: u64, entry: &str, args: Vec<u8>| -> Vec<u8> {
        if value > 0 {
            let b = host.inner.balance(&caller);
            host.inner.set_balance(caller, b - value);
            let m = host.inner.balance(&MARKET);
            host.inner.set_balance(MARKET, m + value);
        }
        let ctx = CallContext {
            caller,
            contract: MARKET,
            value: Amount(value),
            height,
            timestamp: height * 30,
            depth: 0,
        };
        let (r0, w0) = (host.reads, host.writes);
        let mut gm = GasMeter::new(10_000_000);
        let out = vm
            .call(&CallRequest { code: &code, entry, args: &args }, &ctx, host, &mut gm, &limits)
            .expect(label);
        println!("{label:<24} gas={:>8}  reads={:<2} writes={:<2}", gm.used(), host.reads - r0, host.writes - w0);
        out.output
    };

    run(&mut host, "init", ALICE, 0, 100, "init", vec![0u8; 34]);
    run(&mut host, "version", BOB, 0, 100, "version", vec![]);
    run(&mut host, "config", BOB, 0, 100, "config", vec![]);

    let mut l_args = Vec::with_capacity(56);
    l_args.extend_from_slice(&COLL);
    l_args.extend_from_slice(&1u64.to_le_bytes());
    l_args.extend_from_slice(&(5 * ONE_BBC).to_le_bytes());
    let ret = run(&mut host, "create_listing", ALICE, 0, 100, "create_listing", l_args);
    let lid = u64::from_le_bytes(ret.try_into().unwrap());

    host.owners.insert((COLL, 1), MARKET.0);
    run(&mut host, "activate_listing", ALICE, 0, 100, "activate_listing", lid.to_le_bytes().to_vec());
    run(&mut host, "buy_listing", BOB, 5 * ONE_BBC, 100, "buy_listing", lid.to_le_bytes().to_vec());

    let mut a_args = Vec::with_capacity(74);
    a_args.extend_from_slice(&COLL);
    a_args.extend_from_slice(&2u64.to_le_bytes());
    a_args.extend_from_slice(&ONE_BBC.to_le_bytes());
    a_args.extend_from_slice(&500u16.to_le_bytes());
    a_args.extend_from_slice(&0u64.to_le_bytes());
    a_args.extend_from_slice(&120u64.to_le_bytes());
    let ret = run(&mut host, "create_auction", ALICE, 0, 100, "create_auction", a_args);
    let aid = u64::from_le_bytes(ret.try_into().unwrap());

    host.owners.insert((COLL, 2), MARKET.0);
    run(&mut host, "place_bid (first)", BOB, ONE_BBC, 101, "place_bid", aid.to_le_bytes().to_vec());
    run(&mut host, "place_bid (outbid)", CAROL, 2 * ONE_BBC, 115, "place_bid", aid.to_le_bytes().to_vec());
    run(&mut host, "settle_auction", BOB, 0, 135, "settle_auction", aid.to_le_bytes().to_vec());

    let mut o_args = Vec::with_capacity(48);
    o_args.extend_from_slice(&COLL);
    o_args.extend_from_slice(&3u64.to_le_bytes());
    o_args.extend_from_slice(&200u64.to_le_bytes());
    let ret = run(&mut host, "make_offer", BOB, 3 * ONE_BBC, 135, "make_offer", o_args);
    let oid = u64::from_le_bytes(ret.try_into().unwrap());

    run(&mut host, "prepare_accept_offer", ALICE, 0, 136, "prepare_accept_offer", oid.to_le_bytes().to_vec());
    host.owners.insert((COLL, 3), MARKET.0);
    run(&mut host, "finalize_accept_offer", ALICE, 0, 137, "finalize_accept_offer", oid.to_le_bytes().to_vec());
    run(&mut host, "withdraw", ALICE, 0, 138, "withdraw", vec![]);
}
