//! Flagged BBC <-> Base bridge: config, EIP-712 r1 claims, and policy checks.
//!
//! The Get BBC page is off unless `BBC_BRIDGE_ENABLED` / `--bridge` is set.
//! Contract addresses and relayer URLs stay empty until an operator configures
//! them. Mainnet Base (8453) values may be present but stay disabled.

use crate::addr::{decode_bech32m, encode_bech32m};
use k256::ecdsa::{RecoveryId, Signature, SigningKey, VerifyingKey};
use serde::Serialize;
use sha3::{Digest, Keccak256};
use std::env;
use std::sync::{Arc, Mutex};

/// Base Sepolia. Default and only enabled EVM network.
pub const BASE_SEPOLIA_CHAIN_ID: u64 = 84_532;
/// Base mainnet. Present in config, disabled unless explicitly enabled later.
pub const BASE_MAINNET_CHAIN_ID: u64 = 8_453;
/// BBC mainnet chain id bound into the r1 claim digest.
pub const BBC_MAINNET_CHAIN_ID: u32 = 3_149_922_305;
/// 2-of-3 claim / release threshold.
pub const CLAIM_THRESHOLD: usize = 2;
/// 1 BBC in 18-decimal base units.
pub const ONE_BBC: u128 = 1_000_000_000_000_000_000;
/// Per-transaction cap on both sides.
pub const MAX_PER_TX: u128 = 100 * ONE_BBC;
/// Daily cap: vault releases (Base -> BBC) and token claims (BBC -> Base).
pub const DAILY_LIMIT: u128 = 1_000 * ONE_BBC;
/// secp256k1 curve order / 2, used to reject high-s signatures.
const SECP256K1_HALF_N: [u8; 32] = [
    0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0x5d, 0x57, 0x6e, 0x73, 0x57, 0xa4, 0x50, 0x1d, 0xdf, 0xe9, 0x2f, 0x46, 0x68, 0x1b, 0x20, 0xa0,
];

/// CLAIM-FORMAT.md r1 test vector (throwaway keys, never for a live network).
pub const TEST_VECTOR_VERIFYING_CONTRACT: &str = "0x1111111111111111111111111111111111111111";
pub const TEST_VECTOR_DOMAIN_SEPARATOR: &str =
    "0x6ed37c8e5aad6a2c52ff300ccc651ef0d69b6233506ffb14200afe93e93bb272";
pub const TEST_VECTOR_DIGEST: &str =
    "0x69d646e6120068c6a40ff7762776fe1156204fa7724d211a2931ca6f1679cb25";
pub const TEST_VECTOR_CLAIM_ID: &str =
    "0x729a52d3615aaf5465e9bc938bf65c128bdf72abd751cbe4c0c1ac724a02d3f2";

/// Runtime configuration for the unlisted Get BBC page.
#[derive(Clone, Debug)]
pub struct BridgeConfig {
    pub enabled: bool,
    pub mock: bool,
    pub mainnet_enabled: bool,
    pub base_chain_id: u64,
    pub bbc_chain_id: u32,
    pub base_rpc_url: String,
    pub token_address: String,
    pub vault_address: String,
    pub vault_hex: String,
    pub status_api: String,
    pub sigs_api: String,
    pub dex_url: String,
    pub pool_address: String,
    pub explorer_base_url: String,
}

impl Default for BridgeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mock: false,
            mainnet_enabled: false,
            base_chain_id: BASE_SEPOLIA_CHAIN_ID,
            bbc_chain_id: BBC_MAINNET_CHAIN_ID,
            base_rpc_url: String::new(),
            token_address: String::new(),
            vault_address: String::new(),
            vault_hex: String::new(),
            status_api: String::new(),
            sigs_api: String::new(),
            dex_url: String::new(),
            pool_address: String::new(),
            explorer_base_url: crate::api::DEFAULT_EXPLORER_BASE_URL.to_string(),
        }
    }
}

impl BridgeConfig {
    /// Load from environment. CLI `--bridge` / `--bridge-mock` can force flags on.
    pub fn from_env(cli_enable: bool, cli_mock: bool, explorer_base_url: String) -> Self {
        let mut cfg = Self {
            explorer_base_url,
            ..Self::default()
        };
        cfg.enabled = cli_enable || env_flag("BBC_BRIDGE_ENABLED");
        cfg.mock = cli_mock || env_flag("BBC_BRIDGE_MOCK");
        if cfg.mock {
            cfg.enabled = true;
        }
        cfg.mainnet_enabled = env_flag("BBC_BRIDGE_MAINNET_ENABLED");
        if let Ok(v) = env::var("BBC_BRIDGE_BASE_CHAIN_ID")
            && let Ok(id) = v.trim().parse::<u64>()
        {
            cfg.base_chain_id = id;
        }
        if let Ok(v) = env::var("BBC_BRIDGE_BBC_CHAIN_ID")
            && let Ok(id) = v.trim().parse::<u32>()
        {
            cfg.bbc_chain_id = id;
        }
        cfg.base_rpc_url = env_trimmed("BBC_BRIDGE_BASE_RPC_URL");
        cfg.token_address = normalize_evm_address(&env_trimmed("BBC_BRIDGE_TOKEN"));
        cfg.vault_address = env_trimmed("BBC_BRIDGE_VAULT").to_ascii_lowercase();
        cfg.vault_hex = normalize_bytes32(&env_trimmed("BBC_BRIDGE_VAULT_HEX"));
        cfg.status_api = env_trimmed("BBC_BRIDGE_STATUS_API");
        cfg.sigs_api = env_trimmed("BBC_BRIDGE_SIGS_API");
        cfg.dex_url = env_trimmed("BBC_BRIDGE_DEX_URL");
        cfg.pool_address = normalize_evm_address(&env_trimmed("BBC_BRIDGE_POOL_ADDRESS"));
        if cfg.mock {
            cfg.apply_mock_defaults();
        }
        cfg
    }

    fn apply_mock_defaults(&mut self) {
        if self.token_address.is_empty() {
            self.token_address = TEST_VECTOR_VERIFYING_CONTRACT.to_string();
        }
        if self.vault_hex.is_empty() {
            self.vault_hex =
                "0xabababababababababababababababababababababababababababababababab".to_string();
        }
        if self.vault_address.is_empty() {
            let hex_id = self.vault_hex.trim_start_matches("0x");
            if let Some(addr) = encode_bech32m("bbc", hex_id) {
                self.vault_address = addr;
            }
        }
        if self.base_rpc_url.is_empty() {
            self.base_rpc_url = "mock".to_string();
        }
        if self.status_api.is_empty() {
            self.status_api = "mock".to_string();
        }
        if self.sigs_api.is_empty() {
            self.sigs_api = "mock".to_string();
        }
    }

    /// True when the active EVM network is allowed.
    pub fn network_allowed(&self) -> bool {
        if self.base_chain_id == BASE_SEPOLIA_CHAIN_ID {
            return true;
        }
        self.base_chain_id == BASE_MAINNET_CHAIN_ID && self.mainnet_enabled
    }

    /// True when token, vault, and Base RPC (or mock) are present.
    pub fn contracts_configured(&self) -> bool {
        self.network_allowed()
            && !self.token_address.is_empty()
            && (!self.vault_address.is_empty() || !self.vault_hex.is_empty())
            && (self.mock || !self.base_rpc_url.is_empty())
    }

    /// Public JSON for the web UI. Never includes operator keys or private URLs
    /// beyond the configured public endpoints the page must call.
    pub fn public_json(&self) -> serde_json::Value {
        serde_json::json!({
            "enabled": self.enabled,
            "mock": self.mock,
            "configured": self.enabled && self.contracts_configured(),
            "networkAllowed": self.network_allowed(),
            "mainnetEnabled": self.mainnet_enabled,
            "claimFormat": "eip712-claim-v1",
            "claimThreshold": CLAIM_THRESHOLD,
            "decimals": 18,
            "maxPerTransaction": MAX_PER_TX.to_string(),
            "dailyLimit": DAILY_LIMIT.to_string(),
            "base": {
                "chainId": self.base_chain_id,
                "sepoliaChainId": BASE_SEPOLIA_CHAIN_ID,
                "mainnetChainId": BASE_MAINNET_CHAIN_ID,
                "rpcUrl": if self.mock { "/api/v1/bridge/base-rpc" } else { self.base_rpc_url.as_str() },
                "token": self.token_address,
            },
            "bbc": {
                "chainId": self.bbc_chain_id,
                "vault": self.vault_address,
                "vaultHex": self.vault_hex,
            },
            "statusApi": if self.mock { "/api/v1/bridge/status" } else { self.status_api.as_str() },
            "sigsApi": if self.mock { "/api/v1/bridge" } else { self.sigs_api.as_str() },
            "sigsReadPaths": ["/api/claims/:evmAddress", "/api/claim/:claimId"],
            "buy": {
                "dexUrl": self.dex_url,
                "poolAddress": self.pool_address,
            },
            "explorerBaseUrl": self.explorer_base_url,
            "pollIntervalMs": 15000,
        })
    }
}

fn env_flag(name: &str) -> bool {
    matches!(
        env::var(name).ok().as_deref().map(str::trim),
        Some("1" | "true" | "TRUE" | "yes" | "YES" | "on" | "ON")
    )
}

fn env_trimmed(name: &str) -> String {
    env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .unwrap_or_default()
}

/// Shared mock ledger used only when `BBC_BRIDGE_MOCK` is on.
#[derive(Clone, Default)]
pub struct MockBridge {
    inner: Arc<Mutex<MockState>>,
}

#[derive(Clone, Debug)]
struct MockState {
    paused_token: bool,
    paused_vault: bool,
    minted_today: u128,
    released_today: u128,
    next_lock_nonce: u64,
    next_burn_nonce: u64,
    locks: Vec<MockLock>,
    burns: Vec<MockBurn>,
    base_height: u64,
    bbc_height: u64,
}

