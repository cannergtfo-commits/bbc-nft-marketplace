//! Axum HTTP router: REST API, transaction payload encoders for humans/agents, and embedded web UI.

use crate::codec::{
    IMPERIAL_BASE_URI, IMPERIAL_MAX_SUPPLY, IMPERIAL_NAME, IMPERIAL_PROVENANCE, MINT_PRICE_BASE,
    ONE_BBC, derive_collection_id, encode_coll_item, encode_create_auction, encode_create_listing,
    encode_m2_create_collection, encode_m2_mint_to, encode_m2_transfer,
    encode_make_collection_offer, encode_make_offer, encode_mint_init, encode_offer_item,
    encode_u64_id, parse_hex32, parse_u128, sha3_256_hex,
};
use crate::db::{
    CollectionItemSort, HealthDto, SharedDb, clamp_collection_items_limit,
    clamp_collection_items_offset, clamp_list_limit,
};
use crate::ipfs::{cid_path_ok, fetch_bytes, ipfs_to_http, parse_metadata_json};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tower_http::compression::CompressionLayer;
use tower_http::set_header::SetResponseHeaderLayer;

pub const CONTRACT_CODE_HASH: &str =
    "ab1c01f31e84489739e7b4d82bbd3c6b64279e3227b04d6e18bcadc929736a2c";

const INDEX_HTML: &str = include_str!("../../../web/index.html");
const STYLES_CSS: &str = include_str!("../../../web/styles.css");
const APP_JS: &str = include_str!("../../../web/app.js");
const MINT_ART_JS: &str = include_str!("../../../web/mint-art.js");
const CREATE_PACK_JS: &str = include_str!("../../../web/create-pack.js");
const CREATE_WIZARD_JS: &str = include_str!("../../../web/create-wizard.js");
const BRIDGE_JS: &str = include_str!("../../../web/bridge.js");
const BRIDGE_CRYPTO_JS: &str = include_str!("../../../web/bridge-crypto.js");
const NOBLE_BRIDGE_JS: &str = include_str!("../../../web/vendor/noble-bridge.js");
const LAUNCH_WASM: &[u8] = include_bytes!("../../../web/contracts/bbc_nft_launch.wasm");
pub const LAUNCH_CODE_HASH: &str =
    "b773b0bb1c26b25b08b1f2d71e0bb0e72b586a2c3563648b5743025240260047";
const FAVICON_ICO: &[u8] = include_bytes!("../../../web/brand/favicon.ico");
const FAVICON_PNG_16: &[u8] = include_bytes!("../../../web/brand/favicon-16.png");
const FAVICON_PNG_32: &[u8] = include_bytes!("../../../web/brand/favicon-32.png");
const APPLE_TOUCH_ICON: &[u8] = include_bytes!("../../../web/brand/apple-touch-icon.png");
const ICON_192: &[u8] = include_bytes!("../../../web/brand/icon-192.png");
const LOGO_128: &[u8] = include_bytes!("../../../web/brand/logo-128.png");
const OG_IMAGE: &[u8] = include_bytes!("../../../web/brand/og-image.png");
const IMPERIAL_BANNER: &[u8] = include_bytes!("../../../web/brand/imperial-tesserae-banner.webp");

/// Default Blazar Bot Chain explorer used to build `/#/tx/<txid>` links on the mint page.
pub const DEFAULT_EXPLORER_BASE_URL: &str = "https://explorer.blazarforce.net";

/// Accept an https explorer origin (or localhost http) and strip a trailing slash.
pub fn normalize_explorer_base_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return DEFAULT_EXPLORER_BASE_URL.to_string();
    }
    let allowed = trimmed.starts_with("https://")
        || trimmed.starts_with("http://127.0.0.1")
        || trimmed.starts_with("http://localhost");
    let safe = trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '.' | '-' | '_'));
    if allowed && safe && !trimmed.contains(":///") {
        trimmed.to_string()
    } else {
        DEFAULT_EXPLORER_BASE_URL.to_string()
    }
}

#[derive(Clone)]
pub struct AppState {
    pub db: SharedDb,
    pub mode: String,
    pub market_contract: String,
    pub mint_contract: String,
    pub offers_contract: String,
    pub ipfs_gateway: String,
    pub explorer_base_url: String,
    pub bridge: crate::bridge::BridgeConfig,
    pub mock_bridge: crate::bridge::MockBridge,
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub collection: Option<String>,
    pub item_id: Option<u64>,
    pub buyer: Option<String>,
    pub limit: Option<i64>,
    pub event_type: Option<String>,
    pub address: Option<String>,
    pub before_id: Option<i64>,
    pub q: Option<String>,
    pub include_expired: Option<bool>,
}

#[derive(Deserialize)]
pub struct TxStatusQuery {
    pub raw: Option<bool>,
}

#[derive(Deserialize)]
pub struct ProfileQuery {
    pub collection: Option<String>,
}

#[derive(Deserialize)]
pub struct CollectionQuery {
    pub sort: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// BBC bech32m (`bbc1` / `tbbc1` / `rbbc1`) or a 64-char hex identity used by the indexer.
/// Returns the canonical lowercase 64-char hex identity used in SQLite.
pub fn normalize_profile_address(raw: &str) -> Result<String, String> {
    crate::addr::normalize_identity(raw).map(|a| a.hex)
}

fn display_identity(hex_id: &str, hrp: &str) -> String {
    if hex_id.is_empty() {
        return String::new();
    }
    crate::addr::encode_bech32m(hrp, hex_id).unwrap_or_else(|| hex_id.to_string())
}

fn decorate_profile(mut p: crate::db::ProfileDto, hrp: &str) -> crate::db::ProfileDto {
    p.address_hex = p.address.clone();
    p.address = display_identity(&p.address_hex, hrp);
    p
}

fn decorate_account(mut a: crate::db::AccountDto, hrp: &str) -> crate::db::AccountDto {
    a.address_hex = a.address.clone();
    a.address = display_identity(&a.address_hex, hrp);
    a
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
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; connect-src 'self' http://127.0.0.1:47371 https://ipfs.io https://dweb.link https://cloudflare-ipfs.com https://gateway.pinata.cloud https://arweave.net https://api.pinata.cloud https://rpc.filebase.io; object-src 'none'; base-uri 'self'; frame-ancestors 'none'",
    );
    Router::new()
        .route("/", get(serve_index))
        .route("/mint", get(serve_index))
        .route("/item/{coll}/{id}", get(share_item))
        .route("/collection/{id}", get(share_collection))
        .route("/robots.txt", get(serve_robots))
        .route("/styles.css", get(serve_css))
        .route("/app.js", get(serve_js))
        .route("/mint-art.js", get(serve_mint_art))
        .route("/create-pack.js", get(serve_create_pack))
        .route("/create-wizard.js", get(serve_create_wizard))
        .route("/bridge.js", get(serve_bridge_js))
        .route("/bridge-crypto.js", get(serve_bridge_crypto_js))
        .route("/vendor/noble-bridge.js", get(serve_noble_bridge_js))
        .route("/contracts/bbc_nft_launch.wasm", get(serve_launch_wasm))
        .route("/favicon.ico", get(serve_favicon_ico))
        .route("/favicon.svg", get(serve_favicon_ico))
        .route("/favicon-16x16.png", get(serve_favicon_16))
        .route("/favicon-32x32.png", get(serve_favicon_32))
        .route("/apple-touch-icon.png", get(serve_apple_touch_icon))
        .route(
            "/apple-touch-icon-precomposed.png",
            get(serve_apple_touch_icon),
        )
        .route("/icon-192.png", get(serve_icon_192))
        .route("/brand/logo-128.png", get(serve_logo_128))
        .route(
            "/brand/imperial-tesserae-banner.webp",
            get(serve_imperial_banner),
        )
        .route("/og-image.png", get(serve_og_image))
        .route(
            "/api/v1/bridge/config",
            get(crate::bridge_api::bridge_config),
        )
        .route(
            "/api/v1/bridge/status",
            get(crate::bridge_api::bridge_status),
        )
        .route("/api/v1/bridge/locks", get(crate::bridge_api::bridge_locks))
        .route("/api/v1/bridge/burns", get(crate::bridge_api::bridge_burns))
        .route("/api/v1/bridge/sigs", get(crate::bridge_api::bridge_sigs))
        .route(
            "/api/v1/bridge/bbc-chain",
            get(crate::bridge_api::bridge_bbc_chain),
        )
        .route(
            "/api/v1/bridge/base-rpc",
            post(crate::bridge_api::bridge_base_rpc),
        )
        .route(
            "/api/v1/bridge/validate-burn",
            post(crate::bridge_api::validate_burn),
        )
        .route(
            "/api/v1/bridge/simulate-lock",
            post(crate::bridge_api::simulate_lock),
        )
        .route(
            "/api/v1/bridge/mock/lock",
            post(crate::bridge_api::mock_lock),
        )
        .route(
            "/api/v1/bridge/mock/burn",
            post(crate::bridge_api::mock_burn),
        )
        .route(
            "/api/v1/bridge/mock/claim",
            post(crate::bridge_api::mock_claim),
        )
        .route("/api/v1/health", get(health))
        .route("/api/v1/stats", get(stats))
        .route("/api/v1/collections", get(list_collections))
        .route("/api/v1/collections/{id}", get(get_collection))
        .route(
            "/api/v1/collections/{id}/profile/challenge",
            post(profile_challenge),
        )
        .route("/api/v1/collections/{id}/profile", post(profile_update))
        .route(
            "/api/v1/collections/{id}/profile/reset",
            post(profile_reset),
        )
        .route("/api/v1/collections/{id}/media/{kind}", get(profile_media))
        .route("/api/v1/items", get(list_items))
        .route("/api/v1/items/{coll}/{id}", get(get_item))
        .route("/api/v1/mint/status", get(mint_status))
        .route("/api/v1/mints", get(list_mints))
        .route("/api/v1/mints/{id}", get(get_launch_mint))
        .route("/api/v1/create/config", get(create_config))
        .route("/api/v1/create/validate-uri", post(create_validate_uri))
        .route("/api/v1/create/encode-init", post(create_encode_init))
        .route("/api/v1/create/register", post(create_register))
        .route("/api/v1/create/demo-launch", post(create_demo_launch))
        .route("/api/v1/chain/simulate", post(chain_simulate))
        .route("/api/v1/chain/broadcast", post(chain_broadcast))
        .route("/api/v1/chain/tx/{txid}", get(chain_tx_status))
        .fallback(not_found_page)
        .route("/api/v1/tx/encode/launch-mint", post(tx_launch_mint))
        .route("/api/v1/ipfs/{*path}", get(ipfs_proxy))
        .route("/api/v1/listings", get(list_listings))
        .route("/api/v1/auctions", get(list_auctions))
        .route("/api/v1/offers", get(list_offers))
        .route("/api/v1/collection-offers", get(list_collection_offers))
        .route("/api/v1/collection-offers/best", get(best_collection_offer))
        .route("/api/v1/activity", get(list_activity))
        .route("/api/v1/search", get(search_marketplace))
        .route("/api/v1/account/{addr}", get(get_account))
        .route("/api/v1/profile", get(get_profile_empty))
        .route("/api/v1/profile/{address}", get(get_profile))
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
        .route(
            "/api/v1/tx/encode/prepare-accept-offer",
            post(tx_prepare_accept_offer),
        )
        .route(
            "/api/v1/tx/encode/finalize-accept-offer",
            post(tx_finalize_accept_offer),
        )
        .route(
            "/api/v1/tx/encode/cancel-offer-intent",
            post(tx_cancel_offer_intent),
        )
        .route("/api/v1/tx/encode/withdraw", post(tx_withdraw))
        .route(
            "/api/v1/tx/encode/make-collection-offer",
            post(tx_make_collection_offer),
        )
        .route(
            "/api/v1/tx/encode/cancel-collection-offer",
            post(tx_cancel_collection_offer),
        )
        .route(
            "/api/v1/tx/encode/prepare-accept-collection-offer",
            post(tx_prepare_accept_collection_offer),
        )
        .route(
            "/api/v1/tx/encode/finalize-accept-collection-offer",
            post(tx_finalize_accept_collection_offer),
        )
        .route(
            "/api/v1/tx/encode/cancel-collection-offer-intent",
            post(tx_cancel_collection_offer_intent),
        )
        .route(
            "/api/v1/tx/encode/withdraw-offers",
            post(tx_withdraw_offers),
        )
        .route("/api/v1/tx/encode/mint", post(tx_mint))
        .route("/api/v1/tx/encode/mint-init", post(tx_mint_init))
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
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
        .layer(CompressionLayer::new().gzip(true))
}

