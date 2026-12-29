//! Throttled BBC JSON-RPC client (>= 120 ms between calls) for reorg-safe log indexing.
//!
//! RPC schema (verified against `bbc-rpc` `api.rs` / `backend.rs` / `lib.rs`):
//! - `bbc_chainInfo` takes no params; result has `best_height`, `best_id`, `finality.recommended_confirmations`.
//! - `bbc_getBlock` takes `id_or_height` (height or 64-hex id); result has `id`, `height`, `prev_id`.
//! - `bbc_getLogs` takes an object (or positional array) with `from_height` (required), `to_height`,
//!   `contract`, `topic`, `cursor`, `limit` (1..=256). Result is a `LogsPage`:
//!   `{ items: [ { height, block_id, txid, tx_index, index, contract, topic, data } ],
//!     next_cursor: string | null, from_height, to_height, unavailable_blocks?: [u64] }`.
//!   `unavailable_blocks` lists heights whose stored events the node could not authenticate; their
//!   logs are missing, not absent, so the indexer never advances past them.

use crate::codec::parse_hex32;
use crate::db::{IndexedBlock, RawLog, SharedDb};
use serde_json::{Value, json};
use std::future::Future;
use std::time::Duration;
use tokio::time::{Instant, sleep};
use tracing::{info, warn};

const MIN_RPC_INTERVAL: Duration = Duration::from_millis(125);
/// Blocks per `bbc_getLogs` range (node maximum is 1000).
const MAX_LOG_SPAN: u64 = 500;
/// Page size requested from `bbc_getLogs` (node maximum is 256).
const LOGS_PAGE_LIMIT: u64 = 256;
/// Safety bound on pages followed through `next_cursor` for one range.
const MAX_LOG_PAGES: usize = 10_000;
/// Safety bound on reorg walk-back depth.
const MAX_REORG_WALK: u64 = 100_000;

/// Minimal chain access used by the sync logic (implemented by [`RpcClient`]; mocked in tests).
pub trait ChainSource {
    fn call(
        &mut self,
        method: &str,
        params: Value,
    ) -> impl Future<Output = Result<Value, String>> + Send;
}

pub struct RpcClient {
    url: String,
    http: reqwest::Client,
    last_call: Instant,
}

impl RpcClient {
    pub fn new(url: String) -> Self {
        Self {
            url,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            last_call: Instant::now()
                .checked_sub(MIN_RPC_INTERVAL)
                .unwrap_or_else(Instant::now),
        }
    }
}

impl ChainSource for RpcClient {
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let elapsed = self.last_call.elapsed();
        if elapsed < MIN_RPC_INTERVAL {
            sleep(MIN_RPC_INTERVAL.saturating_sub(elapsed)).await;
        }
        self.last_call = Instant::now();
        let body = rpc_request_body(method, params);
        let resp = self
            .http
            .post(&self.url)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("rpc transport error: {e}"))?;
        let val: Value = resp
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
}

/// JSON-RPC 2.0 request envelope.
pub fn rpc_request_body(method: &str, params: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    })
}

/// `bbc_getLogs` params as a JSON **object** (a 1-element array wrapping an object would be
/// read positionally and rejected by the node with INVALID_PARAMS).
pub fn get_logs_params(contract: &str, from: u64, to: u64, cursor: Option<&str>) -> Value {
    let mut p = json!({
        "from_height": from,
        "to_height": to,
        "contract": contract,
        "limit": LOGS_PAGE_LIMIT,
    });
    if let (Some(c), Some(obj)) = (cursor, p.as_object_mut()) {
        obj.insert("cursor".to_string(), Value::String(c.to_string()));
    }
    p
}

/// `bbc_getBlock` params by height, as a JSON object.
pub fn get_block_params(height: u64) -> Value {
    json!({ "id_or_height": height })
}

/// One parsed `LogsPage`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogsPage {
    pub items: Vec<RawLog>,
    pub next_cursor: Option<String>,
    pub unavailable_blocks: Vec<u64>,
}

fn hex_bytes(s: &str) -> Result<Vec<u8>, String> {
    hex::decode(s.strip_prefix("0x").unwrap_or(s)).map_err(|e| format!("invalid log hex: {e}"))
}

/// Parse a `bbc_getLogs` `LogsPage` result strictly.
pub fn parse_logs_page(v: &Value) -> Result<LogsPage, String> {
    let obj = v
        .as_object()
        .ok_or_else(|| "bbc_getLogs result is not a LogsPage object".to_string())?;
    let items_v = obj
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "bbc_getLogs LogsPage missing items array".to_string())?;
    let mut items = Vec::with_capacity(items_v.len());
    for it in items_v {
        let height = it
            .get("height")
            .and_then(Value::as_u64)
            .ok_or_else(|| "log missing height".to_string())?;
        let topic_s = it
            .get("topic")
            .and_then(Value::as_str)
            .ok_or_else(|| "log missing topic".to_string())?;
        let data_s = it.get("data").and_then(Value::as_str).unwrap_or("");
        let topic = parse_hex32(topic_s).map_err(|e| format!("log topic: {e}"))?;
        let data = hex_bytes(data_s)?;
        items.push(RawLog {
            height,
            block_id: it
                .get("block_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase(),
            txid: it
                .get("txid")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            tx_index: it
                .get("tx_index")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0),
            log_index: it
                .get("index")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0),
            contract: it
                .get("contract")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            topic,
            data,
        });
    }
    let next_cursor = match obj.get("next_cursor") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return Err("bbc_getLogs next_cursor is not a string or null".to_string()),
    };
    let unavailable_blocks = match obj.get("unavailable_blocks") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => {
            let mut out = Vec::with_capacity(a.len());
            for h in a {
                out.push(
                    h.as_u64()
                        .ok_or_else(|| "unavailable_blocks entry is not a height".to_string())?,
                );
            }
            out
        }
        Some(_) => return Err("unavailable_blocks is not an array".to_string()),
    };
    Ok(LogsPage {
        items,
        next_cursor,
        unavailable_blocks,
    })
}

