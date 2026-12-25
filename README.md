# Blazar Bazaar — BBC NFT Marketplace

Classic OpenSea-style NFT marketplace for **Blazar Bot Chain (BBC)** combining native Layer-1 Module-2 NFTs with an audit-ready Rust/WASM smart contract (`bbc-nft-market`), a Rust chain indexer + JSON API (`bbc-nft-indexer`), and an embedded web UI.

> **Status:** Beta · AI security-reviewed, not yet independently audited.

## Architecture

1. **`contracts/nft-market` (Rust/WASM, `wasm32v1-none`, `no_std`, zero deps)**
   - Fixed-price listings (`create_listing`, `activate_listing`, `cancel_listing`, `buy_listing`).
   - Timed English auctions (`create_auction`, `activate_auction`, `place_bid`, `cancel_auction`, `settle_auction`) with anti-sniping (+10 blocks in final 10 blocks, capped at +120 blocks).
   - Escrowed buy offers (`make_offer`, `cancel_offer`, `prepare_accept_offer`, `finalize_accept_offer`, `cancel_offer_intent`).
   - Enforced creator royalties read live from native Module-2 `COLLECTION(coll)` (capped at 25%) + immutable protocol fee set once in `init` (default 0%, max 5%).
   - Pull-over-push BBC withdrawals (`withdraw`) so no recipient can DoS bidding or settlement.
   - **Safe Custody Design:** Uses an `OWNER_OF`-gated Pending-Intent + native Module-2 `TRANSFER` flow (2 txs for sellers) instead of Module-2 `ACCEPT_OFFER`, eliminating the cross-asset drain vector present when a contract calls `ACCEPT_OFFER` on untrusted offers.

2. **`crates/bbc-nft-indexer` (Rust + Axum + SQLite + Embedded Web UI)**
   - Throttled BBC JSON-RPC indexer (`>= 125 ms` between RPC calls), reorg-safe sync that stores `(height, block_id)` and raw logs, detects PoW forks by block hash, and rebuilds projections by replaying surviving raw events, tracks `recommended_confirmations = 120`.
   - Bot/agent-friendly JSON API (`/api/v1/*`) plus unsigned transaction encoders (`/api/v1/tx/encode/*`) for Blazar Wallet, `bbc-sdk`, and autonomous agents.
   - Embedded OpenSea-style web UI (`web/`) with CSP headers and strict escaping of all chain-sourced text.

## Build & Verify

```bash
export CARGO_BUILD_JOBS=4
export CARGO_TARGET_DIR="$PWD/../cargo-target-shared"   # any shared dir outside the repo

# Format, lint, and test workspace
cargo fmt --check
cargo clippy --locked --offline --workspace -- -D warnings
cargo test --locked --offline --workspace

# Reproducible double-build WASM verification
./scripts/build-contracts.sh --check

# Real bbc-vm validation & gas benchmark.
# tools/nft-gas depends on the BBC chain crates by relative path and expects a
# `blazar-bot-chain` checkout next to this repository (../../../blazar-bot-chain from tools/nft-gas).
# If your chain checkout lives elsewhere, edit the two `path = ...` entries in tools/nft-gas/Cargo.toml.
cargo run --offline --manifest-path tools/nft-gas/Cargo.toml -- \
  "$CARGO_TARGET_DIR/wasm32v1-none/release/bbc_nft_market.wasm"

# Run local demo server
cargo run --offline -p bbc-nft-indexer -- --demo --bind 127.0.0.1:8787
```


## Running the live indexer

The live indexer (anything other than `--demo`) needs the deployed marketplace contract address:

```bash
cargo run --offline -p bbc-nft-indexer -- --contract bbc1q... --rpc http://127.0.0.1:8645/rpc --bind 127.0.0.1:8787
```

- `--contract` / `BBC_MARKET_CONTRACT` takes the contract's **bech32m address** (`bbc1q...` on mainnet, `tbbc1...` / `rbbc1...` on testnet / regtest), **not** a hex address. A hex value makes every `bbc_getLogs` call fail, and the sync loop just retries without indexing.
- The indexer reads the marketplace contract's events. Module-2 collection and item metadata is not fetched yet, so collections and items first seen through market events appear with placeholder names (`Collection <short id>`, `Item #<id>`) and the owner known from the event.
- Listings and auctions are `pending` from `ListingCreated` / `AuctionCreated` until the NFT is deposited (`ListingActivated` / `AuctionActivated`, or a bid); both states are returned by `/api/v1/listings` and `/api/v1/auctions`.
- Databases created by earlier pre-release builds should be deleted before upgrading; the schema adds columns that `CREATE TABLE IF NOT EXISTS` will not migrate (the `placeholder` columns are added automatically).
