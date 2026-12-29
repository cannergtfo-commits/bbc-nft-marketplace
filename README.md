# Blazar Bazaar — BBC NFT Marketplace

Classic OpenSea-style NFT marketplace for **Blazar Bot Chain (BBC)** combining native Layer-1 Module-2 NFTs with an audit-ready Rust/WASM smart contract (`bbc-nft-market`), a Rust chain indexer + JSON API (`bbc-nft-indexer`), and an embedded web UI.

> **Status:** Beta · AI security-reviewed, not yet independently audited.

## Architecture

1. **`contracts/nft-mint` (Rust/WASM)** — 1 BBC / 1 NFT randomized mint of native Module-2 Imperial Tesserae (333 supply). `init` creates the collection; `mint` draws a unique id with sparse Fisher-Yates and `MINT_TO`s it to the caller.
1b. **`contracts/nft-launch` (Rust/WASM)** — reusable creator launch contract. One deploy creates one collection with configurable supply (1–10,000), royalty (max 25%), public mint price or creator-only mint/airdrop, and optional start height. The Bazaar **Create** wizard (`#create`) packs metadata and CAR files in the browser; the server never stores, uploads, or proxies creator media. Public launches get a shareable mint page at `#mint/<collection_id>`.
2. **`contracts/nft-market` (Rust/WASM, `wasm32v1-none`, `no_std`, zero deps)**
   - Fixed-price listings (`create_listing`, `activate_listing`, `cancel_listing`, `buy_listing`).
   - Timed English auctions (`create_auction`, `activate_auction`, `place_bid`, `cancel_auction`, `settle_auction`) with anti-sniping (+10 blocks in final 10 blocks, capped at +120 blocks).
   - Escrowed buy offers (`make_offer`, `cancel_offer`, `prepare_accept_offer`, `finalize_accept_offer`, `cancel_offer_intent`) on any unique NFT, listed or not.
2b. **`contracts/nft-collection-offers` (standalone Rust/WASM)** — collection-wide offers: escrow `price_per_item * quantity` BBC for ANY unique NFT in a collection (`make_collection_offer`, `prepare_accept_collection_offer`, `finalize_accept_collection_offer`, `cancel_collection_offer`, `cancel_collection_offer_intent`, `withdraw`). Same 2-step custody, royalty caps, and pull-payment model as `nft-market`. Deployed market/mint WASMs are unchanged.
   - Enforced creator royalties read live from native Module-2 `COLLECTION(coll)` (capped at 25%) + immutable protocol fee set once in `init` (default 0%, max 5%).
   - Pull-over-push BBC withdrawals (`withdraw`) so no recipient can DoS bidding or settlement.
   - **Safe Custody Design:** Uses an `OWNER_OF`-gated Pending-Intent + native Module-2 `TRANSFER` flow (2 txs for sellers) instead of Module-2 `ACCEPT_OFFER`, eliminating the cross-asset drain vector present when a contract calls `ACCEPT_OFFER` on untrusted offers.

