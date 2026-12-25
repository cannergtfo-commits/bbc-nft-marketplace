//! Blazar Bot Chain (BBC) NFT Marketplace Indexer + HTTP API + Embedded Web UI.

mod api;
mod codec;
mod db;
mod rpc;

use crate::api::{AppState, build_router};
use crate::db::Db;
use std::env;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tracing::info;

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
    let mut demo = env::var("BBC_NFT_DEMO")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);

    let mut i = 1usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "--demo" => demo = true,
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
            _ => {}
        }
        i = i.saturating_add(1);
    }

    let db = Db::open(&db_path)?;
    if demo {
        db.seed_demo_data()?;
    }
    let shared_db = Arc::new(Mutex::new(db));

    if !demo {
        let sync_db = Arc::clone(&shared_db);
        let sync_contract = market_contract.clone();
        tokio::spawn(async move {
            rpc::run_sync_loop(rpc_url, sync_db, sync_contract).await;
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
    };

    let app = build_router(state);
    let listener = TcpListener::bind(&bind).await?;
    info!("BBC NFT Marketplace listening on http://{bind} (demo={demo})");
    axum::serve(listener, app).await?;
    Ok(())
}