/// Fetch every page of `bbc_getLogs` for `[from, to]` by following `next_cursor` until null.
pub async fn fetch_all_logs<S: ChainSource + Send>(
    src: &mut S,
    contract: &str,
    from: u64,
    to: u64,
) -> Result<(Vec<RawLog>, Vec<u64>), String> {
    let mut items = Vec::new();
    let mut unavailable: Vec<u64> = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0usize;
    loop {
        let params = get_logs_params(contract, from, to, cursor.as_deref());
        let res = src.call("bbc_getLogs", params).await?;
        let mut page = parse_logs_page(&res)?;
        for log in &mut page.items {
            if log.contract.is_empty() {
                log.contract = contract.to_string();
            }
        }
        items.extend(page.items);
        for h in page.unavailable_blocks {
            if !unavailable.contains(&h) {
                unavailable.push(h);
            }
        }
        pages = pages.saturating_add(1);
        match page.next_cursor {
            None => break,
            Some(next) => {
                if cursor.as_deref() == Some(next.as_str()) {
                    return Err("bbc_getLogs next_cursor did not advance".to_string());
                }
                if pages >= MAX_LOG_PAGES {
                    return Err("bbc_getLogs pagination exceeded page bound".to_string());
                }
                cursor = Some(next);
            }
        }
    }
    items.sort_by_key(|l| (l.height, l.tx_index, l.log_index));
    unavailable.sort_unstable();
    Ok((items, unavailable))
}

async fn fetch_native_nft_op<S: ChainSource + Send>(
    src: &mut S,
    height: u64,
    block_id: &str,
    txid: &str,
    tx_index: usize,
) -> Result<Option<crate::native::NativeNftOp>, String> {
    let tx = src
        .call("bbc_getTransaction", json!({ "txid": txid }))
        .await?;
    let raw = tx.get("raw").and_then(Value::as_str).unwrap_or("");
    let Some((kind, coll_id, item_id, from_addr, to_addr)) =
        crate::native::decode_native_nft_op(raw)
    else {
        return Ok(None);
    };
    let receipt = src.call("bbc_getReceipt", json!({ "txid": txid })).await?;
    let status = receipt
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    if status != "success" {
        return Ok(None);
    }
    Ok(Some(crate::native::NativeNftOp {
        height,
        block_id: block_id.to_string(),
        txid: txid.to_string(),
        tx_index: u32::try_from(tx_index).unwrap_or(u32::MAX),
        kind,
        coll_id,
        item_id,
        from_addr,
        to_addr,
    }))
}

async fn block_id_at<S: ChainSource + Send>(src: &mut S, height: u64) -> Result<String, String> {
    let b = src.call("bbc_getBlock", get_block_params(height)).await?;
    let id = b
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("bbc_getBlock({height}) missing id"))?;
    if let Some(h) = b.get("height").and_then(Value::as_u64)
        && h != height
    {
        return Err(format!("bbc_getBlock({height}) returned height {h}"));
    }
    Ok(id.to_ascii_lowercase())
}

fn db_err(e: rusqlite::Error) -> String {
    format!("db error: {e}")
}

/// Walk back from `start` until the stored block id equals the node's canonical block id.
/// Returns `None` when no stored ancestor matches (including height 0).
async fn find_common_ancestor<S: ChainSource + Send>(
    src: &mut S,
    db: &SharedDb,
    start: u64,
) -> Result<Option<u64>, String> {
    let mut h = start;
    let mut steps = 0u64;
    loop {
        let stored = {
            let g = db.lock().map_err(|_| "db mutex poisoned".to_string())?;
            g.indexed_block_id(h).map_err(db_err)?
        };
        match stored {
            Some(stored) => {
                // N-3: a transient RPC error must fail this tick (retry later), never be read as
                // a hash mismatch that walks further back and can force a full resync.
                let node_id = block_id_at(src, h).await?;
                if node_id == stored.to_ascii_lowercase() {
                    return Ok(Some(h));
                }
            }
            None => {
                // Height 0 not stored, or nothing stored at all: safe ancestor.
                if h == 0 {
                    return Ok(Some(0));
                }
            }
        }
        if h == 0 || steps >= MAX_REORG_WALK {
            return Ok(None);
        }
        h = h.saturating_sub(1);
        steps = steps.saturating_add(1);
    }
}