fn asset_etag(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("\"{}\"", hex::encode(hasher.finalize()))
}

fn cached_bytes(
    content_type: &'static str,
    bytes: &'static [u8],
    headers: &HeaderMap,
    cache_control: &'static str,
) -> Response {
    let etag = asset_etag(bytes);
    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == etag)
    {
        return (
            StatusCode::NOT_MODIFIED,
            [
                (header::ETAG, etag),
                (header::CACHE_CONTROL, cache_control.to_string()),
            ],
        )
            .into_response();
    }
    (
        [
            (header::CONTENT_TYPE, content_type.to_string()),
            (header::ETAG, etag),
            (header::CACHE_CONTROL, cache_control.to_string()),
        ],
        bytes,
    )
        .into_response()
}

async fn serve_index(headers: HeaderMap) -> Response {
    cached_bytes(
        "text/html; charset=utf-8",
        INDEX_HTML.as_bytes(),
        &headers,
        "no-cache",
    )
}

async fn serve_css(headers: HeaderMap) -> Response {
    cached_bytes(
        "text/css; charset=utf-8",
        STYLES_CSS.as_bytes(),
        &headers,
        "no-cache",
    )
}

async fn serve_js(headers: HeaderMap) -> Response {
    cached_bytes(
        "application/javascript; charset=utf-8",
        APP_JS.as_bytes(),
        &headers,
        "no-cache",
    )
}

async fn serve_robots() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        "User-agent: *\nAllow: /\n",
    )
        .into_response()
}

async fn not_found_page() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\" /><title>Page not found — Blazar Bazaar</title></head><body><h1>Page not found</h1><p><a href=\"/\">Back to Blazar Bazaar</a></p></body></html>",
    )
        .into_response()
}

fn html_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn spa_with_meta(title: &str, description: &str, image: &str, url: &str) -> String {
    let mut html = INDEX_HTML.to_string();
    html = html.replace(
        "<title>Blazar Bazaar — BBC NFT Marketplace</title>",
        &format!("<title>{}</title>", html_escape(title)),
    );
    html = html.replace(
        "content=\"Blazar Bazaar — BBC NFT Marketplace\"",
        &format!("content=\"{}\"", html_escape(title)),
    );
    html = html.replace(
        "content=\"The NFT marketplace on Blazar Bot Chain. Discover, collect, and auction native BBC NFTs.\"",
        &format!("content=\"{}\"", html_escape(description)),
    );
    html = html.replace(
        "content=\"The NFT marketplace on Blazar Bot Chain.\"",
        &format!("content=\"{}\"", html_escape(description)),
    );
    if !image.is_empty() {
        html = html.replace(
            "content=\"https://nft.blazarforce.net/og-image.png\"",
            &format!("content=\"{}\"", html_escape(image)),
        );
    }
    html = html.replace(
        "content=\"https://nft.blazarforce.net/\"",
        &format!("content=\"{}\"", html_escape(url)),
    );
    html
}

async fn share_item(State(st): State<AppState>, Path((coll, id)): Path<(String, u64)>) -> Response {
    let detail = {
        let Ok(db) = st.db.lock() else {
            return lock_err_resp();
        };
        db.get_item(&coll, id).ok().flatten()
    };
    let Some(detail) = detail else {
        return not_found_page().await;
    };
    let title = format!("{} — Blazar Bazaar", detail.item.name);
    let description = format!(
        "{} from {} on Blazar Bot Chain.",
        detail.item.name, detail.item.coll_name
    );
    let image = if detail.item.preview_url.is_empty() {
        detail.item.image_url.clone()
    } else {
        detail.item.preview_url.clone()
    };
    let image = if image.starts_with('/') {
        format!("https://nft.blazarforce.net{image}")
    } else {
        image
    };
    let url = format!("https://nft.blazarforce.net/item/{coll}/{id}");
    Html(spa_with_meta(&title, &description, &image, &url)).into_response()
}

async fn share_collection(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    let detail = {
        let Ok(db) = st.db.lock() else {
            return lock_err_resp();
        };
        db.get_collection_items(&id, crate::db::CollectionItemSort::PriceAsc, 1, 0)
            .ok()
            .flatten()
    };
    let Some(detail) = detail else {
        return not_found_page().await;
    };
    let title = format!("{} — Blazar Bazaar", detail.collection.name);
    let description = if detail.collection.description.is_empty() {
        format!("{} on Blazar Bot Chain.", detail.collection.name)
    } else {
        detail.collection.description.clone()
    };
    let image = if detail.collection.banner_url.starts_with('/') {
        format!(
            "https://nft.blazarforce.net{}",
            detail.collection.banner_url
        )
    } else if !detail.collection.banner_url.is_empty() {
        detail.collection.banner_url.clone()
    } else {
        String::new()
    };
    let url = format!("https://nft.blazarforce.net/collection/{id}");
    Html(spa_with_meta(&title, &description, &image, &url)).into_response()
}

fn brand_asset(content_type: &'static str, bytes: &'static [u8]) -> Response {
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=86400"),
            ),
        ],
        bytes,
    )
        .into_response()
}

async fn serve_favicon_ico() -> Response {
    brand_asset("image/x-icon", FAVICON_ICO)
}

async fn serve_favicon_16() -> Response {
    brand_asset("image/png", FAVICON_PNG_16)
}

async fn serve_favicon_32() -> Response {
    brand_asset("image/png", FAVICON_PNG_32)
}

async fn serve_apple_touch_icon() -> Response {
    brand_asset("image/png", APPLE_TOUCH_ICON)
}

async fn serve_icon_192() -> Response {
    brand_asset("image/png", ICON_192)
}

async fn serve_logo_128() -> Response {
    brand_asset("image/png", LOGO_128)
}

async fn serve_og_image() -> Response {
    brand_asset("image/png", OG_IMAGE)
}

async fn serve_imperial_banner() -> Response {
    brand_asset("image/webp", IMPERIAL_BANNER)
}

async fn serve_mint_art(headers: HeaderMap) -> Response {
    cached_bytes(
        "application/javascript; charset=utf-8",
        MINT_ART_JS.as_bytes(),
        &headers,
        "no-cache",
    )
}

async fn serve_create_pack(headers: HeaderMap) -> Response {
    cached_bytes(
        "application/javascript; charset=utf-8",
        CREATE_PACK_JS.as_bytes(),
        &headers,
        "no-cache",
    )
}

async fn serve_create_wizard(headers: HeaderMap) -> Response {
    cached_bytes(
        "application/javascript; charset=utf-8",
        CREATE_WIZARD_JS.as_bytes(),
        &headers,
        "no-cache",
    )
}

async fn serve_bridge_js(headers: HeaderMap) -> Response {
    cached_bytes(
        "application/javascript; charset=utf-8",
        BRIDGE_JS.as_bytes(),
        &headers,
        "no-cache",
    )
}

async fn serve_bridge_crypto_js(headers: HeaderMap) -> Response {
    cached_bytes(
        "application/javascript; charset=utf-8",
        BRIDGE_CRYPTO_JS.as_bytes(),
        &headers,
        "no-cache",
    )
}

async fn serve_noble_bridge_js(headers: HeaderMap) -> Response {
    cached_bytes(
        "application/javascript; charset=utf-8",
        NOBLE_BRIDGE_JS.as_bytes(),
        &headers,
        "no-cache",
    )
}

async fn serve_launch_wasm() -> Response {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/wasm"),
        )],
        LAUNCH_WASM,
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
        offers_contract: st.offers_contract,
        contract_code_hash: CONTRACT_CODE_HASH,
        offers_code_hash: crate::codec::OFFERS_CODE_HASH,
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

async fn get_collection(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<CollectionQuery>,
) -> Response {
    let Some(sort) = CollectionItemSort::parse(q.sort.as_deref()) else {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "invalid sort; use price_asc, price_desc, or id",
        );
    };
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.get_collection_items(
        &id,
        sort,
        clamp_collection_items_limit(q.limit),
        clamp_collection_items_offset(q.offset),
    ) {
        Ok(Some(c)) => Json(c).into_response(),
        Ok(None) => err_resp(StatusCode::NOT_FOUND, "collection not found"),
        Err(e) => db_err_resp("api", e),
    }
}

async fn list_items(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.list_recent_items(clamp_list_limit(q.limit)) {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn mint_status(State(st): State<AppState>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.mint_status(&st.mint_contract) {
        Ok(mut v) => {
            v.explorer_base_url = if st.explorer_base_url.is_empty() {
                DEFAULT_EXPLORER_BASE_URL.to_string()
            } else {
                st.explorer_base_url.clone()
            };
            Json(v).into_response()
        }
        Err(e) => db_err_resp("api", e),
    }
}

async fn ipfs_proxy(State(st): State<AppState>, Path(path): Path<String>) -> Response {
    if !cid_path_ok(&path) {
        return err_resp(StatusCode::BAD_REQUEST, "invalid ipfs path");
    }
    let uri = format!("ipfs://{path}");
    {
        let Ok(db) = st.db.lock() else {
            return lock_err_resp();
        };
        if let Ok(Some((body, ctype))) = db.cache_get(&uri) {
            return ipfs_cached_response(body, &ctype);
        }
    }
    let url = match ipfs_to_http(&st.ipfs_gateway, &uri) {
        Ok(u) => u,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    match fetch_bytes(&url, 2 * 1024 * 1024).await {
        Ok(body) => {
            let ctype = if path.ends_with(".json") {
                "application/json"
            } else if path.ends_with(".jpg") || path.ends_with(".jpeg") {
                "image/jpeg"
            } else if path.ends_with(".png") {
                "image/png"
            } else {
                "application/octet-stream"
            };
            if let Ok(db) = st.db.lock() {
                let _ = db.cache_put(&uri, &body, ctype);
            }
            ipfs_cached_response(body, ctype)
        }
        Err(_) => {
            if is_ipfs_image_path(&path) {
                return ipfs_image_fallback(&path);
            }
            err_resp(StatusCode::BAD_GATEWAY, "ipfs gateway unavailable")
        }
    }
}

fn ipfs_cached_response(body: Vec<u8>, ctype: &str) -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_str(ctype)
                    .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=31536000, immutable"),
            ),
        ],
        body,
    )
        .into_response()
}

fn is_ipfs_image_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".png")
        || lower.ends_with(".webp")
        || lower.ends_with(".svg")
        || lower.ends_with(".gif")
}

fn ipfs_image_fallback(path: &str) -> Response {
    let mut h = 2166136261u32;
    for b in path.as_bytes() {
        h ^= u32::from(*b);
        h = h.wrapping_mul(16777619);
    }
    let grounds = ["#1b3f8b", "#8b1e3f", "#0f6b4c", "#6d4e1d", "#3a2a16"];
    let figures = ["#e8c547", "#f6e27a", "#f3e6c4", "#d4456a", "#2bb37f"];
    let ground = grounds
        .get((h as usize).checked_rem(grounds.len()).unwrap_or(0))
        .copied()
        .unwrap_or("#1b3f8b");
    let figure = figures
        .get(((h >> 5) as usize).checked_rem(figures.len()).unwrap_or(0))
        .copied()
        .unwrap_or("#e8c547");
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 400 400'>\
         <defs><radialGradient id='g' cx='50%' cy='42%' r='62%'>\
         <stop offset='0%' stop-color='#3a2a16'/>\
         <stop offset='55%' stop-color='{ground}'/>\
         <stop offset='100%' stop-color='#1b3f8b'/>\
         </radialGradient></defs>\
         <rect width='400' height='400' fill='url(#g)'/>\
         <circle cx='200' cy='200' r='156' fill='none' stroke='#e8c547' stroke-width='12'/>\
         <circle cx='200' cy='200' r='138' fill='none' stroke='#8b1e3f' stroke-width='4'/>\
         <circle cx='200' cy='176' r='42' fill='#f3e6c4'/>\
         <ellipse cx='200' cy='258' rx='62' ry='74' fill='{figure}'/>\
         <path d='M128 168c18-46 126-46 144 0' fill='none' stroke='#f6e27a' stroke-width='8'/>\
         </svg>"
    );
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("image/svg+xml; charset=utf-8"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=300"),
            ),
        ],
        svg,
    )
        .into_response()
}