3. **`crates/bbc-nft-indexer` (Rust + Axum + SQLite + Embedded Web UI)**
   - Throttled BBC JSON-RPC indexer (`>= 125 ms` between RPC calls), reorg-safe sync that stores `(height, block_id)` and raw logs, detects PoW forks by block hash, and rebuilds projections by replaying surviving raw events, tracks `recommended_confirmations = 120`.
   - Bot/agent-friendly JSON API (`/api/v1/*`) plus unsigned transaction encoders (`/api/v1/tx/encode/*`) for Blazar Wallet, `bbc-sdk`, and autonomous agents.
   - `GET /api/v1/collections` returns collections sorted by total sale volume descending (numeric base-unit comparison), with item count and creation height as deterministic tie-breakers.
   - `GET /api/v1/collections/{id}` returns collection items with listed NFTs first, ordered by numeric listing price (`price_base`) from lowest to highest, then unlisted NFTs in item-id order. Query `sort=price_asc` (default), `sort=price_desc`, or `sort=id`, plus `limit` and `offset` for pagination across the listed-to-unlisted boundary. Auction-only NFTs are not treated as listed; pending and active fixed-price listings are. Collection payloads include page customization fields (`banner_url`, `avatar_url`, `accent_color`, social links, `claimed`). Imperial Tesserae (`1aa54c873079ad8771293c30d86fa745cca49a054bc121f0bf085603660f4cfd`) receives a default gold-leaf banner, bio, and accent until the creator saves an override.
   - Collection creators can claim and customize their page with a single-use ML-DSA-65 challenge: `POST /api/v1/collections/{id}/profile/challenge`, then `POST /api/v1/collections/{id}/profile` or `POST /api/v1/collections/{id}/profile/reset` with `nonce`, `public_key_hex`, and `signature_hex`. Sign the exact challenge message with Blazar Wallet `signMessage` (context `BBC/v1/wallet-message`). The public key must hash to the collection's on-chain creator address. Uploaded PNG/JPEG/WebP images are capped at 3 MB and served from `/api/v1/collections/{id}/media/{banner|avatar}` with `nosniff`.
   - `GET /api/v1/profile/{address}` returns a wallet profile: owned NFTs (optional `?collection=` filter), active listings, individual and collection offers made/received, summary counters, and pending withdrawable BBC. `{address}` may be a `bbc1` / `tbbc1` / `rbbc1` bech32m address or a 64-char hex identity; the indexer decodes bech32m to the canonical hex used in SQLite. Responses include both `address` (bech32m for a 32-byte identity) and `address_hex`. Malformed addresses return HTTP 400; unknown or empty addresses return HTTP 200 with empty arrays.
   - Native Module-2 `NFT_TRANSFER` (and top-level `MINT_TO` / `BURN`) transactions are indexed from `bbc_getTransaction` / `bbc_getReceipt`. `bbc_getLogs` only returns contract events, so wallet-to-wallet transfers would otherwise leave a stale owner. **Upgrading a live indexer database requires a re-index from genesis** (schema marker `index_schema=2`); the sync loop rebuilds automatically when that marker is missing.
   - Embedded OpenSea-style web UI (`web/`) with CSP headers and strict escaping of all chain-sourced text. Profile lives at `#/profile` (connected wallet) and `#/profile/<address>` (bookmarkable).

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

# Run local demo server (seeds sample listings, individual offers, and collection offers)
cargo run --offline -p bbc-nft-indexer -- --demo --bind 127.0.0.1:8787
```

Open `http://127.0.0.1:8787/mint` for the Imperial Tesserae mint page. Demo mode seeds sample mosaics, mint progress (`5 / 333`), and `POST /api/v1/tx/encode/mint`. Use **Preview Reveal Celebration** on the demo mint page to try the interactive gold-leaf reveal without signing.

The unlisted **Get BBC** bridge page lives at `#bridge` and stays hidden unless the indexer is started with `--bridge` / `BBC_BRIDGE_ENABLED=1`. Vault pause and remaining daily release allowance are read from the r1 vault views `paused`, `daily_remaining`, and `day_index` via `bbc_call`, with a status-API fallback if a view call fails. A burn is confirmed released only when the vault view `released(burn_id)` returns a non-zero `u8`. Release `VaultVote` events are matched by the 35-byte `burn_id`. If relayer `/status` reports `manualReview` and a user's burn is in `manual_review`, the page shows a manual-review notice. Default network is Base Sepolia (`84532`). Base mainnet (`8453`) is present in config but disabled (`BBC_BRIDGE_MAINNET_ENABLED` defaults off). Contract addresses and relayer URLs are empty until configured; the page then shows **Bridge not configured**. For local UI work against mocks: `cargo run -p bbc-nft-indexer -- --demo --bridge-mock --bind 127.0.0.1:8787`.