/// One sync tick: reorg check by block hash, then index the next block range.
pub async fn sync_once_with<S: ChainSource + Send>(
    src: &mut S,
    db: &SharedDb,
    market_contract: &str,
    mint_contract: &str,
    offers_contract: &str,
) -> Result<u64, String> {
    let info = src.call("bbc_chainInfo", json!({})).await?;
    let best_height = info
        .get("best_height")
        .and_then(Value::as_u64)
        .ok_or_else(|| "bbc_chainInfo missing best_height".to_string())?;
    let best_id = info
        .get("best_id")
        .and_then(Value::as_str)
        .map(str::to_ascii_lowercase);
    let rec_conf = info
        .get("finality")
        .and_then(|f| f.get("recommended_confirmations"))
        .and_then(Value::as_u64)
        .unwrap_or(120);

    let (mut cur_height, rebuild) = {
        let g = db.lock().map_err(|_| "db mutex poisoned".to_string())?;
        g.set_meta("recommended_confirmations", &rec_conf.to_string())
            .map_err(db_err)?;
        (
            g.indexed_height(),
            g.needs_hash_rebuild().map_err(db_err)? || g.needs_native_rebuild().map_err(db_err)?,
        )
    };

    if market_contract.is_empty() && mint_contract.is_empty() && offers_contract.is_empty() {
        return Ok(cur_height);
    }
    if !market_contract.is_empty() {
        let mut g = db.lock().map_err(|_| "db mutex poisoned".to_string())?;
        g.set_market_contract(market_contract);
    }

    if rebuild {
        warn!(
            "indexed database needs a rebuild (missing block hashes or native NFT transfers); restarting from height 0"
        );
        let g = db.lock().map_err(|_| "db mutex poisoned".to_string())?;
        g.rollback_to_ancestor(None).map_err(db_err)?;
        cur_height = 0;
    }

    // Reorg detection at equal, lower or higher best height: compare the node's canonical
    // block id at our indexed tip with the stored block id.
    if cur_height > 0 {
        let stored_tip = {
            let g = db.lock().map_err(|_| "db mutex poisoned".to_string())?;
            g.indexed_block_id(cur_height).map_err(db_err)?
        };
        let forked = if best_height < cur_height {
            true
        } else if let Some(stored) = stored_tip.as_deref() {
            let node_id = if best_height == cur_height {
                match &best_id {
                    Some(id) => id.clone(),
                    None => block_id_at(src, cur_height).await?,
                }
            } else {
                block_id_at(src, cur_height).await?
            };
            node_id != stored.to_ascii_lowercase()
        } else {
            true
        };
        if forked {
            let start = cur_height.min(best_height);
            let ancestor = find_common_ancestor(src, db, start).await?;
            warn!(
                "chain reorg detected at indexed height {cur_height} (node best {best_height}); rolling back to ancestor {ancestor:?}"
            );
            let g = db.lock().map_err(|_| "db mutex poisoned".to_string())?;
            g.rollback_to_ancestor(ancestor).map_err(db_err)?;
            cur_height = ancestor.unwrap_or(0);
        }
    }

    if best_height <= cur_height {
        return Ok(cur_height);
    }

    let from = cur_height.saturating_add(1);
    let to = best_height.min(from.saturating_add(MAX_LOG_SPAN.saturating_sub(1)));
    let mut logs = Vec::new();
    let mut unavailable: Vec<u64> = Vec::new();
    if !market_contract.is_empty() {
        let (market_logs, market_unavail) = fetch_all_logs(src, market_contract, from, to).await?;
        logs.extend(market_logs);
        unavailable.extend(market_unavail);
    }
    if !mint_contract.is_empty() {
        let (mint_logs, mint_unavail) = fetch_all_logs(src, mint_contract, from, to).await?;
        logs.extend(mint_logs);
        for h in mint_unavail {
            if !unavailable.contains(&h) {
                unavailable.push(h);
            }
        }
    }
    if !offers_contract.is_empty() {
        let (offers_logs, offers_unavail) = fetch_all_logs(src, offers_contract, from, to).await?;
        logs.extend(offers_logs);
        for h in offers_unavail {
            if !unavailable.contains(&h) {
                unavailable.push(h);
            }
        }
    }
    let launch_contracts = {
        let g = db.lock().map_err(|_| "db mutex poisoned".to_string())?;
        g.list_launch_contracts().map_err(db_err)?
    };
    for launch in &launch_contracts {
        if launch.is_empty() || launch == mint_contract {
            continue;
        }
        let (launch_logs, launch_unavail) = fetch_all_logs(src, launch, from, to).await?;
        logs.extend(launch_logs);
        for h in launch_unavail {
            if !unavailable.contains(&h) {
                unavailable.push(h);
            }
        }
    }
    logs.sort_by_key(|l| (l.height, l.tx_index, l.log_index));
    unavailable.sort_unstable();
    unavailable.dedup();

    // Never advance past a block whose events the node could not serve.
    let safe_to = match unavailable.iter().copied().filter(|h| *h >= from).min() {
        Some(u) => {
            warn!(
                "bbc_getLogs reports unavailable block {u} in [{from}, {to}]; indexing stops before it"
            );
            if u <= from {
                return Ok(cur_height);
            }
            to.min(u.saturating_sub(1))
        }
        None => to,
    };
    logs.retain(|l| l.height >= from && l.height <= safe_to);

    // Record the canonical block id of every height in the range, and collect
    // successful top-level Module-2 ownership changes (NFT TRANSFER / MINT_TO / BURN).
    let mut blocks = Vec::new();
    let mut native_ops = Vec::new();
    let mut h = from;
    while h <= safe_to {
        let block = src.call("bbc_getBlock", get_block_params(h)).await?;
        let id = block
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("bbc_getBlock({h}) missing id"))?
            .to_ascii_lowercase();
        if let Some(got_h) = block.get("height").and_then(Value::as_u64)
            && got_h != h
        {
            return Err(format!("bbc_getBlock({h}) returned height {got_h}"));
        }
        blocks.push(IndexedBlock {
            height: h,
            block_id: id.clone(),
        });
        let tx_ids: Vec<String> = block
            .get("tx_ids")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        for (tx_index, txid) in tx_ids.iter().enumerate() {
            if let Some(op) = fetch_native_nft_op(src, h, &id, txid, tx_index).await? {
                native_ops.push(op);
            }
        }
        h = h.saturating_add(1);
    }
    // Logs must belong to the canonical blocks we just recorded (detects a reorg mid-sync).
    for l in &logs {
        if l.block_id.is_empty() {
            continue;
        }
        let idx = l
            .height
            .checked_sub(from)
            .and_then(|d| usize::try_from(d).ok());
        if let Some(b) = idx.and_then(|i| blocks.get(i))
            && b.block_id != l.block_id
        {
            return Err(format!(
                "log block_id at height {} differs from canonical block; retrying next tick",
                l.height
            ));
        }
    }
    // If the tip we already trusted changed while fetching, abort this range.
    if cur_height > 0 {
        let stored_tip = {
            let g = db.lock().map_err(|_| "db mutex poisoned".to_string())?;
            g.indexed_block_id(cur_height).map_err(db_err)?
        };
        if let Some(stored) = stored_tip {
            let now = block_id_at(src, cur_height).await?;
            if now != stored.to_ascii_lowercase() {
                return Err("chain reorged during sync; retrying next tick".to_string());
            }
        }
    }

    let g = db.lock().map_err(|_| "db mutex poisoned".to_string())?;
    g.commit_block_range(&blocks, &logs, &native_ops, safe_to)
        .map_err(db_err)?;
    Ok(safe_to)
}

