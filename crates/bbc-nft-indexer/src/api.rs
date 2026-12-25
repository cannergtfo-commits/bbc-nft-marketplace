//! Axum HTTP router: REST API, transaction payload encoders for humans/agents, and embedded web UI.

use crate::codec::{
    derive_collection_id, encode_create_auction, encode_create_listing,
    encode_m2_create_collection, encode_m2_mint_to, encode_m2_transfer, encode_make_offer,
    encode_u64_id, parse_hex32, parse_u128, sha3_256_hex,
};
use crate::db::{HealthDto, SharedDb, clamp_list_limit};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use tower_http::set_header::SetResponseHeaderLayer;

pub const CONTRACT_CODE_HASH: &str =
    "ab1c01f31e84489739e7b4d82bbd3c6b64279e3227b04d6e18bcadc929736a2c";

const INDEX_HTML: &str = include_str!("../../../web/index.html");
const STYLES_CSS: &str = include_str!("../../../web/styles.css");
const APP_JS: &str = include_str!("../../../web/app.js");

#[derive(Clone)]
pub struct AppState {
    pub db: SharedDb,
    pub mode: String,
    pub market_contract: String,
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub collection: Option<String>,
    pub item_id: Option<u64>,
    pub limit: Option<i64>,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

fn err_resp(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(ErrorBody { error: msg.into() })).into_response()
}

/// HTTP 500 with a generic message; the SQLite details are logged server-side only.
fn db_err_resp(context: &str, e: rusqlite::Error) -> Response {
    tracing::error!("database error in {context}: {e}");
    err_resp(StatusCode::INTERNAL_SERVER_ERROR, "internal database error")
}

fn lock_err_resp() -> Response {
    tracing::error!("database mutex poisoned");
    err_resp(StatusCode::INTERNAL_SERVER_ERROR, "internal database error")
}

pub fn build_router(state: AppState) -> Router {
    let csp = HeaderValue::from_static(
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; object-src 'none'; base-uri 'self'; frame-ancestors 'none'",
    );
    Router::new()
        .route("/", get(serve_index))
        .route("/styles.css", get(serve_css))
        .route("/app.js", get(serve_js))
        .route("/api/v1/health", get(health))
        .route("/api/v1/stats", get(stats))
        .route("/api/v1/collections", get(list_collections))
        .route("/api/v1/collections/{id}", get(get_collection))
        .route("/api/v1/items/{coll}/{id}", get(get_item))
        .route("/api/v1/listings", get(list_listings))
        .route("/api/v1/auctions", get(list_auctions))
        .route("/api/v1/offers", get(list_offers))
        .route("/api/v1/activity", get(list_activity))
        .route("/api/v1/account/{addr}", get(get_account))
        .route(
            "/api/v1/tx/encode/create-collection",
            post(tx_create_collection),
        )
        .route("/api/v1/tx/encode/mint-to", post(tx_mint_to))
        .route("/api/v1/tx/encode/transfer-nft", post(tx_transfer_nft))
        .route("/api/v1/tx/encode/create-listing", post(tx_create_listing))
        .route("/api/v1/tx/encode/buy-listing", post(tx_buy_listing))
        .route("/api/v1/tx/encode/cancel-listing", post(tx_cancel_listing))
        .route("/api/v1/tx/encode/create-auction", post(tx_create_auction))
        .route("/api/v1/tx/encode/place-bid", post(tx_place_bid))
        .route("/api/v1/tx/encode/settle-auction", post(tx_settle_auction))
        .route("/api/v1/tx/encode/make-offer", post(tx_make_offer))
        .route("/api/v1/tx/encode/cancel-offer", post(tx_cancel_offer))
        .route("/api/v1/tx/encode/withdraw", post(tx_withdraw))
        .with_state(state)
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            csp,
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
}

async fn serve_index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn serve_css() -> Response {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        STYLES_CSS,
    )
        .into_response()
}

async fn serve_js() -> Response {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        APP_JS,
    )
        .into_response()
}

