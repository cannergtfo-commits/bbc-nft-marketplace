//! HTTP handlers for the flagged Get BBC bridge page.

use crate::api::AppState;
use crate::bridge::{
    BridgeDirection, MAX_PER_TX, bbc_address_to_bytes32, check_action, parse_evm_address,
    validate_burn_recipient,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;

fn disabled() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({ "error": "bridge disabled" })),
    )
        .into_response()
}

fn bad(msg: impl Into<String>) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "error": msg.into() })),
    )
        .into_response()
}

pub async fn bridge_config(State(st): State<AppState>) -> Response {
    let _ = crate::bridge::self_check();
    Json(st.bridge.public_json()).into_response()
}

pub async fn bridge_status(State(st): State<AppState>) -> Response {
    if !st.bridge.enabled {
        return disabled();
    }
    if st.bridge.mock {
        st.mock_bridge.tick();
        return Json(st.mock_bridge.status_json(&st.bridge)).into_response();
    }
    if st.bridge.status_api.is_empty() {
        return bad("bridge status API is not configured");
    }
    proxy_get(&st.bridge.status_api).await
}

pub async fn bridge_locks(State(st): State<AppState>) -> Response {
    if !st.bridge.enabled {
        return disabled();
    }
    if st.bridge.mock {
        return Json(st.mock_bridge.locks_json(&st.bridge)).into_response();
    }
    if st.bridge.status_api.is_empty() {
        return bad("bridge status API is not configured");
    }
    let url = format!(
        "{}/api/v1/locks",
        st.bridge.status_api.trim_end_matches('/')
    );
    proxy_get(&url).await
}

pub async fn bridge_burns(State(st): State<AppState>) -> Response {
    if !st.bridge.enabled {
        return disabled();
    }
    if st.bridge.mock {
        return Json(st.mock_bridge.burns_json()).into_response();
    }
    if st.bridge.status_api.is_empty() {
        return bad("bridge status API is not configured");
    }
    let url = format!(
        "{}/api/v1/burns",
        st.bridge.status_api.trim_end_matches('/')
    );
    proxy_get(&url).await
}

#[derive(Deserialize)]
pub struct SigsQuery {
    pub lock_nonce: Option<String>,
}

pub async fn bridge_sigs(State(st): State<AppState>, Query(q): Query<SigsQuery>) -> Response {
    if !st.bridge.enabled {
        return disabled();
    }
    let nonce = q
        .lock_nonce
        .as_deref()
        .unwrap_or("")
        .parse::<u64>()
        .unwrap_or(u64::MAX);
    if nonce == u64::MAX {
        return bad("lock_nonce is required");
    }
    if st.bridge.mock {
        return match st.mock_bridge.sigs_json(&st.bridge, nonce) {
            Ok(v) => Json(v).into_response(),
            Err(e) => bad(e),
        };
    }
    if st.bridge.sigs_api.is_empty() {
        return bad("bridge signature API is not configured");
    }
    let url = format!(
        "{}/{}?lockNonce={}",
        st.bridge.sigs_api.trim_end_matches('/'),
        nonce,
        nonce
    );
    proxy_get(&url).await
}