pub async fn run_metadata_loop(db: SharedDb, gateway: String) {
    loop {
        let pending = {
            match db.lock() {
                Ok(g) => g.pending_metadata_uris(8).unwrap_or_default(),
                Err(_) => Vec::new(),
            }
        };
        for (coll, id, uri) in pending {
            let cached = db
                .lock()
                .ok()
                .and_then(|g| g.cache_get(&uri).ok().flatten());
            let body = if let Some((b, _)) = cached {
                b
            } else if let Ok(url) = ipfs_to_http(&gateway, &uri) {
                match fetch_bytes(&url, crate::ipfs::MAX_METADATA_BYTES).await {
                    Ok(b) => {
                        if let Ok(g) = db.lock() {
                            let _ = g.cache_put(&uri, &b, "application/json");
                        }
                        b
                    }
                    Err(_) => continue,
                }
            } else {
                continue;
            };
            if let Ok(meta) = parse_metadata_json(&body) {
                let traits = meta.traits.to_string();
                if let Ok(g) = db.lock() {
                    let _ = g.apply_resolved_metadata(
                        &coll,
                        id,
                        &meta.name,
                        &traits,
                        &meta.image_uri,
                        &meta.preview_uri,
                    );
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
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
    let limit = clamp_list_limit(q.limit);
    let result = if q.include_expired.unwrap_or(false) {
        db.list_expired_offers(q.collection.as_deref(), q.item_id, limit)
    } else {
        db.list_offers(q.collection.as_deref(), q.item_id, limit)
    };
    match result {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn list_collection_offers(
    State(st): State<AppState>,
    Query(q): Query<ListQuery>,
) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    let buyer = match q.buyer.as_deref() {
        Some(raw) if !raw.trim().is_empty() => match normalize_profile_address(raw) {
            Ok(a) => Some(a),
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        },
        _ => None,
    };
    match db.list_collection_offers(
        q.collection.as_deref(),
        buyer.as_deref(),
        clamp_list_limit(q.limit),
    ) {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn best_collection_offer(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Response {
    let Some(coll) = q.collection.as_deref() else {
        return bad_request("collection query parameter is required");
    };
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.best_collection_offer(coll) {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn list_activity(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    let limit = clamp_list_limit(q.limit);
    let address = match q.address.as_deref() {
        Some(raw) if !raw.trim().is_empty() => match normalize_profile_address(raw) {
            Ok(a) => Some(a),
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        },
        _ => None,
    };
    match db.list_activity_filtered(
        q.collection.as_deref(),
        q.item_id,
        q.event_type.as_deref().filter(|s| !s.is_empty()),
        address.as_deref(),
        q.before_id,
        limit,
    ) {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn search_marketplace(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Response {
    let query = q.q.as_deref().unwrap_or("").trim();
    if query.is_empty() {
        return bad_request("q query parameter is required");
    }
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.search(query, clamp_list_limit(q.limit)) {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn get_account(State(st): State<AppState>, Path(addr): Path<String>) -> Response {
    let parsed = match crate::addr::normalize_identity(&addr) {
        Ok(a) => a,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.get_account(&parsed.hex) {
        Ok(a) => Json(decorate_account(a, &parsed.hrp)).into_response(),
        Err(e) => db_err_resp("api", e),
    }
}

async fn get_profile_empty() -> Response {
    Json(crate::db::ProfileDto::empty("")).into_response()
}

async fn get_profile(
    State(st): State<AppState>,
    Path(address): Path<String>,
    Query(q): Query<ProfileQuery>,
) -> Response {
    let parsed = match crate::addr::normalize_identity(&address) {
        Ok(a) => a,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    if parsed.hex.is_empty() {
        return Json(crate::db::ProfileDto::empty("")).into_response();
    }
    let coll = q
        .collection
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.get_profile(&parsed.hex, coll) {
        Ok(p) => Json(decorate_profile(p, &parsed.hrp)).into_response(),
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
    to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    calldata: Option<String>,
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
        to: None,
        value: None,
        calldata: None,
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
        to: None,
        value: None,
        calldata: None,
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
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Always call create_listing / create_auction / prepare_accept_offer / prepare_accept_collection_offer BEFORE transferring an NFT to the matching escrow contract.".to_string(),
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
        to: None,
        value: None,
        calldata: None,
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
        to: None,
        value: None,
        calldata: None,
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
        to: None,
        value: None,
        calldata: None,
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
        to: None,
        value: None,
        calldata: None,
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
        to: None,
        value: None,
        calldata: None,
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
        to: None,
        value: None,
        calldata: None,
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
        to: None,
        value: None,
        calldata: None,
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
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Credits buyer's pending withdrawal balance; call withdraw() to claim BBC."
            .to_string(),
    })
    .into_response()
}

async fn tx_prepare_accept_offer(State(st): State<AppState>, Json(req): Json<IdReq>) -> Response {
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("prepare_accept_offer"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_u64_id(req.id)),
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Step 1 of 2: lock the NFT for this offer. Step 2: Module-2 TRANSFER to the market contract, then finalize_accept_offer.".to_string(),
    })
    .into_response()
}

async fn tx_finalize_accept_offer(State(st): State<AppState>, Json(req): Json<IdReq>) -> Response {
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("finalize_accept_offer"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_u64_id(req.id)),
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Step 2 of 2: after the NFT is held by nft-market, settle the offer. Seller proceeds are claimed with withdraw().".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct CollItemReq {
    coll_id: String,
    item_id: u64,
}

async fn tx_cancel_offer_intent(
    State(st): State<AppState>,
    Json(req): Json<CollItemReq>,
) -> Response {
    let Ok(coll) = parse_hex32(&req.coll_id) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid coll_id");
    };
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.market_contract),
        entry: Some("cancel_offer_intent"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_coll_item(&coll, req.item_id)),
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Reclaim the NFT if the buyer cancelled or the offer expired after deposit."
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
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Withdraws caller's entire pull-over-push BBC balance (sale proceeds, royalties, outbid/offer refunds).".to_string(),
    })
        .into_response()
}

fn require_offers_contract(st: &AppState) -> Result<String, Response> {
    if st.offers_contract.is_empty() {
        Err(err_resp(
            StatusCode::BAD_REQUEST,
            "collection-offers contract is not configured; pass --offers-contract",
        ))
    } else {
        Ok(st.offers_contract.clone())
    }
}

#[derive(Deserialize)]
struct MakeCollectionOfferReq {
    coll_id: String,
    price_base: String,
    quantity: Option<u64>,
    expires_at: u64,
}

async fn tx_make_collection_offer(
    State(st): State<AppState>,
    Json(req): Json<MakeCollectionOfferReq>,
) -> Response {
    let contract = match require_offers_contract(&st) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let (Ok(coll), Ok(price)) = (parse_hex32(&req.coll_id), parse_u128(&req.price_base)) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid coll_id or price_base");
    };
    if let Err(e) = check_market_amount("price_base", price) {
        return bad_request(e);
    }
    let quantity = req.quantity.unwrap_or(1);
    if quantity == 0 || quantity > 10_000 {
        return bad_request("quantity must be between 1 and 10000");
    }
    if req.expires_at == 0 {
        return bad_request("expires_at must be a future block height");
    }
    let Some(escrow) = price.checked_mul(u128::from(quantity)) else {
        return bad_request("price_base * quantity overflow");
    };
    if escrow > MARKET_MAX_PRICE {
        return bad_request("escrow exceeds maximum price");
    }
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(contract),
        entry: Some("make_collection_offer"),
        value_base: escrow.to_string(),
        args_hex: hex::encode(encode_make_collection_offer(
            &coll,
            price,
            quantity,
            req.expires_at,
        )),
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Escrows price_per_item * quantity BBC for any unique NFT in the collection."
            .to_string(),
    })
    .into_response()
}

async fn tx_cancel_collection_offer(
    State(st): State<AppState>,
    Json(req): Json<IdReq>,
) -> Response {
    let contract = match require_offers_contract(&st) {
        Ok(c) => c,
        Err(r) => return r,
    };
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(contract),
        entry: Some("cancel_collection_offer"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_u64_id(req.id)),
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Buyer anytime, or anyone after expires_at. Remaining escrow is credited for withdraw().".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct OfferItemReq {
    offer_id: u64,
    item_id: u64,
}

async fn tx_prepare_accept_collection_offer(
    State(st): State<AppState>,
    Json(req): Json<OfferItemReq>,
) -> Response {
    let contract = match require_offers_contract(&st) {
        Ok(c) => c,
        Err(r) => return r,
    };
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(contract),
        entry: Some("prepare_accept_collection_offer"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_offer_item(req.offer_id, req.item_id)),
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Step 1 of 2: lock the chosen NFT. Step 2: Module-2 TRANSFER to the collection-offers contract, then finalize.".to_string(),
    })
    .into_response()
}

async fn tx_finalize_accept_collection_offer(
    State(st): State<AppState>,
    Json(req): Json<OfferItemReq>,
) -> Response {
    let contract = match require_offers_contract(&st) {
        Ok(c) => c,
        Err(r) => return r,
    };
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(contract),
        entry: Some("finalize_accept_collection_offer"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_offer_item(req.offer_id, req.item_id)),
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note:
            "Step 2 of 2: after the NFT is held by the collection-offers contract, settle one fill."
                .to_string(),
    })
    .into_response()
}

async fn tx_cancel_collection_offer_intent(
    State(st): State<AppState>,
    Json(req): Json<CollItemReq>,
) -> Response {
    let contract = match require_offers_contract(&st) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let Ok(coll) = parse_hex32(&req.coll_id) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid coll_id");
    };
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(contract),
        entry: Some("cancel_collection_offer_intent"),
        value_base: "0".to_string(),
        args_hex: hex::encode(encode_coll_item(&coll, req.item_id)),
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Reclaim the NFT if the collection offer was cancelled or expired after deposit."
            .to_string(),
    })
    .into_response()
}

async fn tx_withdraw_offers(State(st): State<AppState>) -> Response {
    let contract = match require_offers_contract(&st) {
        Ok(c) => c,
        Err(r) => return r,
    };
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(contract),
        entry: Some("withdraw"),
        value_base: "0".to_string(),
        args_hex: String::new(),
        to: None,
        value: None,
        calldata: None,
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Withdraws caller's pull-payment BBC balance on the collection-offers contract."
            .to_string(),
    })
    .into_response()
}

async fn tx_mint(State(st): State<AppState>) -> Response {
    if st.mint_contract.is_empty() {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "mint contract is not configured; pass --mint-contract",
        );
    }
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.mint_contract.clone()),
        entry: Some("mint"),
        value_base: MINT_PRICE_BASE.to_string(),
        args_hex: String::new(),
        to: Some(st.mint_contract),
        value: Some(MINT_PRICE_BASE.to_string()),
        calldata: Some(String::new()),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Pay exactly 1 BBC (1000000000000000000 base units) to mint 1 randomized Imperial Tesserae NFT. Sign with Blazar Wallet or bbc-sdk; simulate with bbc_simulate before broadcasting.".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct MintInitReq {
    treasury_hex: String,
    shuffle_seed_hex: Option<String>,
    salt_hex: Option<String>,
    provenance_hex: Option<String>,
    name: Option<String>,
    base_uri: Option<String>,
    royalty_bps: Option<u16>,
    max_supply: Option<u64>,
}