impl Default for MockState {
    fn default() -> Self {
        Self {
            paused_token: false,
            paused_vault: false,
            minted_today: 100 * ONE_BBC,
            released_today: 50 * ONE_BBC,
            next_lock_nonce: 42,
            next_burn_nonce: 3,
            locks: Vec::new(),
            burns: Vec::new(),
            base_height: 20_001_200,
            bbc_height: 8_780,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
struct MockLock {
    lock_nonce: u64,
    bbc_tx_id: String,
    bbc_event_index: u32,
    to: String,
    amount: String,
    block_height: u64,
    claimed: bool,
    claimed_tx: String,
}

#[derive(Clone, Debug, Serialize)]
struct MockBurn {
    burn_nonce: u64,
    burn_id: String,
    from: String,
    bbc_to: String,
    amount: String,
    tx_hash: String,
    votes: u8,
    released: bool,
    finalized: bool,
    release_txid: String,
    release_state: String,
    receipt_status: String,
    onchain_released: bool,
    hold_manual_review: bool,
}

impl MockBridge {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_state(&self) -> Result<std::sync::MutexGuard<'_, MockState>, String> {
        self.inner
            .lock()
            .map_err(|_| "mock bridge mutex poisoned".to_string())
    }

    /// Advance mock chain heights so confirmation UI can progress.
    pub fn tick(&self) {
        if let Ok(mut g) = self.lock_state() {
            g.bbc_height = g.bbc_height.saturating_add(40);
            g.base_height = g.base_height.saturating_add(2);
            for burn in &mut g.burns {
                if burn.hold_manual_review || burn.release_state == "manual_review" {
                    burn.release_state = "manual_review".to_string();
                    continue;
                }
                if !burn.finalized {
                    burn.finalized = true;
                    burn.release_state = "pending".to_string();
                } else if burn.release_state == "pending" {
                    burn.votes = 1;
                    burn.release_state = "sent".to_string();
                    burn.receipt_status = "pending".to_string();
                    burn.release_txid =
                        "0x1616161616161616161616161616161616161616161616161616161616161616"
                            .to_string();
                } else if burn.release_state == "sent" && !burn.hold_manual_review {
                    burn.votes = 2;
                    burn.release_state = "confirmed".to_string();
                    burn.receipt_status = "success".to_string();
                    burn.released = true;
                    burn.onchain_released = true;
                } else if burn.hold_manual_review && burn.release_state != "manual_review" {
                    burn.release_state = "manual_review".to_string();
                    burn.receipt_status = String::new();
                }
            }
        }
    }

    pub fn status_json(&self, cfg: &BridgeConfig) -> serde_json::Value {
        let (paused_token, paused_vault, minted, released, bbc_height, base_height) = {
            let g = self.lock_state().ok();
            g.as_ref()
                .map(|s| {
                    (
                        s.paused_token,
                        s.paused_vault,
                        s.minted_today,
                        s.released_today,
                        s.bbc_height,
                        s.base_height,
                    )
                })
                .unwrap_or((false, false, 0, 0, 0, 0))
        };
        let mint_left = DAILY_LIMIT.saturating_sub(minted);
        let release_left = DAILY_LIMIT.saturating_sub(released);
        serde_json::json!({
            "meta": {
                "apiVersion": "1",
                "advisory": true,
                "generatedAt": "2026-12-29T07:00:00Z",
                "observedAt": "2026-12-29T06:59:58Z",
                "staleAfter": "2026-12-29T07:01:58Z",
                "complete": true,
                "warnings": []
            },
            "data": {
                "bridge": {
                    "environment": "testnet",
                    "decimals": 18,
                    "claimFormat": "eip712-claim-v1",
                    "burnIdFormat": "evm-bbc-burn-v1",
                    "claimThreshold": 2,
                    "releaseThreshold": 2,
                    "operatorCount": 3
                },
                "chains": {
                    "bbc": {
                        "chainId": cfg.bbc_chain_id,
                        "genesisId": "0xbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                        "network": "mainnet",
                        "bestHeight": bbc_height,
                        "finality": {
                            "recommendedConfirmations": 120,
                            "reorgGuardEnforced": true
                        }
                    },
                    "base": {
                        "chainId": cfg.base_chain_id,
                        "bestHeight": base_height,
                        "finalizedHeight": base_height.saturating_sub(20)
                    }
                },
                "contracts": {
                    "vault": {
                        "address": { "bech32": cfg.vault_address, "hex": cfg.vault_hex },
                        "balance": "300000000000000000000",
                        "paused": paused_vault,
                        "pauseThreshold": 2,
                        "unpauseAuthority": "2-of-3 operators"
                    },
                    "token": {
                        "address": cfg.token_address,
                        "paused": paused_token,
                        "pauseAuthority": "guardian",
                        "unpauseAuthority": "guardian"
                    }
                },
                "bridges": {
                    "bbcToBase": {
                        "maxPerTransaction": MAX_PER_TX.to_string(),
                        "daily": {
                            "day": "20816",
                            "limit": DAILY_LIMIT.to_string(),
                            "used": minted.to_string(),
                            "remaining": mint_left.to_string(),
                            "resetsAt": "2026-12-30T00:00:00Z",
                            "resetsAtHeight": null
                        },
                        "available": !paused_token && !paused_vault,
                        "blockers": []
                    },
                    "baseToBbc": {
                        "maxPerTransaction": MAX_PER_TX.to_string(),
                        "daily": {
                            "day": "3",
                            "limit": DAILY_LIMIT.to_string(),
                            "used": released.to_string(),
                            "remaining": release_left.to_string(),
                            "resetsAt": null,
                            "resetsAtHeight": 11520
                        },
                        "available": !paused_token && !paused_vault,
                        "blockers": []
                    }
                },
                "operators": {
                    "reachable": 3,
                    "total": 3,
                    "items": []
                }
            },
            "releases": self.release_records(),
            "releaseStateCounts": self.release_state_counts(),
            "recentLocks": self.recent_locks(),
            "manualReview": {
                "count": self.manual_review_count(),
                "alert": self.manual_review_count() > 0
            }
        })
    }

    fn manual_review_count(&self) -> u64 {
        manual_review_count(&serde_json::json!({
            "manualReview": self
                .lock_state()
                .ok()
                .map(|s| {
                    s.burns
                        .iter()
                        .filter(|b| b.release_state == "manual_review")
                        .count()
                })
                .unwrap_or(0)
        }))
    }

    fn release_records(&self) -> Vec<serde_json::Value> {
        self.lock_state()
            .ok()
            .map(|s| {
                s.burns
                    .iter()
                    .map(|b| {
                        serde_json::json!({
                            "burnId": b.burn_id,
                            "burnNonce": b.burn_nonce.to_string(),
                            "state": b.release_state,
                            "releaseTxids": if b.release_txid.is_empty() {
                                Vec::<String>::new()
                            } else {
                                vec![b.release_txid.clone()]
                            },
                            "receiptStatus": if b.receipt_status.is_empty() {
                                serde_json::Value::Null
                            } else {
                                serde_json::json!(b.receipt_status)
                            },
                            "submitted": release_is_done(&b.release_state),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn release_state_counts(&self) -> serde_json::Value {
        let mut counts = serde_json::json!({
            "pending": 0,
            "sent": 0,
            "confirmed": 0,
            "failed_retryable": 0,
            "final_already_released": 0,
            "manual_review": 0
        });
        if let Ok(g) = self.lock_state() {
            for burn in &g.burns {
                if let Some(n) = counts.get(&burn.release_state).and_then(|v| v.as_u64())
                    && let Some(slot) = counts.get_mut(&burn.release_state)
                {
                    *slot = serde_json::json!(n.saturating_add(1));
                }
            }
        }
        counts
    }

    fn recent_locks(&self) -> Vec<serde_json::Value> {
        self.lock_state()
            .ok()
            .map(|s| {
                s.locks
                    .iter()
                    .map(|l| {
                        serde_json::json!({
                            "txid": l.bbc_tx_id,
                            "eventIndex": l.bbc_event_index,
                            "lockNonce": l.lock_nonce.to_string(),
                            "to": l.to
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Mock vault views: `paused`, `daily_remaining`, `day_index`.
    pub fn vault_views_json(&self) -> serde_json::Value {
        let g = self.lock_state().ok();
        let paused =
            resolve_optional_bool(g.as_ref().map(|s| s.paused_vault), None).unwrap_or(false);
        let released = g.as_ref().map(|s| s.released_today).unwrap_or(0);
        let height = g.as_ref().map(|s| s.bbc_height).unwrap_or(0);
        let remaining =
            resolve_optional_u128(Some(DAILY_LIMIT.saturating_sub(released)), None).unwrap_or(0);
        serde_json::json!({
            "ok": true,
            "source": "mock-vault-views",
            "paused": paused,
            "dailyRemaining": remaining.to_string(),
            "dayIndex": height.checked_div(2_880).unwrap_or(0),
        })
    }

    pub fn vault_votes_json(&self, burn_id: &str) -> serde_json::Value {
        let votes = self
            .lock_state()
            .ok()
            .and_then(|s| {
                s.burns
                    .iter()
                    .find(|b| b.burn_id.eq_ignore_ascii_case(burn_id))
                    .map(|b| b.votes)
            })
            .unwrap_or(0);
        serde_json::json!({
            "ok": true,
            "burnId": burn_id,
            "count": votes,
            "required": 2,
            "matchedBy": "burn_id"
        })
    }

    pub fn release_check_json(&self, burn_id: &str) -> serde_json::Value {
        let onchain = self
            .lock_state()
            .ok()
            .and_then(|s| {
                s.burns
                    .iter()
                    .find(|b| b.burn_id.eq_ignore_ascii_case(burn_id))
                    .map(|b| b.onchain_released)
            })
            .unwrap_or(false);
        serde_json::json!({
            "ok": true,
            "burnId": burn_id,
            "released": onchain,
            "source": "released"
        })
    }

    pub fn record_lock(&self, to: &str, amount: u128) -> Result<serde_json::Value, String> {
        let mut g = self.lock_state()?;
        let nonce = g.next_lock_nonce;
        g.next_lock_nonce = g.next_lock_nonce.saturating_add(1);
        let tx = format!("0x{:064x}", 0x1111_u64.saturating_add(nonce));
        // Mock locks start already past the confirmation window so the claim UI can be exercised.
        let height = g.bbc_height.saturating_sub(130);
        g.locks.push(MockLock {
            lock_nonce: nonce,
            bbc_tx_id: tx.clone(),
            bbc_event_index: 0,
            to: to.to_ascii_lowercase(),
            amount: amount.to_string(),
            block_height: height,
            claimed: false,
            claimed_tx: String::new(),
        });
        Ok(serde_json::json!({
            "txid": tx.trim_start_matches("0x"),
            "lockNonce": nonce.to_string(),
            "simulation": { "ok": true, "gas_used": 185000, "fee_base": "1200000000000000" }
        }))
    }

    pub fn record_burn(
        &self,
        from: &str,
        bbc_to: &str,
        amount: u128,
    ) -> Result<serde_json::Value, String> {
        let mut g = self.lock_state()?;
        let nonce = g.next_burn_nonce;
        g.next_burn_nonce = g.next_burn_nonce.saturating_add(1);
        let tx = format!("0x{:064x}", 0xcdcd_u64.saturating_add(nonce));
        let burn_id = format!("0x{:064x}", 0xabab_u64.saturating_add(nonce));
        g.burns.push(MockBurn {
            burn_nonce: nonce,
            burn_id: burn_id.clone(),
            from: from.to_ascii_lowercase(),
            bbc_to: bbc_to.to_ascii_lowercase(),
            amount: amount.to_string(),
            tx_hash: tx.clone(),
            votes: 0,
            released: false,
            finalized: false,
            release_txid: String::new(),
            release_state: "pending".to_string(),
            receipt_status: String::new(),
            onchain_released: false,
            hold_manual_review: false,
        });
        Ok(serde_json::json!({
            "txHash": tx,
            "burnNonce": nonce.to_string(),
            "burnId": burn_id
        }))
    }

    pub fn record_claim(&self, lock_nonce: u64) -> Result<serde_json::Value, String> {
        let mut g = self.lock_state()?;
        let Some(lock) = g.locks.iter_mut().find(|l| l.lock_nonce == lock_nonce) else {
            return Err("unknown lock".to_string());
        };
        lock.claimed = true;
        lock.claimed_tx =
            "0x6666666666666666666666666666666666666666666666666666666666666666".to_string();
        Ok(serde_json::json!({
            "txHash": lock.claimed_tx,
            "lockNonce": lock_nonce.to_string()
        }))
    }

    /// Hold the latest burn for operator review. Mock only.
    pub fn hold_latest_burn_for_review(&self) -> Result<serde_json::Value, String> {
        let mut g = self.lock_state()?;
        let Some(burn) = g.burns.last_mut() else {
            return Err("no burn to review".to_string());
        };
        burn.hold_manual_review = true;
        burn.finalized = true;
        burn.release_state = "manual_review".to_string();
        burn.released = false;
        burn.onchain_released = false;
        Ok(serde_json::json!({
            "burnId": burn.burn_id,
            "releaseState": burn.release_state
        }))
    }

    pub fn locks_json(&self, cfg: &BridgeConfig) -> serde_json::Value {
        let g = self.lock_state().ok();
        let height = g.as_ref().map(|s| s.bbc_height).unwrap_or(0);
        let items: Vec<serde_json::Value> = g
            .as_ref()
            .map(|s| {
                s.locks
                    .iter()
                    .map(|l| lock_json(cfg, l, height))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        serde_json::json!({ "items": items, "nextCursor": null })
    }

    pub fn burns_json(&self) -> serde_json::Value {
        let items: Vec<serde_json::Value> = self
            .lock_state()
            .ok()
            .map(|s| s.burns.iter().map(burn_json).collect())
            .unwrap_or_default();
        serde_json::json!({ "items": items, "nextCursor": null })
    }

    pub fn board_claim_json(
        &self,
        cfg: &BridgeConfig,
        claim_id_hex: &str,
    ) -> Result<serde_json::Value, String> {
        let g = self.lock_state()?;
        let height = g.bbc_height;
        for lock in &g.locks {
            let tx = parse_bytes32(&lock.bbc_tx_id)?;
            let id = format!("0x{}", hex::encode(claim_id(&tx, lock.bbc_event_index)));
            if id.eq_ignore_ascii_case(claim_id_hex) {
                return self.board_claim_for_lock(cfg, lock, height);
            }
        }
        Err("NOT_FOUND".to_string())
    }

    pub fn board_claims_json(
        &self,
        cfg: &BridgeConfig,
        address: &str,
        limit: u64,
        cursor: Option<&str>,
        status: Option<&str>,
    ) -> Result<serde_json::Value, String> {
        let g = self.lock_state()?;
        let height = g.bbc_height;
        let mut locks: Vec<&MockLock> = g
            .locks
            .iter()
            .filter(|l| l.to.eq_ignore_ascii_case(address))
            .collect();
        locks.sort_by_key(|lock| std::cmp::Reverse(lock.lock_nonce));
        let after = cursor.and_then(|c| c.parse::<u64>().ok());
        let mut items = Vec::new();
        let mut next_cursor = serde_json::Value::Null;
        for lock in locks {
            if let Some(after_nonce) = after
                && lock.lock_nonce >= after_nonce
            {
                continue;
            }
            let claim = self.board_claim_for_lock(cfg, lock, height)?;
            if let Some(want) = status
                && claim.get("status").and_then(|v| v.as_str()) != Some(want)
            {
                continue;
            }
            if items.len() as u64 >= limit {
                next_cursor = serde_json::json!(lock.lock_nonce.saturating_add(1).to_string());
                break;
            }
            items.push(claim);
        }
        Ok(serde_json::json!({
            "address": address,
            "items": items,
            "limit": limit,
            "nextCursor": next_cursor
        }))
    }

    fn board_claim_for_lock(
        &self,
        cfg: &BridgeConfig,
        lock: &MockLock,
        bbc_height: u64,
    ) -> Result<serde_json::Value, String> {
        let token = parse_evm_address(&cfg.token_address)?;
        let vault = parse_bytes32(&cfg.vault_hex)?;
        let tx = parse_bytes32(&lock.bbc_tx_id)?;
        let to = parse_evm_address(&lock.to)?;
        let amount = lock
            .amount
            .parse::<u128>()
            .map_err(|_| "bad amount".to_string())?;
        let msg = ClaimMessage {
            bbc_chain_id: cfg.bbc_chain_id,
            bbc_vault: vault,
            bbc_tx_id: tx,
            bbc_event_index: lock.bbc_event_index,
            lock_nonce: lock.lock_nonce,
            to,
            amount,
        };
        let digest = claim_digest(cfg.base_chain_id, &token, &msg);
        let s0 = sign_digest(&test_secret_u16(0x1001), &digest)?;
        let s1 = sign_digest(&test_secret_u16(0x1002), &digest)?;
        let ops = test_operator_addresses()?;
        let sorted = verify_and_sort_claim_sigs(&digest, &[s0, s1], &ops)?;
        let current = bbc_height.saturating_sub(lock.block_height);
        let status = if lock.claimed {
            "claimed"
        } else if sorted.len() >= CLAIM_THRESHOLD {
            "ready"
        } else {
            "pending"
        };
        let sig_bytes: Vec<Vec<u8>> = sorted.iter().map(|s| s.signature.clone()).collect();
        let _ = encode_claim_call(
            &tx,
            lock.bbc_event_index,
            lock.lock_nonce,
            &to,
            amount,
            &sig_bytes,
        )?;
        let _ = encode_burn_to_bbc(&vault, amount);
        let signatures: Vec<serde_json::Value> = sorted
            .iter()
            .map(|s| {
                serde_json::json!({
                    "signer": eip55_address(&s.signer),
                    "signature": format!("0x{}", hex::encode(&s.signature))
                })
            })
            .collect();
        Ok(serde_json::json!({
            "format": BOARD_FORMAT,
            "claimId": format!("0x{}", hex::encode(claim_id(&tx, lock.bbc_event_index))),
            "bbcChainId": cfg.bbc_chain_id,
            "bbcVault": cfg.vault_hex,
            "bbcTxId": lock.bbc_tx_id,
            "bbcEventIndex": lock.bbc_event_index,
            "lockNonce": lock.lock_nonce.to_string(),
            "to": eip55_address(&to),
            "amount": lock.amount,
            "domain": {
                "name": "WrappedBBC",
                "version": "1",
                "chainId": cfg.base_chain_id,
                "verifyingContract": eip55_address(&token)
            },
            "signatures": signatures,
            "threshold": CLAIM_THRESHOLD,
            "status": status,
            "confirmations": { "current": current, "required": 120 },
            "claimedTx": if lock.claimed { serde_json::json!(lock.claimed_tx) } else { serde_json::Value::Null }
        }))
    }

    pub fn eth_call(&self, cfg: &BridgeConfig, data_hex: &str) -> Result<String, String> {
        let data =
            hex::decode(data_hex.trim_start_matches("0x")).map_err(|_| "bad data".to_string())?;
        let sel = data
            .get(..4)
            .ok_or_else(|| "missing selector".to_string())?;
        let g = self.lock_state()?;
        let word_u128 = |v: u128| format!("0x{}", hex::encode(u256_be(v)));
        let word_bool = |v: bool| word_u128(u128::from(v));
        if sel == selector("paused()") {
            return Ok(word_bool(g.paused_token));
        }
        if sel == selector("threshold()") {
            return Ok(word_u128(2));
        }
        if sel == selector("DAILY_MINT_LIMIT()") {
            return Ok(word_u128(DAILY_LIMIT));
        }
        if sel == selector("MAX_CLAIM()") || sel == selector("MAX_BURN()") {
            return Ok(word_u128(MAX_PER_TX));
        }
        if sel == selector("mintedOnDay(uint256)") {
            return Ok(word_u128(g.minted_today));
        }
        if sel == selector("balanceOf(address)") {
            return Ok(word_u128(250 * ONE_BBC));
        }
        if sel == selector("isOperator(address)") {
            let addr_word = data
                .get(4..36)
                .ok_or_else(|| "bad isOperator".to_string())?;
            let mut addr = [0u8; 20];
            addr.copy_from_slice(addr_word.get(12..).unwrap_or(&[0u8; 20]));
            let ops = test_operator_addresses()?;
            return Ok(word_bool(ops.iter().any(|o| o == &addr)));
        }
        if sel == selector("isClaimed(bytes32,uint32)") {
            let tx = data.get(4..36).ok_or_else(|| "bad isClaimed".to_string())?;
            let tx_hex = format!("0x{}", hex::encode(tx));
            let claimed = g.locks.iter().any(|l| l.bbc_tx_id == tx_hex && l.claimed);
            return Ok(word_bool(claimed));
        }
        if sel == selector("bbcChainId()") {
            return Ok(word_u128(u128::from(cfg.bbc_chain_id)));
        }
        Err("unsupported mock eth_call".to_string())
    }

    pub fn chain_ids(&self) -> (u64, u64) {
        self.lock_state()
            .ok()
            .map(|s| (s.base_height, s.bbc_height))
            .unwrap_or((0, 0))
    }
}

fn lock_json(cfg: &BridgeConfig, lock: &MockLock, best: u64) -> serde_json::Value {
    let current = best.saturating_sub(lock.block_height);
    let required = 120u64;
    let met = current >= required;
    let state = if lock.claimed {
        "claimed"
    } else if met {
        "claimable"
    } else {
        "locked"
    };
    serde_json::json!({
        "direction": "bbc_to_base",
        "lockNonce": lock.lock_nonce.to_string(),
        "state": state,
        "amount": lock.amount,
        "to": lock.to,
        "lock": {
            "txHash": lock.bbc_tx_id,
            "blockHeight": lock.block_height,
            "eventIndex": lock.bbc_event_index
        },
        "confirmations": { "current": current, "required": required, "met": met },
        "claimed": { "isClaimed": lock.claimed },
        "token": cfg.token_address
    })
}

fn burn_json(burn: &MockBurn) -> serde_json::Value {
    let state = if burn.released {
        "released"
    } else if burn.votes > 0 {
        "releasing"
    } else if burn.finalized {
        "finalized"
    } else {
        "burned"
    };
    serde_json::json!({
        "direction": "base_to_bbc",
        "burnNonce": burn.burn_nonce.to_string(),
        "burnId": burn.burn_id,
        "state": state,
        "amount": burn.amount,
        "from": burn.from,
        "bbcTo": burn.bbc_to,
        "burn": { "txHash": burn.tx_hash },
        "baseFinalized": burn.finalized,
        "releaseVotes": { "count": burn.votes, "required": 2 },
        "releaseState": burn.release_state,
        "releaseLabel": release_state_label(&burn.release_state),
        "releaseVerified": release_verified(&burn.release_state, burn.onchain_released),
        "releaseTxids": if burn.release_txid.is_empty() {
            Vec::<String>::new()
        } else {
            vec![burn.release_txid.clone()]
        },
        "receiptStatus": if burn.receipt_status.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::json!(burn.receipt_status)
        },
        "submitted": release_is_done(&burn.release_state),
        "onchainReleased": burn.onchain_released,
        "release": if release_is_done(&burn.release_state) && burn.onchain_released {
            serde_json::json!({ "transaction": { "txHash": burn.release_txid } })
        } else {
            serde_json::Value::Null
        }
    })
}

/// True only for terminal successful release states.
pub fn release_is_done(state: &str) -> bool {
    matches!(state, "confirmed" | "final_already_released")
}

/// User-facing wording for a relayer release state.
pub fn release_state_label(state: &str) -> &'static str {
    match state {
        "pending" => "Release is queued. Operators have not submitted a payout yet.",
        "sent" => "A release transaction was sent and is waiting for a BBC receipt.",
        "confirmed" => "Release confirmed on BBC.",
        "failed_retryable" => {
            "The last release attempt failed and will be retried. Your burn is still waiting."
        }
        "final_already_released" => "This burn was already released on BBC.",
        "manual_review" => {
            "This release needs operator review before BBC can be paid out. Do not burn again for the same funds."
        }
        _ => "Release state is unknown.",
    }
}

/// A burn is shown as released only when the relayer reports a terminal success
/// and the vault view `released(burn_id)` is true.
pub fn release_verified(state: &str, onchain_released: bool) -> bool {
    release_is_done(state) && onchain_released
}

/// Decode a vault view return. BBC contracts return little-endian integers.
pub fn decode_vault_paused(output_hex: &str) -> Result<bool, String> {
    let bytes = decode_view_bytes(output_hex)?;
    match bytes.len() {
        1 => Ok(bytes.first().copied().unwrap_or(0) != 0),
        8 => Ok(u64::from_le_bytes(copy_array(&bytes)?) != 0),
        _ => Err("paused view returned an unexpected length".to_string()),
    }
}

pub fn decode_vault_daily_remaining(output_hex: &str) -> Result<u128, String> {
    let bytes = decode_view_bytes(output_hex)?;
    if bytes.len() != 16 {
        return Err("daily_remaining view returned an unexpected length".to_string());
    }
    Ok(u128::from_le_bytes(copy_array(&bytes)?))
}

pub fn decode_vault_day_index(output_hex: &str) -> Result<u64, String> {
    let bytes = decode_view_bytes(output_hex)?;
    if bytes.len() != 8 {
        return Err("day_index view returned an unexpected length".to_string());
    }
    Ok(u64::from_le_bytes(copy_array(&bytes)?))
}

fn decode_view_bytes(output_hex: &str) -> Result<Vec<u8>, String> {
    let trimmed = output_hex.trim().trim_start_matches("0x");
    hex::decode(trimmed).map_err(|_| "vault view output is not hex".to_string())
}

fn copy_array<const N: usize>(bytes: &[u8]) -> Result<[u8; N], String> {
    let mut out = [0u8; N];
    let src = bytes
        .get(..N)
        .ok_or_else(|| "view output is too short".to_string())?;
    out.copy_from_slice(src);
    Ok(out)
}

/// Prefer on-chain vault views; if a view call failed, use the advisory status value.
pub fn resolve_optional_bool(onchain: Option<bool>, advisory: Option<bool>) -> Option<bool> {
    onchain.or(advisory)
}

pub fn resolve_optional_u128(onchain: Option<u128>, advisory: Option<u128>) -> Option<u128> {
    onchain.or(advisory)
}

/// Decoded `VaultVote` event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultVote {
    pub kind: u8,
    pub operator: u8,
    pub votes: u8,
    pub burn_id: Option<[u8; 32]>,
}

/// Release votes are 35 bytes and include `burn_id`. Pause/unpause votes stay 3 bytes.
pub fn decode_vault_vote(data: &[u8]) -> Result<VaultVote, String> {
    let kind = *data
        .first()
        .ok_or_else(|| "VaultVote is empty".to_string())?;
    let operator = *data
        .get(1)
        .ok_or_else(|| "VaultVote is missing operator".to_string())?;
    let votes = *data
        .get(2)
        .ok_or_else(|| "VaultVote is missing votes".to_string())?;
    if kind == 1 {
        if data.len() != 35 {
            return Err("release VaultVote must be 35 bytes".to_string());
        }
        let mut burn_id = [0u8; 32];
        let src = data
            .get(3..35)
            .ok_or_else(|| "release VaultVote missing burn_id".to_string())?;
        burn_id.copy_from_slice(src);
        Ok(VaultVote {
            kind,
            operator,
            votes,
            burn_id: Some(burn_id),
        })
    } else if data.len() == 3 {
        Ok(VaultVote {
            kind,
            operator,
            votes,
            burn_id: None,
        })
    } else {
        Err("pause VaultVote must be 3 bytes".to_string())
    }
}

/// Count release votes for one burn from `VaultVote` payloads. Pause votes are ignored.
pub fn count_release_votes(events: &[Vec<u8>], burn_id: &[u8; 32]) -> u32 {
    let mut mask = 0u8;
    for data in events {
        let Ok(vote) = decode_vault_vote(data) else {
            continue;
        };
        if vote.kind != 1 {
            continue;
        }
        if vote.burn_id.as_ref() == Some(burn_id) {
            mask |= vote.votes;
        }
    }
    mask.count_ones()
}

/// Find a lock txid and event index from relayer `recentLocks`.
pub fn find_recent_lock(
    recent: &[serde_json::Value],
    lock_nonce: &str,
    to: &str,
) -> Option<(String, u32)> {
    for item in recent {
        let nonce = item.get("lockNonce").and_then(|v| v.as_str()).unwrap_or("");
        let recipient = item.get("to").and_then(|v| v.as_str()).unwrap_or("");
        let matches_nonce = !lock_nonce.is_empty() && nonce == lock_nonce;
        let matches_to = nonce.is_empty() && !to.is_empty() && recipient.eq_ignore_ascii_case(to);
        if !matches_nonce && !matches_to {
            continue;
        }
        let txid = item
            .get("txid")
            .or_else(|| item.get("txHash"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if txid.is_empty() {
            continue;
        }
        let event_index = item
            .get("eventIndex")
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0);
        return Some((txid, event_index));
    }
    None
}

/// Keccak-256.
pub fn keccak256(data: &[u8]) -> [u8; 32] {
    let mut h = Keccak256::new();
    h.update(data);
    let out = h.finalize();
    let mut res = [0u8; 32];
    res.copy_from_slice(out.as_slice());
    res
}

fn hex32(bytes: &[u8; 32]) -> String {
    format!("0x{}", hex::encode(bytes))
}

/// Parse `0x` + 40 hex chars into 20 bytes.
pub fn parse_evm_address(raw: &str) -> Result<[u8; 20], String> {
    let trimmed = raw.trim();
    let hex_part = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex_part.len() != 40 || !hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid EVM address".to_string());
    }
    let bytes = hex::decode(hex_part).map_err(|_| "invalid EVM address".to_string())?;
    let mut out = [0u8; 20];
    if bytes.len() != 20 {
        return Err("invalid EVM address".to_string());
    }
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn normalize_evm_address(raw: &str) -> String {
    match parse_evm_address(raw) {
        Ok(b) => format!("0x{}", hex::encode(b)),
        Err(_) => String::new(),
    }
}

/// Parse `0x` + 64 hex chars into 32 bytes.
pub fn parse_bytes32(raw: &str) -> Result<[u8; 32], String> {
    let trimmed = raw.trim();
    let hex_part = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex_part.len() != 64 || !hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid bytes32".to_string());
    }
    let bytes = hex::decode(hex_part).map_err(|_| "invalid bytes32".to_string())?;
    let mut out = [0u8; 32];
    if bytes.len() != 32 {
        return Err("invalid bytes32".to_string());
    }
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn normalize_bytes32(raw: &str) -> String {
    match parse_bytes32(raw) {
        Ok(b) => hex32(&b),
        Err(_) => String::new(),
    }
}

/// Decode a BBC bech32m address to the 32-byte identity used as `bytes32`.
pub fn bbc_address_to_bytes32(addr: &str) -> Result<[u8; 32], String> {
    let decoded = decode_bech32m(addr)?;
    parse_bytes32(&decoded.hex)
}

/// Reject a burn recipient that is empty, zero, or the vault itself.
pub fn validate_burn_recipient(bbc_to: &[u8; 32], vault: &[u8; 32]) -> Result<(), String> {
    if bbc_to == &[0u8; 32] {
        return Err("BBC recipient cannot be the zero address".to_string());
    }
    if bbc_to == vault {
        return Err("BBC recipient cannot be the vault address".to_string());
    }
    Ok(())
}

/// Direction of a user action for cap / pause checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeDirection {
    BbcToBase,
    BaseToBbc,
}

/// Fail-closed pause + cap check. `paused` / `remaining` of `None` means unknown.
pub fn check_action(
    direction: BridgeDirection,
    amount: u128,
    paused: Option<bool>,
    remaining_daily: Option<u128>,
) -> Result<(), String> {
    if amount == 0 {
        return Err("Amount must be greater than zero".to_string());
    }
    if amount > MAX_PER_TX {
        return Err("Amount exceeds the 100 BBC per-transaction cap".to_string());
    }
    match paused {
        Some(true) => {
            return Err(match direction {
                BridgeDirection::BbcToBase => {
                    "Bridge paused: vault or token pause is active".to_string()
                }
                BridgeDirection::BaseToBbc => {
                    "Bridge paused: token or vault pause is active".to_string()
                }
            });
        }
        None => return Err("Pause state is unknown; refusing to proceed".to_string()),
        Some(false) => {}
    }
    match remaining_daily {
        Some(left) if amount > left => Err(match direction {
            BridgeDirection::BbcToBase => {
                "Amount exceeds the remaining daily claim allowance on the token".to_string()
            }
            BridgeDirection::BaseToBbc => {
                "Amount exceeds the remaining daily release allowance on the vault".to_string()
            }
        }),
        None => Err("Remaining daily allowance is unknown; refusing to proceed".to_string()),
        Some(_) => Ok(()),
    }
}

fn u256_be(value: u128) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[16..].copy_from_slice(&value.to_be_bytes());
    out
}

fn u256_be_u64(value: u64) -> [u8; 32] {
    u256_be(u128::from(value))
}

fn address_word(addr: &[u8; 20]) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[12..].copy_from_slice(addr);
    out
}

/// EIP-712 domain separator for WrappedBBC.
pub fn domain_separator(chain_id: u64, verifying_contract: &[u8; 20]) -> [u8; 32] {
    let typehash = keccak256(
        b"EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)",
    );
    let name_hash = keccak256(b"WrappedBBC");
    let version_hash = keccak256(b"1");
    let mut enc = Vec::with_capacity(160);
    enc.extend_from_slice(&typehash);
    enc.extend_from_slice(&name_hash);
    enc.extend_from_slice(&version_hash);
    enc.extend_from_slice(&u256_be_u64(chain_id));
    enc.extend_from_slice(&address_word(verifying_contract));
    keccak256(&enc)
}

/// Claim fields hashed by the r1 format.
#[derive(Clone, Debug)]
pub struct ClaimMessage {
    pub bbc_chain_id: u32,
    pub bbc_vault: [u8; 32],
    pub bbc_tx_id: [u8; 32],
    pub bbc_event_index: u32,
    pub lock_nonce: u64,
    pub to: [u8; 20],
    pub amount: u128,
}

/// EIP-712 struct hash of `Claim(...)`.
pub fn claim_struct_hash(msg: &ClaimMessage) -> [u8; 32] {
    let typehash = keccak256(
        b"Claim(uint32 bbcChainId,bytes32 bbcVault,bytes32 bbcTxId,uint32 bbcEventIndex,uint64 lockNonce,address to,uint256 amount)",
    );
    let mut enc = Vec::with_capacity(256);
    enc.extend_from_slice(&typehash);
    enc.extend_from_slice(&u256_be(u128::from(msg.bbc_chain_id)));
    enc.extend_from_slice(&msg.bbc_vault);
    enc.extend_from_slice(&msg.bbc_tx_id);
    enc.extend_from_slice(&u256_be(u128::from(msg.bbc_event_index)));
    enc.extend_from_slice(&u256_be_u64(msg.lock_nonce));
    enc.extend_from_slice(&address_word(&msg.to));
    enc.extend_from_slice(&u256_be(msg.amount));
    keccak256(&enc)
}

/// EIP-712 digest: keccak256(0x1901 || domainSeparator || structHash).
pub fn claim_digest(chain_id: u64, verifying_contract: &[u8; 20], msg: &ClaimMessage) -> [u8; 32] {
    let domain = domain_separator(chain_id, verifying_contract);
    let strukt = claim_struct_hash(msg);
    let mut enc = [0u8; 66];
    enc[0] = 0x19;
    enc[1] = 0x01;
    enc[2..34].copy_from_slice(&domain);
    enc[34..].copy_from_slice(&strukt);
    keccak256(&enc)
}

/// Replay-protection key `keccak256(abi.encode(bbcTxId, bbcEventIndex))`.
pub fn claim_id(bbc_tx_id: &[u8; 32], bbc_event_index: u32) -> [u8; 32] {
    let mut enc = [0u8; 64];
    enc[..32].copy_from_slice(bbc_tx_id);
    enc[32..].copy_from_slice(&u256_be(u128::from(bbc_event_index)));
    keccak256(&enc)
}

fn eth_address_from_verifying_key(vk: &VerifyingKey) -> [u8; 20] {
    let uncompressed = vk.to_sec1_point(false);
    let bytes = uncompressed.as_bytes();
    let hash = keccak256(bytes.get(1..).unwrap_or(&[]));
    let mut addr = [0u8; 20];
    addr.copy_from_slice(hash.get(12..).unwrap_or(&[0u8; 20]));
    addr
}

fn is_high_s(s: &[u8; 32]) -> bool {
    s.as_slice() > SECP256K1_HALF_N.as_slice()
}

/// Recover the Ethereum signer of a 65-byte low-s signature over `digest`.
pub fn recover_signer(digest: &[u8; 32], signature: &[u8]) -> Result<[u8; 20], String> {
    if signature.len() != 65 {
        return Err("signature must be 65 bytes".to_string());
    }
    let rs = signature
        .get(..64)
        .ok_or_else(|| "signature must be 65 bytes".to_string())?;
    let v = *signature
        .get(64)
        .ok_or_else(|| "signature must be 65 bytes".to_string())?;
    let mut s_bytes = [0u8; 32];
    s_bytes.copy_from_slice(rs.get(32..64).unwrap_or(&[0u8; 32]));
    if is_high_s(&s_bytes) {
        return Err("signature has high-s".to_string());
    }
    let recid_byte = match v {
        27 | 28 => v.saturating_sub(27),
        0 | 1 => v,
        _ => return Err("invalid recovery id".to_string()),
    };
    let sig = Signature::from_slice(rs).map_err(|_| "invalid signature".to_string())?;
    let recid =
        RecoveryId::from_byte(recid_byte).ok_or_else(|| "invalid recovery id".to_string())?;
    let vk = VerifyingKey::recover_from_prehash(digest, &sig, recid)
        .map_err(|_| "signature recovery failed".to_string())?;
    let addr = eth_address_from_verifying_key(&vk);
    if addr == [0u8; 20] {
        return Err("recovered the zero address".to_string());
    }
    Ok(addr)
}

/// One recovered signature ready to sort.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveredSig {
    pub signer: [u8; 20],
    pub signature: Vec<u8>,
}

/// Recover valid known-operator signatures, keep exactly 2, sort ascending.
/// Extra valid signatures are ignored. Duplicates and unknown signers are dropped
/// when at least two distinct valid operators remain; otherwise the call fails.
pub fn verify_and_sort_claim_sigs(
    digest: &[u8; 32],
    signatures: &[Vec<u8>],
    operators: &[[u8; 20]],
) -> Result<Vec<RecoveredSig>, String> {
    let mut recovered = Vec::new();
    for sig in signatures {
        let Ok(signer) = recover_signer(digest, sig) else {
            continue;
        };
        if !operators.iter().any(|op| op == &signer) {
            continue;
        }
        if recovered.iter().any(|r: &RecoveredSig| r.signer == signer) {
            continue;
        }
        recovered.push(RecoveredSig {
            signer,
            signature: sig.clone(),
        });
    }
    recovered.sort_by_key(|a| a.signer);
    if recovered.len() < CLAIM_THRESHOLD {
        return Err("need at least 2 valid operator signatures".to_string());
    }
    recovered.truncate(CLAIM_THRESHOLD);
    let a = recovered.first().map(|r| r.signer);
    let b = recovered.get(1).map(|r| r.signer);
    if a >= b {
        return Err("signers are not strictly ascending".to_string());
    }
    Ok(recovered)
}

/// Signature-board claim status.
pub const BOARD_FORMAT: &str = "eip712-claim-v1";

/// One signature from `GET /api/claim/:claimId`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardSignature {
    pub signer: String,
    pub signature: String,
}

/// Exact single-claim response from the signature board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardClaim {
    pub format: String,
    pub claim_id: String,
    pub bbc_chain_id: u32,
    pub bbc_vault: String,
    pub bbc_tx_id: String,
    pub bbc_event_index: u32,
    pub lock_nonce: String,
    pub to: String,
    pub amount: String,
    pub domain_name: String,
    pub domain_version: String,
    pub domain_chain_id: u64,
    pub verifying_contract: String,
    pub signatures: Vec<BoardSignature>,
    pub threshold: u64,
    pub status: String,
    pub confirmations_current: Option<u64>,
    pub confirmations_required: u64,
    pub claimed_tx: Option<String>,
}

/// Values the UI pins before trusting a board claim.
#[derive(Clone, Debug)]
pub struct PinnedClaim {
    pub chain_id: u64,
    pub verifying_contract: String,
    pub bbc_chain_id: u32,
    pub bbc_vault: String,
}

/// Parse the signature-board error object `{error:{code,message,requestId}}`.
pub fn parse_board_error(value: &serde_json::Value) -> Result<(String, String, String), String> {
    let err = value
        .get("error")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "board error is missing error object".to_string())?;
    let code = err
        .get("code")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "board error is missing code".to_string())?;
    let message = err
        .get("message")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "board error is missing message".to_string())?;
    let request_id = err
        .get("requestId")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "board error is missing requestId".to_string())?;
    Ok((
        code.to_string(),
        message.to_string(),
        request_id.to_string(),
    ))
}

/// Parse one signature-board claim. Missing or mistyped fields are rejected.
pub fn parse_board_claim(value: &serde_json::Value) -> Result<BoardClaim, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "claim response is not an object".to_string())?;
    let format = required_str(obj, "format")?;
    if format != BOARD_FORMAT {
        return Err("claim format is not eip712-claim-v1".to_string());
    }
    let domain = obj
        .get("domain")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "claim is missing domain".to_string())?;
    let signatures = obj
        .get("signatures")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "claim is missing signatures".to_string())?;
    let mut parsed_sigs = Vec::new();
    for item in signatures {
        let sig = item
            .as_object()
            .ok_or_else(|| "signature entry is not an object".to_string())?;
        parsed_sigs.push(BoardSignature {
            signer: required_str(sig, "signer")?,
            signature: required_str(sig, "signature")?,
        });
    }
    let confirmations = obj
        .get("confirmations")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "claim is missing confirmations".to_string())?;
    let current = match confirmations.get("current") {
        Some(serde_json::Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .ok_or_else(|| "confirmations.current must be an integer or null".to_string())?,
        ),
        None => return Err("claim is missing confirmations.current".to_string()),
    };
    let claimed_tx = match obj.get("claimedTx") {
        Some(serde_json::Value::Null) => None,
        Some(v) => Some(
            v.as_str()
                .ok_or_else(|| "claimedTx must be a string or null".to_string())?
                .to_string(),
        ),
        None => return Err("claim is missing claimedTx".to_string()),
    };
    let status = required_str(obj, "status")?;
    if !matches!(status.as_str(), "pending" | "ready" | "claimed") {
        return Err("claim status is not pending, ready, or claimed".to_string());
    }
    Ok(BoardClaim {
        format,
        claim_id: required_str(obj, "claimId")?,
        bbc_chain_id: required_u32(obj, "bbcChainId")?,
        bbc_vault: required_str(obj, "bbcVault")?,
        bbc_tx_id: required_str(obj, "bbcTxId")?,
        bbc_event_index: required_u32(obj, "bbcEventIndex")?,
        lock_nonce: required_str(obj, "lockNonce")?,
        to: required_str(obj, "to")?,
        amount: required_str(obj, "amount")?,
        domain_name: required_str(domain, "name")?,
        domain_version: required_str(domain, "version")?,
        domain_chain_id: required_u64(domain, "chainId")?,
        verifying_contract: required_str(domain, "verifyingContract")?,
        signatures: parsed_sigs,
        threshold: required_u64(obj, "threshold")?,
        status,
        confirmations_current: current,
        confirmations_required: required_u64(confirmations, "required")?,
        claimed_tx,
    })
}

/// Parse `GET /api/claims/:evmAddress`.
pub fn parse_board_claims_page(
    value: &serde_json::Value,
) -> Result<(String, Vec<BoardClaim>, u64, Option<String>), String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "claims response is not an object".to_string())?;
    let address = required_str(obj, "address")?;
    let limit = required_u64(obj, "limit")?;
    let next = match obj.get("nextCursor") {
        Some(serde_json::Value::Null) => None,
        Some(v) => Some(
            v.as_str()
                .ok_or_else(|| "nextCursor must be a string or null".to_string())?
                .to_string(),
        ),
        None => return Err("claims response is missing nextCursor".to_string()),
    };
    let items = obj
        .get("items")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "claims response is missing items".to_string())?;
    let mut claims = Vec::new();
    for item in items {
        claims.push(parse_board_claim(item)?);
    }
    Ok((address, claims, limit, next))
}