pub async fn bridge_bbc_chain(State(st): State<AppState>) -> Response {
    if !st.bridge.enabled {
        return disabled();
    }
    if st.bridge.mock {
        let (_base, bbc) = st.mock_bridge.chain_ids();
        return Json(serde_json::json!({
            "best_height": bbc,
            "finality": {
                "recommended_confirmations": 120,
                "reorg_guard_enforced": true
            },
            "chain_id": st.bridge.bbc_chain_id
        }))
        .into_response();
    }
    let rpc =
        std::env::var("BBC_RPC_URL").unwrap_or_else(|_| "http://127.0.0.1:8645/rpc".to_string());
    match rpc_call(&rpc, "bbc_chainInfo", serde_json::json!({})).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct BaseRpcReq {
    pub method: String,
    pub params: Option<serde_json::Value>,
}

pub async fn bridge_base_rpc(State(st): State<AppState>, Json(req): Json<BaseRpcReq>) -> Response {
    if !st.bridge.enabled {
        return disabled();
    }
    const ALLOW: &[&str] = &[
        "eth_chainId",
        "eth_blockNumber",
        "eth_call",
        "eth_getTransactionReceipt",
        "eth_getBlockByNumber",
        "eth_getBalance",
    ];
    if !ALLOW.iter().any(|m| *m == req.method) {
        return bad("method not allowed");
    }
    if st.bridge.mock {
        return Json(mock_base_rpc(&st, &req)).into_response();
    }
    if st.bridge.base_rpc_url.is_empty() {
        return bad("Base RPC is not configured");
    }
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": req.method,
        "params": req.params.unwrap_or(serde_json::json!([]))
    });
    match reqwest::Client::new()
        .post(&st.bridge.base_rpc_url)
        .json(&body)
        .send()
        .await
    {
        Ok(r) => match r.json::<serde_json::Value>().await {
            Ok(v) => Json(v).into_response(),
            Err(e) => (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response(),
        },
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

fn mock_base_rpc(st: &AppState, req: &BaseRpcReq) -> serde_json::Value {
    let (base_height, _) = st.mock_bridge.chain_ids();
    let result = match req.method.as_str() {
        "eth_chainId" => serde_json::json!(format!("0x{:x}", st.bridge.base_chain_id)),
        "eth_blockNumber" => serde_json::json!(format!("0x{:x}", base_height)),
        "eth_getBlockByNumber" => serde_json::json!({
            "number": format!("0x{:x}", base_height.saturating_sub(20)),
            "hash": "0x7777777777777777777777777777777777777777777777777777777777777777"
        }),
        "eth_getTransactionReceipt" => serde_json::json!({
            "status": "0x1",
            "blockNumber": format!("0x{:x}", base_height.saturating_sub(1))
        }),
        "eth_call" => {
            let data = req
                .params
                .as_ref()
                .and_then(|p| p.get(0))
                .and_then(|c| c.get("data"))
                .and_then(|d| d.as_str())
                .unwrap_or("0x");
            match st.mock_bridge.eth_call(&st.bridge, data) {
                Ok(v) => serde_json::json!(v),
                Err(e) => {
                    return serde_json::json!({ "jsonrpc": "2.0", "id": 1, "error": { "message": e } });
                }
            }
        }
        "eth_getBalance" => serde_json::json!("0xde0b6b3a7640000"),
        _ => serde_json::Value::Null,
    };
    serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": result })
}

#[derive(Deserialize)]
pub struct MockLockReq {
    pub to: String,
    pub amount: String,
}

pub async fn mock_lock(State(st): State<AppState>, Json(req): Json<MockLockReq>) -> Response {
    if !st.bridge.enabled || !st.bridge.mock {
        return disabled();
    }
    if parse_evm_address(&req.to).is_err() {
        return bad("invalid Base recipient");
    }
    let amount = req.amount.parse::<u128>().unwrap_or(0);
    if let Err(e) = check_action(
        BridgeDirection::BbcToBase,
        amount,
        Some(false),
        Some(MAX_PER_TX.saturating_mul(10)),
    ) {
        return bad(e);
    }
    match st.mock_bridge.record_lock(&req.to, amount) {
        Ok(v) => Json(v).into_response(),
        Err(e) => bad(e),
    }
}

#[derive(Deserialize)]
pub struct MockBurnReq {
    pub from: String,
    pub bbc_to: String,
    pub amount: String,
}

pub async fn mock_burn(State(st): State<AppState>, Json(req): Json<MockBurnReq>) -> Response {
    if !st.bridge.enabled || !st.bridge.mock {
        return disabled();
    }
    let bbc_to = match bbc_address_to_bytes32(&req.bbc_to) {
        Ok(b) => b,
        Err(_) => {
            // also accept 0x + 64 hex
            match crate::bridge::parse_bytes32(&req.bbc_to) {
                Ok(b) => b,
                Err(e) => return bad(e),
            }
        }
    };
    let vault = match crate::bridge::parse_bytes32(&st.bridge.vault_hex) {
        Ok(v) => v,
        Err(e) => return bad(e),
    };
    if let Err(e) = validate_burn_recipient(&bbc_to, &vault) {
        return bad(e);
    }
    let amount = req.amount.parse::<u128>().unwrap_or(0);
    if let Err(e) = check_action(
        BridgeDirection::BaseToBbc,
        amount,
        Some(false),
        Some(MAX_PER_TX.saturating_mul(10)),
    ) {
        return bad(e);
    }
    match st
        .mock_bridge
        .record_burn(&req.from, &format!("0x{}", hex::encode(bbc_to)), amount)
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => bad(e),
    }
}

#[derive(Deserialize)]
pub struct MockClaimReq {
    pub lock_nonce: String,
}

pub async fn mock_claim(State(st): State<AppState>, Json(req): Json<MockClaimReq>) -> Response {
    if !st.bridge.enabled || !st.bridge.mock {
        return disabled();
    }
    let nonce = req.lock_nonce.parse::<u64>().unwrap_or(u64::MAX);
    match st.mock_bridge.record_claim(nonce) {
        Ok(v) => Json(v).into_response(),
        Err(e) => bad(e),
    }
}

#[derive(Deserialize)]
pub struct ValidateBurnReq {
    pub bbc_to: String,
}

pub async fn validate_burn(
    State(st): State<AppState>,
    Json(req): Json<ValidateBurnReq>,
) -> Response {
    if !st.bridge.enabled {
        return disabled();
    }
    let bbc_to = match bbc_address_to_bytes32(&req.bbc_to) {
        Ok(b) => b,
        Err(e) => return bad(e),
    };
    if st.bridge.vault_hex.is_empty() && st.bridge.vault_address.is_empty() {
        return bad("vault is not configured");
    }
    let vault = if !st.bridge.vault_hex.is_empty() {
        match crate::bridge::parse_bytes32(&st.bridge.vault_hex) {
            Ok(v) => v,
            Err(e) => return bad(e),
        }
    } else {
        match bbc_address_to_bytes32(&st.bridge.vault_address) {
            Ok(v) => v,
            Err(e) => return bad(e),
        }
    };
    if let Err(e) = validate_burn_recipient(&bbc_to, &vault) {
        return bad(e);
    }
    Json(serde_json::json!({
        "ok": true,
        "bbcToHex": format!("0x{}", hex::encode(bbc_to))
    }))
    .into_response()
}

pub async fn simulate_lock(State(st): State<AppState>) -> Response {
    if !st.bridge.enabled {
        return disabled();
    }
    if st.bridge.mock {
        return Json(serde_json::json!({
            "ok": true,
            "gas_used": 185000,
            "fee_base": "1200000000000000",
            "note": "Mock simulation. Live locks still simulate with bbc_simulate before signing."
        }))
        .into_response();
    }
    Json(serde_json::json!({
        "ok": true,
        "gas_used": null,
        "fee_base": null,
        "note": "Simulate the signed lock with bbc_simulate before broadcast. The Blazar Extension simulates fail-closed."
    }))
    .into_response()
}

async fn proxy_get(url: &str) -> Response {
    match reqwest::Client::new().get(url).send().await {
        Ok(r) => match r.json::<serde_json::Value>().await {
            Ok(v) => Json(v).into_response(),
            Err(e) => (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response(),
        },
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn rpc_call(
    rpc: &str,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params
    });
    let res = reqwest::Client::new()
        .post(rpc)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = res.json().await.map_err(|e| e.to_string())?;
    if let Some(err) = v.get("error") {
        return Err(err.to_string());
    }
    Ok(v.get("result").cloned().unwrap_or(serde_json::Value::Null))
}

#[allow(dead_code)]
pub async fn lock_by_nonce(Path(_n): Path<String>) -> Response {
    disabled()
}