async fn tx_mint_init(State(st): State<AppState>, Json(req): Json<MintInitReq>) -> Response {
    let Ok(treasury) = parse_hex32(&req.treasury_hex) else {
        return err_resp(StatusCode::BAD_REQUEST, "treasury_hex must be 32-byte hex");
    };
    let seed = match req.shuffle_seed_hex.as_deref() {
        Some(s) => match parse_hex32(s) {
            Ok(v) => v,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        },
        None => [0x5E; 32],
    };
    let salt = match req.salt_hex.as_deref() {
        Some(s) => match parse_hex32(s) {
            Ok(v) => v,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        },
        None => [0x51; 32],
    };
    let provenance = match req.provenance_hex.as_deref() {
        Some(s) => match parse_hex32(s) {
            Ok(v) => v,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        },
        None => match parse_hex32(IMPERIAL_PROVENANCE) {
            Ok(v) => v,
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e),
        },
    };
    let name = req.name.unwrap_or_else(|| IMPERIAL_NAME.to_string());
    let base_uri = req
        .base_uri
        .unwrap_or_else(|| IMPERIAL_BASE_URI.to_string());
    let args = match encode_mint_init(&crate::codec::MintInitArgs {
        treasury: &treasury,
        shuffle_seed: &seed,
        provenance: &provenance,
        mint_price: ONE_BBC,
        max_supply: req.max_supply.unwrap_or(IMPERIAL_MAX_SUPPLY),
        royalty_bps: req.royalty_bps.unwrap_or(500),
        salt: &salt,
        name: &name,
        base_uri: &base_uri,
    }) {
        Ok(a) => a,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(st.mint_contract.clone()),
        entry: Some("init"),
        value_base: "0".to_string(),
        args_hex: hex::encode(&args),
        to: Some(st.mint_contract),
        value: Some("0".to_string()),
        calldata: Some(hex::encode(args)),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "BBC runs init inside the deploy transaction itself. Put these encoded init args on the deploy tx (value = 0). There is no separate follow-up init call. This encoder never broadcasts.".to_string(),
    })
    .into_response()
}

async fn create_config(State(st): State<AppState>) -> Response {
    let rec = st
        .db
        .lock()
        .ok()
        .map(|g| g.recommended_confirmations())
        .unwrap_or(120);
    let _ = crate::create_pack::self_check();
    Json(serde_json::json!({
        "launch_code_hash": LAUNCH_CODE_HASH,
        "wasm_url": "/contracts/bbc_nft_launch.wasm",
        "max_supply": crate::create_pack::MAX_SUPPLY,
        "max_royalty_bps": 2500,
        "recommended_confirmations": rec,
        "mode": st.mode,
        "hosts_media": false,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct UriReq {
    uri: String,
}

async fn create_validate_uri(Json(req): Json<UriReq>) -> Response {
    match crate::create_pack::validate_base_uri(&req.uri) {
        Ok(uri) => Json(serde_json::json!({ "ok": true, "uri": uri })).into_response(),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct EncodeInitReq {
    treasury: String,
    name: String,
    base_uri: String,
    max_supply: u64,
    royalty_bps: u16,
    mint_mode: u8,
    price_bbc: Option<String>,
    price_base: Option<String>,
    start_height: Option<u64>,
    salt_hex: Option<String>,
}

fn parse_price_base(req_base: Option<&str>, req_bbc: Option<&str>) -> Result<u128, String> {
    if let Some(b) = req_base {
        return parse_u128(b);
    }
    let bbc = req_bbc.unwrap_or("0").trim();
    if !bbc.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err("invalid price".to_string());
    }
    let parts: Vec<&str> = bbc.split('.').collect();
    let whole = parts
        .first()
        .unwrap_or(&"0")
        .parse::<u128>()
        .map_err(|_| "invalid price".to_string())?;
    let frac = parts.get(1).copied().unwrap_or("");
    if frac.len() > 18 {
        return Err("invalid price".to_string());
    }
    let mut frac_pad = frac.to_string();
    while frac_pad.len() < 18 {
        frac_pad.push('0');
    }
    let frac_n = if frac_pad.is_empty() {
        0
    } else {
        frac_pad
            .parse::<u128>()
            .map_err(|_| "invalid price".to_string())?
    };
    whole
        .checked_mul(ONE_BBC)
        .and_then(|v| v.checked_add(frac_n))
        .ok_or_else(|| "price overflow".to_string())
}

async fn create_encode_init(Json(req): Json<EncodeInitReq>) -> Response {
    let treasury = match crate::addr::normalize_identity(&req.treasury) {
        Ok(a) => match parse_hex32(&a.hex) {
            Ok(b) => b,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        },
        Err(_) => match parse_hex32(&req.treasury) {
            Ok(b) => b,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        },
    };
    let salt = match req.salt_hex.as_deref() {
        Some(s) => match parse_hex32(s) {
            Ok(v) => v,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        },
        None => {
            let mut buf = [0u8; 32];
            if getrandom::getrandom(&mut buf).is_err() {
                return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "rng failure");
            }
            buf
        }
    };
    let price = match parse_price_base(req.price_base.as_deref(), req.price_bbc.as_deref()) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    let args = match crate::create_pack::encode_launch_init(&crate::create_pack::LaunchInit {
        treasury: &treasury,
        mint_price: price,
        max_supply: req.max_supply,
        royalty_bps: req.royalty_bps,
        start_height: req.start_height.unwrap_or(0),
        mint_mode: req.mint_mode,
        salt: &salt,
        name: &req.name,
        base_uri: &req.base_uri,
    }) {
        Ok(a) => a,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    Json(EncodedTx {
        action_type: "DeployContract",
        module: None,
        method: None,
        contract: None,
        entry: Some("init"),
        value_base: "0".to_string(),
        args_hex: hex::encode(&args),
        to: None,
        value: Some("0".to_string()),
        calldata: Some(hex::encode(&args)),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Deploy bbc-nft-launch with these init args on the deploy transaction (value = 0). BBC runs init inside deploy. Simulate before signing. This encoder never broadcasts.".to_string(),
    })
    .into_response()
}

#[derive(Deserialize)]
struct RegisterReq {
    contract: String,
}

async fn create_register(State(st): State<AppState>, Json(req): Json<RegisterReq>) -> Response {
    let contract = req.contract.trim();
    if contract.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "contract is required");
    }
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.register_launch_contract(contract, db.indexed_height()) {
        Ok(()) => Json(serde_json::json!({ "ok": true, "contract": contract })).into_response(),
        Err(e) => db_err_resp("register", e),
    }
}

#[derive(Deserialize)]
struct DemoLaunchReq {
    name: String,
    description: Option<String>,
    symbol: Option<String>,
    supply: u64,
    royalty_bps: u16,
    mint_mode: u8,
    price_bbc: Option<String>,
    start_height: Option<u64>,
    base_uri: String,
    creator: Option<String>,
}

async fn create_demo_launch(
    State(st): State<AppState>,
    Json(req): Json<DemoLaunchReq>,
) -> Response {
    if st.mode != "demo" {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "demo launch is only available in --demo mode",
        );
    }
    let uri = match crate::create_pack::validate_base_uri(&req.base_uri) {
        Ok(u) => u,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    if req.name.trim().is_empty() || req.name.len() > 32 {
        return err_resp(StatusCode::BAD_REQUEST, "name must be 1..=32 characters");
    }
    let price = match parse_price_base(None, req.price_bbc.as_deref()) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    let desc = req.description.unwrap_or_default();
    let _ = req.symbol;
    let creator = req.creator.unwrap_or_default();
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.demo_launch_collection(&crate::db::DemoLaunchWrite {
        name: req.name.trim().to_string(),
        description: desc,
        creator,
        base_uri: uri.clone(),
        supply: req.supply,
        royalty_bps: req.royalty_bps,
        mint_mode: req.mint_mode,
        price_base: price.to_string(),
        start_height: req.start_height.unwrap_or(0),
    }) {
        Ok((coll, contract)) => Json(serde_json::json!({
            "ok": true,
            "collection_id": coll,
            "mint_contract": contract,
            "base_uri": uri,
            "demo": true,
        }))
        .into_response(),
        Err(e) => db_err_resp("demo-launch", e),
    }
}

async fn list_mints(State(st): State<AppState>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.list_active_launches() {
        Ok(v) => Json(v).into_response(),
        Err(e) => db_err_resp("mints", e),
    }
}

async fn get_launch_mint(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    match db.launch_status_for_collection(&id) {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => err_resp(StatusCode::NOT_FOUND, "mint not found"),
        Err(e) => db_err_resp("mint", e),
    }
}

#[derive(Deserialize)]
struct SimulateReq {
    tx: Option<String>,
    code_hash: Option<String>,
}

async fn chain_simulate(State(st): State<AppState>, Json(req): Json<SimulateReq>) -> Response {
    if st.mode == "demo" {
        return Json(serde_json::json!({
            "ok": true,
            "gas_used": 850000,
            "fee_base": "1200000000000000",
            "fee_bbc": "0.0012",
            "demo": true,
        }))
        .into_response();
    }
    if let Some(hash) = req.code_hash.as_deref()
        && !hash.is_empty()
        && hash != LAUNCH_CODE_HASH
    {
        return err_resp(StatusCode::BAD_REQUEST, "launch code hash mismatch");
    }
    let rpc =
        std::env::var("BBC_RPC_URL").unwrap_or_else(|_| "http://127.0.0.1:8645/rpc".to_string());
    let Some(tx) = req.tx.as_deref().filter(|s| !s.is_empty()) else {
        // Unsigned deploy quote: estimate fee from a default deploy gas limit.
        return match rpc_call(&rpc, "bbc_estimateFee", serde_json::json!({ "gas_limit": 4_000_000 })).await
        {
            Ok(v) => Json(serde_json::json!({
                "ok": true,
                "gas_used": 4000000,
                "fee_base": v.get("fee_base").or_else(|| v.get("max_fee_base")).cloned().unwrap_or(serde_json::json!("0")),
                "estimate": v,
                "note": "Unsigned quote. Sign, then simulate the raw transaction with bbc_simulate before broadcast.",
            }))
            .into_response(),
            Err(_) => Json(serde_json::json!({
                "ok": true,
                "gas_used": 4000000,
                "fee_bbc": "unknown",
                "note": "RPC fee estimate unavailable; wallet simulation still runs before broadcast.",
            }))
            .into_response(),
        };
    };
    match rpc_call(&rpc, "bbc_simulate", serde_json::json!({ "tx": tx })).await {
        Ok(v) => {
            let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false)
                || v.get("status").and_then(|x| x.as_str()) == Some("success");
            Json(serde_json::json!({
                "ok": ok,
                "gas_used": v.get("gas_used").cloned().unwrap_or(serde_json::json!(0)),
                "fee_base": v.get("fee_base").cloned().unwrap_or(serde_json::json!("0")),
                "simulation": v,
            }))
            .into_response()
        }
        Err(e) => err_resp(StatusCode::BAD_GATEWAY, e),
    }
}

#[derive(Deserialize)]
struct BroadcastReq {
    tx: String,
}

async fn chain_broadcast(State(st): State<AppState>, Json(req): Json<BroadcastReq>) -> Response {
    if st.mode == "demo" {
        return err_resp(StatusCode::BAD_REQUEST, "demo mode never broadcasts");
    }
    if st.mode == "mainnet" {
        return err_resp(
            StatusCode::FORBIDDEN,
            "this server will not broadcast mainnet transactions",
        );
    }
    let rpc =
        std::env::var("BBC_RPC_URL").unwrap_or_else(|_| "http://127.0.0.1:8645/rpc".to_string());
    match rpc_call(
        &rpc,
        "bbc_sendRawTransaction",
        serde_json::json!({ "tx": req.tx }),
    )
    .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => err_resp(StatusCode::BAD_GATEWAY, e),
    }
}

async fn chain_tx_status(
    State(st): State<AppState>,
    Path(txid): Path<String>,
    Query(q): Query<TxStatusQuery>,
) -> Response {
    if st.mode == "demo" {
        return Json(serde_json::json!({
            "txid": txid,
            "confirmations": 120,
            "recommended_confirmations": 120,
            "included": true,
            "final": true,
        }))
        .into_response();
    }
    let rpc =
        std::env::var("BBC_RPC_URL").unwrap_or_else(|_| "http://127.0.0.1:8645/rpc".to_string());
    match rpc_call(
        &rpc,
        "bbc_getTransaction",
        serde_json::json!({ "txid": txid }),
    )
    .await
    {
        Ok(v) => {
            let conf = v.get("confirmations").and_then(|c| c.as_u64()).unwrap_or(0);
            let failed = v.get("status").and_then(|s| s.as_str()).is_some_and(|s| {
                s.eq_ignore_ascii_case("failed") || s.eq_ignore_ascii_case("error")
            });
            let need = st
                .db
                .lock()
                .ok()
                .map(|g| g.recommended_confirmations())
                .unwrap_or(120);
            let mut body = serde_json::json!({
                "txid": txid,
                "confirmations": conf,
                "recommended_confirmations": need,
                "included": conf > 0,
                "failed": failed,
                "final": conf >= need && !failed,
            });
            if q.raw.unwrap_or(false)
                && let Some(obj) = body.as_object_mut()
            {
                obj.insert("tx".to_string(), v);
            }
            Json(body).into_response()
        }
        Err(e) => err_resp(StatusCode::BAD_GATEWAY, e),
    }
}

#[derive(Deserialize)]
struct LaunchMintReq {
    contract: String,
}

async fn tx_launch_mint(Json(req): Json<LaunchMintReq>) -> Response {
    Json(EncodedTx {
        action_type: "CallContract",
        module: None,
        method: None,
        contract: Some(req.contract),
        entry: Some("mint"),
        value_base: "0".to_string(),
        args_hex: String::new(),
        to: None,
        value: None,
        calldata: Some(String::new()),
        derived_collection_id: None,
        metadata_sha3_hex: None,
        note: "Public mint on a creator launch contract. Pay the collection mint price. Simulate with bbc_simulate before broadcasting.".to_string(),
    })
    .into_response()
}

async fn rpc_call(
    url: &str,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    let body = serde_json::json!({"jsonrpc":"2.0","id":1,"method": method, "params": params});
    let resp = client
        .post(url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("rpc transport error: {e}"))?;
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("rpc json error: {e}"))?;
    if let Some(err) = val.get("error") {
        return Err(format!("rpc error: {err}"));
    }
    val.get("result")
        .cloned()
        .ok_or_else(|| "missing rpc result".to_string())
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn random_nonce_hex() -> Result<String, String> {
    let mut buf = [0u8; 32];
    getrandom::getrandom(&mut buf).map_err(|_| "rng failure".to_string())?;
    Ok(hex::encode(buf))
}

#[derive(Serialize)]
struct ProfileChallengeDto {
    collection_id: String,
    creator: String,
    nonce: String,
    expires_at: u64,
    message: String,
    sign_context: &'static str,
    scheme: &'static str,
}

#[derive(Deserialize)]
struct ProfileAuthBody {
    nonce: String,
    public_key_hex: String,
    signature_hex: String,
}

#[derive(Deserialize)]
struct ProfileUpdateBody {
    nonce: String,
    public_key_hex: String,
    signature_hex: String,
    description: Option<String>,
    banner_url: Option<String>,
    banner_upload_b64: Option<String>,
    avatar_url: Option<String>,
    avatar_upload_b64: Option<String>,
    accent_color: Option<String>,
    website_url: Option<String>,
    twitter_url: Option<String>,
    discord_url: Option<String>,
}

fn normalize_coll_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_start_matches("0x");
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(trimmed.to_ascii_lowercase())
    } else {
        Err("collection id must be 64 hex characters".to_string())
    }
}