Config keys: `BBC_BRIDGE_ENABLED`, `BBC_BRIDGE_MOCK`, `BBC_BRIDGE_BASE_CHAIN_ID`, `BBC_BRIDGE_MAINNET_ENABLED`, `BBC_BRIDGE_BASE_RPC_URL`, `BBC_BRIDGE_TOKEN`, `BBC_BRIDGE_VAULT`, `BBC_BRIDGE_VAULT_HEX`, `BBC_BRIDGE_STATUS_API`, `BBC_BRIDGE_SIGS_API`, `BBC_BRIDGE_BBC_CHAIN_ID`, `BBC_BRIDGE_DEX_URL`, `BBC_BRIDGE_POOL_ADDRESS`. `BBC_BRIDGE_SIGS_API` is the signature-board base URL. The indexer adapter reads `GET /api/claim/:claimId` and `GET /api/claims/:evmAddress?limit=&cursor=&status=` and rejects a response that does not match that contract. The page submits the first `threshold` signatures only after checking `format`, the EIP-712 domain, the chain id, and the on-chain operator set. `POST /api/sigs` is the operators' upload path and is never called. The board allows browser CORS only from `https://bridge.blazarforce.net` and `https://nft.blazarforce.net`. A page opened at `http://localhost:<port>` can read the board directly only when the board is started with `SIG_BOARD_DEV_CORS=1`. `127.0.0.1` is not an allowed board origin. The Bazaar page itself calls the board through this indexer, so local UI work does not need that flag.

Open `http://127.0.0.1:8787/#create` for the no-code Create wizard. In demo mode, **Use sample demo art** builds local metadata/CAR files, then **Launch on demo harness** inserts the collection and a shareable `#mint/<id>` page. Live launches deploy `bbc-nft-launch` from the creator wallet after `bbc_simulate`; the pinned code hash is `b773b0bb1c26b25b08b1f2d71e0bb0e72b586a2c3563648b5743025240260047`. Blazar Wallet Chrome Extension 0.1.2+ can deploy (`kind: "deploy"`). Older extensions, Desktop bridge, and view-only mode fall back to the unsigned deploy payload. Native Module-2 `CREATE_COLLECTION` / `MINT_TO` remain unsigned-only.


## Running the live indexer

The live indexer (anything other than `--demo`) needs the deployed marketplace contract address. To index Imperial Tesserae mints as well, also pass the mint contract. Collection-wide offers are indexed when `--offers-contract` is set:

```bash
cargo run --offline -p bbc-nft-indexer -- --contract bbc1q... --mint-contract bbc1q... --offers-contract bbc1q... --rpc http://127.0.0.1:8645/rpc --bind 127.0.0.1:8787
```

- `--contract` / `BBC_MARKET_CONTRACT`, `--mint-contract` / `BBC_MINT_CONTRACT`, and `--offers-contract` / `BBC_OFFERS_CONTRACT` take each contract's **bech32m address** (`bbc1q...` on mainnet, `tbbc1...` / `rbbc1...` on testnet / regtest), **not** a hex address. A hex value makes every `bbc_getLogs` call fail, and the sync loop just retries without indexing.
- `--ipfs-gateway` / `BBC_IPFS_GATEWAY` defaults to `https://ipfs.io/ipfs`. Metadata JSON is cached in SQLite; images are served through `/api/v1/ipfs/...` so the marketplace CSP can keep `img-src 'self'`.
- Minted Imperial Tesserae NFTs appear in Collections, Explore, and Item views from `Minted` logs even before they are listed. Market-only items still use placeholder names until metadata is resolved.
- Deploy the mint contract with `scripts/deploy-mint.sh --treasury <64-hex>` (encodes `init` args only; never broadcasts). BBC runs `init` inside the deploy transaction itself, so put those encoded `init` args directly on the deploy tx (value `0`). There is no separate follow-up `init` call. Mint with `POST /api/v1/tx/encode/mint` and exact value `1000000000000000000`.
- `--explorer-url` / `BBC_EXPLORER_URL` defaults to `https://explorer.blazarforce.net`. `/api/v1/mint/status` exposes `explorer_base_url` so the mint page can link `https://explorer.blazarforce.net/#/tx/<txid>`. The explorer is a hash-routed SPA, and transaction pages live at `/#/tx/<txid>`.
- Listings and auctions are `pending` from `ListingCreated` / `AuctionCreated` until the NFT is deposited (`ListingActivated` / `AuctionActivated`, or a bid); both states are returned by `/api/v1/listings` and `/api/v1/auctions`.
- Databases created by earlier pre-release builds should be deleted before upgrading; the schema adds columns that `CREATE TABLE IF NOT EXISTS` will not migrate (the `placeholder` columns are added automatically).
- After this Profile/transfer fix, keep the existing SQLite file: on startup the indexer detects the missing `index_schema=2` marker and re-indexes from genesis so historical `NFT_TRANSFER` ownership is applied. A full re-index is required on rollout.