async fn health(State(st): State<AppState>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    Json(HealthDto {
        status: "ok",
        mode: st.mode,
        indexed_height: db.indexed_height(),
        recommended_confirmations: db.recommended_confirmations(),
        market_contract: st.market_contract,
        contract_code_hash: CONTRACT_CODE_HASH,
        notice: "Beta · AI security-reviewed, not yet independently audited.",
    })
    .into_response()
}

async fn stats(State(st): State<AppState>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.get_stats() {
        Ok(s) => Json(s).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn list_collections(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.list_collections(clamp_list_limit(q.limit)) {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn get_collection(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.get_collection(&id) {
        Ok(Some(c)) => Json(c).into_response(),
        Ok(None) => err_resp(StatusCode::NOT_FOUND, "collection not found"),
        Err(e) => db_err_resp("api", e),
    }
}

async fn get_item(State(st): State<AppState>, Path((coll, id)): Path<(String, u64)>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.get_item(&coll, id) {
        Ok(Some(it)) => Json(it).into_response(),
        Ok(None) => err_resp(StatusCode::NOT_FOUND, "item not found"),
        Err(e) => db_err_resp("api", e),
    }
}

async fn list_listings(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.list_listings(q.collection.as_deref(), clamp_list_limit(q.limit)) {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn list_auctions(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.list_auctions(q.collection.as_deref(), clamp_list_limit(q.limit)) {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn list_offers(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.list_offers(
        q.collection.as_deref(),
        q.item_id,
        clamp_list_limit(q.limit),
    ) {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn list_activity(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    let limit = clamp_list_limit(q.limit);
    match db.list_activity(q.collection.as_deref(), q.item_id, limit) {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn get_account(State(st): State<AppState>, Path(addr): Path<String>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.get_account(&addr) {
        Ok(a) => Json(a).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

// ---------------------------------------------------------------------------
// Encoder input validation (L-4): mirror the contract's basic bounds so callers get a
// 400 instead of an unsigned payload the chain would reject.
// ---------------------------------------------------------------------------

/// `nft-market` MIN_PRICE: 0.001 BBC in base units.
const MARKET_MIN_PRICE: u128 = 1_000_000_000_000_000;
/// `nft-market` MAX_PRICE: u128::MAX / 10_000.
const MARKET_MAX_PRICE: u128 = u128::MAX / 10_000;
const MARKET_MIN_AUCTION_DURATION: u64 = 10;
const MARKET_MAX_AUCTION_DURATION: u64 = 86_400;
const MARKET_MIN_INCREMENT_BPS_MIN: u16 = 100;
const MARKET_MIN_INCREMENT_BPS_MAX: u16 = 5_000;

fn check_market_amount(name: &str, v: u128) -> Result<(), String> {
    if !(MARKET_MIN_PRICE..=MARKET_MAX_PRICE).contains(&v) {
        return Err(format!(
            "{name} must be between {MARKET_MIN_PRICE} and {MARKET_MAX_PRICE} base units"
        ));
    }
    Ok(())
}

fn bad_request(msg: impl Into<String>) -> Response {
    err_resp(StatusCode::BAD_REQUEST, msg)
}

// ---------------------------------------------------------------------------
// Transaction Payload Encoders (for Blazar Wallet, CLI, and AI Agents)
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct EncodedTx {
    action_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    module: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    method: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    contract: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entry: Option<&'static str>,
    value_base: String,
    args_hex: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    derived_collection_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata_sha3_hex: Option<String>,
    note: String,
}

#[derive(Deserialize)]
struct CreateCollectionReq {
    creator: Option<String>,
    salt_hex: String,
    flags: u8,
    royalty_bps: u16,
    metadata_hex: Option<String>,
    metadata_json: Option<String>,
    name: String,
}

async fn tx_create_collection(Json(req): Json<CreateCollectionReq>) -> Response {
    let Ok(salt) = parse_hex32(&req.salt_hex) else {
        return err_resp(StatusCode::BAD_REQUEST, "salt_hex must be 32-byte hex");
    };
    let (metadata, meta_hex) = if let Some(ref mh) = req.metadata_hex {
        match parse_hex32(mh) {
            Ok(b) => (b, hex::encode(b)),
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        }
    } else if let Some(ref mj) = req.metadata_json {
        let h = sha3_256_hex(mj.as_bytes());
        match parse_hex32(&h) {
            Ok(b) => (b, h),
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e),
        }
    } else {
        ([0u8; 32], hex::encode([0u8; 32]))
    };

    let args = match encode_m2_create_collection(
        &salt,
        req.flags,
        req.royalty_bps,
        &metadata,
        &req.name,
    ) {
        Ok(a) => a,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    let derived = req
        .creator
        .as_deref()
        .and_then(|c| parse_hex32(c).ok())
        .map(|cr| hex::encode(derive_collection_id(&cr, &salt)));

    Json(EncodedTx {
        action_type: "NativeCall",
        module: Some(2),
        method: Some(3),
        contract: None,
        entry: None,
        value_base: "0".to_string(),
        args_hex: hex::encode(args),
        derived_collection_id: derived,
        metadata_sha3_hex: Some(meta_hex),
        note: "Sign with ML-DSA-65 via Blazar Wallet or bbc-sdk; simulate with bbc_simulate before broadcasting.".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct MintToReq {
    coll_id: String,
    to: String,
    item_id: u64,
    amount: Option<String>,
    metadata_hex: Option<String>,
    metadata_json: Option<String>,
}

async fn tx_mint_to(Json(req): Json<MintToReq>) -> Response {
    let (Ok(coll), Ok(to)) = (parse_hex32(&req.coll_id), parse_hex32(&req.to)) else {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "coll_id and to must be 32-byte hex",
        );
    };
    let amount = match req.amount.as_deref() {
        Some(s) => match parse_u128(s) {
            Ok(v) => v,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        },
        None => 1,
    };
    if amount == 0 {
        return err_resp(StatusCode::BAD_REQUEST, "amount must be nonzero");
    }
    let (metadata, meta_hex) = if let Some(ref mh) = req.metadata_hex {
        match parse_hex32(mh) {
            Ok(b) => (b, hex::encode(b)),
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        }
    } else if let Some(ref mj) = req.metadata_json {
        let h = sha3_256_hex(mj.as_bytes());
        match parse_hex32(&h) {
            Ok(b) => (b, h),
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e),
        }
    } else {
        ([0u8; 32], hex::encode([0u8; 32]))
    };
    let args = match encode_m2_mint_to(&coll, &to, req.item_id, amount, &metadata) {
        Ok(a) => a,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    Json(EncodedTx {
        action_type: "NativeCall",
        module: Some(2),
        method: Some(4),
        contract: None,
        entry: None,
        value_base: "0".to_string(),
        args_hex: hex::encode(args),
        derived_collection_id: None,
        metadata_sha3_hex: Some(meta_hex),
        note: "Creator-only Module-2 MINT_TO. Unique collections require amount = 1.".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct TransferNftReq {
    coll_id: String,
    item_id: u64,
    to: String,
    amount: Option<String>,
}

async fn tx_transfer_nft(Json(req): Json<TransferNftReq>) -> Response {
    let (Ok(coll), Ok(to)) = (parse_hex32(&req.coll_id), parse_hex32(&req.to)) else {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "coll_id and to must be 32-byte hex",
        );
    };
    let amount = match req.amount.as_deref() {
        Some(s) => match parse_u128(s) {
            Ok(v) => v,
            Err(_) => {
                return err_resp(
                    StatusCode::BAD_REQUEST,
                    "amount must be a decimal u128 string",
                );
            }
        },
        None => 1,
    };
    if amount == 0 {
        return err_resp(StatusCode::BAD_REQUEST, "amount must be nonzero");
    }
    let args = match encode_m2_transfer(&coll, req.item_id, &to, amount) {
        Ok(a) => a,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    Json(EncodedTx {
        action_type: "NativeCall",
        module: Some(2),
        method: Some(5),
        contract: None,
        entry: None,
        value_base: "0".to_string(),
        args_hex: hex::encode(args),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Always call create_listing / create_auction / prepare_accept_offer BEFORE transferring an NFT to the market contract.".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct CreateListingReq {
    coll_id: String,
    item_id: u64,
    price_base: String,
}

async fn tx_create_listing(
    State(st): State<AppState>,
    Json(req): Json<CreateListingReq>,
) -> Response {
    let (Ok(coll), Ok(price)) = (parse_hex32(&req.coll_id), parse_u128(&req.price_base)) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid coll_id or price_base");
    };
    if let Err(e) = check_market_amount("price_base", price) {
        return bad_request(e);
    }
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("create_listing"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_create_listing(&coll, req.item_id, price)),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Step 1 of 2: registers listing intent. Step 2: send Module-2 TRANSFER(coll, item_id, market_contract, 1).".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct BuyListingReq {
    listing_id: u64,
    price_base: String,
}

async fn tx_buy_listing(State(st): State<AppState>, Json(req): Json<BuyListingReq>) -> Response {
    let Ok(price) = parse_u128(&req.price_base) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid price_base");
    };
    if let Err(e) = check_market_amount("price_base", price) {
        return bad_request(e);
    }
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("buy_listing"),
        value_base: price.to_string(),
        args_hex: hex::encode(encode_u64_id(req.listing_id)),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Attach exact listing price in BBC base units; seller & creator royalties credit pull balances.".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct IdReq {
    id: u64,
}

async fn tx_cancel_listing(State(st): State<AppState>, Json(req): Json<IdReq>) -> Response {
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("cancel_listing"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_u64_id(req.id)),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Seller-only cancellation; returns escrowed NFT if deposited.".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct CreateAuctionReq {
    coll_id: String,
    item_id: u64,
    reserve_base: String,
    min_increment_bps: u16,
    start_height: u64,
    end_height: u64,
}

async fn tx_create_auction(
    State(st): State<AppState>,
    Json(req): Json<CreateAuctionReq>,
) -> Response {
    let (Ok(coll), Ok(reserve)) = (parse_hex32(&req.coll_id), parse_u128(&req.reserve_base)) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid coll_id or reserve_base");
    };
    if let Err(e) = check_market_amount("reserve_base", reserve) {
        return bad_request(e);
    }
    if !(MARKET_MIN_INCREMENT_BPS_MIN..=MARKET_MIN_INCREMENT_BPS_MAX)
        .contains(&req.min_increment_bps)
    {
        return bad_request("min_increment_bps must be between 100 and 5000");
    }
    if req.start_height != 0 && req.end_height <= req.start_height {
        return bad_request("end_height must be greater than start_height");
    }
    if req.start_height != 0 {
        let duration = req.end_height.saturating_sub(req.start_height);
        if !(MARKET_MIN_AUCTION_DURATION..=MARKET_MAX_AUCTION_DURATION).contains(&duration) {
            return bad_request("auction duration must be between 10 and 86400 blocks");
        }
    }
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("create_auction"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_create_auction(
            &coll,
            req.item_id,
            reserve,
            req.min_increment_bps,
            req.start_height,
            req.end_height,
        )),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Step 1 of 2: registers auction intent (start_height=0 starts immediately). Step 2: Module-2 TRANSFER to contract.".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct PlaceBidReq {
    auction_id: u64,
    bid_base: String,
}

async fn tx_place_bid(State(st): State<AppState>, Json(req): Json<PlaceBidReq>) -> Response {
    let Ok(bid) = parse_u128(&req.bid_base) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid bid_base");
    };
    if let Err(e) = check_market_amount("bid_base", bid) {
        return bad_request(e);
    }
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("place_bid"),
        value_base: bid.to_string(),
        args_hex: hex::encode(encode_u64_id(req.auction_id)),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Bids in the final 10 blocks extend end_height by 10 blocks (up to +120 blocks). Previous bidder withdraws via withdraw().".to_string(),
    })
    .into_response()
}

async fn tx_settle_auction(State(st): State<AppState>, Json(req): Json<IdReq>) -> Response {
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("settle_auction"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_u64_id(req.id)),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Permissionless once block_height >= end_height.".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct MakeOfferReq {
    coll_id: String,
    item_id: u64,
    amount_base: String,
    expires_at: u64,
}

async fn tx_make_offer(State(st): State<AppState>, Json(req): Json<MakeOfferReq>) -> Response {
    let (Ok(coll), Ok(amount)) = (parse_hex32(&req.coll_id), parse_u128(&req.amount_base)) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid coll_id or amount_base");
    };
    if let Err(e) = check_market_amount("amount_base", amount) {
        return bad_request(e);
    }
    if req.expires_at == 0 {
        return bad_request("expires_at must be a future block height");
    }
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("make_offer"),
        value_base: amount.to_string(),
        args_hex: hex::encode(encode_make_offer(&coll, req.item_id, req.expires_at)),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Escrows BBC in contract until accepted or cancelled.".to_string(),
    })
    .into_response()
}

async fn tx_cancel_offer(State(st): State<AppState>, Json(req): Json<IdReq>) -> Response {
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("cancel_offer"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_u64_id(req.id)),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Credits buyer's pending withdrawal balance; call withdraw() to claim BBC."
            .to_string(),
    })
    .into_response()
}

async fn tx_withdraw(State(st): State<AppState>) -> Response {
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("withdraw"),
        value_base: "0".to_string(),
        args_hex: String::new(),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Withdraws caller's entire pull-over-push BBC balance (sale proceeds, royalties, outbid/offer refunds).".to_string(),
    })
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use std::sync::{Arc, Mutex};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn api_smoke_and_tx_encoders() {
        let db = Db::open(":memory:").ok();
        assert!(db.is_some());
        let Some(db) = db else { return };
        assert!(db.seed_demo_data().is_ok());

        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            mode: "demo".to_string(),
            market_contract: "cc".repeat(32),
        };
        let app = build_router(state);
        let Ok(listener) = TcpListener::bind("127.0.0.1:0").await else {
            return;
        };
        let Ok(addr) = listener.local_addr() else {
            return;
        };
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let base = format!("http://{addr}");

        let health = client.get(format!("{base}/api/v1/health")).send().await;
        assert!(health.is_ok());
        if let Ok(r) = health {
            assert_eq!(r.status(), 200);
            assert!(r.headers().contains_key("content-security-policy"));
        }

        let colls = client
            .get(format!("{base}/api/v1/collections"))
            .send()
            .await;
        assert!(colls.is_ok());
        if let Ok(r) = colls {
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            assert_eq!(body.as_array().map(Vec::len), Some(4));
        }

        let auctions = client.get(format!("{base}/api/v1/auctions")).send().await;
        assert!(auctions.is_ok());
        if let Ok(r) = auctions {
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            assert_eq!(body.as_array().map(Vec::len), Some(4));
        }

        let enc = client
            .post(format!("{base}/api/v1/tx/encode/create-listing"))
            .json(&serde_json::json!({
                "coll_id": "11".repeat(32),
                "item_id": 1,
                "price_base": "1000000000000000000"
            }))
            .send()
            .await;
        assert!(enc.is_ok());
        if let Ok(r) = enc {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            assert_eq!(
                body.get("entry").and_then(|v| v.as_str()),
                Some("create_listing")
            );
            assert_eq!(
                body.get("args_hex").and_then(|v| v.as_str()).map(str::len),
                Some(112)
            );
        }

        let html = client.get(format!("{base}/")).send().await;
        assert!(html.is_ok());
        if let Ok(r) = html {
            assert_eq!(r.status(), 200);
            let txt = r.text().await.unwrap_or_default();
            assert!(txt.contains("Blazar Bazaar"));
        }

        server.abort();
    }

    async fn post_json(
        client: &reqwest::Client,
        url: String,
        body: serde_json::Value,
    ) -> (u16, serde_json::Value) {
        match client.post(url).json(&body).send().await {
            Ok(r) => {
                let st = r.status().as_u16();
                let v = r.json().await.unwrap_or_default();
                (st, v)
            }
            Err(_) => (0, serde_json::Value::Null),
        }
    }

    #[tokio::test]
    async fn l4_encoder_validation_returns_400() {
        let Some(db) = Db::open(":memory:").ok() else {
            return;
        };
        assert!(db.seed_demo_data().is_ok());
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            mode: "demo".to_string(),
            market_contract: "cc".repeat(32),
        };
        let app = build_router(state);
        let Ok(listener) = TcpListener::bind("127.0.0.1:0").await else {
            return;
        };
        let Ok(addr) = listener.local_addr() else {
            return;
        };
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let client = reqwest::Client::new();
        let base = format!("http://{addr}");
        let coll = "11".repeat(32);

        // transfer-nft: invalid amount is 400, not silently 1.
        let (st, _) = post_json(
            &client,
            format!("{base}/api/v1/tx/encode/transfer-nft"),
            serde_json::json!({"coll_id": coll, "item_id": 1, "to": "22".repeat(32), "amount": "abc"}),
        )
        .await;
        assert_eq!(st, 400);
        let (st, _) = post_json(
            &client,
            format!("{base}/api/v1/tx/encode/transfer-nft"),
            serde_json::json!({"coll_id": coll, "item_id": 1, "to": "22".repeat(32), "amount": "0"}),
        )
        .await;
        assert_eq!(st, 400);
        let (st, _) = post_json(
            &client,
            format!("{base}/api/v1/tx/encode/transfer-nft"),
            serde_json::json!({"coll_id": "1234", "item_id": 1, "to": "22".repeat(32)}),
        )
        .await;
        assert_eq!(st, 400);
        let (st, _) = post_json(
            &client,
            format!("{base}/api/v1/tx/encode/transfer-nft"),
            serde_json::json!({"coll_id": coll, "item_id": u64::MAX, "to": "22".repeat(32)}),
        )
        .await;
        assert_eq!(st, 200);

        // Zero / dust prices rejected.
        for price in ["0", "1", "999999999999999"] {
            let (st, _) = post_json(
                &client,
                format!("{base}/api/v1/tx/encode/create-listing"),
                serde_json::json!({"coll_id": coll, "item_id": 1, "price_base": price}),
            )
            .await;
            assert_eq!(st, 400, "price {price}");
        }
        let (st, _) = post_json(
            &client,
            format!("{base}/api/v1/tx/encode/buy-listing"),
            serde_json::json!({"listing_id": 1, "price_base": "0"}),
        )
        .await;
        assert_eq!(st, 400);
        let (st, _) = post_json(
            &client,
            format!("{base}/api/v1/tx/encode/place-bid"),
            serde_json::json!({"auction_id": 1, "bid_base": "0"}),
        )
        .await;
        assert_eq!(st, 400);
        let (st, _) = post_json(
            &client,
            format!("{base}/api/v1/tx/encode/make-offer"),
            serde_json::json!({"coll_id": coll, "item_id": 1, "amount_base": "0", "expires_at": 100}),
        )
        .await;
        assert_eq!(st, 400);
        let (st, _) = post_json(
            &client,
            format!("{base}/api/v1/tx/encode/make-offer"),
            serde_json::json!({"coll_id": coll, "item_id": 1, "amount_base": "2000000000000000", "expires_at": 0}),
        )
        .await;
        assert_eq!(st, 400);
        // Auction bounds.
        let (st, _) = post_json(
            &client,
            format!("{base}/api/v1/tx/encode/create-auction"),
            serde_json::json!({"coll_id": coll, "item_id": 1, "reserve_base": "2000000000000000", "min_increment_bps": 50, "start_height": 100, "end_height": 200}),
        )
        .await;
        assert_eq!(st, 400);
        let (st, _) = post_json(
            &client,
            format!("{base}/api/v1/tx/encode/create-auction"),
            serde_json::json!({"coll_id": coll, "item_id": 1, "reserve_base": "2000000000000000", "min_increment_bps": 500, "start_height": 100, "end_height": 105}),
        )
        .await;
        assert_eq!(st, 400);
        let (st, _) = post_json(
            &client,
            format!("{base}/api/v1/tx/encode/create-auction"),
            serde_json::json!({"coll_id": coll, "item_id": 1, "reserve_base": "2000000000000000", "min_increment_bps": 500, "start_height": 100, "end_height": 200}),
        )
        .await;
        assert_eq!(st, 200);

        // L-5: list limit is capped; demo has 4 collections.
        let r = client
            .get(format!("{base}/api/v1/collections?limit=2"))
            .send()
            .await;
        if let Ok(r) = r {
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            assert_eq!(body.as_array().map(Vec::len), Some(2));
        }
        server.abort();
    }
}