async fn profile_challenge(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    let coll_id = match normalize_coll_id(&id) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    let creator = match db.collection_creator(&coll_id) {
        Ok(Some(c)) if !c.is_empty() => c,
        Ok(_) => return err_resp(StatusCode::NOT_FOUND, "collection not found"),
        Err(e) => return db_err_resp("profile_challenge", e),
    };
    let nonce = match random_nonce_hex() {
        Ok(n) => n,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let now = unix_now();
    let expires_at = now.saturating_add(crate::profile::CHALLENGE_TTL_SECS);
    let message = crate::profile::challenge_message(&coll_id, &creator, &nonce, expires_at);
    if let Err(e) =
        db.insert_profile_challenge(&nonce, &coll_id, &creator, &message, expires_at, now)
    {
        return db_err_resp("profile_challenge", e);
    }
    Json(ProfileChallengeDto {
        collection_id: coll_id,
        creator,
        nonce,
        expires_at,
        message,
        sign_context: "BBC/v1/wallet-message",
        scheme: "ML-DSA-65",
    })
    .into_response()
}

fn verify_profile_auth(
    db: &crate::db::Db,
    coll_id: &str,
    nonce: &str,
    public_key_hex: &str,
    signature_hex: &str,
    now: u64,
) -> Result<String, Response> {
    let creator = match db.collection_creator(coll_id) {
        Ok(Some(c)) if !c.is_empty() => c,
        Ok(_) => {
            return Err(err_resp(StatusCode::NOT_FOUND, "collection not found"));
        }
        Err(e) => return Err(db_err_resp("profile_auth", e)),
    };
    let challenge = match db.load_profile_challenge(nonce) {
        Ok(Some(c)) => c,
        Ok(None) => {
            return Err(err_resp(
                StatusCode::UNAUTHORIZED,
                "unknown challenge nonce",
            ));
        }
        Err(e) => return Err(db_err_resp("profile_auth", e)),
    };
    if challenge.used {
        return Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "challenge nonce already used",
        ));
    }
    if challenge.expires_at <= now {
        return Err(err_resp(StatusCode::UNAUTHORIZED, "challenge expired"));
    }
    if challenge.coll_id != coll_id || challenge.creator != creator {
        return Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "challenge does not match this collection",
        ));
    }
    if let Err(e) = crate::sig::verify_creator_wallet_signature(
        &creator,
        public_key_hex,
        challenge.message.as_bytes(),
        signature_hex,
    ) {
        return Err(err_resp(StatusCode::UNAUTHORIZED, e));
    }
    match db.consume_profile_challenge(nonce) {
        Ok(true) => Ok(creator),
        Ok(false) => Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "challenge nonce already used",
        )),
        Err(e) => Err(db_err_resp("profile_auth", e)),
    }
}

fn parse_optional_image(
    url: Option<&str>,
    upload_b64: Option<&str>,
) -> Result<(String, Option<Vec<u8>>, String), String> {
    if let Some(raw) = upload_b64.map(str::trim).filter(|s| !s.is_empty()) {
        let bytes = crate::profile::decode_image_b64(raw)?;
        let ctype = crate::profile::image_content_type(&bytes)?.to_string();
        return Ok((String::new(), Some(bytes), ctype));
    }
    let stored = crate::profile::validate_image_url(url.unwrap_or(""))?;
    Ok((stored, None, String::new()))
}

async fn profile_update(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ProfileUpdateBody>,
) -> Response {
    let coll_id = match normalize_coll_id(&id) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    let description =
        match crate::profile::validate_description(body.description.as_deref().unwrap_or("")) {
            Ok(v) => v,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        };
    let accent =
        match crate::profile::validate_accent_color(body.accent_color.as_deref().unwrap_or("")) {
            Ok(v) => v,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        };
    let website = match crate::profile::validate_social_url(
        body.website_url.as_deref().unwrap_or(""),
        "website_url",
    ) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    let twitter = match crate::profile::validate_social_url(
        body.twitter_url.as_deref().unwrap_or(""),
        "twitter_url",
    ) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    let discord = match crate::profile::validate_social_url(
        body.discord_url.as_deref().unwrap_or(""),
        "discord_url",
    ) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    let (banner_url, banner_blob, banner_ct) = match parse_optional_image(
        body.banner_url.as_deref(),
        body.banner_upload_b64.as_deref(),
    ) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    let (avatar_url, avatar_blob, avatar_ct) = match parse_optional_image(
        body.avatar_url.as_deref(),
        body.avatar_upload_b64.as_deref(),
    ) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };

    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    let now = unix_now();
    let creator = match verify_profile_auth(
        &db,
        &coll_id,
        body.nonce.trim(),
        &body.public_key_hex,
        &body.signature_hex,
        now,
    ) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let write = crate::db::CollectionProfileWrite {
        description,
        banner_url,
        banner_blob,
        banner_content_type: banner_ct,
        avatar_url,
        avatar_blob,
        avatar_content_type: avatar_ct,
        accent_color: accent,
        website_url: website,
        twitter_url: twitter,
        discord_url: discord,
        claimed_at: now,
        claimed_by: creator,
        updated_at: now,
    };
    if let Err(e) = db.save_collection_profile(&coll_id, &write) {
        return db_err_resp("profile_update", e);
    }
    match db.get_collection_items(&coll_id, CollectionItemSort::PriceAsc, 1, 0) {
        Ok(Some(detail)) => Json(detail.collection).into_response(),
        Ok(None) => err_resp(StatusCode::NOT_FOUND, "collection not found"),
        Err(e) => db_err_resp("profile_update", e),
    }
}

async fn profile_reset(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ProfileAuthBody>,
) -> Response {
    let coll_id = match normalize_coll_id(&id) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    let Ok(db) = st.db.lock() else {
        return lock_err_resp();
    };
    let now = unix_now();
    let creator = match verify_profile_auth(
        &db,
        &coll_id,
        body.nonce.trim(),
        &body.public_key_hex,
        &body.signature_hex,
        now,
    ) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    if let Err(e) = db.reset_collection_profile(&coll_id, &creator, now) {
        return db_err_resp("profile_reset", e);
    }
    match db.get_collection_items(&coll_id, CollectionItemSort::PriceAsc, 1, 0) {
        Ok(Some(detail)) => Json(detail.collection).into_response(),
        Ok(None) => err_resp(StatusCode::NOT_FOUND, "collection not found"),
        Err(e) => db_err_resp("profile_reset", e),
    }
}

async fn profile_media(
    State(st): State<AppState>,
    Path((id, kind)): Path<(String, String)>,
) -> Response {
    let coll_id = match normalize_coll_id(&id) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
    };
    if kind != "banner" && kind != "avatar" {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "media kind must be banner or avatar",
        );
    }
    let blob = {
        let Ok(db) = st.db.lock() else {
            return lock_err_resp();
        };
        match db.profile_media_blob(&coll_id, &kind) {
            Ok(v) => v,
            Err(e) => return db_err_resp("profile_media", e),
        }
    };
    if let Some((bytes, ctype)) = blob {
        return serve_profile_image(&bytes, &ctype);
    }
    let stored = {
        let Ok(db) = st.db.lock() else {
            return lock_err_resp();
        };
        match db.profile_media_url(&coll_id, &kind) {
            Ok(v) => v,
            Err(e) => return db_err_resp("profile_media", e),
        }
    };
    let Some(url) = stored else {
        return err_resp(StatusCode::NOT_FOUND, "media not found");
    };
    let fetch_url = if url.starts_with("ipfs://") {
        match ipfs_to_http(&st.ipfs_gateway, &url) {
            Ok(u) => u,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e),
        }
    } else if url.starts_with("https://") {
        url
    } else {
        return err_resp(StatusCode::NOT_FOUND, "media not found");
    };
    match fetch_bytes(&fetch_url, crate::profile::MAX_IMAGE_BYTES).await {
        Ok(bytes) => match crate::profile::image_content_type(&bytes) {
            Ok(ctype) => serve_profile_image(&bytes, ctype),
            Err(e) => err_resp(StatusCode::BAD_GATEWAY, e),
        },
        Err(_) => err_resp(StatusCode::BAD_GATEWAY, "failed to fetch collection media"),
    }
}