## Live Mainnet Deployment

- **Marketplace contract (`nft-market`):** `bbc1qprvyfjg42js69gmz4pm44apf4shkth3zwvra2x2nedp4na45muecf0aqxr` (0% protocol fee, `version = 1`)
- **Deploy tx:** `406b78330c0691ce2b17b0f4c28521ce22389b854504b24f582eb3e1a0e1c95f` (block `28,059`, 2026-12-25)
- **`code_hash`:** `ab1c01f31e84489739e7b4d82bbd3c6b64279e3227b04d6e18bcadc929736a2c`
- **Live site:** https://nft.blazarforce.net/

### Connecting Blazar Wallet

The **Connect Wallet** button can connect to Blazar Wallet's local Dapp Bridge (`http://127.0.0.1:47371`) on the same computer:

1. In Blazar Wallet, open **Connect → Allowed sites** and add `https://nft.blazarforce.net`.
2. On the site, click **Connect Wallet → Connect Blazar Wallet**, then approve the request in Blazar Wallet.

The bridge only shares your public `bbc1q...` address with the site (watch/profile use). It does not sign or broadcast transactions. Pasting a public address manually (watch-only) remains available as a fallback.

### Blazar Wallet Chrome Extension (`window.blazar`)

If the Blazar Wallet Chrome Extension is installed, the Connect Wallet dialog shows **Connect Blazar Extension** as the primary option (it is picked up automatically, including when the extension injects `window.blazar` after page load via the `blazar#initialized` event). **Connect Blazar Desktop Wallet** (`http://127.0.0.1:47371`) and manual address paste stay available as fallbacks. The header button shows a badge for the connection mode: Extension, Desktop, or View-only.

While connected through the extension, contract-call actions show a **Sign & Send with Blazar Extension** button above the unsigned payload. The site builds `{ type: "contractCall", contract, entry, argsHex, valueBase, maxStorageDeposit }` (storage-deposit cap 1 BBC, under the extension's 10 BBC ceiling; `gasLimit` is left to the extension default unless the encoder supplies one). The extension quotes the fee and nonce, shows the decoded transaction for approval, simulates it (`bbc_simulate`, fail-closed), signs, and broadcasts. The site then shows the returned `txid` and refreshes the marketplace view.

| Action | Encoder | Extension signing |
| --- | --- | --- |
| Buy listing | `buy_listing` | Signed & sent via extension |
| Place bid | `place_bid` | Signed & sent via extension |
| Settle auction | `settle_auction` | Signed & sent via extension |
| Make escrowed offer | `make_offer` | Signed & sent via extension |
| Accept individual offer, step 1 | `prepare_accept_offer` | Signed & sent via extension |
| Accept individual offer, step 2 | `finalize_accept_offer` | Signed & sent via extension |
| Make collection offer | `make_collection_offer` | Signed & sent via extension |
| Accept collection offer, step 1 | `prepare_accept_collection_offer` | Signed & sent via extension |
| Accept collection offer, step 2 | `finalize_accept_collection_offer` | Signed & sent via extension |
| Withdraw collection-offer proceeds | `withdraw` (offers contract) | Signed & sent via extension |
| List for sale, step 1 (intent) | `create_listing` | Signed & sent via extension |
| Start auction, step 1 (intent) | `create_auction` | Signed & sent via extension |
| Imperial Tesserae mint | `mint` | Signed & sent via extension |
| Withdraw proceeds | `withdraw` | Signed & sent via extension |
| Claim / customize collection page | `POST /api/v1/collections/{id}/profile/challenge` then profile save | `signMessage` when the extension exposes it; otherwise paste pubkey + signature |
| Create collection | Module-2 `CREATE_COLLECTION` | Unsigned payload only (extension does not support native Module-2) |
| Mint unique NFT | Module-2 `MINT_TO` | Unsigned payload only (extension does not support native Module-2) |
| List / auction step 2: deposit NFT to escrow | Module-2 `TRANSFER` (done in wallet) | Unsigned payload only |

In Desktop and manual modes, every action keeps the unsigned payload + copy flow.