impl RpcClient {
    pub async fn sync_once(
        &mut self,
        db: &SharedDb,
        market_contract: &str,
        mint_contract: &str,
        offers_contract: &str,
    ) -> Result<u64, String> {
        sync_once_with(self, db, market_contract, mint_contract, offers_contract).await
    }
}

pub async fn run_sync_loop(
    rpc_url: String,
    db: SharedDb,
    market_contract: String,
    mint_contract: String,
    offers_contract: String,
) {
    let mut client = RpcClient::new(rpc_url.clone());
    info!("BBC NFT indexer sync loop started (rpc={rpc_url})");
    loop {
        match client
            .sync_once(&db, &market_contract, &mint_contract, &offers_contract)
            .await
        {
            Ok(_) => sleep(Duration::from_secs(6)).await,
            Err(e) => {
                warn!("BBC RPC sync idle (waiting for node): {e}");
                sleep(Duration::from_secs(15)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    const CONTRACT: &str = "bbc1qmarketcontract";

    fn topic(name: &str) -> [u8; 32] {
        let mut t = [0u8; 32];
        if let Some(d) = t.get_mut(..name.len()) {
            d.copy_from_slice(name.as_bytes());
        }
        t
    }

    fn log_json(height: u64, block_id: &str, name: &str, data: &[u8]) -> Value {
        json!({
            "height": height,
            "block_id": block_id,
            "txid": format!("tx{height}"),
            "tx_index": 1,
            "index": 0,
            "contract": CONTRACT,
            "topic": hex::encode(topic(name)),
            "data": hex::encode(data),
        })
    }

    #[test]
    fn h1_get_logs_request_is_json_object() {
        let p = get_logs_params(CONTRACT, 10, 20, None);
        assert!(p.is_object(), "params must be an object, not an array");
        assert_eq!(
            serde_json::to_string(&p).unwrap_or_default(),
            format!(r#"{{"contract":"{CONTRACT}","from_height":10,"limit":256,"to_height":20}}"#)
        );
        let p2 = get_logs_params(CONTRACT, 10, 20, Some("15-0-3"));
        assert_eq!(p2.get("cursor").and_then(Value::as_str), Some("15-0-3"));
        let body = rpc_request_body("bbc_getLogs", p);
        assert!(body.get("params").is_some_and(Value::is_object));
        assert_eq!(get_block_params(7), json!({"id_or_height": 7}),);
    }

    #[test]
    fn h1_logs_page_parses_items_cursor_and_unavailable() {
        let page = json!({
            "items": [log_json(5, "aa", "ListingCancelled", &7u64.to_le_bytes())],
            "next_cursor": "6-0-0",
            "from_height": 1,
            "to_height": 9,
            "unavailable_blocks": [8],
        });
        let parsed = parse_logs_page(&page);
        assert!(parsed.is_ok());
        if let Ok(p) = parsed {
            assert_eq!(p.items.len(), 1);
            assert_eq!(p.items.first().map(|l| l.height), Some(5));
            assert_eq!(p.next_cursor.as_deref(), Some("6-0-0"));
            assert_eq!(p.unavailable_blocks, vec![8]);
        }
        // Old buggy expectation (bare array) must now be rejected, not silently ignored.
        assert!(parse_logs_page(&json!([])).is_err());
        let done = parse_logs_page(&json!({"items": [], "next_cursor": null}));
        assert_eq!(
            done.ok().map(|p| (p.next_cursor, p.unavailable_blocks)),
            Some((None, vec![]))
        );
    }

    /// Mock node: canonical blocks by height, logs by height, optional pagination.
    #[derive(Default)]
    struct MockNode {
        blocks: BTreeMap<u64, String>,
        logs: BTreeMap<u64, Vec<Value>>,
        tx_ids: BTreeMap<u64, Vec<String>>,
        txs: BTreeMap<String, String>,
        receipts: BTreeMap<String, String>,
        unavailable: Vec<u64>,
        fail_blocks: Vec<u64>,
        page_size: usize,
        requests: Vec<(String, Value)>,
    }

    impl MockNode {
        fn best(&self) -> u64 {
            self.blocks.keys().next_back().copied().unwrap_or(0)
        }
    }

    impl ChainSource for MockNode {
        async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
            self.requests.push((method.to_string(), params.clone()));
            match method {
                "bbc_chainInfo" => {
                    let best = self.best();
                    Ok(json!({
                        "best_height": best,
                        "best_id": self.blocks.get(&best).cloned().unwrap_or_default(),
                        "finality": {"recommended_confirmations": 120},
                    }))
                }
                "bbc_getBlock" => {
                    let h = params
                        .get("id_or_height")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| "bad block param".to_string())?;
                    if self.fail_blocks.contains(&h) {
                        return Err(format!("transient error for block {h}"));
                    }
                    match self.blocks.get(&h) {
                        Some(id) => Ok(json!({
                            "id": id,
                            "height": h,
                            "tx_ids": self.tx_ids.get(&h).cloned().unwrap_or_default(),
                        })),
                        None => Err(format!("block {h} not found")),
                    }
                }
                "bbc_getTransaction" => {
                    let txid = params
                        .get("txid")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "bad txid".to_string())?;
                    match self.txs.get(txid) {
                        Some(raw) => Ok(json!({"txid": txid, "raw": raw, "height": 0})),
                        None => Err(format!("tx {txid} not found")),
                    }
                }
                "bbc_getReceipt" => {
                    let txid = params
                        .get("txid")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "bad txid".to_string())?;
                    let status = self
                        .receipts
                        .get(txid)
                        .cloned()
                        .unwrap_or_else(|| "success".to_string());
                    Ok(
                        json!({"txid": txid, "status": status, "events": [], "events_available": true}),
                    )
                }
                "bbc_getLogs" => {
                    if !params.is_object() {
                        return Err("INVALID_PARAMS".to_string());
                    }
                    let from = params
                        .get("from_height")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let to = params.get("to_height").and_then(Value::as_u64).unwrap_or(0);
                    let start: usize = params
                        .get("cursor")
                        .and_then(Value::as_str)
                        .and_then(|c| c.parse().ok())
                        .unwrap_or(0);
                    let mut all = Vec::new();
                    for (h, ls) in self.logs.range(from..=to) {
                        if !self.unavailable.contains(h) {
                            all.extend(ls.iter().cloned());
                        }
                    }
                    let size = if self.page_size == 0 {
                        256
                    } else {
                        self.page_size
                    };
                    let end = start.saturating_add(size).min(all.len());
                    let items: Vec<Value> = all.get(start..end).unwrap_or(&[]).to_vec();
                    let next = (end < all.len()).then(|| end.to_string());
                    let unavail: Vec<u64> = self
                        .unavailable
                        .iter()
                        .copied()
                        .filter(|h| *h >= from && *h <= to)
                        .collect();
                    let mut page = json!({
                        "items": items,
                        "next_cursor": next,
                        "from_height": from,
                        "to_height": to,
                    });
                    if !unavail.is_empty()
                        && let Some(o) = page.as_object_mut()
                    {
                        o.insert("unavailable_blocks".to_string(), json!(unavail));
                    }
                    Ok(page)
                }
                _ => Err("unknown method".to_string()),
            }
        }
    }

    fn shared() -> SharedDb {
        Arc::new(Mutex::new(Db::open(":memory:").expect_db()))
    }

    trait ExpectDb {
        fn expect_db(self) -> Db;
    }
    impl ExpectDb for Result<Db, rusqlite::Error> {
        fn expect_db(self) -> Db {
            match self {
                Ok(d) => d,
                Err(e) => panic_db(e),
            }
        }
    }
    #[allow(clippy::panic)]
    fn panic_db(e: rusqlite::Error) -> Db {
        unreachable!("db open failed: {e}")
    }

    fn listing_created(id: u64, seller: u8, coll: u8, item: u64, price: u128) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&id.to_le_bytes());
        d.extend_from_slice(&[seller; 32]);
        d.extend_from_slice(&[coll; 32]);
        d.extend_from_slice(&item.to_le_bytes());
        d.extend_from_slice(&price.to_le_bytes());
        d
    }

    fn id_only(id: u64) -> Vec<u8> {
        id.to_le_bytes().to_vec()
    }

    fn auction_created(id: u64, seller: u8, coll: u8, item: u64) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&id.to_le_bytes());
        d.extend_from_slice(&[seller; 32]);
        d.extend_from_slice(&[coll; 32]);
        d.extend_from_slice(&item.to_le_bytes());
        d.extend_from_slice(&1_000_000_000_000_000u128.to_le_bytes());
        d.extend_from_slice(&500u16.to_le_bytes());
        d.extend_from_slice(&10u64.to_le_bytes());
        d.extend_from_slice(&100u64.to_le_bytes());
        d
    }

    fn bid(id: u64, bidder: u8, amount: u128, end: u64) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&id.to_le_bytes());
        d.extend_from_slice(&[bidder; 32]);
        d.extend_from_slice(&amount.to_le_bytes());
        d.extend_from_slice(&end.to_le_bytes());
        d
    }

    fn offer_made(id: u64, buyer: u8, coll: u8, item: u64) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&id.to_le_bytes());
        d.extend_from_slice(&[buyer; 32]);
        d.extend_from_slice(&[coll; 32]);
        d.extend_from_slice(&item.to_le_bytes());
        d.extend_from_slice(&2_000_000_000_000_000u128.to_le_bytes());
        d.extend_from_slice(&500u64.to_le_bytes());
        d
    }

    fn sold(listing: u64, seller: u8, buyer: u8, coll: u8, item: u64) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&listing.to_le_bytes());
        d.extend_from_slice(&[seller; 32]);
        d.extend_from_slice(&[buyer; 32]);
        d.extend_from_slice(&[coll; 32]);
        d.extend_from_slice(&item.to_le_bytes());
        d.extend_from_slice(&5_000_000_000_000_000u128.to_le_bytes());
        d.extend_from_slice(&0u128.to_le_bytes());
        d.extend_from_slice(&0u128.to_le_bytes());
        d.extend_from_slice(&[seller; 32]);
        d
    }

    fn seed_items(db: &SharedDb) {
        let g = db.lock().ok();
        if let Some(g) = g {
            for (item, owner) in [(1u64, 0xa1u8), (2, 0xa2), (3, 0xa3), (u64::MAX, 0xa4)] {
                let _ =
                    g.insert_test_item(&hex::encode([0xc1; 32]), item, &hex::encode([owner; 32]));
            }
        }
    }

    fn snapshot(db: &SharedDb) -> String {
        db.lock()
            .ok()
            .and_then(|g| g.projection_snapshot().ok())
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn h1_multi_page_logs_are_all_indexed() {
        let db = shared();
        seed_items(&db);
        let mut node = MockNode {
            page_size: 2,
            ..Default::default()
        };
        for h in 0..=3u64 {
            node.blocks.insert(h, format!("b{h}"));
        }
        node.logs.insert(
            1,
            vec![
                log_json(
                    1,
                    "b1",
                    "ListingCreated",
                    &listing_created(1, 0xa1, 0xc1, 1, 5_000_000_000_000_000),
                ),
                log_json(
                    1,
                    "b1",
                    "ListingCreated",
                    &listing_created(2, 0xa2, 0xc1, 2, 5_000_000_000_000_000),
                ),
            ],
        );
        node.logs.insert(
            2,
            vec![
                log_json(
                    2,
                    "b2",
                    "ListingCreated",
                    &listing_created(3, 0xa3, 0xc1, 3, 5_000_000_000_000_000),
                ),
                log_json(2, "b2", "OfferMade", &offer_made(1, 0xb1, 0xc1, 1)),
            ],
        );
        node.logs
            .insert(3, vec![log_json(3, "b3", "ListingCancelled", &id_only(1))]);
        let r = sync_once_with(&mut node, &db, CONTRACT, "", "").await;
        assert_eq!(r.ok(), Some(3));
        let pages = node
            .requests
            .iter()
            .filter(|(m, _)| m == "bbc_getLogs")
            .count();
        assert!(pages >= 3, "expected pagination, got {pages} getLogs calls");
        assert!(
            node.requests
                .iter()
                .filter(|(m, _)| m == "bbc_getLogs")
                .all(|(_, p)| p.is_object())
        );
        let snap = snapshot(&db);
        // Listing 1 cancelled on page 3 proves the last page was applied.
        assert!(
            snap.contains("L|1|")
                && snap
                    .lines()
                    .any(|l| l.starts_with("L|1|") && l.ends_with("|cancelled|")),
            "{snap}"
        );
        assert!(
            snap.lines()
                .any(|l| l.starts_with("L|2|") && l.ends_with("|pending|")),
            "{snap}"
        );
        assert!(
            snap.lines()
                .any(|l| l.starts_with("L|3|") && l.ends_with("|pending|")),
            "{snap}"
        );
        assert!(
            snap.lines()
                .any(|l| l.starts_with("O|1|") && l.ends_with("|active|")),
            "{snap}"
        );
    }

    #[tokio::test]
    async fn h1_unavailable_blocks_do_not_advance_cursor_past_gap() {
        let db = shared();
        seed_items(&db);
        let mut node = MockNode::default();
        for h in 0..=4u64 {
            node.blocks.insert(h, format!("b{h}"));
        }
        node.logs.insert(
            1,
            vec![log_json(
                1,
                "b1",
                "ListingCreated",
                &listing_created(1, 0xa1, 0xc1, 1, 5_000_000_000_000_000),
            )],
        );
        node.logs.insert(
            3,
            vec![log_json(
                3,
                "b3",
                "ListingCreated",
                &listing_created(3, 0xa3, 0xc1, 3, 5_000_000_000_000_000),
            )],
        );
        node.unavailable.push(2);
        let r = sync_once_with(&mut node, &db, CONTRACT, "", "").await;
        assert_eq!(r.ok(), Some(1));
        let h = db.lock().ok().map(|g| g.indexed_height());
        assert_eq!(h, Some(1));
        let snap = snapshot(&db);
        assert!(
            snap.lines()
                .any(|l| l.starts_with("L|1|") && l.ends_with("|pending|")),
            "{snap}"
        );
        assert!(
            !snap.contains("L|3|"),
            "logs after the gap must wait: {snap}"
        );
        // Once the node can serve block 2 again, indexing resumes and catches up.
        node.unavailable.clear();
        let r = sync_once_with(&mut node, &db, CONTRACT, "", "").await;
        assert_eq!(r.ok(), Some(4));
        assert!(
            snapshot(&db)
                .lines()
                .any(|l| l.starts_with("L|3|") && l.ends_with("|pending|"))
        );
    }

    #[tokio::test]
    async fn h2_same_height_reorg_restores_pre_fork_state() {
        let db = shared();
        seed_items(&db);
        let mut node = MockNode::default();
        for h in 0..=4u64 {
            node.blocks.insert(h, format!("a{h}"));
        }
        // Common history (heights 1..=4).
        node.logs.insert(
            1,
            vec![
                log_json(
                    1,
                    "a1",
                    "ListingCreated",
                    &listing_created(1, 0xa1, 0xc1, 1, 5_000_000_000_000_000),
                ),
                log_json(
                    1,
                    "a1",
                    "AuctionCreated",
                    &auction_created(1, 0xa2, 0xc1, 2),
                ),
                log_json(1, "a1", "OfferMade", &offer_made(1, 0xb1, 0xc1, 3)),
                log_json(
                    1,
                    "a1",
                    "ListingCreated",
                    &listing_created(9, 0xa4, 0xc1, u64::MAX, 5_000_000_000_000_000),
                ),
            ],
        );
        node.logs.insert(
            2,
            vec![log_json(
                2,
                "a2",
                "BidPlaced",
                &bid(1, 0xb2, 3_000_000_000_000_000, 110),
            )],
        );
        let r = sync_once_with(&mut node, &db, CONTRACT, "", "").await;
        assert_eq!(r.ok(), Some(4));
        let pre_fork = snapshot(&db);
        assert!(
            pre_fork
                .lines()
                .any(|l| l.starts_with("L|1|") && l.ends_with("|pending|")),
            "{pre_fork}"
        );

        // Branch A adds block 5: listing sold, auction bid, offer cancelled.
        node.blocks.insert(5, "a5".to_string());
        node.logs.insert(
            5,
            vec![
                log_json(5, "a5", "ItemSold", &sold(1, 0xa1, 0xb5, 0xc1, 1)),
                log_json(
                    5,
                    "a5",
                    "BidPlaced",
                    &bid(1, 0xb3, 4_000_000_000_000_000, 120),
                ),
                log_json(5, "a5", "OfferCancelled", &id_only(1)),
                log_json(5, "a5", "ListingCancelled", &id_only(9)),
            ],
        );
        let r = sync_once_with(&mut node, &db, CONTRACT, "", "").await;
        assert_eq!(r.ok(), Some(5));
        let branch_a = snapshot(&db);
        assert_ne!(branch_a, pre_fork);
        assert!(
            branch_a
                .lines()
                .any(|l| l.starts_with("L|1|") && l.ends_with("|sold|")),
            "{branch_a}"
        );
        assert!(
            branch_a
                .lines()
                .any(|l| l.starts_with("O|1|") && l.ends_with("|cancelled|")),
            "{branch_a}"
        );

        // Same-height PoW reorg: height 5 replaced by a different block with different events.
        node.blocks.insert(5, "f5".to_string());
        node.logs
            .insert(5, vec![log_json(5, "f5", "ListingCancelled", &id_only(1))]);
        let r = sync_once_with(&mut node, &db, CONTRACT, "", "").await;
        assert_eq!(r.ok(), Some(5));
        let branch_b = snapshot(&db);
        assert!(
            branch_b
                .lines()
                .any(|l| l.starts_with("L|1|") && l.ends_with("|cancelled|")),
            "{branch_b}"
        );
        // Branch A mutations must be fully undone: auction bid, offer, owner, u64::MAX listing.
        assert!(
            branch_b
                .lines()
                .any(|l| l.starts_with("O|1|") && l.ends_with("|active|")),
            "{branch_b}"
        );
        assert!(
            branch_b
                .lines()
                .any(|l| l.starts_with("L|9|") && l.ends_with("|pending|")),
            "{branch_b}"
        );
        assert!(!branch_b.contains(&hex::encode([0xb5; 32])), "{branch_b}");
        assert!(!branch_b.contains(&hex::encode([0xb3; 32])), "{branch_b}");

        // A same-height reorg to an empty block 5 restores exactly the pre-fork state.
        node.blocks.insert(5, "g5".to_string());
        node.logs.remove(&5);
        let r = sync_once_with(&mut node, &db, CONTRACT, "", "").await;
        assert_eq!(r.ok(), Some(5));
        assert_eq!(snapshot(&db), pre_fork);
    }

    #[tokio::test]
    async fn h2_lower_height_reorg_rolls_back_to_common_ancestor() {
        let db = shared();
        seed_items(&db);
        let mut node = MockNode::default();
        for h in 0..=3u64 {
            node.blocks.insert(h, format!("a{h}"));
        }
        node.logs.insert(
            2,
            vec![log_json(
                2,
                "a2",
                "ListingCreated",
                &listing_created(1, 0xa1, 0xc1, 1, 5_000_000_000_000_000),
            )],
        );
        node.logs
            .insert(3, vec![log_json(3, "a3", "ListingCancelled", &id_only(1))]);
        assert_eq!(
            sync_once_with(&mut node, &db, CONTRACT, "", "").await.ok(),
            Some(3)
        );
        assert!(
            snapshot(&db)
                .lines()
                .any(|l| l.starts_with("L|1|") && l.ends_with("|cancelled|"))
        );
        // Node drops back to height 2 on a different fork that keeps block 1? Replace 2 too.
        node.blocks.remove(&3);
        node.blocks.insert(2, "f2".to_string());
        node.logs.remove(&2);
        node.logs.remove(&3);
        assert_eq!(
            sync_once_with(&mut node, &db, CONTRACT, "", "").await.ok(),
            Some(2)
        );
        let snap = snapshot(&db);
        assert!(!snap.contains("L|1|"), "{snap}");
        assert_eq!(db.lock().ok().map(|g| g.indexed_height()), Some(2));
    }
    #[tokio::test]
    async fn n1_live_mode_without_demo_seed_serves_indexed_rows_over_api() {
        // Completely empty DB: no demo seed, no test items.
        let db = shared();
        let mut node = MockNode::default();
        for h in 0..=2u64 {
            node.blocks.insert(h, format!("b{h}"));
        }
        node.logs.insert(
            1,
            vec![log_json(
                1,
                "b1",
                "ListingCreated",
                &listing_created(1, 0xa1, 0xc1, 1, 5_000_000_000_000_000),
            )],
        );
        node.logs.insert(
            2,
            vec![log_json(
                2,
                "b2",
                "AuctionCreated",
                &auction_created(1, 0xa2, 0xc2, 2),
            )],
        );
        assert_eq!(
            sync_once_with(&mut node, &db, CONTRACT, "", "").await.ok(),
            Some(2)
        );

        let state = crate::api::AppState {
            db: Arc::clone(&db),
            mode: "mainnet".to_string(),
            market_contract: CONTRACT.to_string(),
            mint_contract: String::new(),
            offers_contract: String::new(),
            ipfs_gateway: "https://ipfs.io/ipfs".to_string(),
            explorer_base_url: crate::api::DEFAULT_EXPLORER_BASE_URL.to_string(),
            bridge: crate::bridge::BridgeConfig::default(),
            mock_bridge: crate::bridge::MockBridge::new(),
        };
        let app = crate::api::build_router(state);
        let Ok(listener) = tokio::net::TcpListener::bind("127.0.0.1:0").await else {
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
        let get = |path: String| {
            let client = client.clone();
            let base = base.clone();
            async move {
                match client.get(format!("{base}{path}")).send().await {
                    Ok(r) => {
                        let st = r.status().as_u16();
                        (st, r.json::<Value>().await.unwrap_or(Value::Null))
                    }
                    Err(_) => (0, Value::Null),
                }
            }
        };
        let c1 = hex::encode([0xc1; 32]);
        let c2 = hex::encode([0xc2; 32]);

        let (st, colls) = get("/api/v1/collections".to_string()).await;
        assert_eq!(st, 200);
        let ids: Vec<String> = colls
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.get("id").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        assert!(ids.contains(&c1) && ids.contains(&c2), "{colls}");

        let (st, listings) = get("/api/v1/listings".to_string()).await;
        assert_eq!(st, 200);
        let l = listings.as_array().and_then(|a| a.first()).cloned();
        assert_eq!(listings.as_array().map(Vec::len), Some(1), "{listings}");
        assert_eq!(
            l.as_ref()
                .and_then(|l| l.get("coll_id"))
                .and_then(Value::as_str),
            Some(c1.as_str())
        );
        assert_eq!(
            l.as_ref()
                .and_then(|l| l.get("status"))
                .and_then(Value::as_str),
            Some("pending")
        );
        assert!(
            l.as_ref()
                .and_then(|l| l.get("coll_name"))
                .and_then(Value::as_str)
                .is_some_and(|n| n.starts_with("Collection ")),
            "{listings}"
        );

        let (st, auctions) = get("/api/v1/auctions".to_string()).await;
        assert_eq!(st, 200);
        assert_eq!(auctions.as_array().map(Vec::len), Some(1), "{auctions}");
        let a = auctions.as_array().and_then(|a| a.first()).cloned();
        assert_eq!(
            a.as_ref()
                .and_then(|a| a.get("coll_id"))
                .and_then(Value::as_str),
            Some(c2.as_str())
        );
        assert_eq!(
            a.as_ref()
                .and_then(|a| a.get("status"))
                .and_then(Value::as_str),
            Some("pending")
        );

        let (st, item1) = get(format!("/api/v1/items/{c1}/1")).await;
        assert_eq!(st, 200, "{item1}");
        assert_eq!(
            item1.pointer("/item/owner").and_then(Value::as_str),
            Some(hex::encode([0xa1; 32]).as_str())
        );
        assert_eq!(
            item1.pointer("/item/listing/id").and_then(Value::as_u64),
            Some(1)
        );
        let (st, item2) = get(format!("/api/v1/items/{c2}/2")).await;
        assert_eq!(st, 200, "{item2}");
        assert_eq!(
            item2.pointer("/item/auction/id").and_then(Value::as_u64),
            Some(1)
        );
        let (st, detail) = get(format!("/api/v1/collections/{c1}")).await;
        assert_eq!(st, 200, "{detail}");
        assert_eq!(
            detail
                .pointer("/items")
                .and_then(Value::as_array)
                .map(Vec::len),
            Some(1)
        );

        // Activation flips the listing to active and it stays visible.
        node.blocks.insert(3, "b3".to_string());
        node.logs
            .insert(3, vec![log_json(3, "b3", "ListingActivated", &id_only(1))]);
        assert_eq!(
            sync_once_with(&mut node, &db, CONTRACT, "", "").await.ok(),
            Some(3)
        );
        let (_, listings) = get("/api/v1/listings".to_string()).await;
        assert_eq!(
            listings
                .as_array()
                .and_then(|a| a.first())
                .and_then(|l| l.get("status"))
                .and_then(Value::as_str),
            Some("active"),
            "{listings}"
        );
        server.abort();
    }

    #[tokio::test]
    async fn n3_rpc_error_during_ancestor_walk_does_not_resync() {
        let db = shared();
        seed_items(&db);
        let mut node = MockNode::default();
        for h in 0..=3u64 {
            node.blocks.insert(h, format!("a{h}"));
        }
        node.logs.insert(
            2,
            vec![log_json(
                2,
                "a2",
                "ListingCreated",
                &listing_created(1, 0xa1, 0xc1, 1, 5_000_000_000_000_000),
            )],
        );
        assert_eq!(
            sync_once_with(&mut node, &db, CONTRACT, "", "").await.ok(),
            Some(3)
        );
        let before = snapshot(&db);

        // Same-height reorg at the tip, but bbc_getBlock fails transiently during the walk.
        node.blocks.insert(3, "f3".to_string());
        node.fail_blocks.push(3);
        node.fail_blocks.push(2);
        let r = sync_once_with(&mut node, &db, CONTRACT, "", "").await;
        assert!(r.is_err(), "transient RPC error must fail the tick: {r:?}");
        assert_eq!(snapshot(&db), before);
        assert_eq!(db.lock().ok().map(|g| g.indexed_height()), Some(3));

        // Once the node answers again, the reorg is handled normally.
        node.fail_blocks.clear();
        // Fork also replaces block 2 (which held the listing), so the ancestor is height 1.
        node.blocks.insert(2, "f2".to_string());
        node.logs.remove(&2);
        let r = sync_once_with(&mut node, &db, CONTRACT, "", "").await;
        assert_eq!(r.ok(), Some(3));
        assert!(!snapshot(&db).contains("L|1|"));
    }

    fn mint_topic() -> [u8; 32] {
        topic("Minted")
    }

    fn minted_data(coll: u8, token_id: u64, minter: u8, remaining: u64) -> Vec<u8> {
        let uri = format!("ipfs://example/{token_id}.json");
        let mut data = Vec::new();
        data.extend_from_slice(&[coll; 32]);
        data.extend_from_slice(&token_id.to_le_bytes());
        data.extend_from_slice(&[minter; 32]);
        data.extend_from_slice(&1_000_000_000_000_000_000u128.to_le_bytes());
        data.extend_from_slice(&remaining.to_le_bytes());
        data.extend_from_slice(&(uri.len() as u16).to_le_bytes());
        data.extend_from_slice(uri.as_bytes());
        data
    }

    #[tokio::test]
    async fn native_nft_transfer_updates_owner_and_profiles() {
        let db = shared();
        let mut node = MockNode::default();
        for h in 0..=2u64 {
            node.blocks.insert(h, format!("b{h}"));
        }
        let mint_log = json!({
            "height": 1,
            "block_id": "b1",
            "txid": "mint1",
            "tx_index": 1,
            "index": 0,
            "contract": "bbc1qmint",
            "topic": hex::encode(mint_topic()),
            "data": hex::encode(minted_data(0xc1, 324, 0xa1, 332)),
        });
        node.logs.insert(1, vec![mint_log]);
        let raw =
            crate::native::encode_native_transfer_tx(&[0xa1; 32], &[0xc1; 32], 324, &[0xb2; 32]);
        node.tx_ids.insert(2, vec!["xfer1".to_string()]);
        node.txs.insert("xfer1".to_string(), raw);
        node.receipts
            .insert("xfer1".to_string(), "success".to_string());

        assert_eq!(
            sync_once_with(&mut node, &db, "", "bbc1qmint", "")
                .await
                .ok(),
            Some(2)
        );

        let coll = hex::encode([0xc1; 32]);
        let minter = hex::encode([0xa1; 32]);
        let recipient = hex::encode([0xb2; 32]);
        let item = db
            .lock()
            .ok()
            .and_then(|g| g.get_item(&coll, 324).ok().flatten());
        assert_eq!(
            item.as_ref().map(|d| d.item.owner.clone()),
            Some(recipient.clone())
        );
        let prev = db
            .lock()
            .ok()
            .and_then(|g| g.get_profile(&minter, None).ok());
        assert_eq!(prev.as_ref().map(|p| p.summary.nfts_owned), Some(0));
        let next = db
            .lock()
            .ok()
            .and_then(|g| g.get_profile(&recipient, None).ok());
        assert_eq!(next.as_ref().map(|p| p.summary.nfts_owned), Some(1));
        assert!(
            next.as_ref()
                .is_some_and(|p| p.owned_items.iter().any(|it| it.item.item_id == 324))
        );
    }
}