/// Reject a board claim whose format, domain, or chain ids do not match the pinned deployment.
pub fn validate_board_claim(claim: &BoardClaim, pinned: &PinnedClaim) -> Result<(), String> {
    if claim.format != BOARD_FORMAT {
        return Err("claim format is not eip712-claim-v1".to_string());
    }
    if claim.domain_name != "WrappedBBC" || claim.domain_version != "1" {
        return Err("claim domain does not match WrappedBBC version 1".to_string());
    }
    if claim.domain_chain_id != pinned.chain_id {
        return Err("claim domain chain id does not match the pinned Base network".to_string());
    }
    if !claim
        .verifying_contract
        .eq_ignore_ascii_case(&pinned.verifying_contract)
    {
        return Err("claim verifying contract does not match the pinned token".to_string());
    }
    if claim.bbc_chain_id != pinned.bbc_chain_id {
        return Err("claim BBC chain id does not match the pinned chain".to_string());
    }
    if !claim.bbc_vault.eq_ignore_ascii_case(&pinned.bbc_vault) {
        return Err("claim vault does not match the pinned vault".to_string());
    }
    Ok(())
}

/// Verify board signatures and return the first `threshold` entries, still sorted by signer.
pub fn submit_board_signatures(
    claim: &BoardClaim,
    operators: &[[u8; 20]],
) -> Result<Vec<RecoveredSig>, String> {
    if claim.status != "ready" {
        return Err("claim is not ready".to_string());
    }
    let threshold = usize::try_from(claim.threshold).unwrap_or(0);
    if threshold == 0 || claim.signatures.len() < threshold {
        return Err("claim does not have threshold signatures".to_string());
    }
    let token = parse_evm_address(&claim.verifying_contract)?;
    let msg = ClaimMessage {
        bbc_chain_id: claim.bbc_chain_id,
        bbc_vault: parse_bytes32(&claim.bbc_vault)?,
        bbc_tx_id: parse_bytes32(&claim.bbc_tx_id)?,
        bbc_event_index: claim.bbc_event_index,
        lock_nonce: claim
            .lock_nonce
            .parse::<u64>()
            .map_err(|_| "lockNonce is not a uint64".to_string())?,
        to: parse_evm_address(&claim.to)?,
        amount: claim
            .amount
            .parse::<u128>()
            .map_err(|_| "amount is not base units".to_string())?,
    };
    let digest = claim_digest(claim.domain_chain_id, &token, &msg);
    let mut recovered = Vec::new();
    let mut prev: Option<[u8; 20]> = None;
    for item in &claim.signatures {
        let bytes = hex::decode(item.signature.trim_start_matches("0x"))
            .map_err(|_| "signature is not hex".to_string())?;
        let signer = recover_signer(&digest, &bytes)?;
        let listed = parse_evm_address(&item.signer)?;
        if signer != listed {
            return Err("signature signer does not match the recovered address".to_string());
        }
        if !operators.iter().any(|op| op == &signer) {
            return Err("signature is not from a known operator".to_string());
        }
        if let Some(prev_signer) = prev
            && signer <= prev_signer
        {
            return Err("board signatures are not strictly ascending by signer".to_string());
        }
        prev = Some(signer);
        recovered.push(RecoveredSig {
            signer,
            signature: bytes,
        });
    }
    recovered.truncate(threshold);
    Ok(recovered)
}