fn serve_profile_image(bytes: &[u8], content_type: &str) -> Response {
    let ctype = HeaderValue::from_str(content_type)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    (
        [
            (header::CONTENT_TYPE, ctype),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=60"),
            ),
        ],
        bytes.to_vec(),
    )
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
            mint_contract: "rbbc1qimperialtesseraemintdemo000000000000".to_string(),
            offers_contract: "rbbc1qblazarbazaaroffersdemo000000000000".to_string(),
            ipfs_gateway: "https://ipfs.io/ipfs".to_string(),
            explorer_base_url: DEFAULT_EXPLORER_BASE_URL.to_string(),
            bridge: crate::bridge::BridgeConfig::default(),
            mock_bridge: crate::bridge::MockBridge::new(),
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
            assert_eq!(body.as_array().map(Vec::len), Some(5));
        }

        let mint = client
            .get(format!("{base}/api/v1/mint/status"))
            .send()
            .await;
        assert!(mint.is_ok());
        if let Ok(r) = mint {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            assert_eq!(body.get("max_supply").and_then(|v| v.as_u64()), Some(333));
            assert_eq!(
                body.get("price_base").and_then(|v| v.as_str()),
                Some("1000000000000000000")
            );
            assert_eq!(
                body.get("explorer_base_url").and_then(|v| v.as_str()),
                Some(DEFAULT_EXPLORER_BASE_URL)
            );
            let recent = body
                .get("recent_mints")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            assert!(!recent.is_empty());
            assert!(recent.iter().any(|m| {
                m.get("txid")
                    .and_then(|v| v.as_str())
                    .is_some_and(|t| !t.is_empty())
            }));
        }

        let mint_page = client.get(format!("{base}/mint")).send().await;
        assert!(mint_page.is_ok());
        if let Ok(r) = mint_page {
            assert_eq!(r.status(), 200);
            let txt = r.text().await.unwrap_or_default();
            assert!(txt.contains("mint-art.js"));
            assert!(txt.contains("reveal-backdrop"));
        }

        let ipfs_img = client
            .get(format!(
                "{base}/api/v1/ipfs/bafybeigrnbf44oq557mipq36ntzac3pb4wxok77isqigxmdkzoq2p24lk4/322.jpg"
            ))
            .send()
            .await;
        assert!(ipfs_img.is_ok());
        if let Ok(r) = ipfs_img {
            assert_eq!(r.status(), 200);
            let ctype = r
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_string();
            assert!(ctype.starts_with("image/"));
        }

        let mint_art = client.get(format!("{base}/mint-art.js")).send().await;
        assert!(mint_art.is_ok());
        if let Ok(r) = mint_art {
            assert_eq!(r.status(), 200);
            let txt = r.text().await.unwrap_or_default();
            assert!(txt.contains("TesseraeArt"));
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

        let enc_mint = client
            .post(format!("{base}/api/v1/tx/encode/mint"))
            .json(&serde_json::json!({}))
            .send()
            .await;
        assert!(enc_mint.is_ok());
        if let Ok(r) = enc_mint {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            assert_eq!(body.get("entry").and_then(|v| v.as_str()), Some("mint"));
            assert_eq!(
                body.get("value_base").and_then(|v| v.as_str()),
                Some("1000000000000000000")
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
            mint_contract: "rbbc1qimperialtesseraemintdemo000000000000".to_string(),
            offers_contract: "rbbc1qblazarbazaaroffersdemo000000000000".to_string(),
            ipfs_gateway: "https://ipfs.io/ipfs".to_string(),
            explorer_base_url: DEFAULT_EXPLORER_BASE_URL.to_string(),
            bridge: crate::bridge::BridgeConfig::default(),
            mock_bridge: crate::bridge::MockBridge::new(),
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

    #[tokio::test]
    async fn csp_connect_src_allows_blazar_wallet_bridge() {
        let db = Db::open(":memory:").ok();
        assert!(db.is_some());
        let Some(db) = db else { return };
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            mode: "demo".to_string(),
            market_contract: "cc".repeat(32),
            mint_contract: "rbbc1qimperialtesseraemintdemo000000000000".to_string(),
            offers_contract: "rbbc1qblazarbazaaroffersdemo000000000000".to_string(),
            ipfs_gateway: "https://ipfs.io/ipfs".to_string(),
            explorer_base_url: DEFAULT_EXPLORER_BASE_URL.to_string(),
            bridge: crate::bridge::BridgeConfig::default(),
            mock_bridge: crate::bridge::MockBridge::new(),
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
        for path in ["/", "/app.js", "/mint-art.js"] {
            let resp = client.get(format!("{base}{path}")).send().await;
            assert!(resp.is_ok(), "GET {path} failed");
            let Ok(r) = resp else { return };
            assert_eq!(r.status(), 200);
            let csp = r
                .headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_string();
            assert!(
                csp.contains("connect-src 'self' http://127.0.0.1:47371"),
                "CSP on {path} must allow the Blazar Wallet Dapp Bridge: {csp}"
            );
            // Every other strict directive is preserved.
            for directive in [
                "default-src 'self';",
                "script-src 'self';",
                "style-src 'self' 'unsafe-inline';",
                "img-src 'self' data: blob: https:;",
                "object-src 'none';",
                "base-uri 'self';",
                "frame-ancestors 'none'",
            ] {
                assert!(
                    csp.contains(directive),
                    "CSP on {path} lost {directive}: {csp}"
                );
            }
            assert!(!csp.contains("'unsafe-eval'"));
            assert!(!csp.contains("connect-src *"));
        }
        server.abort();
    }

    async fn spawn_demo_api() -> Option<(String, tokio::task::JoinHandle<()>)> {
        let db = Db::open(":memory:").ok()?;
        db.seed_demo_data().ok()?;
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            mode: "demo".to_string(),
            market_contract: "cc".repeat(32),
            mint_contract: "rbbc1qimperialtesseraemintdemo000000000000".to_string(),
            offers_contract: "rbbc1qblazarbazaaroffersdemo000000000000".to_string(),
            ipfs_gateway: "https://ipfs.io/ipfs".to_string(),
            explorer_base_url: DEFAULT_EXPLORER_BASE_URL.to_string(),
            bridge: crate::bridge::BridgeConfig::default(),
            mock_bridge: crate::bridge::MockBridge::new(),
        };
        let app = build_router(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.ok()?;
        let addr = listener.local_addr().ok()?;
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Some((format!("http://{addr}"), server))
    }

    #[tokio::test]
    async fn profile_api_owned_listings_offers_and_validation() {
        let Some((base, server)) = spawn_demo_api().await else {
            return;
        };
        let client = reqwest::Client::new();
        let alice = "b100000000000000000000000000000000000000000000000000000000000001";
        let c1 = "1111111111111111111111111111111111111111111111111111111111111111";

        let profile = client
            .get(format!("{base}/api/v1/profile/{alice}"))
            .send()
            .await;
        assert!(profile.is_ok());
        if let Ok(r) = profile {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            assert_eq!(
                body.get("address_hex").and_then(|v| v.as_str()),
                Some(alice)
            );
            assert!(
                body.get("address")
                    .and_then(|v| v.as_str())
                    .is_some_and(|a| a.starts_with("bbc1") || a == alice)
            );
            let owned = body
                .get("owned_items")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            assert!(!owned.is_empty());
            assert!(
                owned
                    .iter()
                    .any(|it| it.get("listing").is_some_and(|v| !v.is_null()))
            );
            assert!(owned.iter().any(|it| {
                it.get("top_offer").is_some_and(|v| !v.is_null())
                    || it
                        .get("best_collection_offer")
                        .is_some_and(|v| !v.is_null())
            }));
            let listings = body
                .get("active_listings")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            assert!(!listings.is_empty());
            assert!(
                listings
                    .iter()
                    .all(|l| l.get("seller").and_then(|v| v.as_str()) == Some(alice))
            );
            let offers_made = body
                .get("offers_made")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let coll_made = body
                .get("collection_offers_made")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            assert!(!offers_made.is_empty() || !coll_made.is_empty());
            let offers_recv = body
                .get("offers_received")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            assert!(!offers_recv.is_empty());
            assert!(offers_recv.iter().all(|o| {
                o.get("item_name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| !s.is_empty())
            }));
            let coll_recv = body
                .get("collection_offers_received")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            assert!(!coll_recv.is_empty());
            assert_eq!(
                body.pointer("/summary/nfts_owned").and_then(|v| v.as_i64()),
                Some(i64::try_from(owned.len()).unwrap_or(0))
            );
        }

        let filtered = client
            .get(format!("{base}/api/v1/profile/{alice}?collection={c1}"))
            .send()
            .await;
        if let Ok(r) = filtered {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            let owned = body
                .get("owned_items")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            assert!(!owned.is_empty());
            assert!(
                owned
                    .iter()
                    .all(|it| it.get("coll_id").and_then(|v| v.as_str()) == Some(c1))
            );
        }

        let unknown = client
            .get(format!(
                "{base}/api/v1/profile/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            ))
            .send()
            .await;
        if let Ok(r) = unknown {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            assert_eq!(
                body.get("owned_items")
                    .and_then(|v| v.as_array())
                    .map(Vec::len),
                Some(0)
            );
            assert_eq!(
                body.get("active_listings")
                    .and_then(|v| v.as_array())
                    .map(Vec::len),
                Some(0)
            );
        }

        let empty = client.get(format!("{base}/api/v1/profile")).send().await;
        if let Ok(r) = empty {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            assert_eq!(
                body.get("owned_items")
                    .and_then(|v| v.as_array())
                    .map(Vec::len),
                Some(0)
            );
        }

        let unknown_bech32 = client
            .get(format!(
                "{base}/api/v1/profile/bbc1qxy2kgdygjrsqtzq2n0yrf2493p83kkfjhx0wlh"
            ))
            .send()
            .await;
        if let Ok(r) = unknown_bech32 {
            assert_eq!(r.status(), 400);
        }

        for bad in [
            "not-an-address",
            "bbc1",
            "0x1234",
            "bbc1q!!!",
            "bbc1q7zrh2dv9k6a7y5fqd8ygg7c327epz7s4wmc46suegwel7h0zr9vq0pafll",
        ] {
            let resp = client
                .get(format!("{base}/api/v1/profile/{bad}"))
                .send()
                .await;
            if let Ok(r) = resp {
                assert_eq!(r.status(), 400, "expected 400 for {bad}");
            }
        }

        server.abort();
    }

    #[test]
    fn profile_address_normalization() {
        assert_eq!(normalize_profile_address("").ok().as_deref(), Some(""));
        assert_eq!(
            normalize_profile_address(
                "B100000000000000000000000000000000000000000000000000000000000001"
            )
            .ok()
            .as_deref(),
            Some("b100000000000000000000000000000000000000000000000000000000000001")
        );
        assert_eq!(
            normalize_profile_address(
                "bbc1qrcgwaf4skmthcj3yp5u3prmz9tmyyt6z4m0zh2rn9pm8l6augv4suhrq46"
            )
            .ok()
            .as_deref(),
            Some("f087753585b6bbe2512069c8847b1157b2117a1576f15d439943b3ff5de21958")
        );
        assert!(normalize_profile_address("bbc1qxy2kgdygjrsqtzq2n0yrf2493p83kkfjhx0wlh").is_err());
        assert!(normalize_profile_address("not-an-address").is_err());
        assert!(normalize_profile_address("bbc1").is_err());
    }

    #[test]
    fn explorer_base_url_normalization() {
        assert_eq!(
            normalize_explorer_base_url("https://explorer.blazarforce.net/"),
            "https://explorer.blazarforce.net"
        );
        assert_eq!(
            normalize_explorer_base_url("javascript:alert(1)"),
            DEFAULT_EXPLORER_BASE_URL
        );
        assert_eq!(
            normalize_explorer_base_url("https://evil.example/<script>"),
            DEFAULT_EXPLORER_BASE_URL
        );
        assert_eq!(
            normalize_explorer_base_url("http://127.0.0.1:8080"),
            "http://127.0.0.1:8080"
        );
    }

    #[tokio::test]
    async fn profile_and_account_accept_bech32m_and_hex_equally() {
        let Some(db) = Db::open(":memory:").ok() else {
            return;
        };
        let minter_hex = "f087753585b6bbe2512069c8847b1157b2117a1576f15d439943b3ff5de21958";
        let minter_bech32 = "bbc1qrcgwaf4skmthcj3yp5u3prmz9tmyyt6z4m0zh2rn9pm8l6augv4suhrq46";
        let coll = "1aa54c873079ad8771293c30d86fa745cca49a054bc121f0bf085603660f4cfd";
        assert!(
            db.insert_test_item(coll, 324, minter_hex).is_ok(),
            "seed transferred-from owner"
        );
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            mode: "mainnet".to_string(),
            market_contract: "cc".repeat(32),
            mint_contract: String::new(),
            offers_contract: String::new(),
            ipfs_gateway: "https://ipfs.io/ipfs".to_string(),
            explorer_base_url: DEFAULT_EXPLORER_BASE_URL.to_string(),
            bridge: crate::bridge::BridgeConfig::default(),
            mock_bridge: crate::bridge::MockBridge::new(),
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

        let hex_profile = client
            .get(format!("{base}/api/v1/profile/{minter_hex}"))
            .send()
            .await;
        let bech_profile = client
            .get(format!("{base}/api/v1/profile/{minter_bech32}"))
            .send()
            .await;
        let bech_account = client
            .get(format!("{base}/api/v1/account/{minter_bech32}"))
            .send()
            .await;
        assert!(hex_profile.is_ok() && bech_profile.is_ok() && bech_account.is_ok());
        let Ok(hex_resp) = hex_profile else {
            server.abort();
            return;
        };
        let Ok(bech_resp) = bech_profile else {
            server.abort();
            return;
        };
        let Ok(acct_resp) = bech_account else {
            server.abort();
            return;
        };
        assert_eq!(hex_resp.status(), 200);
        assert_eq!(bech_resp.status(), 200);
        assert_eq!(acct_resp.status(), 200);
        let hex_body: serde_json::Value = hex_resp.json().await.unwrap_or_default();
        let bech_body: serde_json::Value = bech_resp.json().await.unwrap_or_default();
        let acct_body: serde_json::Value = acct_resp.json().await.unwrap_or_default();

        assert_eq!(
            hex_body.get("address_hex").and_then(|v| v.as_str()),
            Some(minter_hex)
        );
        assert_eq!(
            bech_body.get("address_hex").and_then(|v| v.as_str()),
            Some(minter_hex)
        );
        assert_eq!(
            bech_body.get("address").and_then(|v| v.as_str()),
            Some(minter_bech32)
        );
        assert_eq!(
            hex_body
                .get("owned_items")
                .and_then(|v| v.as_array())
                .map(Vec::len),
            Some(1)
        );
        assert_eq!(
            bech_body
                .get("owned_items")
                .and_then(|v| v.as_array())
                .map(Vec::len),
            hex_body
                .get("owned_items")
                .and_then(|v| v.as_array())
                .map(Vec::len)
        );
        assert_eq!(
            acct_body
                .get("owned_items")
                .and_then(|v| v.as_array())
                .map(Vec::len),
            Some(1)
        );
        assert_eq!(
            acct_body.get("address_hex").and_then(|v| v.as_str()),
            Some(minter_hex)
        );
        server.abort();
    }

    #[tokio::test]
    async fn collection_items_default_to_lowest_listed_price_and_paginate() {
        let Some(db) = Db::open(":memory:").ok() else {
            return;
        };
        assert!(db.seed_demo_data().is_ok());
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            mode: "demo".to_string(),
            market_contract: "cc".repeat(32),
            mint_contract: "rbbc1qimperialtesseraemintdemo000000000000".to_string(),
            offers_contract: "rbbc1qblazarbazaaroffersdemo000000000000".to_string(),
            ipfs_gateway: "https://ipfs.io/ipfs".to_string(),
            explorer_base_url: DEFAULT_EXPLORER_BASE_URL.to_string(),
            bridge: crate::bridge::BridgeConfig::default(),
            mock_bridge: crate::bridge::MockBridge::new(),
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
        let coll = "1111111111111111111111111111111111111111111111111111111111111111";

        let default_resp = client
            .get(format!("{base}/api/v1/collections/{coll}"))
            .send()
            .await;
        assert!(default_resp.is_ok());
        if let Ok(r) = default_resp {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            let ids: Vec<u64> = body
                .get("items")
                .and_then(|v| v.as_array())
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|it| it.get("item_id").and_then(|v| v.as_u64()))
                        .collect()
                })
                .unwrap_or_default();
            // Demo collection: item 1 listed at 12 BBC, item 3 listed at 18 BBC, item 2 auction-only.
            assert_eq!(ids, vec![1, 3, 2], "{body}");
            assert_eq!(
                body.get("items_sort").and_then(|v| v.as_str()),
                Some("price_asc")
            );
        }

        let page_resp = client
            .get(format!(
                "{base}/api/v1/collections/{coll}?sort=price_asc&limit=2&offset=1"
            ))
            .send()
            .await;
        assert!(page_resp.is_ok());
        if let Ok(r) = page_resp {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            let ids: Vec<u64> = body
                .get("items")
                .and_then(|v| v.as_array())
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|it| it.get("item_id").and_then(|v| v.as_u64()))
                        .collect()
                })
                .unwrap_or_default();
            assert_eq!(ids, vec![3, 2], "{body}");
            assert_eq!(body.get("items_offset").and_then(|v| v.as_i64()), Some(1));
            assert_eq!(body.get("items_limit").and_then(|v| v.as_i64()), Some(2));
        }

        let id_resp = client
            .get(format!("{base}/api/v1/collections/{coll}?sort=id"))
            .send()
            .await;
        assert!(id_resp.is_ok());
        if let Ok(r) = id_resp {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            let ids: Vec<u64> = body
                .get("items")
                .and_then(|v| v.as_array())
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|it| it.get("item_id").and_then(|v| v.as_u64()))
                        .collect()
                })
                .unwrap_or_default();
            assert_eq!(ids, vec![1, 2, 3], "{body}");
        }

        let bad = client
            .get(format!("{base}/api/v1/collections/{coll}?sort=random"))
            .send()
            .await;
        assert!(bad.is_ok());
        if let Ok(r) = bad {
            assert_eq!(r.status(), 400);
        }

        server.abort();
    }

    async fn spawn_app(
        db: Db,
    ) -> Option<(String, tokio::task::JoinHandle<()>, crate::db::SharedDb)> {
        let shared = Arc::new(Mutex::new(db));
        let state = AppState {
            db: Arc::clone(&shared),
            mode: "demo".to_string(),
            market_contract: "cc".repeat(32),
            mint_contract: "rbbc1qimperialtesseraemintdemo000000000000".to_string(),
            offers_contract: "rbbc1qblazarbazaaroffersdemo000000000000".to_string(),
            ipfs_gateway: "https://ipfs.io/ipfs".to_string(),
            explorer_base_url: DEFAULT_EXPLORER_BASE_URL.to_string(),
            bridge: crate::bridge::BridgeConfig::default(),
            mock_bridge: crate::bridge::MockBridge::new(),
        };
        let app = build_router(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.ok()?;
        let addr = listener.local_addr().ok()?;
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Some((format!("http://{addr}"), server, shared))
    }

    #[tokio::test]
    async fn collections_list_is_sorted_by_volume_desc() {
        let Some(db) = Db::open(":memory:").ok() else {
            return;
        };
        assert!(db.seed_demo_data().is_ok());
        let Some((base, server, _)) = spawn_app(db).await else {
            return;
        };
        let client = reqwest::Client::new();
        let resp = client
            .get(format!("{base}/api/v1/collections"))
            .send()
            .await
            .ok();
        let Some(r) = resp else {
            server.abort();
            return;
        };
        assert_eq!(r.status(), 200);
        let body: serde_json::Value = r.json().await.unwrap_or_default();
        let arr = body.as_array().cloned().unwrap_or_default();
        let volumes: Vec<u128> = arr
            .iter()
            .filter_map(|c| c.get("volume_base").and_then(|v| v.as_str()))
            .filter_map(|s| s.parse::<u128>().ok())
            .collect();
        assert!(volumes.len() >= 4, "{body}");
        for pair in volumes.windows(2) {
            if let [a, b] = pair {
                assert!(a >= b, "volumes not descending: {volumes:?}");
            }
        }
        let names: Vec<&str> = arr
            .iter()
            .filter_map(|c| c.get("name").and_then(|v| v.as_str()))
            .collect();
        assert_eq!(names.first().copied(), Some("Lattice Relics"));
        server.abort();
    }

    #[tokio::test]
    async fn imperial_collection_defaults_and_banner_are_served() {
        let Some(db) = Db::open(":memory:").ok() else {
            return;
        };
        assert!(db.seed_demo_data().is_ok());
        let Some((base, server, _)) = spawn_app(db).await else {
            return;
        };
        let client = reqwest::Client::new();
        let coll = crate::profile::IMPERIAL_DEMO_COLLECTION_ID;
        let resp = client
            .get(format!("{base}/api/v1/collections/{coll}"))
            .send()
            .await
            .ok();
        let Some(r) = resp else {
            server.abort();
            return;
        };
        let body: serde_json::Value = r.json().await.unwrap_or_default();
        assert_eq!(
            body.pointer("/collection/description")
                .and_then(|v| v.as_str()),
            Some(crate::profile::IMPERIAL_BIO)
        );
        assert_eq!(
            body.pointer("/collection/banner_url")
                .and_then(|v| v.as_str()),
            Some(crate::profile::IMPERIAL_BANNER_PATH)
        );
        let banner = client
            .get(format!("{base}/brand/imperial-tesserae-banner.webp"))
            .send()
            .await
            .ok();
        if let Some(b) = banner {
            assert_eq!(b.status(), 200);
            assert_eq!(
                b.headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok()),
                Some("image/webp")
            );
        }
        server.abort();
    }

    #[tokio::test]
    async fn creator_profile_challenge_claim_and_rejections() {
        let kp = crate::sig::test_keys::TestKeypair::from_seed([11u8; 32]);
        let other = crate::sig::test_keys::TestKeypair::from_seed([12u8; 32]);
        let coll = "abababababababababababababababababababababababababababababababab";
        let Some(db) = Db::open(":memory:").ok() else {
            return;
        };
        assert!(
            db.conn_insert_collection_for_test(coll, &kp.address_hex())
                .is_ok()
        );
        let Some((base, server, shared)) = spawn_app(db).await else {
            return;
        };
        let client = reqwest::Client::new();

        let challenge = client
            .post(format!(
                "{base}/api/v1/collections/{coll}/profile/challenge"
            ))
            .send()
            .await
            .ok();
        let Some(ch) = challenge else {
            server.abort();
            return;
        };
        assert_eq!(ch.status(), 200);
        let ch_body: serde_json::Value = ch.json().await.unwrap_or_default();
        let nonce = ch_body
            .get("nonce")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let message = ch_body
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        assert!(message.contains(coll));
        assert_eq!(
            ch_body.get("sign_context").and_then(|v| v.as_str()),
            Some("BBC/v1/wallet-message")
        );

        let png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let good_sig = hex::encode(kp.sign_wallet_message(message.as_bytes()));
        let claim = client
            .post(format!("{base}/api/v1/collections/{coll}/profile"))
            .json(&serde_json::json!({
                "nonce": nonce,
                "public_key_hex": hex::encode(kp.public_key()),
                "signature_hex": good_sig,
                "description": "Custom creator bio",
                "banner_upload_b64": png_b64,
                "accent_color": "gold",
                "website_url": "https://example.com/tesserae",
                "twitter_url": "https://x.com/tesserae",
                "discord_url": "https://discord.gg/tesserae"
            }))
            .send()
            .await
            .ok();
        let Some(claimed) = claim else {
            server.abort();
            return;
        };
        assert_eq!(claimed.status(), 200, "claim should succeed");
        let claimed_body: serde_json::Value = claimed.json().await.unwrap_or_default();
        assert_eq!(
            claimed_body.get("description").and_then(|v| v.as_str()),
            Some("Custom creator bio")
        );
        assert_eq!(
            claimed_body.get("claimed").and_then(|v| v.as_bool()),
            Some(true)
        );
        assert_eq!(
            claimed_body.get("accent_color").and_then(|v| v.as_str()),
            Some("#c9a227")
        );

        let media = client
            .get(format!("{base}/api/v1/collections/{coll}/media/banner"))
            .send()
            .await
            .ok();
        if let Some(m) = media {
            assert_eq!(m.status(), 200);
            assert_eq!(
                m.headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok()),
                Some("image/png")
            );
            assert_eq!(
                m.headers()
                    .get("x-content-type-options")
                    .and_then(|v| v.to_str().ok()),
                Some("nosniff")
            );
        }

        let replay = client
            .post(format!("{base}/api/v1/collections/{coll}/profile"))
            .json(&serde_json::json!({
                "nonce": nonce,
                "public_key_hex": hex::encode(kp.public_key()),
                "signature_hex": good_sig,
                "description": "replay"
            }))
            .send()
            .await
            .ok();
        if let Some(r) = replay {
            assert_eq!(r.status(), 401);
        }

        let ch2 = client
            .post(format!(
                "{base}/api/v1/collections/{coll}/profile/challenge"
            ))
            .send()
            .await
            .ok();
        if let Some(c2) = ch2 {
            let body2: serde_json::Value = c2.json().await.unwrap_or_default();
            let nonce2 = body2.get("nonce").and_then(|v| v.as_str()).unwrap_or("");
            let message2 = body2.get("message").and_then(|v| v.as_str()).unwrap_or("");
            let wrong = client
                .post(format!("{base}/api/v1/collections/{coll}/profile"))
                .json(&serde_json::json!({
                    "nonce": nonce2,
                    "public_key_hex": hex::encode(other.public_key()),
                    "signature_hex": hex::encode(other.sign_wallet_message(message2.as_bytes())),
                    "description": "nope"
                }))
                .send()
                .await
                .ok();
            if let Some(w) = wrong {
                assert_eq!(w.status(), 401);
            }
            let bad_sig = client
                .post(format!("{base}/api/v1/collections/{coll}/profile"))
                .json(&serde_json::json!({
                    "nonce": nonce2,
                    "public_key_hex": hex::encode(kp.public_key()),
                    "signature_hex": hex::encode(kp.sign_wallet_message(b"different-message")),
                    "description": "nope"
                }))
                .send()
                .await
                .ok();
            if let Some(b) = bad_sig {
                assert_eq!(b.status(), 401);
            }
        }

        let ch3 = client
            .post(format!(
                "{base}/api/v1/collections/{coll}/profile/challenge"
            ))
            .send()
            .await
            .ok();
        if let Some(c3) = ch3 {
            let body3: serde_json::Value = c3.json().await.unwrap_or_default();
            let nonce3 = body3
                .get("nonce")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if let Ok(db) = shared.lock() {
                let _ = db.expire_profile_challenge_for_test(&nonce3);
            }
            let message3 = body3.get("message").and_then(|v| v.as_str()).unwrap_or("");
            let expired = client
                .post(format!("{base}/api/v1/collections/{coll}/profile"))
                .json(&serde_json::json!({
                    "nonce": nonce3,
                    "public_key_hex": hex::encode(kp.public_key()),
                    "signature_hex": hex::encode(kp.sign_wallet_message(message3.as_bytes())),
                    "description": "late"
                }))
                .send()
                .await
                .ok();
            if let Some(e) = expired {
                assert_eq!(e.status(), 401);
            }
        }

        let bad_color = client
            .post(format!(
                "{base}/api/v1/collections/{coll}/profile/challenge"
            ))
            .send()
            .await
            .ok();
        if let Some(c4) = bad_color {
            let body4: serde_json::Value = c4.json().await.unwrap_or_default();
            let nonce4 = body4.get("nonce").and_then(|v| v.as_str()).unwrap_or("");
            let message4 = body4.get("message").and_then(|v| v.as_str()).unwrap_or("");
            let rejected = client
                .post(format!("{base}/api/v1/collections/{coll}/profile"))
                .json(&serde_json::json!({
                    "nonce": nonce4,
                    "public_key_hex": hex::encode(kp.public_key()),
                    "signature_hex": hex::encode(kp.sign_wallet_message(message4.as_bytes())),
                    "accent_color": "red; background:url(x)",
                    "website_url": "http://example.com"
                }))
                .send()
                .await
                .ok();
            if let Some(r) = rejected {
                assert_eq!(r.status(), 400);
            }
        }

        server.abort();
    }

    #[tokio::test]
    async fn create_wizard_endpoints_validate_and_demo_launch() {
        let Some(db) = Db::open(":memory:").ok() else {
            return;
        };
        assert!(db.seed_demo_data().is_ok());
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            mode: "demo".to_string(),
            market_contract: "cc".repeat(32),
            mint_contract: "rbbc1qimperialtesseraemintdemo000000000000".to_string(),
            offers_contract: "rbbc1qblazarbazaaroffersdemo000000000000".to_string(),
            ipfs_gateway: "https://ipfs.io/ipfs".to_string(),
            explorer_base_url: DEFAULT_EXPLORER_BASE_URL.to_string(),
            bridge: crate::bridge::BridgeConfig::default(),
            mock_bridge: crate::bridge::MockBridge::new(),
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

        let bad = client
            .post(format!("{base}/api/v1/create/validate-uri"))
            .json(&serde_json::json!({"uri": "javascript:alert(1)"}))
            .send()
            .await;
        assert!(bad.is_ok());
        if let Ok(r) = bad {
            assert_eq!(r.status(), 400);
        }
        let good = client
            .post(format!("{base}/api/v1/create/validate-uri"))
            .json(&serde_json::json!({"uri": "ipfs://bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi"}))
            .send()
            .await;
        assert!(good.is_ok());
        if let Ok(r) = good {
            assert_eq!(r.status(), 200);
        }

        let launch = client
            .post(format!("{base}/api/v1/create/demo-launch"))
            .json(&serde_json::json!({
                "name": "Wizard Demo",
                "description": "Client-hosted art",
                "supply": 4,
                "royalty_bps": 500,
                "mint_mode": 0,
                "price_bbc": "1",
                "base_uri": "ipfs://bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi/",
                "creator": "b100000000000000000000000000000000000000000000000000000000000001"
            }))
            .send()
            .await;
        assert!(launch.is_ok());
        if let Ok(r) = launch {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            let coll = body
                .get("collection_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            assert!(!coll.is_empty());
            let mint = client
                .get(format!("{base}/api/v1/mints/{coll}"))
                .send()
                .await;
            assert!(mint.is_ok());
            if let Ok(m) = mint {
                assert_eq!(m.status(), 200);
            }
            let page = client
                .get(format!("{base}/api/v1/collections/{coll}"))
                .send()
                .await;
            assert!(page.is_ok());
            if let Ok(p) = page {
                assert_eq!(p.status(), 200);
            }
        }

        let sim = client
            .post(format!("{base}/api/v1/chain/simulate"))
            .json(&serde_json::json!({"kind": "deploy"}))
            .send()
            .await;
        assert!(sim.is_ok());
        if let Ok(r) = sim {
            assert_eq!(r.status(), 200);
        }

        let wasm = client
            .get(format!("{base}/contracts/bbc_nft_launch.wasm"))
            .send()
            .await;
        assert!(wasm.is_ok());
        if let Ok(r) = wasm {
            assert_eq!(r.status(), 200);
        }

        server.abort();
    }

    #[tokio::test]
    async fn bridge_flag_off_hides_page_and_status() {
        let Some(db) = Db::open(":memory:").ok() else {
            return;
        };
        assert!(db.seed_demo_data().is_ok());
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            mode: "demo".to_string(),
            market_contract: "cc".repeat(32),
            mint_contract: "rbbc1qimperialtesseraemintdemo000000000000".to_string(),
            offers_contract: "rbbc1qblazarbazaaroffersdemo000000000000".to_string(),
            ipfs_gateway: "https://ipfs.io/ipfs".to_string(),
            explorer_base_url: DEFAULT_EXPLORER_BASE_URL.to_string(),
            bridge: crate::bridge::BridgeConfig::default(),
            mock_bridge: crate::bridge::MockBridge::new(),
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
        let cfg = client
            .get(format!("{base}/api/v1/bridge/config"))
            .send()
            .await;
        assert!(cfg.is_ok());
        if let Ok(r) = cfg {
            assert_eq!(r.status(), 200);
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            assert_eq!(body.get("enabled").and_then(|v| v.as_bool()), Some(false));
            assert_eq!(
                body.get("configured").and_then(|v| v.as_bool()),
                Some(false)
            );
            assert_eq!(
                body.pointer("/base/chainId").and_then(|v| v.as_u64()),
                Some(84532)
            );
            assert_eq!(
                body.get("mainnetEnabled").and_then(|v| v.as_bool()),
                Some(false)
            );
        }
        let status = client
            .get(format!("{base}/api/v1/bridge/status"))
            .send()
            .await;
        assert!(status.is_ok());
        if let Ok(r) = status {
            assert_eq!(r.status(), 404);
        }
        let html = client.get(format!("{base}/")).send().await;
        assert!(html.is_ok());
        if let Ok(r) = html {
            let text = r.text().await.unwrap_or_default();
            assert!(text.contains("id=\"nav-bridge\""));
            assert!(text.contains("class=\"hidden\""));
            assert!(!text.contains("id=\"nav-bridge\" class=\"active\""));
        }
        server.abort();
    }

    #[tokio::test]
    async fn qol_listings_offers_activity_and_cache_headers() {
        let Some(db) = Db::open(":memory:").ok() else {
            return;
        };
        assert!(db.seed_demo_data().is_ok());
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            mode: "demo".to_string(),
            market_contract: "cc".repeat(32),
            mint_contract: "rbbc1qimperialtesseraemintdemo000000000000".to_string(),
            offers_contract: "rbbc1qblazarbazaaroffersdemo000000000000".to_string(),
            ipfs_gateway: "https://ipfs.io/ipfs".to_string(),
            explorer_base_url: DEFAULT_EXPLORER_BASE_URL.to_string(),
            bridge: crate::bridge::BridgeConfig::default(),
            mock_bridge: crate::bridge::MockBridge::new(),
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

        let listings = client.get(format!("{base}/api/v1/listings")).send().await;
        assert!(listings.is_ok());
        if let Ok(r) = listings {
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            let rows = body.as_array().cloned().unwrap_or_default();
            assert!(!rows.is_empty());
            assert!(rows.iter().all(|row| row.get("image_url").is_some()));
        }

        let js = client
            .get(format!("{base}/app.js"))
            .header("Accept-Encoding", "gzip")
            .send()
            .await;
        assert!(js.is_ok());
        if let Ok(r) = js {
            assert_eq!(r.status(), 200);
            assert!(r.headers().get("etag").is_some());
            assert_eq!(
                r.headers()
                    .get("cache-control")
                    .and_then(|v| v.to_str().ok()),
                Some("no-cache")
            );
            assert_eq!(
                r.headers()
                    .get("content-encoding")
                    .and_then(|v| v.to_str().ok()),
                Some("gzip")
            );
        }

        let page1 = client
            .get(format!("{base}/api/v1/activity?limit=2"))
            .send()
            .await;
        assert!(page1.is_ok());
        if let Ok(r) = page1 {
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            let rows = body.as_array().cloned().unwrap_or_default();
            assert_eq!(rows.len(), 2);
            let before = rows
                .last()
                .and_then(|v| v.get("id"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let page2 = client
                .get(format!("{base}/api/v1/activity?limit=2&before_id={before}"))
                .send()
                .await;
            assert!(page2.is_ok());
            if let Ok(r2) = page2 {
                let body2: serde_json::Value = r2.json().await.unwrap_or_default();
                let rows2 = body2.as_array().cloned().unwrap_or_default();
                assert!(!rows2.is_empty());
                assert!(rows2.iter().all(|v| {
                    v.get("id").and_then(|id| id.as_i64()).unwrap_or(i64::MAX) < before
                }));
            }
        }

        let missing = client
            .get(format!("{base}/this-page-does-not-exist"))
            .send()
            .await;
        assert!(missing.is_ok());
        if let Ok(r) = missing {
            assert_eq!(r.status(), 404);
            let txt = r.text().await.unwrap_or_default();
            assert!(txt.contains("Page not found"));
        }

        server.abort();
    }
}
