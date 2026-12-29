//! Blazar Bot Chain (BBC) NFT Marketplace Indexer + HTTP API + Embedded Web UI.

mod addr;
mod api;
mod bridge;
mod bridge_api;
mod codec;
mod create_pack;
mod db;
mod ipfs;
mod native;
mod profile;
mod rpc;
mod sig;

use crate::api::{AppState, build_router};
use crate::db::Db;
use std::env;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tracing::info;

fn looks_like_bech32m_contract(addr: &str) -> bool {
    let a = addr.trim();
    (a.starts_with("bbc1") || a.starts_with("tbbc1") || a.starts_with("rbbc1")) && a.len() >= 14
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            env::var("RUST_LOG").unwrap_or_else(|_| "bbc_nft_indexer=info".to_string()),
        )
        .init();

    let args: Vec<String> = env::args().collect();
    let mut bind = env::var("BBC_NFT_BIND").unwrap_or_else(|_| "127.0.0.1:8787".to_string());
    let mut rpc_url =
        env::var("BBC_RPC_URL").unwrap_or_else(|_| "http://127.0.0.1:8645/rpc".to_string());
    let mut db_path =
        env::var("BBC_NFT_DB").unwrap_or_else(|_| "bbc-nft-marketplace.sqlite".to_string());
    let mut market_contract = env::var("BBC_MARKET_CONTRACT").unwrap_or_default();
    let mut mint_contract = env::var("BBC_MINT_CONTRACT").unwrap_or_default();
    let mut offers_contract = env::var("BBC_OFFERS_CONTRACT").unwrap_or_default();
    let mut ipfs_gateway =
        env::var("BBC_IPFS_GATEWAY").unwrap_or_else(|_| "https://ipfs.io/ipfs".to_string());
    let mut explorer_base_url = env::var("BBC_EXPLORER_URL")
        .unwrap_or_else(|_| crate::api::DEFAULT_EXPLORER_BASE_URL.to_string());
    let mut demo = env::var("BBC_NFT_DEMO")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let mut bridge_flag = false;
    let mut bridge_mock = false;

    let mut i = 1usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "--demo" => demo = true,
            "--bridge" => bridge_flag = true,
            "--bridge-mock" => {
                bridge_flag = true;
                bridge_mock = true;
            }
            "--bind" => {
                i = i.saturating_add(1);
                if let Some(v) = args.get(i) {
                    bind = v.clone();
                }
            }
            "--rpc" => {
                i = i.saturating_add(1);
                if let Some(v) = args.get(i) {
                    rpc_url = v.clone();
                }
            }
            "--db" => {
                i = i.saturating_add(1);
                if let Some(v) = args.get(i) {
                    db_path = v.clone();
                }
            }
            "--contract" => {
                i = i.saturating_add(1);
                if let Some(v) = args.get(i) {
                    market_contract = v.clone();
                }
            }
            "--mint-contract" => {
                i = i.saturating_add(1);
                if let Some(v) = args.get(i) {
                    mint_contract = v.clone();
                }
            }
            "--offers-contract" => {
                i = i.saturating_add(1);
                if let Some(v) = args.get(i) {
                    offers_contract = v.clone();
                }
            }
            "--ipfs-gateway" => {
                i = i.saturating_add(1);
                if let Some(v) = args.get(i) {
                    ipfs_gateway = v.clone();
                }
            }
            "--explorer-url" => {
                i = i.saturating_add(1);
                if let Some(v) = args.get(i) {
                    explorer_base_url = v.clone();
                }
            }
            _ => {}
        }
        i = i.saturating_add(1);
    }

    if !demo {
        if !market_contract.is_empty() && !looks_like_bech32m_contract(&market_contract) {
            tracing::warn!(
                "--contract / BBC_MARKET_CONTRACT should be a bech32m address (bbc1q... / tbbc1... / rbbc1...), not hex"
            );
        }
        if !mint_contract.is_empty() && !looks_like_bech32m_contract(&mint_contract) {
            tracing::warn!(
                "--mint-contract / BBC_MINT_CONTRACT should be a bech32m address (bbc1q... / tbbc1... / rbbc1...), not hex"
            );
        }
        if !offers_contract.is_empty() && !looks_like_bech32m_contract(&offers_contract) {
            tracing::warn!(
                "--offers-contract / BBC_OFFERS_CONTRACT should be a bech32m address (bbc1q... / tbbc1... / rbbc1...), not hex"
            );
        }
    }

    let mut db = Db::open(&db_path)?;
    if demo {
        db.seed_demo_data()?;
        if mint_contract.is_empty() {
            mint_contract = "rbbc1qimperialtesseraemintdemo000000000000".to_string();
        }
        if market_contract.is_empty() {
            market_contract = "rbbc1qblazarbazaarmarketdemo0000000000000".to_string();
        }
        if offers_contract.is_empty() {
            offers_contract = "rbbc1qblazarbazaaroffersdemo000000000000".to_string();
        }
    }
    if !market_contract.is_empty() {
        db.set_market_contract(&market_contract);
    }
    let shared_db = Arc::new(Mutex::new(db));

    if !demo {
        let sync_db = Arc::clone(&shared_db);
        let sync_contract = market_contract.clone();
        let sync_mint = mint_contract.clone();
        let sync_offers = offers_contract.clone();
        tokio::spawn(async move {
            rpc::run_sync_loop(rpc_url, sync_db, sync_contract, sync_mint, sync_offers).await;
        });
        let meta_db = Arc::clone(&shared_db);
        let gw = ipfs_gateway.clone();
        tokio::spawn(async move {
            api::run_metadata_loop(meta_db, gw).await;
        });
    }

    let state = AppState {
        db: shared_db,
        mode: if demo {
            "demo".to_string()
        } else {
            "mainnet".to_string()
        },
        market_contract,
        mint_contract,
        offers_contract,
        ipfs_gateway,
        explorer_base_url: crate::api::normalize_explorer_base_url(&explorer_base_url),
        bridge: crate::bridge::BridgeConfig::from_env(
            bridge_flag,
            bridge_mock,
            crate::api::normalize_explorer_base_url(&explorer_base_url),
        ),
        mock_bridge: crate::bridge::MockBridge::new(),
    };

    let app = build_router(state);
    let listener = TcpListener::bind(&bind).await?;
    info!("BBC NFT Marketplace listening on http://{bind} (demo={demo})");
    axum::serve(listener, app).await?;
    Ok(())
}