fn required_str(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<String, String> {
    obj.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("claim is missing {key}"))
}

fn required_u64(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<u64, String> {
    obj.get(key)
        .and_then(|v| v.as_u64())
        .ok_or_else(|| format!("claim is missing {key}"))
}

fn required_u32(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<u32, String> {
    let n = required_u64(obj, key)?;
    u32::try_from(n).map_err(|_| format!("{key} is out of range"))
}

/// EIP-55 checksum for a 20-byte address.
pub fn eip55_address(addr: &[u8; 20]) -> String {
    let lower = hex::encode(addr);
    let hash = keccak256(lower.as_bytes());
    let mut out = String::from("0x");
    for (i, ch) in lower.chars().enumerate() {
        let nibble = hash.get(i / 2).copied().unwrap_or(0);
        let hi = if i % 2 == 0 {
            nibble >> 4
        } else {
            nibble & 0x0f
        };
        if ch.is_ascii_alphabetic() && hi >= 8 {
            out.push(ch.to_ascii_uppercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// Read paths on the public signature board. `/api/sigs` is upload-only.
pub fn signature_board_claim_url(base: &str, claim_id_hex: &str) -> String {
    format!(
        "{}/api/claim/{}",
        base.trim().trim_end_matches('/'),
        claim_id_hex
    )
}

pub fn signature_board_claims_url(
    base: &str,
    evm_address: &str,
    limit: Option<u64>,
    cursor: Option<&str>,
    status: Option<&str>,
) -> String {
    let mut url = format!(
        "{}/api/claims/{}",
        base.trim().trim_end_matches('/'),
        evm_address
    );
    let mut parts = Vec::new();
    if let Some(limit) = limit {
        parts.push(format!("limit={limit}"));
    }
    if let Some(cursor) = cursor.filter(|s| !s.is_empty()) {
        parts.push(format!("cursor={cursor}"));
    }
    if let Some(status) = status.filter(|s| !s.is_empty()) {
        parts.push(format!("status={status}"));
    }
    if !parts.is_empty() {
        url.push('?');
        url.push_str(&parts.join("&"));
    }
    url
}

/// `manualReview` on relayer `/status` is a count, or `{count, alert}`.
pub fn manual_review_count(status: &serde_json::Value) -> u64 {
    let value = status
        .get("manualReview")
        .or_else(|| status.get("data").and_then(|d| d.get("manualReview")));
    match value {
        Some(v) if v.as_u64().is_some() => v.as_u64().unwrap_or(0),
        Some(v) => v.get("count").and_then(|c| c.as_u64()).unwrap_or(0),
        None => 0,
    }
}

pub fn decode_vault_released(output_hex: &str) -> Result<bool, String> {
    let bytes = decode_view_bytes(output_hex)?;
    if bytes.len() != 1 {
        return Err("released view returned an unexpected length".to_string());
    }
    Ok(bytes.first().copied().unwrap_or(0) != 0)
}

/// Sign a digest with a 32-byte test key. Used only by mock mode and unit tests.
pub fn sign_digest(secret: &[u8; 32], digest: &[u8; 32]) -> Result<Vec<u8>, String> {
    let key = SigningKey::from_slice(secret).map_err(|_| "invalid signing key".to_string())?;
    let (sig, recid) = key.sign_prehash_recoverable(digest);
    let mut out = sig.to_bytes().to_vec();
    out.push(recid.to_byte().saturating_add(27));
    Ok(out)
}

/// Operator addresses derived from the CLAIM-FORMAT throwaway keys 0x..1001 / 0x..1002.
pub fn test_operator_addresses() -> Result<[[u8; 20]; 2], String> {
    let a =
        SigningKey::from_slice(&test_secret_u16(0x1001)).map_err(|_| "bad test key".to_string())?;
    let b =
        SigningKey::from_slice(&test_secret_u16(0x1002)).map_err(|_| "bad test key".to_string())?;
    Ok([
        eth_address_from_verifying_key(a.verifying_key()),
        eth_address_from_verifying_key(b.verifying_key()),
    ])
}

fn test_secret_u16(n: u16) -> [u8; 32] {
    let mut k = [0u8; 32];
    let bytes = n.to_be_bytes();
    k[30] = bytes[0];
    k[31] = bytes[1];
    k
}

/// ABI-encode `burnToBBC(bytes32,uint256)`.
pub fn encode_burn_to_bbc(bbc_to: &[u8; 32], amount: u128) -> Vec<u8> {
    let selector = keccak256(b"burnToBBC(bytes32,uint256)");
    let mut out = Vec::with_capacity(68);
    out.extend_from_slice(selector.get(..4).unwrap_or(&[0u8; 4]));
    out.extend_from_slice(bbc_to);
    out.extend_from_slice(&u256_be(amount));
    out
}

/// ABI-encode `claim(bytes32,uint32,uint64,address,uint256,bytes[])` with 2 sigs.
pub fn encode_claim_call(
    bbc_tx_id: &[u8; 32],
    bbc_event_index: u32,
    lock_nonce: u64,
    to: &[u8; 20],
    amount: u128,
    sigs: &[Vec<u8>],
) -> Result<Vec<u8>, String> {
    if sigs.len() != CLAIM_THRESHOLD {
        return Err("claim requires exactly 2 signatures".to_string());
    }
    let selector = keccak256(b"claim(bytes32,uint32,uint64,address,uint256,bytes[])");
    // head: selector + 6 words; offset of sigs is 6*32 = 192
    let mut out = Vec::new();
    out.extend_from_slice(selector.get(..4).unwrap_or(&[0u8; 4]));
    out.extend_from_slice(bbc_tx_id);
    out.extend_from_slice(&u256_be(u128::from(bbc_event_index)));
    out.extend_from_slice(&u256_be_u64(lock_nonce));
    out.extend_from_slice(&address_word(to));
    out.extend_from_slice(&u256_be(amount));
    out.extend_from_slice(&u256_be(192));
    // tail: length, then offsets, then each bytes element
    out.extend_from_slice(&u256_be(sigs.len() as u128));
    // Standard ABI for bytes[]: length, then offset of each element relative to start of array data.
    let first_off = 32u128.saturating_add(32u128.saturating_mul(sigs.len() as u128));
    let mut offsets = Vec::new();
    let mut bodies = Vec::new();
    let mut running = first_off;
    for sig in sigs {
        offsets.push(running);
        let mut body = Vec::new();
        body.extend_from_slice(&u256_be(sig.len() as u128));
        body.extend_from_slice(sig);
        let rem = sig.len() % 32;
        let pad = if rem == 0 {
            0
        } else {
            32usize.saturating_sub(rem)
        };
        body.extend(std::iter::repeat_n(0u8, pad));
        running = running.saturating_add(body.len() as u128);
        bodies.push(body);
    }
    for off in offsets {
        out.extend_from_slice(&u256_be(off));
    }
    for body in bodies {
        out.extend_from_slice(&body);
    }
    Ok(out)
}

/// Confirm the r1 test vector still matches this build.
pub fn self_check() -> Result<(), String> {
    let token = parse_evm_address(TEST_VECTOR_VERIFYING_CONTRACT)?;
    let domain = domain_separator(BASE_SEPOLIA_CHAIN_ID, &token);
    if hex32(&domain) != TEST_VECTOR_DOMAIN_SEPARATOR {
        return Err("domain separator mismatch".to_string());
    }
    let msg = ClaimMessage {
        bbc_chain_id: BBC_MAINNET_CHAIN_ID,
        bbc_vault: parse_bytes32(
            "0xabababababababababababababababababababababababababababababababab",
        )?,
        bbc_tx_id: parse_bytes32(
            "0xcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd",
        )?,
        bbc_event_index: 0,
        lock_nonce: 42,
        to: parse_evm_address("0x2222222222222222222222222222222222222222")?,
        amount: 10 * ONE_BBC,
    };
    let digest = claim_digest(BASE_SEPOLIA_CHAIN_ID, &token, &msg);
    if hex32(&digest) != TEST_VECTOR_DIGEST {
        return Err("claim digest mismatch".to_string());
    }
    if hex32(&claim_id(&msg.bbc_tx_id, 0)) != TEST_VECTOR_CLAIM_ID {
        return Err("claim id mismatch".to_string());
    }
    Ok(())
}

/// Function selector helper.
pub fn selector(sig: &str) -> [u8; 4] {
    let hash = keccak256(sig.as_bytes());
    let mut out = [0u8; 4];
    out.copy_from_slice(hash.get(..4).unwrap_or(&[0u8; 4]));
    out
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]

    use super::*;

    fn vector_message() -> ClaimMessage {
        ClaimMessage {
            bbc_chain_id: BBC_MAINNET_CHAIN_ID,
            bbc_vault: parse_bytes32(
                "0xabababababababababababababababababababababababababababababababab",
            )
            .unwrap(),
            bbc_tx_id: parse_bytes32(
                "0xcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd",
            )
            .unwrap(),
            bbc_event_index: 0,
            lock_nonce: 42,
            to: parse_evm_address("0x2222222222222222222222222222222222222222").unwrap(),
            amount: 10 * ONE_BBC,
        }
    }

    fn vector_contract() -> [u8; 20] {
        parse_evm_address(TEST_VECTOR_VERIFYING_CONTRACT).unwrap()
    }

    #[test]
    fn eip712_digest_matches_claim_format_test_vector() {
        let domain = domain_separator(BASE_SEPOLIA_CHAIN_ID, &vector_contract());
        assert_eq!(hex32(&domain), TEST_VECTOR_DOMAIN_SEPARATOR);
        let digest = claim_digest(BASE_SEPOLIA_CHAIN_ID, &vector_contract(), &vector_message());
        assert_eq!(hex32(&digest), TEST_VECTOR_DIGEST);
        let id = claim_id(&vector_message().bbc_tx_id, 0);
        assert_eq!(hex32(&id), TEST_VECTOR_CLAIM_ID);
    }

    #[test]
    fn recovers_and_sorts_test_vector_signatures() {
        let digest = parse_bytes32(TEST_VECTOR_DIGEST).unwrap();
        let sig0 = hex::decode(
            "5768dc3f5f699b02177194fd742fd9576d20dc263d43fd6f7c542f74228cf81877199309f0eae6548d550b965d3419d9666990af9427cdd0a7019d386866e33c1c",
        )
        .unwrap();
        let sig1 = hex::decode(
            "9e328ae85f0ea6a540bee4d93d88c5e2e34eacc71f56010dadb404f751e327c830e998e190f5010d9d984c84b57256ad67ac6441674944a8cc7118a9b14dc68e1c",
        )
        .unwrap();
        let ops = test_operator_addresses().unwrap();
        assert_eq!(
            hex::encode(ops[0]),
            "123abaf7a75fe084f7f5bf8dd7e3e6d9e6027b3b"
        );
        assert_eq!(
            hex::encode(ops[1]),
            "9b11740ea6d46b9176b1ebb69a1672be9c2c63d8"
        );
        let recovered0 = recover_signer(&digest, &sig0).unwrap();
        let recovered1 = recover_signer(&digest, &sig1).unwrap();
        assert_eq!(recovered0, ops[0]);
        assert_eq!(recovered1, ops[1]);
        // Submit unsorted; verifier must sort strictly ascending by signer.
        let sorted =
            verify_and_sort_claim_sigs(&digest, &[sig1.clone(), sig0.clone()], &ops).unwrap();
        assert_eq!(sorted[0].signer, ops[0]);
        assert_eq!(sorted[1].signer, ops[1]);
        assert_eq!(sorted[0].signature, sig0);
        assert_eq!(sorted[1].signature, sig1);
    }

    #[test]
    fn rejects_duplicate_and_wrong_signers() {
        let digest = parse_bytes32(TEST_VECTOR_DIGEST).unwrap();
        let sig0 = hex::decode(
            "5768dc3f5f699b02177194fd742fd9576d20dc263d43fd6f7c542f74228cf81877199309f0eae6548d550b965d3419d9666990af9427cdd0a7019d386866e33c1c",
        )
        .unwrap();
        let sig1 = hex::decode(
            "9e328ae85f0ea6a540bee4d93d88c5e2e34eacc71f56010dadb404f751e327c830e998e190f5010d9d984c84b57256ad67ac6441674944a8cc7118a9b14dc68e1c",
        )
        .unwrap();
        let ops = test_operator_addresses().unwrap();
        let dup = verify_and_sort_claim_sigs(&digest, &[sig0.clone(), sig0.clone()], &ops);
        assert!(dup.unwrap_err().contains("at least 2"));
        let stranger = parse_evm_address("0x3333333333333333333333333333333333333333").unwrap();
        let wrong = verify_and_sort_claim_sigs(&digest, &[sig0, sig1], &[ops[0], stranger]);
        assert!(wrong.unwrap_err().contains("at least 2"));
        let one = verify_and_sort_claim_sigs(
            &digest,
            &[hex::decode(
                "5768dc3f5f699b02177194fd742fd9576d20dc263d43fd6f7c542f74228cf81877199309f0eae6548d550b965d3419d9666990af9427cdd0a7019d386866e33c1c",
            )
            .unwrap()],
            &ops,
        );
        assert!(one.unwrap_err().contains("at least 2"));
    }

    #[test]
    fn three_operator_signatures_select_two_sorted() {
        let digest = claim_digest(BASE_SEPOLIA_CHAIN_ID, &vector_contract(), &vector_message());
        let s0 = sign_digest(&test_secret_u16(0x1001), &digest).unwrap();
        let s1 = sign_digest(&test_secret_u16(0x1002), &digest).unwrap();
        let s2 = sign_digest(&test_secret_u16(0x1003), &digest).unwrap();
        let mut ops = test_operator_addresses().unwrap().to_vec();
        let third = {
            let key = SigningKey::from_slice(&test_secret_u16(0x1003)).unwrap();
            eth_address_from_verifying_key(key.verifying_key())
        };
        ops.push(third);
        let sorted = verify_and_sort_claim_sigs(&digest, &[s2, s1, s0], &ops).unwrap();
        assert_eq!(sorted.len(), 2);
        assert!(sorted[0].signer < sorted[1].signer);
        for item in &sorted {
            assert!(ops.iter().any(|op| op == &item.signer));
        }
    }

    fn board_test_vector() -> serde_json::Value {
        serde_json::json!({
            "format": "eip712-claim-v1",
            "claimId": "0x729a52d3615aaf5465e9bc938bf65c128bdf72abd751cbe4c0c1ac724a02d3f2",
            "bbcChainId": 3149922305u32,
            "bbcVault": "0xabababababababababababababababababababababababababababababababab",
            "bbcTxId": "0xcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd",
            "bbcEventIndex": 0,
            "lockNonce": "42",
            "to": "0x2222222222222222222222222222222222222222",
            "amount": "10000000000000000000",
            "domain": {
                "name": "WrappedBBC",
                "version": "1",
                "chainId": 84532,
                "verifyingContract": "0x1111111111111111111111111111111111111111"
            },
            "signatures": [
                {
                    "signer": "0x123ABAF7a75FE084F7F5Bf8dd7e3e6D9E6027B3b",
                    "signature": "0x5768dc3f5f699b02177194fd742fd9576d20dc263d43fd6f7c542f74228cf81877199309f0eae6548d550b965d3419d9666990af9427cdd0a7019d386866e33c1c"
                },
                {
                    "signer": "0x9B11740EA6d46b9176B1eBB69a1672BE9c2c63d8",
                    "signature": "0x9e328ae85f0ea6a540bee4d93d88c5e2e34eacc71f56010dadb404f751e327c830e998e190f5010d9d984c84b57256ad67ac6441674944a8cc7118a9b14dc68e1c"
                }
            ],
            "threshold": 2,
            "status": "ready",
            "confirmations": { "current": 120, "required": 120 },
            "claimedTx": null
        })
    }

    fn pinned_test_claim() -> PinnedClaim {
        PinnedClaim {
            chain_id: BASE_SEPOLIA_CHAIN_ID,
            verifying_contract: TEST_VECTOR_VERIFYING_CONTRACT.to_string(),
            bbc_chain_id: BBC_MAINNET_CHAIN_ID,
            bbc_vault: "0xabababababababababababababababababababababababababababababababab"
                .to_string(),
        }
    }

    #[test]
    fn signature_board_test_vector_submits_first_threshold_sigs() {
        let claim = parse_board_claim(&board_test_vector()).unwrap();
        validate_board_claim(&claim, &pinned_test_claim()).unwrap();
        let ops = test_operator_addresses().unwrap();
        assert_eq!(
            eip55_address(&ops[0]),
            "0x123ABAF7a75FE084F7F5Bf8dd7e3e6D9E6027B3b"
        );
        assert_eq!(
            eip55_address(&ops[1]),
            "0x9B11740EA6d46b9176B1eBB69a1672BE9c2c63d8"
        );
        let submitted = submit_board_signatures(&claim, &ops).unwrap();
        assert_eq!(submitted.len(), 2);
        assert!(submitted[0].signer < submitted[1].signer);
        let mut wrong_chain = board_test_vector();
        wrong_chain["domain"]["chainId"] = serde_json::json!(8453);
        let bad = parse_board_claim(&wrong_chain).unwrap();
        assert!(
            validate_board_claim(&bad, &pinned_test_claim())
                .unwrap_err()
                .contains("chain id")
        );
        let mut wrong_format = board_test_vector();
        wrong_format["format"] = serde_json::json!("other");
        assert!(parse_board_claim(&wrong_format).is_err());
        let page = parse_board_claims_page(&serde_json::json!({
            "address": "0x2222222222222222222222222222222222222222",
            "items": [],
            "limit": 20,
            "nextCursor": null
        }))
        .unwrap();
        assert!(page.1.is_empty());
        assert_eq!(page.2, 20);
        let err = parse_board_error(&serde_json::json!({
            "error": {
                "code": "NOT_FOUND",
                "message": "Claim not found.",
                "requestId": "req_7f3a9c21"
            }
        }))
        .unwrap();
        assert_eq!(err.0, "NOT_FOUND");
        let claim_url =
            signature_board_claim_url("https://bridge.blazarforce.net/", TEST_VECTOR_CLAIM_ID);
        let list_url = signature_board_claims_url(
            "https://bridge.blazarforce.net/",
            "0x2222222222222222222222222222222222222222",
            Some(20),
            None,
            Some("ready"),
        );
        assert!(claim_url.ends_with(&format!("/api/claim/{TEST_VECTOR_CLAIM_ID}")));
        assert!(list_url.contains(
            "/api/claims/0x2222222222222222222222222222222222222222?limit=20&status=ready"
        ));
        assert!(!claim_url.contains("/api/sigs"));
        assert!(!list_url.contains("/api/sigs"));
    }

    #[test]
    fn three_board_signatures_submit_the_first_threshold() {
        let mut value = board_test_vector();
        let digest = claim_digest(BASE_SEPOLIA_CHAIN_ID, &vector_contract(), &vector_message());
        let third = sign_digest(&test_secret_u16(0x1003), &digest).unwrap();
        let third_addr = {
            let key = SigningKey::from_slice(&test_secret_u16(0x1003)).unwrap();
            eip55_address(&eth_address_from_verifying_key(key.verifying_key()))
        };
        value["signatures"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "signer": third_addr,
                "signature": format!("0x{}", hex::encode(third))
            }));
        let mut claim = parse_board_claim(&value).unwrap();
        claim
            .signatures
            .sort_by_key(|s| parse_evm_address(&s.signer).unwrap_or([0u8; 20]));
        let mut ops = test_operator_addresses().unwrap().to_vec();
        ops.push(parse_evm_address(&third_addr).unwrap());
        let submitted = submit_board_signatures(&claim, &ops).unwrap();
        assert_eq!(submitted.len(), 2);
        assert_eq!(
            format!("0x{}", hex::encode(submitted[0].signer)),
            claim.signatures[0].signer.to_ascii_lowercase()
        );
    }

    #[test]
    fn released_view_and_manual_review_parse() {
        assert_eq!(decode_vault_released("01").ok(), Some(true));
        assert_eq!(decode_vault_released("00").ok(), Some(false));
        assert!(decode_vault_released("0001").is_err());
        assert_eq!(
            manual_review_count(&serde_json::json!({ "manualReview": 2 })),
            2
        );
        assert_eq!(
            manual_review_count(
                &serde_json::json!({ "manualReview": { "count": 1, "alert": true } })
            ),
            1
        );
    }

    #[test]
    fn bech32m_decodes_to_bytes32() {
        let addr = "bbc1qrcgwaf4skmthcj3yp5u3prmz9tmyyt6z4m0zh2rn9pm8l6augv4suhrq46";
        let bytes = bbc_address_to_bytes32(addr).unwrap();
        assert_eq!(
            hex::encode(bytes),
            "f087753585b6bbe2512069c8847b1157b2117a1576f15d439943b3ff5de21958"
        );
        assert!(bbc_address_to_bytes32("bbc1qxy2kgdygjrsqtzq2n0yrf2493p83kkfjhx0wlh").is_err());
        assert!(bbc_address_to_bytes32("0xdead").is_err());
    }

    #[test]
    fn rejects_vault_recipient() {
        let vault = [0xabu8; 32];
        let user = [0x11u8; 32];
        assert!(validate_burn_recipient(&user, &vault).is_ok());
        assert!(
            validate_burn_recipient(&vault, &vault)
                .unwrap_err()
                .contains("vault")
        );
        assert!(
            validate_burn_recipient(&[0u8; 32], &vault)
                .unwrap_err()
                .contains("zero")
        );
    }

    #[test]
    fn cap_and_pause_checks_fail_closed() {
        assert!(
            check_action(
                BridgeDirection::BaseToBbc,
                10 * ONE_BBC,
                Some(false),
                Some(900 * ONE_BBC)
            )
            .is_ok()
        );
        assert!(
            check_action(
                BridgeDirection::BaseToBbc,
                101 * ONE_BBC,
                Some(false),
                Some(900 * ONE_BBC)
            )
            .unwrap_err()
            .contains("100 BBC")
        );
        assert!(
            check_action(
                BridgeDirection::BbcToBase,
                10 * ONE_BBC,
                Some(true),
                Some(900 * ONE_BBC)
            )
            .unwrap_err()
            .contains("paused")
        );
        assert!(
            check_action(
                BridgeDirection::BbcToBase,
                10 * ONE_BBC,
                None,
                Some(900 * ONE_BBC)
            )
            .unwrap_err()
            .contains("unknown")
        );
        assert!(
            check_action(
                BridgeDirection::BaseToBbc,
                10 * ONE_BBC,
                Some(false),
                Some(5 * ONE_BBC)
            )
            .unwrap_err()
            .contains("daily")
        );
        assert!(check_action(BridgeDirection::BaseToBbc, 0, Some(false), Some(ONE_BBC)).is_err());
    }

    #[test]
    fn default_config_is_off_and_unconfigured() {
        let cfg = BridgeConfig::default();
        assert!(!cfg.enabled);
        assert!(!cfg.mock);
        assert!(!cfg.mainnet_enabled);
        assert_eq!(cfg.base_chain_id, BASE_SEPOLIA_CHAIN_ID);
        assert!(!cfg.contracts_configured());
        let json = cfg.public_json();
        assert_eq!(json.get("enabled").and_then(|v| v.as_bool()), Some(false));
    }

    #[test]
    fn mainnet_chain_id_stays_disabled() {
        let mut cfg = BridgeConfig::default();
        cfg.enabled = true;
        cfg.base_chain_id = BASE_MAINNET_CHAIN_ID;
        cfg.token_address = TEST_VECTOR_VERIFYING_CONTRACT.to_string();
        cfg.vault_hex = "0xabababababababababababababababababababababababababababababababab".into();
        cfg.base_rpc_url = "http://127.0.0.1:8545".into();
        assert!(!cfg.network_allowed());
        assert!(!cfg.contracts_configured());
        cfg.mainnet_enabled = true;
        assert!(cfg.network_allowed());
    }

    #[test]
    fn mock_signatures_round_trip() {
        let digest = claim_digest(BASE_SEPOLIA_CHAIN_ID, &vector_contract(), &vector_message());
        let s0 = sign_digest(&test_secret_u16(0x1001), &digest).unwrap();
        let s1 = sign_digest(&test_secret_u16(0x1002), &digest).unwrap();
        let ops = test_operator_addresses().unwrap();
        let sorted = verify_and_sort_claim_sigs(&digest, &[s1, s0], &ops).unwrap();
        assert_eq!(sorted[0].signer, ops[0]);
        assert!(self_check().is_ok());
        assert!(release_is_done("confirmed"));
        assert!(release_is_done("final_already_released"));
        assert!(!release_is_done("sent"));
        assert!(!release_verified("confirmed", false));
        assert!(release_verified("confirmed", true));
        assert!(release_state_label("manual_review").contains("operator review"));
        assert!(release_state_label("failed_retryable").contains("retried"));
        let encoded = encode_burn_to_bbc(&msg_vault(), 10 * ONE_BBC);
        assert_eq!(encoded.len(), 68);
        let claim = encode_claim_call(
            &vector_message().bbc_tx_id,
            0,
            42,
            &vector_message().to,
            10 * ONE_BBC,
            &[sorted[0].signature.clone(), sorted[1].signature.clone()],
        )
        .unwrap();
        assert!(claim.len() > 4);
    }

    #[test]
    fn vault_views_decode_little_endian() {
        assert_eq!(decode_vault_paused("01").ok(), Some(true));
        assert_eq!(decode_vault_paused("00").ok(), Some(false));
        let remaining = (950 * ONE_BBC).to_le_bytes();
        assert_eq!(
            decode_vault_daily_remaining(&hex::encode(remaining)).ok(),
            Some(950 * ONE_BBC)
        );
        assert_eq!(
            decode_vault_day_index(&hex::encode(3u64.to_le_bytes())).ok(),
            Some(3)
        );
        assert!(decode_vault_paused("zz").is_err());
        assert_eq!(resolve_optional_bool(None, Some(false)), Some(false));
        assert_eq!(resolve_optional_bool(Some(true), Some(false)), Some(true));
        assert_eq!(resolve_optional_u128(None, Some(7)), Some(7));
    }

    #[test]
    fn vault_vote_matches_release_by_burn_id() {
        let burn = [0xabu8; 32];
        let other = [0xcdu8; 32];
        let mut release = vec![1, 0, 0b001];
        release.extend_from_slice(&burn);
        let mut other_release = vec![1, 1, 0b010];
        other_release.extend_from_slice(&other);
        let pause = vec![2, 0, 1];
        assert_eq!(
            decode_vault_vote(&release).ok().and_then(|v| v.burn_id),
            Some(burn)
        );
        assert!(
            decode_vault_vote(&pause)
                .ok()
                .and_then(|v| v.burn_id)
                .is_none()
        );
        assert!(decode_vault_vote(&[1, 0, 1]).is_err());
        let events = vec![release.clone(), other_release, pause];
        assert_eq!(count_release_votes(&events, &burn), 1);
        let mut second = vec![1, 2, 0b101];
        second.extend_from_slice(&burn);
        assert_eq!(count_release_votes(&[release, second], &burn), 2);
    }

    #[test]
    fn recent_locks_supply_txid_and_event_index() {
        let recent = vec![serde_json::json!({
            "txid": "0x1111",
            "eventIndex": 2,
            "lockNonce": "42",
            "to": "0x2222222222222222222222222222222222222222"
        })];
        let found = find_recent_lock(&recent, "42", "0x2222222222222222222222222222222222222222");
        assert_eq!(found, Some(("0x1111".to_string(), 2)));
        assert!(find_recent_lock(&recent, "99", "0x3333").is_none());
        let two = vec![
            serde_json::json!({
                "txid": "0xaaa",
                "eventIndex": 0,
                "lockNonce": "42",
                "to": "0x2222222222222222222222222222222222222222"
            }),
            serde_json::json!({
                "txid": "0xbbb",
                "eventIndex": 1,
                "lockNonce": "43",
                "to": "0x2222222222222222222222222222222222222222"
            }),
        ];
        assert_eq!(
            find_recent_lock(&two, "43", "0x2222222222222222222222222222222222222222"),
            Some(("0xbbb".to_string(), 1))
        );
    }

    #[test]
    fn mock_status_includes_r1_release_fields() {
        let mock = MockBridge::new();
        let cfg = BridgeConfig::default();
        let status = mock.status_json(&cfg);
        assert!(status.get("releaseStateCounts").is_some());
        assert!(status.get("recentLocks").is_some());
        assert!(status.get("releases").is_some());
        let views = mock.vault_views_json();
        assert_eq!(views.get("ok").and_then(|v| v.as_bool()), Some(true));
        assert!(views.get("dailyRemaining").is_some());
    }

    fn msg_vault() -> [u8; 32] {
        vector_message().bbc_vault
    }
}
