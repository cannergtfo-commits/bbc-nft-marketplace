//! SQLite storage layer for the BBC NFT Marketplace indexer.

use crate::codec::{CollectionOfferEvent, MarketEvent, MintEvent, ONE_BBC, format_bbc};
use crate::ipfs::media_proxy_url;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub type SharedDb = Arc<Mutex<Db>>;

pub struct Db {
    conn: Connection,
    market_contract_hex: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct HealthDto {
    pub status: &'static str,
    pub mode: String,
    pub indexed_height: u64,
    pub recommended_confirmations: u64,
    pub market_contract: String,
    pub offers_contract: String,
    pub contract_code_hash: &'static str,
    pub offers_code_hash: &'static str,
    pub notice: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct StatsDto {
    pub indexed_height: u64,
    pub recommended_confirmations: u64,
    pub collections_count: i64,
    pub items_count: i64,
    pub active_listings: i64,
    pub active_auctions: i64,
    pub active_offers: i64,
    pub active_collection_offers: i64,
    pub total_sales: i64,
    pub total_volume_bbc: String,
    pub protocol_fee_bps: u16,
}

#[derive(Clone, Debug, Serialize)]
pub struct CollectionDto {
    pub id: String,
    pub creator: String,
    pub name: String,
    pub description: String,
    pub flags: u8,
    pub royalty_bps: u16,
    pub enforced_royalty_bps: u16,
    pub metadata_hash: String,
    pub art_seed: String,
    pub created_height: u64,
    pub items_count: i64,
    pub owners_count: i64,
    pub floor_bbc: Option<String>,
    pub volume_bbc: String,
    pub volume_base: String,
    pub sales_count: i64,
    pub banner_url: String,
    pub avatar_url: String,
    pub accent_color: String,
    pub website_url: String,
    pub twitter_url: String,
    pub discord_url: String,
    pub claimed: bool,
    pub claimed_by: String,
    pub claimed_at: u64,
    pub imperial: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ItemDto {
    pub coll_id: String,
    pub coll_name: String,
    pub item_id: u64,
    pub name: String,
    pub owner: String,
    pub creator: String,
    pub supply: String,
    pub metadata_hash: String,
    pub frozen: bool,
    pub royalty_bps: u16,
    pub enforced_royalty_bps: u16,
    pub traits: serde_json::Value,
    pub art_seed: String,
    pub minted_height: u64,
    pub confirmations: u64,
    pub metadata_uri: String,
    pub image_url: String,
    pub preview_url: String,
    pub listing: Option<ListingDto>,
    pub auction: Option<AuctionDto>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MintRecentDto {
    pub coll_id: String,
    pub token_id: u64,
    pub name: String,
    pub owner: String,
    pub image_url: String,
    pub metadata_uri: String,
    pub traits: serde_json::Value,
    pub minted_height: u64,
    pub txid: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct DemoLaunchWrite {
    pub name: String,
    pub description: String,
    pub creator: String,
    pub base_uri: String,
    pub supply: u64,
    pub royalty_bps: u16,
    pub mint_mode: u8,
    pub price_base: String,
    pub start_height: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct LaunchStatusDto {
    pub mint_contract: String,
    pub collection_id: String,
    pub treasury: String,
    pub collection_name: String,
    pub base_uri: String,
    pub price_base: String,
    pub price_bbc: String,
    pub minted: u64,
    pub max_supply: u64,
    pub remaining: u64,
    pub royalty_bps: u16,
    pub start_height: u64,
    pub mint_mode: u8,
    pub sale_active: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct MintStatusDto {
    pub collection_id: String,
    pub collection_name: String,
    pub mint_contract: String,
    pub price_base: String,
    pub price_bbc: String,
    pub minted: u64,
    pub max_supply: u64,
    pub remaining: u64,
    pub sale_active: bool,
    pub base_uri: String,
    pub provenance: String,
    pub mint_code_hash: &'static str,
    pub recent_mints: Vec<MintRecentDto>,
    pub explorer_base_url: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ListingDto {
    pub id: u64,
    pub coll_id: String,
    pub coll_name: String,
    pub item_id: u64,
    pub item_name: String,
    pub art_seed: String,
    pub seller: String,
    pub price_base: String,
    pub price_bbc: String,
    pub status: String,
    pub created_height: u64,
    pub image_url: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AuctionDto {
    pub id: u64,
    pub coll_id: String,
    pub coll_name: String,
    pub item_id: u64,
    pub item_name: String,
    pub art_seed: String,
    pub seller: String,
    pub reserve_base: String,
    pub reserve_bbc: String,
    pub min_increment_bps: u16,
    pub start_height: u64,
    pub end_height: u64,
    pub blocks_remaining: u64,
    pub extended_blocks: u64,
    pub highest_bidder: String,
    pub highest_bid_base: String,
    pub highest_bid_bbc: String,
    pub status: String,
    pub image_url: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct OfferDto {
    pub id: u64,
    pub coll_id: String,
    pub item_id: u64,
    pub buyer: String,
    pub amount_base: String,
    pub amount_bbc: String,
    pub expires_at: u64,
    pub status: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct CollectionOfferDto {
    pub id: u64,
    pub coll_id: String,
    pub coll_name: String,
    pub buyer: String,
    pub price_base: String,
    pub price_bbc: String,
    pub quantity: u64,
    pub remaining: u64,
    pub expires_at: u64,
    pub status: String,
    pub created_height: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct SearchResultDto {
    pub query: String,
    pub collections: Vec<CollectionDto>,
    pub items: Vec<ItemDto>,
    pub listings: Vec<ListingDto>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ActivityDto {
    pub id: i64,
    pub event_type: String,
    pub coll_id: String,
    pub coll_name: String,
    pub item_id: u64,
    pub item_name: String,
    pub from_addr: String,
    pub to_addr: String,
    pub amount_bbc: String,
    pub royalty_bbc: String,
    pub block_height: u64,
    pub confirmations: u64,
    pub txid: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct CollectionDetailDto {
    pub collection: CollectionDto,
    pub items: Vec<ItemDto>,
    pub collection_offers: Vec<CollectionOfferDto>,
    pub expired_collection_offers: Vec<CollectionOfferDto>,
    pub best_collection_offer: Option<CollectionOfferDto>,
    pub items_total: i64,
    pub items_limit: i64,
    pub items_offset: i64,
    pub items_sort: String,
}

/// Sort modes for items returned by `GET /api/v1/collections/{id}`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CollectionItemSort {
    /// Listed NFTs first, lowest listing price to highest, then unlisted in item-id order.
    #[default]
    PriceAsc,
    /// Existing collection order: `length(item_id)`, then `item_id`.
    Id,
    /// Listed NFTs first, highest listing price to lowest, then unlisted in item-id order.
    PriceDesc,
}

impl CollectionItemSort {
    /// Parse a client `sort` query value. Empty / omitted values use the default listed-price order.
    pub fn parse(raw: Option<&str>) -> Option<Self> {
        match raw.map(str::trim).unwrap_or("") {
            "" | "price_asc" | "listed_asc" | "listed" => Some(Self::PriceAsc),
            "id" | "item_id" | "token_id" => Some(Self::Id),
            "price_desc" => Some(Self::PriceDesc),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::PriceAsc => "price_asc",
            Self::Id => "id",
            Self::PriceDesc => "price_desc",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ItemDetailDto {
    pub item: ItemDto,
    pub offers: Vec<OfferDto>,
    pub expired_offers: Vec<OfferDto>,
    pub collection_offers: Vec<CollectionOfferDto>,
    pub expired_collection_offers: Vec<CollectionOfferDto>,
    pub best_collection_offer: Option<CollectionOfferDto>,
    pub activity: Vec<ActivityDto>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AccountDto {
    pub address: String,
    pub address_hex: String,
    pub owned_items: Vec<ItemDto>,
    pub active_listings: Vec<ListingDto>,
    pub active_offers: Vec<OfferDto>,
    pub active_collection_offers: Vec<CollectionOfferDto>,
    pub pending_market_base: String,
    pub pending_market_bbc: String,
    pub pending_offers_base: String,
    pub pending_offers_bbc: String,
    pub activity: Vec<ActivityDto>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProfileCollectionDto {
    pub id: String,
    pub name: String,
    pub items_count: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProfileItemDto {
    #[serde(flatten)]
    pub item: ItemDto,
    pub top_offer: Option<OfferDto>,
    pub best_collection_offer: Option<CollectionOfferDto>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProfileOfferDto {
    #[serde(flatten)]
    pub offer: OfferDto,
    pub coll_name: String,
    pub item_name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProfileSummaryDto {
    pub nfts_owned: i64,
    pub collections_held: i64,
    pub active_listings: i64,
    pub offers_received: i64,
    pub offers_made: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProfileDto {
    pub address: String,
    pub address_hex: String,
    pub summary: ProfileSummaryDto,
    pub collections: Vec<ProfileCollectionDto>,
    pub owned_items: Vec<ProfileItemDto>,
    pub active_listings: Vec<ListingDto>,
    pub offers_made: Vec<ProfileOfferDto>,
    pub collection_offers_made: Vec<CollectionOfferDto>,
    pub offers_received: Vec<ProfileOfferDto>,
    pub collection_offers_received: Vec<CollectionOfferDto>,
    pub pending_market_base: String,
    pub pending_market_bbc: String,
    pub pending_offers_base: String,
    pub pending_offers_bbc: String,
}

impl ProfileDto {
    pub fn empty(addr: &str) -> Self {
        Self {
            address: addr.to_string(),
            address_hex: addr.to_string(),
            summary: ProfileSummaryDto {
                nfts_owned: 0,
                collections_held: 0,
                active_listings: 0,
                offers_received: 0,
                offers_made: 0,
            },
            collections: Vec::new(),
            owned_items: Vec::new(),
            active_listings: Vec::new(),
            offers_made: Vec::new(),
            collection_offers_made: Vec::new(),
            offers_received: Vec::new(),
            collection_offers_received: Vec::new(),
            pending_market_base: "0".to_string(),
            pending_market_bbc: format_bbc(0),
            pending_offers_base: "0".to_string(),
            pending_offers_bbc: format_bbc(0),
        }
    }
}

/// Default row cap for list endpoints (L-5).
pub const DEFAULT_LIST_LIMIT: i64 = 100;
/// Hard maximum row cap for list endpoints (L-5).
pub const MAX_LIST_LIMIT: i64 = 500;

/// Clamp an optional client `limit` to `1..=MAX_LIST_LIMIT` (default 100).
pub fn clamp_list_limit(limit: Option<i64>) -> i64 {
    limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT)
}

/// Collection item pages default to the previous hard cap so the web UI still receives a full window.
pub fn clamp_collection_items_limit(limit: Option<i64>) -> i64 {
    limit.unwrap_or(MAX_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT)
}

/// Negative offsets are treated as the start of the collection.
pub fn clamp_collection_items_offset(offset: Option<i64>) -> i64 {
    offset.unwrap_or(0).max(0)
}

fn compare_item_id_keys(a: &str, b: &str) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn compare_listed_price(
    a_price: Option<u128>,
    b_price: Option<u128>,
    descending: bool,
) -> Ordering {
    match (a_price, b_price) {
        (Some(pa), Some(pb)) => {
            if descending {
                pb.cmp(&pa)
            } else {
                pa.cmp(&pb)
            }
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn compare_collection_item_rows(
    sort: CollectionItemSort,
    a_id: &str,
    a_price: Option<u128>,
    b_id: &str,
    b_price: Option<u128>,
) -> Ordering {
    match sort {
        CollectionItemSort::Id => compare_item_id_keys(a_id, b_id),
        CollectionItemSort::PriceAsc => compare_listed_price(a_price, b_price, false)
            .then_with(|| compare_item_id_keys(a_id, b_id)),
        CollectionItemSort::PriceDesc => compare_listed_price(a_price, b_price, true)
            .then_with(|| compare_item_id_keys(a_id, b_id)),
    }
}

/// `item_id` is stored as a decimal TEXT string so the full `u64` range is lossless (L-6).
fn item_key(id: u64) -> String {
    id.to_string()
}

fn parse_item_key(s: &str) -> u64 {
    s.parse::<u64>().unwrap_or(0)
}

/// One indexed block: `(height, block_id)` on the chain we indexed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedBlock {
    pub height: u64,
    pub block_id: String,
}

/// One raw contract log as served by `bbc_getLogs`, stored in chain order for replay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawLog {
    pub height: u64,
    pub block_id: String,
    pub txid: String,
    pub tx_index: u32,
    pub log_index: u32,
    pub contract: String,
    pub topic: [u8; 32],
    pub data: Vec<u8>,
}

enum ReplayStep {
    Log {
        txid: String,
        topic: String,
        data: String,
        contract: String,
    },
    Native {
        txid: String,
        kind: String,
        coll_id: String,
        item_id: String,
        from_addr: String,
        to_addr: String,
    },
}

enum ApplyNow<'a> {
    Log(&'a RawLog),
    Native(&'a crate::native::NativeNftOp),
}

fn sql_height(h: u64) -> i64 {
    i64::try_from(h).unwrap_or(i64::MAX)
}

type CollectionRow = (String, String, String, String, u8, u16, String, String, u64);

struct CollectionStats {
    items_count: i64,
    owners_count: i64,
    floor_bbc: Option<String>,
    volume_bbc: String,
    sales_count: i64,
    volume_base: u128,
}

#[derive(Clone, Debug)]
struct StoredCollectionProfile {
    description: String,
    banner_url: String,
    has_banner_blob: bool,
    avatar_url: String,
    has_avatar_blob: bool,
    accent_color: String,
    website_url: String,
    twitter_url: String,
    discord_url: String,
    claimed_at: u64,
    claimed_by: String,
}

/// Challenge row loaded for creator-profile verification.
#[derive(Clone, Debug)]
pub struct ProfileChallengeRow {
    pub coll_id: String,
    pub creator: String,
    pub message: String,
    pub expires_at: u64,
    pub used: bool,
}

/// Validated profile fields written after a successful creator signature.
#[derive(Clone, Debug, Default)]
pub struct CollectionProfileWrite {
    pub description: String,
    pub banner_url: String,
    pub banner_blob: Option<Vec<u8>>,
    pub banner_content_type: String,
    pub avatar_url: String,
    pub avatar_blob: Option<Vec<u8>>,
    pub avatar_content_type: String,
    pub accent_color: String,
    pub website_url: String,
    pub twitter_url: String,
    pub discord_url: String,
    pub claimed_at: u64,
    pub claimed_by: String,
    pub updated_at: u64,
}

fn parse_base_or_zero(s: &str) -> u128 {
    s.parse::<u128>().unwrap_or(0)
}

impl Db {
    pub fn open(path: &str) -> Result<Self, rusqlite::Error> {
        let conn = if path == ":memory:" {
            Connection::open_in_memory()?
        } else {
            Connection::open(path)?
        };
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            CREATE TABLE IF NOT EXISTS sync_state (
                k TEXT PRIMARY KEY,
                v TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS collections (
                id TEXT PRIMARY KEY,
                creator TEXT NOT NULL,
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                flags INTEGER NOT NULL DEFAULT 0,
                royalty_bps INTEGER NOT NULL DEFAULT 0,
                metadata_hash TEXT NOT NULL,
                art_seed TEXT NOT NULL DEFAULT '',
                created_height INTEGER NOT NULL DEFAULT 0,
                placeholder INTEGER NOT NULL DEFAULT 0,
                origin TEXT NOT NULL DEFAULT '',
                base_uri TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS items (
                coll_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                name TEXT NOT NULL,
                owner TEXT NOT NULL,
                creator TEXT NOT NULL,
                supply TEXT NOT NULL DEFAULT '1',
                metadata_hash TEXT NOT NULL,
                frozen INTEGER NOT NULL DEFAULT 0,
                traits_json TEXT NOT NULL DEFAULT '[]',
                art_seed TEXT NOT NULL DEFAULT '',
                minted_height INTEGER NOT NULL DEFAULT 0,
                base_owner TEXT NOT NULL DEFAULT '',
                placeholder INTEGER NOT NULL DEFAULT 0,
                origin TEXT NOT NULL DEFAULT '',
                metadata_uri TEXT NOT NULL DEFAULT '',
                image_uri TEXT NOT NULL DEFAULT '',
                preview_uri TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (coll_id, item_id)
            );
            CREATE TABLE IF NOT EXISTS mint_state (
                k TEXT PRIMARY KEY,
                v TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS ipfs_cache (
                uri TEXT PRIMARY KEY,
                body BLOB NOT NULL,
                content_type TEXT NOT NULL DEFAULT 'application/octet-stream',
                fetched_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS listings (
                id INTEGER PRIMARY KEY,
                coll_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                seller TEXT NOT NULL,
                price_base TEXT NOT NULL,
                status TEXT NOT NULL,
                created_height INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS auctions (
                id INTEGER PRIMARY KEY,
                coll_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                seller TEXT NOT NULL,
                reserve_base TEXT NOT NULL,
                min_increment_bps INTEGER NOT NULL,
                start_height INTEGER NOT NULL,
                end_height INTEGER NOT NULL,
                extended_blocks INTEGER NOT NULL DEFAULT 0,
                highest_bidder TEXT NOT NULL DEFAULT '',
                highest_bid_base TEXT NOT NULL DEFAULT '0',
                status TEXT NOT NULL,
                created_height INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS offers (
                id INTEGER PRIMARY KEY,
                coll_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                buyer TEXT NOT NULL,
                amount_base TEXT NOT NULL,
                expires_at INTEGER NOT NULL,
                status TEXT NOT NULL,
                created_height INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS collection_offers (
                id INTEGER PRIMARY KEY,
                coll_id TEXT NOT NULL,
                buyer TEXT NOT NULL,
                price_base TEXT NOT NULL,
                quantity INTEGER NOT NULL,
                remaining INTEGER NOT NULL,
                expires_at INTEGER NOT NULL,
                status TEXT NOT NULL,
                created_height INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS collection_offer_intents (
                coll_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                offer_id INTEGER NOT NULL,
                seller TEXT NOT NULL,
                status TEXT NOT NULL,
                PRIMARY KEY (coll_id, item_id)
            );
            CREATE TABLE IF NOT EXISTS pending_balances (
                contract TEXT NOT NULL,
                addr TEXT NOT NULL,
                amount_base TEXT NOT NULL,
                PRIMARY KEY (contract, addr)
            );
            CREATE TABLE IF NOT EXISTS activity (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                event_type TEXT NOT NULL,
                coll_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                from_addr TEXT NOT NULL,
                to_addr TEXT NOT NULL,
                amount_base TEXT NOT NULL DEFAULT '0',
                royalty_base TEXT NOT NULL DEFAULT '0',
                fee_base TEXT NOT NULL DEFAULT '0',
                block_height INTEGER NOT NULL,
                txid TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS indexed_blocks (
                height INTEGER PRIMARY KEY,
                block_id TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS raw_events (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                height INTEGER NOT NULL,
                block_id TEXT NOT NULL DEFAULT '',
                txid TEXT NOT NULL DEFAULT '',
                tx_index INTEGER NOT NULL DEFAULT 0,
                log_index INTEGER NOT NULL DEFAULT 0,
                topic TEXT NOT NULL,
                data TEXT NOT NULL,
                contract TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS raw_native_ops (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                height INTEGER NOT NULL,
                block_id TEXT NOT NULL DEFAULT '',
                txid TEXT NOT NULL DEFAULT '',
                tx_index INTEGER NOT NULL DEFAULT 0,
                kind TEXT NOT NULL,
                coll_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                from_addr TEXT NOT NULL,
                to_addr TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_raw_events_order ON raw_events(height, tx_index, log_index, seq);
            CREATE INDEX IF NOT EXISTS idx_raw_native_ops_order ON raw_native_ops(height, tx_index, seq);
            CREATE INDEX IF NOT EXISTS idx_items_owner ON items(owner);
            CREATE INDEX IF NOT EXISTS idx_listings_status ON listings(status, coll_id);
            CREATE INDEX IF NOT EXISTS idx_auctions_status ON auctions(status, end_height);
            CREATE INDEX IF NOT EXISTS idx_activity_height ON activity(block_height DESC);
            CREATE INDEX IF NOT EXISTS idx_collection_offers_coll ON collection_offers(coll_id, status);
            CREATE INDEX IF NOT EXISTS idx_offers_item ON offers(coll_id, item_id, status);
            CREATE INDEX IF NOT EXISTS idx_listings_seller ON listings(seller, status);
            CREATE INDEX IF NOT EXISTS idx_offers_buyer ON offers(buyer, status);
            CREATE INDEX IF NOT EXISTS idx_collection_offers_buyer ON collection_offers(buyer, status);
            CREATE TABLE IF NOT EXISTS collection_profiles (
                coll_id TEXT PRIMARY KEY,
                description TEXT NOT NULL DEFAULT '',
                banner_url TEXT NOT NULL DEFAULT '',
                banner_blob BLOB,
                banner_content_type TEXT NOT NULL DEFAULT '',
                avatar_url TEXT NOT NULL DEFAULT '',
                avatar_blob BLOB,
                avatar_content_type TEXT NOT NULL DEFAULT '',
                accent_color TEXT NOT NULL DEFAULT '',
                website_url TEXT NOT NULL DEFAULT '',
                twitter_url TEXT NOT NULL DEFAULT '',
                discord_url TEXT NOT NULL DEFAULT '',
                claimed_at INTEGER NOT NULL DEFAULT 0,
                claimed_by TEXT NOT NULL DEFAULT '',
                updated_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS collection_profile_challenges (
                nonce TEXT PRIMARY KEY,
                coll_id TEXT NOT NULL,
                creator TEXT NOT NULL,
                message TEXT NOT NULL,
                expires_at INTEGER NOT NULL,
                used INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_profile_challenges_coll
                ON collection_profile_challenges(coll_id, expires_at);
            CREATE TABLE IF NOT EXISTS launch_mints (
                contract TEXT PRIMARY KEY,
                coll_id TEXT NOT NULL DEFAULT '',
                treasury TEXT NOT NULL DEFAULT '',
                name TEXT NOT NULL DEFAULT '',
                base_uri TEXT NOT NULL DEFAULT '',
                price_base TEXT NOT NULL DEFAULT '0',
                max_supply INTEGER NOT NULL DEFAULT 0,
                minted INTEGER NOT NULL DEFAULT 0,
                remaining INTEGER NOT NULL DEFAULT 0,
                royalty_bps INTEGER NOT NULL DEFAULT 0,
                start_height INTEGER NOT NULL DEFAULT 0,
                mint_mode INTEGER NOT NULL DEFAULT 0,
                sale_active INTEGER NOT NULL DEFAULT 1,
                registered_height INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_launch_mints_coll ON launch_mints(coll_id);
            ",
        )?;
        // Pre-release databases created before the placeholder columns existed: add them.
        for table in ["collections", "items"] {
            let names: Vec<String> = {
                let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
                stmt.query_map([], |r| r.get::<_, String>(1))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            if !names.iter().any(|n| n == "placeholder") {
                conn.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN placeholder INTEGER NOT NULL DEFAULT 0"
                ))?;
            }
            if !names.iter().any(|n| n == "origin") {
                conn.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN origin TEXT NOT NULL DEFAULT ''"
                ))?;
            }
        }
        {
            let names: Vec<String> = {
                let mut stmt = conn.prepare("PRAGMA table_info(raw_events)")?;
                stmt.query_map([], |r| r.get::<_, String>(1))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            if !names.iter().any(|n| n == "contract") {
                conn.execute_batch(
                    "ALTER TABLE raw_events ADD COLUMN contract TEXT NOT NULL DEFAULT ''",
                )?;
            }
        }
        {
            let names: Vec<String> = {
                let mut stmt = conn.prepare("PRAGMA table_info(collections)")?;
                stmt.query_map([], |r| r.get::<_, String>(1))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            if !names.iter().any(|n| n == "base_uri") {
                conn.execute_batch(
                    "ALTER TABLE collections ADD COLUMN base_uri TEXT NOT NULL DEFAULT ''",
                )?;
            }
        }
        {
            let names: Vec<String> = {
                let mut stmt = conn.prepare("PRAGMA table_info(items)")?;
                stmt.query_map([], |r| r.get::<_, String>(1))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            if !names.iter().any(|n| n == "metadata_uri") {
                conn.execute_batch(
                    "ALTER TABLE items ADD COLUMN metadata_uri TEXT NOT NULL DEFAULT ''",
                )?;
            }
            if !names.iter().any(|n| n == "image_uri") {
                conn.execute_batch(
                    "ALTER TABLE items ADD COLUMN image_uri TEXT NOT NULL DEFAULT ''",
                )?;
            }
            if !names.iter().any(|n| n == "preview_uri") {
                conn.execute_batch(
                    "ALTER TABLE items ADD COLUMN preview_uri TEXT NOT NULL DEFAULT ''",
                )?;
            }
        }
        Ok(Self {
            conn,
            market_contract_hex: String::new(),
        })
    }

    /// Configure the marketplace escrow contract address (bech32m or 64-char hex) so native
    /// Module-2 NFT deposits to escrow automatically activate matching pending listings/auctions.
    pub fn set_market_contract(&mut self, addr: &str) {
        if let Ok(c) = crate::addr::normalize_identity(addr)
            && !c.hex.is_empty()
        {
            self.market_contract_hex = c.hex;
        }
    }

    pub fn set_meta(&self, key: &str, val: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO sync_state(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![key, val],
        )?;
        Ok(())
    }

    pub fn get_meta(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT v FROM sync_state WHERE k = ?1", params![key], |r| {
                r.get::<_, String>(0)
            })
            .optional()
            .ok()
            .flatten()
    }

    pub fn indexed_height(&self) -> u64 {
        self.get_meta("indexed_height")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
    }

    pub fn recommended_confirmations(&self) -> u64 {
        self.get_meta("recommended_confirmations")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(120)
    }

    /// Block id stored for an indexed `height`, if that height was indexed.
    pub fn indexed_block_id(&self, height: u64) -> Result<Option<String>, rusqlite::Error> {
        self.conn
            .query_row(
                "SELECT block_id FROM indexed_blocks WHERE height = ?1",
                params![sql_height(height)],
                |r| r.get::<_, String>(0),
            )
            .optional()
    }

    /// Highest stored indexed block height (`None` if no block hashes are stored yet).
    pub fn highest_indexed_block(&self) -> Result<Option<u64>, rusqlite::Error> {
        let v: Option<i64> =
            self.conn
                .query_row("SELECT MAX(height) FROM indexed_blocks", [], |r| r.get(0))?;
        Ok(v.and_then(|h| u64::try_from(h).ok()))
    }

    /// True when a pre-reorg-tracking database has an indexed height but no stored block
    /// hashes, so its history cannot be verified and must be rebuilt from the chain.
    pub fn needs_hash_rebuild(&self) -> Result<bool, rusqlite::Error> {
        Ok(self.indexed_height() > 0 && self.highest_indexed_block()?.is_none())
    }

    /// Schema 2 stores native Module-2 ownership changes. Older live databases never
    /// ingested `NFT_TRANSFER`, so they must be rebuilt from genesis.
    pub fn needs_native_rebuild(&self) -> Result<bool, rusqlite::Error> {
        Ok(self.indexed_height() > 0 && self.get_meta("index_schema").as_deref() != Some("2"))
    }

    /// Roll back everything above `ancestor` and deterministically rebuild the derived
    /// projections by replaying the surviving `raw_events` in chain order, all inside one
    /// SQLite transaction (H-2).
    /// `ancestor = None` means no common ancestor was found: drop every indexed block/event.
    pub fn rollback_to_ancestor(&self, ancestor: Option<u64>) -> Result<(), rusqlite::Error> {
        let tx = self.conn.unchecked_transaction()?;
        match ancestor {
            Some(a) => {
                let h = sql_height(a);
                tx.execute("DELETE FROM raw_events WHERE height > ?1", params![h])?;
                tx.execute("DELETE FROM raw_native_ops WHERE height > ?1", params![h])?;
                tx.execute("DELETE FROM indexed_blocks WHERE height > ?1", params![h])?;
            }
            None => {
                tx.execute("DELETE FROM raw_events", [])?;
                tx.execute("DELETE FROM raw_native_ops", [])?;
                tx.execute("DELETE FROM indexed_blocks", [])?;
            }
        }
        Self::rebuild_projections(&tx, &self.market_contract_hex)?;
        tx.execute(
            "INSERT INTO sync_state(k, v) VALUES('indexed_height', ?1)
             ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![ancestor.unwrap_or(0).to_string()],
        )?;
        tx.commit()
    }

    /// Wipe derived projection tables and replay every stored raw event in order.
    fn rebuild_projections(
        tx: &rusqlite::Transaction<'_>,
        market_contract_hex: &str,
    ) -> Result<(), rusqlite::Error> {
        tx.execute("DELETE FROM listings", [])?;
        tx.execute("DELETE FROM auctions", [])?;
        tx.execute("DELETE FROM offers", [])?;
        tx.execute("DELETE FROM collection_offers", [])?;
        tx.execute("DELETE FROM collection_offer_intents", [])?;
        tx.execute("DELETE FROM pending_balances", [])?;
        tx.execute("DELETE FROM activity", [])?;
        // N-1: placeholder collections/items are derived from market events, so drop them and
        // let the replay recreate exactly the ones the surviving events reference.
        tx.execute(
            "DELETE FROM items WHERE placeholder = 1 OR origin = 'mint' OR origin = 'launch'",
            [],
        )?;
        tx.execute(
            "DELETE FROM collections WHERE placeholder = 1 OR origin = 'mint' OR origin = 'launch'",
            [],
        )?;
        tx.execute("DELETE FROM mint_state", [])?;
        tx.execute(
            "UPDATE launch_mints SET minted = 0, remaining = max_supply, sale_active = 1",
            [],
        )?;
        tx.execute(
            "UPDATE items SET owner = base_owner WHERE base_owner <> ''",
            [],
        )?;
        let mut steps: Vec<(i64, i64, i64, i64, ReplayStep)> = Vec::new();
        {
            let mut stmt = tx.prepare(
                "SELECT height, tx_index, log_index, seq, txid, topic, data, COALESCE(contract, '') FROM raw_events",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                ))
            })?;
            for row in rows {
                let (height, tx_index, log_index, seq, txid, topic, data, contract) = row?;
                steps.push((
                    height,
                    tx_index,
                    log_index,
                    seq,
                    ReplayStep::Log {
                        txid,
                        topic,
                        data,
                        contract,
                    },
                ));
            }
        }
        {
            let mut stmt = tx.prepare(
                "SELECT height, tx_index, seq, txid, kind, coll_id, item_id, from_addr, to_addr
                 FROM raw_native_ops",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                ))
            })?;
            for row in rows {
                let (height, tx_index, seq, txid, kind, coll_id, item_id, from_addr, to_addr) =
                    row?;
                steps.push((
                    height,
                    tx_index,
                    i64::from(u32::MAX),
                    seq,
                    ReplayStep::Native {
                        txid,
                        kind,
                        coll_id,
                        item_id,
                        from_addr,
                        to_addr,
                    },
                ));
            }
        }
        steps.sort_by_key(|s| (s.0, s.1, s.2, s.3));
        for (height, _, _, _, step) in steps {
            let h = u64::try_from(height).unwrap_or(0);
            match step {
                ReplayStep::Log {
                    txid,
                    topic,
                    data,
                    contract,
                } => {
                    let topic = crate::codec::parse_hex32(&topic).ok();
                    let data = hex::decode(&data).ok();
                    if let (Some(topic), Some(data)) = (topic, data) {
                        if let Some(ev) = crate::codec::decode_market_event(&topic, &data) {
                            Self::apply_market_event_on(tx, &ev, h, &txid)?;
                        } else if let Some(ev) = crate::codec::decode_mint_event(&topic, &data) {
                            Self::apply_mint_event_on(tx, &ev, h, &txid)?;
                        } else if let Some(ev) = crate::codec::decode_launch_event(&topic, &data) {
                            Self::apply_launch_event_on(tx, &ev, h, &txid, &contract)?;
                        } else if let Some(ev) =
                            crate::codec::decode_collection_offer_event(&topic, &data)
                        {
                            Self::apply_collection_offer_event_on(tx, &ev, h, &txid)?;
                        }
                    }
                }
                ReplayStep::Native {
                    txid,
                    kind,
                    coll_id,
                    item_id,
                    from_addr,
                    to_addr,
                } => {
                    if let Some(kind) = crate::native::NativeNftKind::parse(&kind) {
                        Self::apply_native_nft_op_on(
                            tx,
                            h,
                            &txid,
                            &crate::native::NativeNftOp {
                                height: h,
                                block_id: String::new(),
                                txid: txid.clone(),
                                tx_index: 0,
                                kind,
                                coll_id,
                                item_id: parse_item_key(&item_id),
                                from_addr,
                                to_addr,
                            },
                            market_contract_hex,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Store one fully fetched block range (block hashes + raw logs) and apply its decoded
    /// market events, atomically. `blocks` must cover every height in the range.
    pub fn commit_block_range(
        &self,
        blocks: &[IndexedBlock],
        logs: &[RawLog],
        native_ops: &[crate::native::NativeNftOp],
        indexed_to: u64,
    ) -> Result<(), rusqlite::Error> {
        let tx = self.conn.unchecked_transaction()?;
        for b in blocks {
            tx.execute(
                "INSERT INTO indexed_blocks(height, block_id) VALUES(?1, ?2)
                 ON CONFLICT(height) DO UPDATE SET block_id = excluded.block_id",
                params![sql_height(b.height), b.block_id],
            )?;
        }
        for l in logs {
            tx.execute(
                "INSERT INTO raw_events(height, block_id, txid, tx_index, log_index, topic, data, contract)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    sql_height(l.height),
                    l.block_id,
                    l.txid,
                    i64::from(l.tx_index),
                    i64::from(l.log_index),
                    hex::encode(l.topic),
                    hex::encode(&l.data),
                    l.contract
                ],
            )?;
        }
        for op in native_ops {
            tx.execute(
                "INSERT INTO raw_native_ops(height, block_id, txid, tx_index, kind, coll_id, item_id, from_addr, to_addr)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    sql_height(op.height),
                    op.block_id,
                    op.txid,
                    i64::from(op.tx_index),
                    op.kind.as_str(),
                    op.coll_id,
                    item_key(op.item_id),
                    op.from_addr,
                    op.to_addr
                ],
            )?;
        }
        let mut ordered: Vec<(u64, u32, u32, ApplyNow<'_>)> = Vec::new();
        for l in logs {
            ordered.push((l.height, l.tx_index, l.log_index, ApplyNow::Log(l)));
        }
        for op in native_ops {
            ordered.push((op.height, op.tx_index, u32::MAX, ApplyNow::Native(op)));
        }
        ordered.sort_by_key(|s| (s.0, s.1, s.2));
        for (_, _, _, step) in ordered {
            match step {
                ApplyNow::Log(l) => {
                    if let Some(ev) = crate::codec::decode_market_event(&l.topic, &l.data) {
                        Self::apply_market_event_on(&tx, &ev, l.height, &l.txid)?;
                    } else if let Some(ev) = crate::codec::decode_mint_event(&l.topic, &l.data) {
                        Self::apply_mint_event_on(&tx, &ev, l.height, &l.txid)?;
                    } else if let Some(ev) = crate::codec::decode_launch_event(&l.topic, &l.data) {
                        Self::apply_launch_event_on(&tx, &ev, l.height, &l.txid, &l.contract)?;
                    } else if let Some(ev) =
                        crate::codec::decode_collection_offer_event(&l.topic, &l.data)
                    {
                        Self::apply_collection_offer_event_on(&tx, &ev, l.height, &l.txid)?;
                    }
                }
                ApplyNow::Native(op) => {
                    Self::apply_native_nft_op_on(
                        &tx,
                        op.height,
                        &op.txid,
                        op,
                        &self.market_contract_hex,
                    )?;
                }
            }
        }
        tx.execute(
            "INSERT INTO sync_state(k, v) VALUES('indexed_height', ?1)
             ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![indexed_to.to_string()],
        )?;
        tx.execute(
            "INSERT INTO sync_state(k, v) VALUES('index_schema', '2')
             ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            [],
        )?;
        tx.commit()
    }

    #[cfg(test)]
    pub fn apply_mint_event(
        &self,
        ev: &MintEvent,
        block_height: u64,
        txid: &str,
    ) -> Result<(), rusqlite::Error> {
        Self::apply_mint_event_on(&self.conn, ev, block_height, txid)
    }

    #[cfg(test)]
    pub fn apply_market_event(
        &self,
        ev: &MarketEvent,
        block_height: u64,
        txid: &str,
    ) -> Result<(), rusqlite::Error> {
        Self::apply_market_event_on(&self.conn, ev, block_height, txid)
    }

    #[cfg(test)]
    pub fn apply_collection_offer_event(
        &self,
        ev: &CollectionOfferEvent,
        block_height: u64,
        txid: &str,
    ) -> Result<(), rusqlite::Error> {
        Self::apply_collection_offer_event_on(&self.conn, ev, block_height, txid)
    }

    /// N-1: make sure a collections row exists for coll_id. Live mode only sees market-contract
    /// events, so a missing collection gets a placeholder row ("Collection <short id>") that later
    /// metadata lookups can overwrite. Existing rows are never modified here.
    fn ensure_collection_on(
        conn: &Connection,
        coll_id: &str,
        height: i64,
    ) -> Result<(), rusqlite::Error> {
        let short: String = coll_id.chars().take(8).collect();
        conn.execute(
            "INSERT OR IGNORE INTO collections(id, creator, name, metadata_hash, created_height, placeholder)
             VALUES(?1, '', ?2, '', ?3, 1)",
            params![coll_id, format!("Collection {short}"), height],
        )?;
        Ok(())
    }

    /// N-1: make sure an items row exists for (coll_id, item_id) and record the owner known
    /// from the market event. owner is the current owner (empty if the event does not reveal
    /// it); base_owner is the owner before any market sale, used to restore state on reorg.
    /// Rows that already exist only get an owner filled in when they have none yet.
    fn ensure_item_on(
        conn: &Connection,
        coll_id: &str,
        item_id: u64,
        owner: &str,
        base_owner: &str,
        height: i64,
    ) -> Result<(), rusqlite::Error> {
        Self::ensure_collection_on(conn, coll_id, height)?;
        let key = item_key(item_id);
        conn.execute(
            "INSERT OR IGNORE INTO items(coll_id, item_id, name, owner, creator, metadata_hash, minted_height, base_owner, placeholder)
             VALUES(?1, ?2, ?3, ?4, '', '', ?5, ?6, 1)",
            params![coll_id, key, format!("Item #{item_id}"), owner, height, base_owner],
        )?;
        if !owner.is_empty() {
            conn.execute(
                "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3 AND owner = ''",
                params![owner, coll_id, key],
            )?;
        }
        if !base_owner.is_empty() {
            conn.execute(
                "UPDATE items SET base_owner = ?1 WHERE coll_id = ?2 AND item_id = ?3 AND base_owner = ''",
                params![base_owner, coll_id, key],
            )?;
        }
        Ok(())
    }

    /// Record the collection creator learned from a settlement event (only if still unknown).
    fn note_collection_creator_on(
        conn: &Connection,
        coll_id: &str,
        creator: &str,
    ) -> Result<(), rusqlite::Error> {
        if creator.is_empty() || creator.chars().all(|c| c == '0') {
            return Ok(());
        }
        conn.execute(
            "UPDATE collections SET creator = ?1 WHERE id = ?2 AND creator = ''",
            params![creator, coll_id],
        )?;
        Ok(())
    }

    /// N-2: one on-chain ItemLock per item, so a new listing/auction intent replaces any earlier
    /// pending or active listing AND auction for that (coll_id, item_id) without a cancel event.
    fn supersede_item_intents_on(
        conn: &Connection,
        coll_id: &str,
        item_id: u64,
        keep_listing: Option<u64>,
        keep_auction: Option<u64>,
    ) -> Result<(), rusqlite::Error> {
        let key = item_key(item_id);
        conn.execute(
            "UPDATE listings SET status = 'superseded'
             WHERE coll_id = ?1 AND item_id = ?2 AND status IN ('pending', 'active') AND id <> ?3",
            params![
                coll_id,
                key,
                keep_listing
                    .and_then(|v| i64::try_from(v).ok())
                    .unwrap_or(-1)
            ],
        )?;
        conn.execute(
            "UPDATE auctions SET status = 'superseded'
             WHERE coll_id = ?1 AND item_id = ?2 AND status IN ('pending', 'active') AND id <> ?3",
            params![
                coll_id,
                key,
                keep_auction
                    .and_then(|v| i64::try_from(v).ok())
                    .unwrap_or(-1)
            ],
        )?;
        Ok(())
    }

    fn apply_market_event_on(
        conn: &Connection,
        ev: &MarketEvent,
        block_height: u64,
        txid: &str,
    ) -> Result<(), rusqlite::Error> {
        let h = i64::try_from(block_height).unwrap_or(i64::MAX);
        match ev {
            MarketEvent::ListingCreated {
                listing_id,
                seller,
                coll_id,
                item_id,
                price_base,
            } => {
                Self::ensure_item_on(conn, coll_id, *item_id, seller, seller, h)?;
                // L-3 / N-2: a newer intent supersedes earlier pending/active listings and auctions.
                Self::supersede_item_intents_on(conn, coll_id, *item_id, Some(*listing_id), None)?;
                // N-2: the intent is pending until the NFT is deposited (ListingActivated).
                conn.execute(
                    "INSERT OR REPLACE INTO listings(id, coll_id, item_id, seller, price_base, status, created_height)
                     VALUES(?1, ?2, ?3, ?4, ?5, 'pending', ?6)",
                    params![
                        i64::try_from(*listing_id).unwrap_or(0),
                        coll_id,
                        item_key(*item_id),
                        seller,
                        price_base,
                        h
                    ],
                )?;
                conn.execute(
                    "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, block_height, txid)
                     VALUES('Listing', ?1, ?2, ?3, '', ?4, ?5, ?6)",
                    params![coll_id, item_key(*item_id), seller, price_base, h, txid],
                )?;
            }
            MarketEvent::ListingActivated { listing_id } => {
                conn.execute(
                    "UPDATE listings SET status = 'active' WHERE id = ?1 AND status = 'pending'",
                    params![i64::try_from(*listing_id).unwrap_or(0)],
                )?;
            }
            MarketEvent::ListingCancelled { listing_id } => {
                if let Some((coll_id, item_id, seller)) = conn
                    .query_row(
                        "SELECT coll_id, item_id, seller FROM listings WHERE id = ?1",
                        params![i64::try_from(*listing_id).unwrap_or(0)],
                        |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, String>(2)?,
                            ))
                        },
                    )
                    .optional()?
                {
                    conn.execute(
                        "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3",
                        params![seller, coll_id, item_id],
                    )?;
                }
                conn.execute(
                    "UPDATE listings SET status = 'cancelled' WHERE id = ?1",
                    params![i64::try_from(*listing_id).unwrap_or(0)],
                )?;
            }
            MarketEvent::ItemSold {
                listing_id,
                seller,
                buyer,
                coll_id,
                item_id,
                price_base,
                royalty_base,
                fee_base,
                creator,
            } => {
                Self::ensure_item_on(conn, coll_id, *item_id, seller, seller, h)?;
                Self::note_collection_creator_on(conn, coll_id, creator)?;
                conn.execute(
                    "UPDATE listings SET status = 'sold' WHERE id = ?1",
                    params![i64::try_from(*listing_id).unwrap_or(0)],
                )?;
                // Remember the pre-market owner once so a reorg replay can restore it.
                conn.execute(
                    "UPDATE items SET base_owner = owner WHERE coll_id = ?1 AND item_id = ?2 AND base_owner = '' AND owner <> ''",
                    params![coll_id, item_key(*item_id)],
                )?;
                conn.execute(
                    "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3",
                    params![buyer, coll_id, item_key(*item_id)],
                )?;
                conn.execute(
                    "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, royalty_base, fee_base, block_height, txid)
                     VALUES('Sale', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        coll_id,
                        item_key(*item_id),
                        seller,
                        buyer,
                        price_base,
                        royalty_base,
                        fee_base,
                        h,
                        txid
                    ],
                )?;
            }
            MarketEvent::AuctionCreated {
                auction_id,
                seller,
                coll_id,
                item_id,
                reserve_base,
                min_increment_bps,
                start_height,
                end_height,
            } => {
                Self::ensure_item_on(conn, coll_id, *item_id, seller, seller, h)?;
                // L-3 / N-2: a newer intent supersedes earlier pending/active auctions and listings.
                Self::supersede_item_intents_on(conn, coll_id, *item_id, None, Some(*auction_id))?;
                // N-2: the intent is pending until the NFT is deposited (AuctionActivated / bid).
                conn.execute(
                    "INSERT OR REPLACE INTO auctions(id, coll_id, item_id, seller, reserve_base, min_increment_bps, start_height, end_height, status, created_height)
                     VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending', ?9)",
                    params![
                        i64::try_from(*auction_id).unwrap_or(0),
                        coll_id,
                        item_key(*item_id),
                        seller,
                        reserve_base,
                        i64::from(*min_increment_bps),
                        i64::try_from(*start_height).unwrap_or(0),
                        i64::try_from(*end_height).unwrap_or(0),
                        h
                    ],
                )?;
            }
            MarketEvent::AuctionActivated { auction_id } => {
                conn.execute(
                    "UPDATE auctions SET status = 'active' WHERE id = ?1 AND status = 'pending'",
                    params![i64::try_from(*auction_id).unwrap_or(0)],
                )?;
            }
            MarketEvent::BidPlaced {
                auction_id,
                bidder,
                bid_base,
                new_end_height,
            } => {
                conn.execute(
                    "UPDATE auctions SET highest_bidder = ?1, highest_bid_base = ?2, end_height = ?3, status = 'active' WHERE id = ?4 AND status IN ('pending', 'active')",
                    params![
                        bidder,
                        bid_base,
                        i64::try_from(*new_end_height).unwrap_or(0),
                        i64::try_from(*auction_id).unwrap_or(0)
                    ],
                )?;
            }
            MarketEvent::AuctionCancelled { auction_id } => {
                if let Some((coll_id, item_id, seller)) = conn
                    .query_row(
                        "SELECT coll_id, item_id, seller FROM auctions WHERE id = ?1",
                        params![i64::try_from(*auction_id).unwrap_or(0)],
                        |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, String>(2)?,
                            ))
                        },
                    )
                    .optional()?
                {
                    conn.execute(
                        "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3",
                        params![seller, coll_id, item_id],
                    )?;
                }
                conn.execute(
                    "UPDATE auctions SET status = 'cancelled' WHERE id = ?1",
                    params![i64::try_from(*auction_id).unwrap_or(0)],
                )?;
            }
            MarketEvent::AuctionSettled {
                auction_id,
                seller,
                winner,
                coll_id,
                item_id,
                price_base,
                royalty_base,
                fee_base,
                creator,
            } => {
                Self::ensure_item_on(conn, coll_id, *item_id, seller, seller, h)?;
                Self::note_collection_creator_on(conn, coll_id, creator)?;
                conn.execute(
                    "UPDATE auctions SET status = 'settled' WHERE id = ?1",
                    params![i64::try_from(*auction_id).unwrap_or(0)],
                )?;
                if parse_base_or_zero(price_base) > 0 {
                    // Remember the pre-market owner once so a reorg replay can restore it.
                    conn.execute(
                        "UPDATE items SET base_owner = owner WHERE coll_id = ?1 AND item_id = ?2 AND base_owner = '' AND owner <> ''",
                        params![coll_id, item_key(*item_id)],
                    )?;
                    conn.execute(
                        "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3",
                        params![winner, coll_id, item_key(*item_id)],
                    )?;
                    conn.execute(
                        "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, royalty_base, fee_base, block_height, txid)
                         VALUES('AuctionSale', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![
                            coll_id,
                            item_key(*item_id),
                            seller,
                            winner,
                            price_base,
                            royalty_base,
                            fee_base,
                            h,
                            txid
                        ],
                    )?;
                }
            }
            MarketEvent::OfferMade {
                offer_id,
                buyer,
                coll_id,
                item_id,
                amount_base,
                expires_at,
            } => {
                // Offers work on unlisted / newly minted NFTs; record a placeholder if needed.
                Self::ensure_item_on(conn, coll_id, *item_id, "", "", h)?;
                conn.execute(
                    "INSERT OR REPLACE INTO offers(id, coll_id, item_id, buyer, amount_base, expires_at, status, created_height)
                     VALUES(?1, ?2, ?3, ?4, ?5, ?6, 'active', ?7)",
                    params![
                        i64::try_from(*offer_id).unwrap_or(0),
                        coll_id,
                        item_key(*item_id),
                        buyer,
                        amount_base,
                        i64::try_from(*expires_at).unwrap_or(0),
                        h
                    ],
                )?;
                conn.execute(
                    "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, block_height, txid)
                     VALUES('Offer', ?1, ?2, ?3, '', ?4, ?5, ?6)",
                    params![coll_id, item_key(*item_id), buyer, amount_base, h, txid],
                )?;
            }
            MarketEvent::OfferCancelled { offer_id } => {
                if let Some((buyer, amount)) = conn
                    .query_row(
                        "SELECT buyer, amount_base FROM offers WHERE id = ?1",
                        params![i64::try_from(*offer_id).unwrap_or(0)],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                    )
                    .optional()?
                {
                    Self::credit_pending_on(conn, "market", &buyer, &amount)?;
                }
                conn.execute(
                    "UPDATE offers SET status = 'cancelled' WHERE id = ?1",
                    params![i64::try_from(*offer_id).unwrap_or(0)],
                )?;
            }
            MarketEvent::OfferAccepted {
                offer_id,
                seller,
                buyer,
                coll_id,
                item_id,
                price_base,
                royalty_base,
                fee_base,
                creator,
            } => {
                Self::ensure_item_on(conn, coll_id, *item_id, seller, seller, h)?;
                Self::note_collection_creator_on(conn, coll_id, creator)?;
                conn.execute(
                    "UPDATE offers SET status = 'accepted' WHERE id = ?1",
                    params![i64::try_from(*offer_id).unwrap_or(0)],
                )?;
                // Remember the pre-market owner once so a reorg replay can restore it.
                conn.execute(
                    "UPDATE items SET base_owner = owner WHERE coll_id = ?1 AND item_id = ?2 AND base_owner = '' AND owner <> ''",
                    params![coll_id, item_key(*item_id)],
                )?;
                conn.execute(
                    "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3",
                    params![buyer, coll_id, item_key(*item_id)],
                )?;
                conn.execute(
                    "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, royalty_base, fee_base, block_height, txid)
                     VALUES('OfferSale', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        coll_id,
                        item_key(*item_id),
                        seller,
                        buyer,
                        price_base,
                        royalty_base,
                        fee_base,
                        h,
                        txid
                    ],
                )?;
                let proceeds = parse_base_or_zero(price_base)
                    .saturating_sub(parse_base_or_zero(royalty_base))
                    .saturating_sub(parse_base_or_zero(fee_base));
                Self::credit_pending_on(conn, "market", seller, &proceeds.to_string())?;
                Self::credit_pending_on(conn, "market", creator, royalty_base)?;
            }
            MarketEvent::OfferIntentSet { .. } => {}
            MarketEvent::OfferIntentCancelled { coll_id, item_id } => {
                if let Some(seller) = conn
                    .query_row(
                        "SELECT seller FROM listings WHERE coll_id = ?1 AND item_id = ?2
                         UNION ALL
                         SELECT seller FROM auctions WHERE coll_id = ?1 AND item_id = ?2
                         LIMIT 1",
                        params![coll_id, item_key(*item_id)],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                {
                    conn.execute(
                        "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3",
                        params![seller, coll_id, item_key(*item_id)],
                    )?;
                } else if let Some(owner) = conn
                    .query_row(
                        "SELECT base_owner FROM items WHERE coll_id = ?1 AND item_id = ?2 AND base_owner <> ''",
                        params![coll_id, item_key(*item_id)],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                {
                    conn.execute(
                        "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3",
                        params![owner, coll_id, item_key(*item_id)],
                    )?;
                }
            }
            MarketEvent::Withdrawn { addr, amount_base } => {
                Self::debit_pending_on(conn, "market", addr, amount_base)?;
            }
        }
        Ok(())
    }

    fn credit_pending_on(
        conn: &Connection,
        contract: &str,
        addr: &str,
        amount_base: &str,
    ) -> Result<(), rusqlite::Error> {
        if addr.is_empty() || addr.chars().all(|c| c == '0') {
            return Ok(());
        }
        let add = parse_base_or_zero(amount_base);
        if add == 0 {
            return Ok(());
        }
        let cur: String = conn
            .query_row(
                "SELECT amount_base FROM pending_balances WHERE contract = ?1 AND addr = ?2",
                params![contract, addr],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_else(|| "0".to_string());
        let next = parse_base_or_zero(&cur).saturating_add(add);
        conn.execute(
            "INSERT INTO pending_balances(contract, addr, amount_base) VALUES(?1, ?2, ?3)
             ON CONFLICT(contract, addr) DO UPDATE SET amount_base = excluded.amount_base",
            params![contract, addr, next.to_string()],
        )?;
        Ok(())
    }

    fn debit_pending_on(
        conn: &Connection,
        contract: &str,
        addr: &str,
        amount_base: &str,
    ) -> Result<(), rusqlite::Error> {
        let sub = parse_base_or_zero(amount_base);
        let cur: String = conn
            .query_row(
                "SELECT amount_base FROM pending_balances WHERE contract = ?1 AND addr = ?2",
                params![contract, addr],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_else(|| "0".to_string());
        let next = parse_base_or_zero(&cur).saturating_sub(sub);
        if next == 0 {
            conn.execute(
                "DELETE FROM pending_balances WHERE contract = ?1 AND addr = ?2",
                params![contract, addr],
            )?;
        } else {
            conn.execute(
                "INSERT INTO pending_balances(contract, addr, amount_base) VALUES(?1, ?2, ?3)
                 ON CONFLICT(contract, addr) DO UPDATE SET amount_base = excluded.amount_base",
                params![contract, addr, next.to_string()],
            )?;
        }
        Ok(())
    }

    fn pending_of(&self, contract: &str, addr: &str) -> Result<u128, rusqlite::Error> {
        let v: Option<String> = self
            .conn
            .query_row(
                "SELECT amount_base FROM pending_balances WHERE contract = ?1 AND addr = ?2",
                params![contract, addr],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v.map(|s| parse_base_or_zero(&s)).unwrap_or(0))
    }

    fn apply_collection_offer_event_on(
        conn: &Connection,
        ev: &CollectionOfferEvent,
        block_height: u64,
        txid: &str,
    ) -> Result<(), rusqlite::Error> {
        let h = i64::try_from(block_height).unwrap_or(i64::MAX);
        match ev {
            CollectionOfferEvent::Init { .. } => {}
            CollectionOfferEvent::Made {
                offer_id,
                buyer,
                coll_id,
                price_base,
                quantity,
                expires_at,
            } => {
                Self::ensure_collection_on(conn, coll_id, h)?;
                conn.execute(
                    "INSERT OR REPLACE INTO collection_offers(id, coll_id, buyer, price_base, quantity, remaining, expires_at, status, created_height)
                     VALUES(?1, ?2, ?3, ?4, ?5, ?5, ?6, 'active', ?7)",
                    params![
                        i64::try_from(*offer_id).unwrap_or(0),
                        coll_id,
                        buyer,
                        price_base,
                        i64::try_from(*quantity).unwrap_or(0),
                        i64::try_from(*expires_at).unwrap_or(0),
                        h
                    ],
                )?;
                conn.execute(
                    "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, block_height, txid)
                     VALUES('CollectionOffer', ?1, '0', ?2, '', ?3, ?4, ?5)",
                    params![coll_id, buyer, price_base, h, txid],
                )?;
            }
            CollectionOfferEvent::Intent {
                offer_id,
                seller,
                coll_id,
                item_id,
            } => {
                Self::ensure_item_on(conn, coll_id, *item_id, seller, seller, h)?;
                conn.execute(
                    "INSERT OR REPLACE INTO collection_offer_intents(coll_id, item_id, offer_id, seller, status)
                     VALUES(?1, ?2, ?3, ?4, 'pending')",
                    params![
                        coll_id,
                        item_key(*item_id),
                        i64::try_from(*offer_id).unwrap_or(0),
                        seller
                    ],
                )?;
            }
            CollectionOfferEvent::Filled {
                offer_id,
                seller,
                buyer,
                coll_id,
                item_id,
                price_base,
                royalty_base,
                fee_base,
                creator,
                remaining,
            } => {
                Self::ensure_item_on(conn, coll_id, *item_id, seller, seller, h)?;
                Self::note_collection_creator_on(conn, coll_id, creator)?;
                let status = if *remaining == 0 { "filled" } else { "active" };
                conn.execute(
                    "UPDATE collection_offers SET remaining = ?1, status = ?2 WHERE id = ?3",
                    params![
                        i64::try_from(*remaining).unwrap_or(0),
                        status,
                        i64::try_from(*offer_id).unwrap_or(0)
                    ],
                )?;
                conn.execute(
                    "DELETE FROM collection_offer_intents WHERE coll_id = ?1 AND item_id = ?2",
                    params![coll_id, item_key(*item_id)],
                )?;
                conn.execute(
                    "UPDATE items SET base_owner = owner WHERE coll_id = ?1 AND item_id = ?2 AND base_owner = '' AND owner <> ''",
                    params![coll_id, item_key(*item_id)],
                )?;
                conn.execute(
                    "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3",
                    params![buyer, coll_id, item_key(*item_id)],
                )?;
                conn.execute(
                    "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, royalty_base, fee_base, block_height, txid)
                     VALUES('CollectionOfferSale', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        coll_id,
                        item_key(*item_id),
                        seller,
                        buyer,
                        price_base,
                        royalty_base,
                        fee_base,
                        h,
                        txid
                    ],
                )?;
                let proceeds = parse_base_or_zero(price_base)
                    .saturating_sub(parse_base_or_zero(royalty_base))
                    .saturating_sub(parse_base_or_zero(fee_base));
                Self::credit_pending_on(conn, "offers", seller, &proceeds.to_string())?;
                Self::credit_pending_on(conn, "offers", creator, royalty_base)?;
            }
            CollectionOfferEvent::Canceled {
                offer_id,
                remaining: _,
                refund_base,
            } => {
                if let Some(buyer) = conn
                    .query_row(
                        "SELECT buyer FROM collection_offers WHERE id = ?1",
                        params![i64::try_from(*offer_id).unwrap_or(0)],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                {
                    Self::credit_pending_on(conn, "offers", &buyer, refund_base)?;
                }
                conn.execute(
                    "UPDATE collection_offers SET status = 'cancelled', remaining = 0 WHERE id = ?1",
                    params![i64::try_from(*offer_id).unwrap_or(0)],
                )?;
            }
            CollectionOfferEvent::IntentCanceled { coll_id, item_id } => {
                if let Some(seller) = conn
                    .query_row(
                        "SELECT seller FROM collection_offer_intents WHERE coll_id = ?1 AND item_id = ?2",
                        params![coll_id, item_key(*item_id)],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                {
                    conn.execute(
                        "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3",
                        params![seller, coll_id, item_key(*item_id)],
                    )?;
                }
                conn.execute(
                    "DELETE FROM collection_offer_intents WHERE coll_id = ?1 AND item_id = ?2",
                    params![coll_id, item_key(*item_id)],
                )?;
            }
            CollectionOfferEvent::Withdraw { addr, amount_base } => {
                Self::debit_pending_on(conn, "offers", addr, amount_base)?;
            }
        }
        Ok(())
    }

    fn apply_native_nft_op_on(
        conn: &Connection,
        height: u64,
        txid: &str,
        op: &crate::native::NativeNftOp,
        market_contract_hex: &str,
    ) -> Result<(), rusqlite::Error> {
        let h = sql_height(height);
        let item_key_s = item_key(op.item_id);
        match op.kind {
            crate::native::NativeNftKind::Transfer => {
                Self::ensure_item_on(conn, &op.coll_id, op.item_id, &op.to_addr, &op.from_addr, h)?;
                conn.execute(
                    "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3",
                    params![op.to_addr, op.coll_id, item_key_s],
                )?;
                conn.execute(
                    "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, block_height, txid)
                     VALUES('Transfer', ?1, ?2, ?3, ?4, '0', ?5, ?6)",
                    params![op.coll_id, item_key_s, op.from_addr, op.to_addr, h, txid],
                )?;
                // Native Module-2 deposit to the marketplace escrow contract activates matching
                // pending listings and auctions (matching on-chain OWNER_OF custody verification).
                if !market_contract_hex.is_empty()
                    && op.to_addr.eq_ignore_ascii_case(market_contract_hex)
                {
                    conn.execute(
                        "UPDATE listings SET status = 'active'
                         WHERE coll_id = ?1 AND item_id = ?2 AND status = 'pending'",
                        params![op.coll_id, item_key_s],
                    )?;
                    conn.execute(
                        "UPDATE auctions SET status = 'active'
                         WHERE coll_id = ?1 AND item_id = ?2 AND status = 'pending'",
                        params![op.coll_id, item_key_s],
                    )?;
                }
            }
            crate::native::NativeNftKind::MintTo => {
                Self::ensure_item_on(conn, &op.coll_id, op.item_id, &op.to_addr, &op.to_addr, h)?;
                conn.execute(
                    "UPDATE items SET owner = ?1 WHERE coll_id = ?2 AND item_id = ?3",
                    params![op.to_addr, op.coll_id, item_key_s],
                )?;
            }
            crate::native::NativeNftKind::Burn => {
                conn.execute(
                    "UPDATE items SET owner = '' WHERE coll_id = ?1 AND item_id = ?2",
                    params![op.coll_id, item_key_s],
                )?;
                conn.execute(
                    "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, block_height, txid)
                     VALUES('Burn', ?1, ?2, ?3, '', '0', ?4, ?5)",
                    params![op.coll_id, item_key_s, op.from_addr, h, txid],
                )?;
            }
        }
        Ok(())
    }

    fn mint_meta_on(conn: &Connection, key: &str, val: &str) -> Result<(), rusqlite::Error> {
        conn.execute(
            "INSERT INTO mint_state(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![key, val],
        )?;
        Ok(())
    }

    fn apply_mint_event_on(
        conn: &Connection,
        ev: &MintEvent,
        block_height: u64,
        txid: &str,
    ) -> Result<(), rusqlite::Error> {
        let h = i64::try_from(block_height).unwrap_or(i64::MAX);
        match ev {
            MintEvent::MintConfigured {
                treasury,
                coll_id,
                mint_price_base,
                max_supply,
                royalty_bps,
            } => {
                Self::mint_meta_on(conn, "treasury", treasury)?;
                Self::mint_meta_on(conn, "collection_id", coll_id)?;
                Self::mint_meta_on(conn, "price_base", mint_price_base)?;
                Self::mint_meta_on(conn, "max_supply", &max_supply.to_string())?;
                Self::mint_meta_on(conn, "royalty_bps", &royalty_bps.to_string())?;
                Self::mint_meta_on(conn, "sale_active", "1")?;
                conn.execute(
                    "INSERT INTO collections(id, creator, name, description, flags, royalty_bps, metadata_hash, created_height, placeholder, origin)
                     VALUES(?1, ?2, ?3, ?4, 0, ?5, '', ?6, 0, 'mint')
                     ON CONFLICT(id) DO UPDATE SET creator = excluded.creator, royalty_bps = excluded.royalty_bps, origin = 'mint', placeholder = 0",
                    params![
                        coll_id,
                        treasury,
                        crate::codec::IMPERIAL_NAME,
                        "Byzantine Gold-Leaf Mosaics. 321 generative mosaics and 12 Mythic 1-of-1 Roman Gods.",
                        i64::from(*royalty_bps),
                        h
                    ],
                )?;
            }
            MintEvent::CollectionCreated {
                coll_id,
                name,
                base_uri,
            } => {
                Self::mint_meta_on(conn, "collection_id", coll_id)?;
                Self::mint_meta_on(conn, "base_uri", base_uri)?;
                conn.execute(
                    "INSERT INTO collections(id, creator, name, description, metadata_hash, created_height, placeholder, origin, base_uri)
                     VALUES(?1, '', ?2, ?3, '', ?4, 0, 'mint', ?5)
                     ON CONFLICT(id) DO UPDATE SET name = excluded.name, base_uri = excluded.base_uri, origin = 'mint', placeholder = 0",
                    params![
                        coll_id,
                        name,
                        "Byzantine Gold-Leaf Mosaics. 321 generative mosaics and 12 Mythic 1-of-1 Roman Gods.",
                        h,
                        base_uri
                    ],
                )?;
            }
            MintEvent::Minted {
                coll_id,
                token_id,
                minter,
                price_base,
                remaining,
                metadata_uri,
            } => {
                Self::ensure_collection_on(conn, coll_id, h)?;
                let minted = {
                    let max_supply = conn
                        .query_row("SELECT v FROM mint_state WHERE k = 'max_supply'", [], |r| {
                            r.get::<_, String>(0)
                        })
                        .optional()?
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(crate::codec::IMPERIAL_MAX_SUPPLY);
                    max_supply.saturating_sub(*remaining)
                };
                Self::mint_meta_on(conn, "minted", &minted.to_string())?;
                Self::mint_meta_on(conn, "remaining", &remaining.to_string())?;
                Self::mint_meta_on(conn, "collection_id", coll_id)?;
                let image_uri = format!("{}{}.jpg", crate::codec::IMPERIAL_IMAGE_BASE, token_id);
                let name = if *token_id >= 322 {
                    format!("Imperial Tesserae Mythic #{token_id}")
                } else {
                    format!("Imperial Tesserae #{token_id}")
                };
                conn.execute(
                    "INSERT INTO items(coll_id, item_id, name, owner, creator, supply, metadata_hash, frozen, traits_json, art_seed, minted_height, base_owner, placeholder, origin, metadata_uri, image_uri)
                     VALUES(?1, ?2, ?3, ?4, '', '1', '', 1, '[]', ?5, ?6, ?4, 0, 'mint', ?7, ?8)
                     ON CONFLICT(coll_id, item_id) DO UPDATE SET owner = excluded.owner, name = excluded.name, metadata_uri = excluded.metadata_uri, image_uri = excluded.image_uri, origin = 'mint', placeholder = 0, base_owner = excluded.base_owner",
                    params![
                        coll_id,
                        item_key(*token_id),
                        name,
                        minter,
                        format!("tesserae-{token_id}"),
                        h,
                        metadata_uri,
                        image_uri
                    ],
                )?;
                conn.execute(
                    "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, block_height, txid)
                     VALUES('Mint', ?1, ?2, '', ?3, ?4, ?5, ?6)",
                    params![coll_id, item_key(*token_id), minter, price_base, h, txid],
                )?;
            }
            MintEvent::SalePaused => {
                Self::mint_meta_on(conn, "sale_active", "0")?;
            }
            MintEvent::SaleUnpaused => {
                Self::mint_meta_on(conn, "sale_active", "1")?;
            }
            MintEvent::Withdrawn { .. } => {}
        }
        Ok(())
    }

    fn apply_launch_event_on(
        conn: &Connection,
        ev: &crate::codec::LaunchEvent,
        block_height: u64,
        txid: &str,
        contract: &str,
    ) -> Result<(), rusqlite::Error> {
        let h = i64::try_from(block_height).unwrap_or(i64::MAX);
        match ev {
            crate::codec::LaunchEvent::Configured {
                treasury,
                coll_id,
                mint_price_base,
                max_supply,
                royalty_bps,
                start_height,
                mint_mode,
            } => {
                conn.execute(
                    "INSERT INTO launch_mints(contract, coll_id, treasury, price_base, max_supply, remaining, royalty_bps, start_height, mint_mode, sale_active, registered_height)
                     VALUES(?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, ?8, 1, ?9)
                     ON CONFLICT(contract) DO UPDATE SET coll_id = excluded.coll_id, treasury = excluded.treasury, price_base = excluded.price_base, max_supply = excluded.max_supply, remaining = excluded.remaining, royalty_bps = excluded.royalty_bps, start_height = excluded.start_height, mint_mode = excluded.mint_mode, sale_active = 1",
                    params![
                        if contract.is_empty() { coll_id.as_str() } else { contract },
                        coll_id,
                        treasury,
                        mint_price_base,
                        i64::try_from(*max_supply).unwrap_or(i64::MAX),
                        i64::from(*royalty_bps),
                        i64::try_from(*start_height).unwrap_or(i64::MAX),
                        i64::from(*mint_mode),
                        h
                    ],
                )?;
                conn.execute(
                    "INSERT INTO collections(id, creator, name, description, flags, royalty_bps, metadata_hash, created_height, placeholder, origin)
                     VALUES(?1, ?2, ?3, '', 0, ?4, '', ?5, 0, 'launch')
                     ON CONFLICT(id) DO UPDATE SET creator = excluded.creator, royalty_bps = excluded.royalty_bps, origin = 'launch', placeholder = 0",
                    params![
                        coll_id,
                        treasury,
                        format!("Collection {}", &coll_id[..8.min(coll_id.len())]),
                        i64::from(*royalty_bps),
                        h
                    ],
                )?;
            }
            crate::codec::LaunchEvent::CollectionCreated {
                coll_id,
                name,
                base_uri,
            } => {
                conn.execute(
                    "UPDATE launch_mints SET name = ?1, base_uri = ?2, coll_id = ?3 WHERE coll_id = ?3 OR contract = ?4 OR contract = ?3",
                    params![name, base_uri, coll_id, contract],
                )?;
                conn.execute(
                    "INSERT INTO collections(id, creator, name, description, metadata_hash, created_height, placeholder, origin, base_uri)
                     VALUES(?1, '', ?2, '', '', ?3, 0, 'launch', ?4)
                     ON CONFLICT(id) DO UPDATE SET name = excluded.name, base_uri = excluded.base_uri, origin = 'launch', placeholder = 0",
                    params![coll_id, name, h, base_uri],
                )?;
            }
            crate::codec::LaunchEvent::Minted {
                coll_id,
                token_id,
                minter,
                price_base,
                remaining,
                metadata_uri,
            } => {
                Self::ensure_collection_on(conn, coll_id, h)?;
                conn.execute(
                    "UPDATE launch_mints SET remaining = ?1, minted = CASE WHEN max_supply >= ?1 THEN max_supply - ?1 ELSE minted END WHERE coll_id = ?2 OR contract = ?3",
                    params![
                        i64::try_from(*remaining).unwrap_or(0),
                        coll_id,
                        contract
                    ],
                )?;
                let name = format!("#{token_id}");
                conn.execute(
                    "INSERT INTO items(coll_id, item_id, name, owner, creator, supply, metadata_hash, frozen, traits_json, art_seed, minted_height, base_owner, placeholder, origin, metadata_uri, image_uri)
                     VALUES(?1, ?2, ?3, ?4, '', '1', '', 1, '[]', ?5, ?6, ?4, 0, 'launch', ?7, '')
                     ON CONFLICT(coll_id, item_id) DO UPDATE SET owner = excluded.owner, metadata_uri = excluded.metadata_uri, origin = 'launch', placeholder = 0, base_owner = excluded.base_owner",
                    params![
                        coll_id,
                        item_key(*token_id),
                        name,
                        minter,
                        format!("launch-{token_id}"),
                        h,
                        metadata_uri
                    ],
                )?;
                conn.execute(
                    "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, block_height, txid)
                     VALUES('Mint', ?1, ?2, '', ?3, ?4, ?5, ?6)",
                    params![coll_id, item_key(*token_id), minter, price_base, h, txid],
                )?;
            }
            crate::codec::LaunchEvent::SalePaused => {
                conn.execute(
                    "UPDATE launch_mints SET sale_active = 0 WHERE contract = ?1 OR coll_id = ?1",
                    params![contract],
                )?;
            }
            crate::codec::LaunchEvent::SaleUnpaused => {
                conn.execute(
                    "UPDATE launch_mints SET sale_active = 1 WHERE contract = ?1 OR coll_id = ?1",
                    params![contract],
                )?;
            }
            crate::codec::LaunchEvent::Withdrawn { .. } => {}
        }
        Ok(())
    }

    pub fn register_launch_contract(
        &self,
        contract: &str,
        registered_height: u64,
    ) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO launch_mints(contract, registered_height) VALUES(?1, ?2)
             ON CONFLICT(contract) DO UPDATE SET registered_height = excluded.registered_height",
            params![contract, i64::try_from(registered_height).unwrap_or(0)],
        )?;
        Ok(())
    }

    pub fn list_launch_contracts(&self) -> Result<Vec<String>, rusqlite::Error> {
        let mut stmt = self
            .conn
            .prepare("SELECT contract FROM launch_mints WHERE contract <> ''")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect()
    }

    pub fn launch_status_for_collection(
        &self,
        coll_id: &str,
    ) -> Result<Option<crate::db::LaunchStatusDto>, rusqlite::Error> {
        self.conn
            .query_row(
                "SELECT contract, coll_id, treasury, name, base_uri, price_base, max_supply, minted, remaining, royalty_bps, start_height, mint_mode, sale_active
                 FROM launch_mints WHERE coll_id = ?1 OR contract = ?1 LIMIT 1",
                params![coll_id],
                |r| {
                    let price_base: String = r.get(5)?;
                    Ok(LaunchStatusDto {
                        mint_contract: r.get(0)?,
                        collection_id: r.get(1)?,
                        treasury: r.get(2)?,
                        collection_name: r.get(3)?,
                        base_uri: r.get(4)?,
                        price_bbc: format_bbc(parse_base_or_zero(&price_base)),
                        price_base,
                        max_supply: r.get::<_, i64>(6)? as u64,
                        minted: r.get::<_, i64>(7)? as u64,
                        remaining: r.get::<_, i64>(8)? as u64,
                        royalty_bps: r.get::<_, i64>(9)? as u16,
                        start_height: r.get::<_, i64>(10)? as u64,
                        mint_mode: r.get::<_, i64>(11)? as u8,
                        sale_active: r.get::<_, i64>(12)? != 0,
                    })
                },
            )
            .optional()
    }

    pub fn demo_launch_collection(
        &self,
        req: &DemoLaunchWrite,
    ) -> Result<(String, String), rusqlite::Error> {
        let name = req.name.as_str();
        let description = req.description.as_str();
        let creator = req.creator.as_str();
        let base_uri = req.base_uri.as_str();
        let supply = req.supply;
        let royalty_bps = req.royalty_bps;
        let mint_mode = req.mint_mode;
        let price_base = req.price_base.as_str();
        let start_height = req.start_height;
        let digest = crate::codec::sha3_256_hex(format!("{name}|{base_uri}|{supply}").as_bytes());
        let coll_id = digest.clone();
        let contract = format!("rbbc1qlaunch{}", &digest[..24]);
        let creator = if creator.is_empty() {
            "b100000000000000000000000000000000000000000000000000000000000001".to_string()
        } else {
            creator.to_string()
        };
        let height = self.indexed_height().max(1);
        self.conn.execute(
            "INSERT INTO collections(id, creator, name, description, flags, royalty_bps, metadata_hash, created_height, placeholder, origin, base_uri)
             VALUES(?1, ?2, ?3, ?4, 0, ?5, '', ?6, 0, 'demo-launch', ?7)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, description = excluded.description, base_uri = excluded.base_uri, origin = 'demo-launch'",
            params![
                coll_id,
                creator,
                name,
                description,
                i64::from(royalty_bps),
                sql_height(height),
                base_uri
            ],
        )?;
        let minted = if mint_mode == 1 { supply.min(8) } else { 0 };
        self.conn.execute(
            "INSERT INTO launch_mints(contract, coll_id, treasury, name, base_uri, price_base, max_supply, minted, remaining, royalty_bps, start_height, mint_mode, sale_active, registered_height)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 1, ?13)
             ON CONFLICT(contract) DO UPDATE SET coll_id = excluded.coll_id, name = excluded.name, base_uri = excluded.base_uri, sale_active = 1",
            params![
                contract,
                coll_id,
                creator,
                name,
                base_uri,
                price_base,
                i64::try_from(supply).unwrap_or(0),
                i64::try_from(minted).unwrap_or(0),
                i64::try_from(supply.saturating_sub(minted)).unwrap_or(0),
                i64::from(royalty_bps),
                i64::try_from(start_height).unwrap_or(0),
                i64::from(mint_mode),
                sql_height(height)
            ],
        )?;
        for id in 1..=minted {
            self.conn.execute(
                "INSERT INTO items(coll_id, item_id, name, owner, creator, supply, metadata_hash, frozen, traits_json, art_seed, minted_height, base_owner, placeholder, origin, metadata_uri, image_uri)
                 VALUES(?1, ?2, ?3, ?4, ?4, '1', '', 1, '[]', ?5, ?6, ?4, 0, 'demo-launch', ?7, '')
                 ON CONFLICT(coll_id, item_id) DO NOTHING",
                params![
                    coll_id,
                    item_key(id),
                    format!("{name} #{id}"),
                    creator,
                    format!("launch-{id}"),
                    sql_height(height),
                    format!("{base_uri}{id}.json")
                ],
            )?;
        }
        Ok((coll_id, contract))
    }

    pub fn list_active_launches(&self) -> Result<Vec<LaunchStatusDto>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT contract, coll_id, treasury, name, base_uri, price_base, max_supply, minted, remaining, royalty_bps, start_height, mint_mode, sale_active
             FROM launch_mints WHERE sale_active = 1 AND mint_mode = 0 AND coll_id <> ''",
        )?;
        let rows = stmt.query_map([], |r| {
            let price_base: String = r.get(5)?;
            Ok(LaunchStatusDto {
                mint_contract: r.get(0)?,
                collection_id: r.get(1)?,
                treasury: r.get(2)?,
                collection_name: r.get(3)?,
                base_uri: r.get(4)?,
                price_bbc: format_bbc(parse_base_or_zero(&price_base)),
                price_base,
                max_supply: r.get::<_, i64>(6)? as u64,
                minted: r.get::<_, i64>(7)? as u64,
                remaining: r.get::<_, i64>(8)? as u64,
                royalty_bps: r.get::<_, i64>(9)? as u16,
                start_height: r.get::<_, i64>(10)? as u64,
                mint_mode: r.get::<_, i64>(11)? as u8,
                sale_active: r.get::<_, i64>(12)? != 0,
            })
        })?;
        rows.collect()
    }

    pub fn get_stats(&self) -> Result<StatsDto, rusqlite::Error> {
        let collections_count: i64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM collections", [], |r| r.get(0))?;
        let items_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0))?;
        let active_listings: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM listings WHERE status = 'active'",
            [],
            |r| r.get(0),
        )?;
        let active_auctions: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM auctions WHERE status = 'active'",
            [],
            |r| r.get(0),
        )?;
        let head = i64::try_from(self.indexed_height()).unwrap_or(i64::MAX);
        let active_offers: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM offers WHERE status = 'active' AND expires_at >= ?1",
            params![head],
            |r| r.get(0),
        )?;
        let active_collection_offers: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM collection_offers WHERE status = 'active' AND remaining > 0 AND expires_at >= ?1",
            params![head],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT amount_base FROM activity WHERE event_type IN ('Sale', 'AuctionSale', 'OfferSale', 'CollectionOfferSale')",
        )?;
        let mut total_vol = 0u128;
        let mut total_sales = 0i64;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        for row in rows {
            let s = row?;
            total_vol = total_vol.saturating_add(parse_base_or_zero(&s));
            total_sales = total_sales.saturating_add(1);
        }
        Ok(StatsDto {
            indexed_height: self.indexed_height(),
            recommended_confirmations: self.recommended_confirmations(),
            collections_count,
            items_count,
            active_listings,
            active_auctions,
            active_offers,
            active_collection_offers,
            total_sales,
            total_volume_bbc: format_bbc(total_vol),
            protocol_fee_bps: 0,
        })
    }

    fn collection_stats(&self, coll_id: &str) -> Result<CollectionStats, rusqlite::Error> {
        let items_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM items WHERE coll_id = ?1",
            params![coll_id],
            |r| r.get(0),
        )?;
        let owners_count: i64 = self.conn.query_row(
            "SELECT COUNT(DISTINCT owner) FROM items WHERE coll_id = ?1",
            params![coll_id],
            |r| r.get(0),
        )?;
        let mut l_stmt = self
            .conn
            .prepare("SELECT price_base FROM listings WHERE coll_id = ?1 AND status = 'active'")?;
        let mut min_price: Option<u128> = None;
        for row in l_stmt.query_map(params![coll_id], |r| r.get::<_, String>(0))? {
            let p = parse_base_or_zero(&row?);
            if p > 0 {
                min_price = Some(min_price.map_or(p, |cur| cur.min(p)));
            }
        }
        let mut a_stmt = self.conn.prepare(
            "SELECT amount_base FROM activity WHERE coll_id = ?1 AND event_type IN ('Sale', 'AuctionSale', 'OfferSale', 'CollectionOfferSale')",
        )?;
        let mut vol = 0u128;
        let mut sales = 0i64;
        for row in a_stmt.query_map(params![coll_id], |r| r.get::<_, String>(0))? {
            vol = vol.saturating_add(parse_base_or_zero(&row?));
            sales = sales.saturating_add(1);
        }
        Ok(CollectionStats {
            items_count,
            owners_count,
            floor_bbc: min_price.map(format_bbc),
            volume_bbc: format_bbc(vol),
            sales_count: sales,
            volume_base: vol,
        })
    }

    pub fn list_collections(&self, limit: i64) -> Result<Vec<CollectionDto>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT id, creator, name, description, flags, royalty_bps, metadata_hash, art_seed, created_height
             FROM collections",
        )?;
        let raw: Vec<CollectionRow> = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    u8::try_from(r.get::<_, i64>(4)?).unwrap_or(0),
                    u16::try_from(r.get::<_, i64>(5)?).unwrap_or(0),
                    r.get(6)?,
                    r.get(7)?,
                    u64::try_from(r.get::<_, i64>(8)?).unwrap_or(0),
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut ranked: Vec<(u128, CollectionDto)> = Vec::with_capacity(raw.len());
        for row in raw {
            let dto = self.collection_dto_from_row(row)?;
            let volume = parse_base_or_zero(&dto.volume_base);
            ranked.push((volume, dto));
        }
        ranked.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.items_count.cmp(&a.1.items_count))
                .then_with(|| a.1.created_height.cmp(&b.1.created_height))
                .then_with(|| a.1.id.cmp(&b.1.id))
        });
        let take = usize::try_from(clamp_list_limit(Some(limit))).unwrap_or(100);
        Ok(ranked.into_iter().map(|(_, dto)| dto).take(take).collect())
    }

    fn collection_dto_from_row(
        &self,
        row: CollectionRow,
    ) -> Result<CollectionDto, rusqlite::Error> {
        let (
            id,
            creator,
            name,
            description,
            flags,
            royalty_bps,
            metadata_hash,
            art_seed,
            created_height,
        ) = row;
        let stats = self.collection_stats(&id)?;
        let mut dto = CollectionDto {
            id,
            creator,
            name,
            description,
            flags,
            royalty_bps,
            enforced_royalty_bps: royalty_bps.min(2500),
            metadata_hash,
            art_seed,
            created_height,
            items_count: stats.items_count,
            owners_count: stats.owners_count,
            floor_bbc: stats.floor_bbc,
            volume_bbc: stats.volume_bbc,
            volume_base: stats.volume_base.to_string(),
            sales_count: stats.sales_count,
            banner_url: String::new(),
            avatar_url: String::new(),
            accent_color: String::new(),
            website_url: String::new(),
            twitter_url: String::new(),
            discord_url: String::new(),
            claimed: false,
            claimed_by: String::new(),
            claimed_at: 0,
            imperial: false,
        };
        self.apply_profile_overlay(&mut dto)?;
        Ok(dto)
    }

    fn apply_profile_overlay(&self, dto: &mut CollectionDto) -> Result<(), rusqlite::Error> {
        dto.imperial = crate::profile::is_imperial_tesserae(&dto.id, &dto.name);
        if dto.imperial {
            dto.description = crate::profile::IMPERIAL_BIO.to_string();
            dto.banner_url = crate::profile::IMPERIAL_BANNER_PATH.to_string();
            dto.accent_color = crate::profile::IMPERIAL_ACCENT.to_string();
        }
        let Some(profile) = self.load_collection_profile(&dto.id)? else {
            return Ok(());
        };
        if !profile.description.is_empty() {
            dto.description = profile.description;
        }
        let banner = crate::profile::media_public_url(
            &dto.id,
            "banner",
            &profile.banner_url,
            profile.has_banner_blob,
        );
        if !banner.is_empty() {
            dto.banner_url = banner;
        }
        let avatar = crate::profile::media_public_url(
            &dto.id,
            "avatar",
            &profile.avatar_url,
            profile.has_avatar_blob,
        );
        if !avatar.is_empty() {
            dto.avatar_url = avatar;
        }
        if !profile.accent_color.is_empty() {
            dto.accent_color = profile.accent_color;
        }
        dto.website_url = profile.website_url;
        dto.twitter_url = profile.twitter_url;
        dto.discord_url = profile.discord_url;
        dto.claimed = profile.claimed_at > 0 && !profile.claimed_by.is_empty();
        dto.claimed_by = profile.claimed_by;
        dto.claimed_at = profile.claimed_at;
        Ok(())
    }

    #[cfg(test)]
    pub fn get_collection(
        &self,
        coll_id: &str,
    ) -> Result<Option<CollectionDetailDto>, rusqlite::Error> {
        self.get_collection_items(coll_id, CollectionItemSort::PriceAsc, MAX_LIST_LIMIT, 0)
    }

    pub fn get_collection_items(
        &self,
        coll_id: &str,
        sort: CollectionItemSort,
        limit: i64,
        offset: i64,
    ) -> Result<Option<CollectionDetailDto>, rusqlite::Error> {
        // N-4: look the collection up by primary key instead of scanning the first 500 rows.
        let row: Option<CollectionRow> = self
            .conn
            .query_row(
                "SELECT id, creator, name, description, flags, royalty_bps, metadata_hash, art_seed, created_height
                 FROM collections WHERE id = ?1",
                params![coll_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        u8::try_from(r.get::<_, i64>(4)?).unwrap_or(0),
                        u16::try_from(r.get::<_, i64>(5)?).unwrap_or(0),
                        r.get(6)?,
                        r.get(7)?,
                        u64::try_from(r.get::<_, i64>(8)?).unwrap_or(0),
                    ))
                },
            )
            .optional()?;
        let Some((
            id,
            creator,
            name,
            description,
            flags,
            royalty_bps,
            metadata_hash,
            art_seed,
            created_height,
        )) = row
        else {
            return Ok(None);
        };
        let collection = self.collection_dto_from_row((
            id,
            creator,
            name,
            description,
            flags,
            royalty_bps,
            metadata_hash,
            art_seed,
            created_height,
        ))?;
        let items_limit = clamp_collection_items_limit(Some(limit));
        let items_offset = clamp_collection_items_offset(Some(offset));
        let (items, items_total) =
            self.list_items_for_collection(coll_id, sort, items_limit, items_offset)?;
        let collection_offers = self.list_collection_offers(Some(coll_id), None, MAX_LIST_LIMIT)?;
        let expired_collection_offers =
            self.list_expired_collection_offers(Some(coll_id), MAX_LIST_LIMIT)?;
        let best_collection_offer = collection_offers.first().cloned();
        Ok(Some(CollectionDetailDto {
            collection,
            items,
            collection_offers,
            expired_collection_offers,
            best_collection_offer,
            items_total,
            items_limit,
            items_offset,
            items_sort: sort.as_str().to_string(),
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_item_dto(
        &self,
        coll_id: String,
        coll_name: String,
        item_id: u64,
        name: String,
        owner: String,
        creator: String,
        supply: String,
        metadata_hash: String,
        frozen: bool,
        royalty_bps: u16,
        traits_json: String,
        art_seed: String,
        minted_height: u64,
        metadata_uri: String,
        image_uri: String,
    ) -> Result<ItemDto, rusqlite::Error> {
        let head = self.indexed_height();
        let confirmations = head.saturating_sub(minted_height).saturating_add(1);
        let listing = self.find_active_listing_for_item(&coll_id, item_id)?;
        let auction = self.find_active_auction_for_item(&coll_id, item_id)?;
        let traits = serde_json::from_str(&traits_json).unwrap_or_else(|_| serde_json::json!([]));
        let image_url = media_proxy_url(&image_uri).unwrap_or_default();
        let preview_url = self.item_preview_url(&coll_id, item_id);
        Ok(ItemDto {
            coll_id,
            coll_name,
            item_id,
            name,
            owner,
            creator,
            supply,
            metadata_hash,
            frozen,
            royalty_bps,
            enforced_royalty_bps: royalty_bps.min(2500),
            traits,
            art_seed,
            minted_height,
            confirmations,
            metadata_uri,
            image_url,
            preview_url,
            listing,
            auction,
        })
    }

    fn item_preview_url(&self, coll_id: &str, item_id: u64) -> String {
        let uri: String = self
            .conn
            .query_row(
                "SELECT COALESCE(preview_uri, '') FROM items WHERE coll_id = ?1 AND item_id = ?2",
                params![coll_id, item_key(item_id)],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or_default();
        media_proxy_url(&uri).unwrap_or_default()
    }

    fn list_items_for_collection(
        &self,
        coll_id: &str,
        sort: CollectionItemSort,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<ItemDto>, i64), rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT i.coll_id, COALESCE(c.name, 'Collection ' || substr(i.coll_id, 1, 8)), i.item_id, i.name, i.owner, i.creator, i.supply, i.metadata_hash, i.frozen, COALESCE(c.royalty_bps, 0), i.traits_json, i.art_seed, i.minted_height, COALESCE(i.metadata_uri, ''), COALESCE(i.image_uri, ''),
                    (SELECT l.price_base FROM listings l
                     WHERE l.coll_id = i.coll_id AND l.item_id = i.item_id AND l.status IN ('pending', 'active')
                     ORDER BY l.id DESC LIMIT 1)
             FROM items i LEFT JOIN collections c ON c.id = i.coll_id
             WHERE i.coll_id = ?1",
        )?;
        let mut rows: Vec<_> = stmt
            .query_map(params![coll_id], |r| {
                let item_id_key: String = r.get(2)?;
                let listing_price: Option<String> = r.get(15)?;
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    item_id_key,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)? != 0,
                    u16::try_from(r.get::<_, i64>(9)?).unwrap_or(0),
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                    u64::try_from(r.get::<_, i64>(12)?).unwrap_or(0),
                    r.get::<_, String>(13)?,
                    r.get::<_, String>(14)?,
                    listing_price,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let items_total = i64::try_from(rows.len()).unwrap_or(i64::MAX);
        rows.sort_by(|a, b| {
            let a_price = a.15.as_deref().map(parse_base_or_zero);
            let b_price = b.15.as_deref().map(parse_base_or_zero);
            compare_collection_item_rows(sort, &a.2, a_price, &b.2, b_price)
        });
        let start = usize::try_from(offset.max(0)).unwrap_or(0);
        let take = usize::try_from(limit.max(0)).unwrap_or(0);
        let mut out = Vec::new();
        for (
            cid,
            cname,
            item_id_key,
            name,
            owner,
            creator,
            supply,
            mhash,
            frozen,
            roy,
            tjson,
            seed,
            mh,
            muri,
            iuri,
            _listing_price,
        ) in rows.into_iter().skip(start).take(take)
        {
            out.push(self.build_item_dto(
                cid,
                cname,
                parse_item_key(&item_id_key),
                name,
                owner,
                creator,
                supply,
                mhash,
                frozen,
                roy,
                tjson,
                seed,
                mh,
                muri,
                iuri,
            )?);
        }
        Ok((out, items_total))
    }

    pub fn get_item(
        &self,
        coll_id: &str,
        item_id: u64,
    ) -> Result<Option<ItemDetailDto>, rusqlite::Error> {
        let row = self
            .conn
            .query_row(
                "SELECT i.coll_id, COALESCE(c.name, 'Collection ' || substr(i.coll_id, 1, 8)), i.item_id, i.name, i.owner, i.creator, i.supply, i.metadata_hash, i.frozen, COALESCE(c.royalty_bps, 0), i.traits_json, i.art_seed, i.minted_height, COALESCE(i.metadata_uri, ''), COALESCE(i.image_uri, '')
                 FROM items i LEFT JOIN collections c ON c.id = i.coll_id
                 WHERE i.coll_id = ?1 AND i.item_id = ?2",
                params![coll_id, item_key(item_id)],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        parse_item_key(&r.get::<_, String>(2)?),
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, i64>(8)? != 0,
                        u16::try_from(r.get::<_, i64>(9)?).unwrap_or(0),
                        r.get::<_, String>(10)?,
                        r.get::<_, String>(11)?,
                        u64::try_from(r.get::<_, i64>(12)?).unwrap_or(0),
                        r.get::<_, String>(13)?,
                        r.get::<_, String>(14)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            cid,
            cname,
            iid,
            name,
            owner,
            creator,
            supply,
            mhash,
            frozen,
            roy,
            tjson,
            seed,
            mh,
            muri,
            iuri,
        )) = row
        else {
            return Ok(None);
        };
        let item = self.build_item_dto(
            cid, cname, iid, name, owner, creator, supply, mhash, frozen, roy, tjson, seed, mh,
            muri, iuri,
        )?;
        let offers = self.list_offers(Some(coll_id), Some(item_id), MAX_LIST_LIMIT)?;
        let expired_offers =
            self.list_expired_offers(Some(coll_id), Some(item_id), MAX_LIST_LIMIT)?;
        let collection_offers = self.list_collection_offers(Some(coll_id), None, MAX_LIST_LIMIT)?;
        let expired_collection_offers =
            self.list_expired_collection_offers(Some(coll_id), MAX_LIST_LIMIT)?;
        let best_collection_offer = collection_offers.first().cloned();
        let activity = self.list_activity(Some(coll_id), Some(item_id), 50)?;
        Ok(Some(ItemDetailDto {
            item,
            offers,
            expired_offers,
            collection_offers,
            expired_collection_offers,
            best_collection_offer,
            activity,
        }))
    }

    fn find_active_listing_for_item(
        &self,
        coll_id: &str,
        item_id: u64,
    ) -> Result<Option<ListingDto>, rusqlite::Error> {
        self.conn
            .query_row(
                "SELECT l.id, l.coll_id, COALESCE(c.name, 'Collection ' || substr(l.coll_id, 1, 8)), l.item_id, COALESCE(i.name, 'Item #' || l.item_id), COALESCE(i.art_seed, ''), l.seller, l.price_base, l.status, l.created_height, COALESCE(NULLIF(i.preview_uri, ''), i.image_uri, '')
                 FROM listings l
                 LEFT JOIN collections c ON c.id = l.coll_id
                 LEFT JOIN items i ON i.coll_id = l.coll_id AND i.item_id = l.item_id
                 WHERE l.coll_id = ?1 AND l.item_id = ?2 AND l.status IN ('pending', 'active')
             ORDER BY l.id DESC LIMIT 1",
                params![coll_id, item_key(item_id)],
                Self::map_listing_row,
            )
            .optional()
    }

    fn find_active_auction_for_item(
        &self,
        coll_id: &str,
        item_id: u64,
    ) -> Result<Option<AuctionDto>, rusqlite::Error> {
        let head = self.indexed_height();
        self.conn
            .query_row(
                "SELECT a.id, a.coll_id, COALESCE(c.name, 'Collection ' || substr(a.coll_id, 1, 8)), a.item_id, COALESCE(i.name, 'Item #' || a.item_id), COALESCE(i.art_seed, ''), a.seller, a.reserve_base, a.min_increment_bps, a.start_height, a.end_height, a.extended_blocks, a.highest_bidder, a.highest_bid_base, a.status, COALESCE(NULLIF(i.preview_uri, ''), i.image_uri, '')
                 FROM auctions a
                 LEFT JOIN collections c ON c.id = a.coll_id
                 LEFT JOIN items i ON i.coll_id = a.coll_id AND i.item_id = a.item_id
                 WHERE a.coll_id = ?1 AND a.item_id = ?2 AND a.status IN ('pending', 'active')
                 ORDER BY a.id DESC LIMIT 1",
                params![coll_id, item_key(item_id)],
                |r| Self::map_auction_row(r, head),
            )
            .optional()
    }

    pub fn list_listings(
        &self,
        coll_filter: Option<&str>,
        limit: i64,
    ) -> Result<Vec<ListingDto>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT l.id, l.coll_id, COALESCE(c.name, 'Collection ' || substr(l.coll_id, 1, 8)), l.item_id, COALESCE(i.name, 'Item #' || l.item_id), COALESCE(i.art_seed, ''), l.seller, l.price_base, l.status, l.created_height, COALESCE(NULLIF(i.preview_uri, ''), i.image_uri, '')
             FROM listings l
             LEFT JOIN collections c ON c.id = l.coll_id
             LEFT JOIN items i ON i.coll_id = l.coll_id AND i.item_id = l.item_id
             WHERE l.status IN ('pending', 'active') AND (?1 IS NULL OR l.coll_id = ?1)
             ORDER BY l.created_height DESC, l.id DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(
                params![coll_filter, clamp_list_limit(Some(limit))],
                Self::map_listing_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_auctions(
        &self,
        coll_filter: Option<&str>,
        limit: i64,
    ) -> Result<Vec<AuctionDto>, rusqlite::Error> {
        let head = self.indexed_height();
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.coll_id, COALESCE(c.name, 'Collection ' || substr(a.coll_id, 1, 8)), a.item_id, COALESCE(i.name, 'Item #' || a.item_id), COALESCE(i.art_seed, ''), a.seller, a.reserve_base, a.min_increment_bps, a.start_height, a.end_height, a.extended_blocks, a.highest_bidder, a.highest_bid_base, a.status, COALESCE(NULLIF(i.preview_uri, ''), i.image_uri, '')
             FROM auctions a
             LEFT JOIN collections c ON c.id = a.coll_id
             LEFT JOIN items i ON i.coll_id = a.coll_id AND i.item_id = a.item_id
             WHERE a.status IN ('pending', 'active') AND (?1 IS NULL OR a.coll_id = ?1)
             ORDER BY a.end_height ASC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![coll_filter, clamp_list_limit(Some(limit))], |r| {
                Self::map_auction_row(r, head)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_offers(
        &self,
        coll_filter: Option<&str>,
        item_filter: Option<u64>,
        limit: i64,
    ) -> Result<Vec<OfferDto>, rusqlite::Error> {
        self.list_offers_filtered(coll_filter, item_filter, limit, false)
    }

    pub fn list_expired_offers(
        &self,
        coll_filter: Option<&str>,
        item_filter: Option<u64>,
        limit: i64,
    ) -> Result<Vec<OfferDto>, rusqlite::Error> {
        self.list_offers_filtered(coll_filter, item_filter, limit, true)
    }

    fn list_offers_filtered(
        &self,
        coll_filter: Option<&str>,
        item_filter: Option<u64>,
        limit: i64,
        expired: bool,
    ) -> Result<Vec<OfferDto>, rusqlite::Error> {
        let iid = item_filter.map(item_key);
        let head = i64::try_from(self.indexed_height()).unwrap_or(i64::MAX);
        let expiry_clause = if expired {
            "expires_at < ?4"
        } else {
            "expires_at >= ?4"
        };
        let sql = format!(
            "SELECT id, coll_id, item_id, buyer, amount_base, expires_at, status
             FROM offers
             WHERE status = 'active'
               AND {expiry_clause}
               AND (?1 IS NULL OR coll_id = ?1)
               AND (?2 IS NULL OR item_id = ?2)
             ORDER BY id DESC LIMIT ?3"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut rows = stmt
            .query_map(
                params![coll_filter, iid, clamp_list_limit(Some(limit)), head],
                Self::map_offer_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        if expired {
            for offer in &mut rows {
                offer.status = "expired".to_string();
            }
        }
        Ok(rows)
    }

    pub fn list_collection_offers(
        &self,
        coll_filter: Option<&str>,
        buyer_filter: Option<&str>,
        limit: i64,
    ) -> Result<Vec<CollectionOfferDto>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT o.id, o.coll_id, COALESCE(c.name, 'Collection ' || substr(o.coll_id, 1, 8)), o.buyer, o.price_base, o.quantity, o.remaining, o.expires_at, o.status, o.created_height
             FROM collection_offers o
             LEFT JOIN collections c ON c.id = o.coll_id
             WHERE o.status = 'active' AND o.remaining > 0
               AND o.expires_at >= ?3
               AND (?1 IS NULL OR o.coll_id = ?1)
               AND (?2 IS NULL OR o.buyer = ?2)",
        )?;
        let head = i64::try_from(self.indexed_height()).unwrap_or(i64::MAX);
        let mut rows = stmt
            .query_map(
                params![coll_filter, buyer_filter, head],
                Self::map_collection_offer_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        rows.sort_by(|a, b| {
            parse_base_or_zero(&b.price_base)
                .cmp(&parse_base_or_zero(&a.price_base))
                .then(b.id.cmp(&a.id))
        });
        rows.truncate(usize::try_from(clamp_list_limit(Some(limit))).unwrap_or(100));
        Ok(rows)
    }

    pub fn list_expired_collection_offers(
        &self,
        coll_filter: Option<&str>,
        limit: i64,
    ) -> Result<Vec<CollectionOfferDto>, rusqlite::Error> {
        let head = i64::try_from(self.indexed_height()).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(
            "SELECT o.id, o.coll_id, COALESCE(c.name, 'Collection ' || substr(o.coll_id, 1, 8)), o.buyer, o.price_base, o.quantity, o.remaining, o.expires_at, o.status, o.created_height
             FROM collection_offers o
             LEFT JOIN collections c ON c.id = o.coll_id
             WHERE o.status = 'active' AND o.remaining > 0
               AND o.expires_at < ?2
               AND (?1 IS NULL OR o.coll_id = ?1)
             ORDER BY o.id DESC LIMIT ?3",
        )?;
        let mut rows = stmt
            .query_map(
                params![coll_filter, head, clamp_list_limit(Some(limit))],
                Self::map_collection_offer_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        for offer in &mut rows {
            offer.status = "expired".to_string();
        }
        Ok(rows)
    }

    pub fn best_collection_offer(
        &self,
        coll_id: &str,
    ) -> Result<Option<CollectionOfferDto>, rusqlite::Error> {
        Ok(self
            .list_collection_offers(Some(coll_id), None, 1)?
            .into_iter()
            .next())
    }

    pub fn list_activity(
        &self,
        coll_filter: Option<&str>,
        item_filter: Option<u64>,
        limit: i64,
    ) -> Result<Vec<ActivityDto>, rusqlite::Error> {
        self.list_activity_filtered(coll_filter, item_filter, None, None, None, limit)
    }

    pub fn list_activity_filtered(
        &self,
        coll_filter: Option<&str>,
        item_filter: Option<u64>,
        event_filter: Option<&str>,
        address_filter: Option<&str>,
        before_id: Option<i64>,
        limit: i64,
    ) -> Result<Vec<ActivityDto>, rusqlite::Error> {
        let head = self.indexed_height();
        let iid = item_filter.map(item_key);
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.event_type, a.coll_id, COALESCE(c.name, ''), a.item_id, COALESCE(i.name, ''), a.from_addr, a.to_addr, a.amount_base, a.royalty_base, a.block_height, a.txid
             FROM activity a
             LEFT JOIN collections c ON c.id = a.coll_id
             LEFT JOIN items i ON i.coll_id = a.coll_id AND i.item_id = a.item_id
             WHERE (?1 IS NULL OR a.coll_id = ?1)
               AND (?2 IS NULL OR a.item_id = ?2)
               AND (?3 IS NULL OR a.event_type = ?3)
               AND (?4 IS NULL OR a.from_addr = ?4 OR a.to_addr = ?4)
               AND (?5 IS NULL OR a.id < ?5)
             ORDER BY a.block_height DESC, a.id DESC LIMIT ?6",
        )?;
        let rows = stmt
            .query_map(
                params![
                    coll_filter,
                    iid,
                    event_filter,
                    address_filter,
                    before_id,
                    limit
                ],
                |r| {
                    let amount_base: String = r.get(8)?;
                    let royalty_base: String = r.get(9)?;
                    let bh = u64::try_from(r.get::<_, i64>(10)?).unwrap_or(0);
                    Ok(ActivityDto {
                        id: r.get(0)?,
                        event_type: r.get(1)?,
                        coll_id: r.get(2)?,
                        coll_name: r.get(3)?,
                        item_id: parse_item_key(&r.get::<_, String>(4)?),
                        item_name: r.get(5)?,
                        from_addr: r.get(6)?,
                        to_addr: r.get(7)?,
                        amount_bbc: format_bbc(parse_base_or_zero(&amount_base)),
                        royalty_bbc: format_bbc(parse_base_or_zero(&royalty_base)),
                        block_height: bh,
                        confirmations: head.saturating_sub(bh).saturating_add(1),
                        txid: r.get(11)?,
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_account(&self, addr: &str) -> Result<AccountDto, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT i.coll_id, COALESCE(c.name, 'Collection ' || substr(i.coll_id, 1, 8)), i.item_id, i.name, i.owner, i.creator, i.supply, i.metadata_hash, i.frozen, COALESCE(c.royalty_bps, 0), i.traits_json, i.art_seed, i.minted_height, COALESCE(i.metadata_uri, ''), COALESCE(i.image_uri, '')
             FROM items i LEFT JOIN collections c ON c.id = i.coll_id
             WHERE i.owner = ?1 ORDER BY i.minted_height DESC LIMIT ?2",
        )?;
        let rows: Vec<_> = stmt
            .query_map(params![addr, MAX_LIST_LIMIT], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    parse_item_key(&r.get::<_, String>(2)?),
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)? != 0,
                    u16::try_from(r.get::<_, i64>(9)?).unwrap_or(0),
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                    u64::try_from(r.get::<_, i64>(12)?).unwrap_or(0),
                    r.get::<_, String>(13)?,
                    r.get::<_, String>(14)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut owned_items = Vec::with_capacity(rows.len());
        for (
            cid,
            cname,
            iid,
            name,
            owner,
            creator,
            supply,
            mhash,
            frozen,
            roy,
            tjson,
            seed,
            mh,
            muri,
            iuri,
        ) in rows
        {
            owned_items.push(self.build_item_dto(
                cid, cname, iid, name, owner, creator, supply, mhash, frozen, roy, tjson, seed, mh,
                muri, iuri,
            )?);
        }
        let active_listings: Vec<ListingDto> = self
            .list_listings(None, MAX_LIST_LIMIT)?
            .into_iter()
            .filter(|l| l.seller == addr)
            .collect();
        let active_offers: Vec<OfferDto> = self
            .list_offers(None, None, MAX_LIST_LIMIT)?
            .into_iter()
            .filter(|o| o.buyer == addr)
            .collect();
        let active_collection_offers =
            self.list_collection_offers(None, Some(addr), MAX_LIST_LIMIT)?;
        let pending_market = self.pending_of("market", addr)?;
        let pending_offers = self.pending_of("offers", addr)?;
        let activity: Vec<ActivityDto> = self
            .list_activity(None, None, 100)?
            .into_iter()
            .filter(|a| a.from_addr == addr || a.to_addr == addr)
            .collect();
        Ok(AccountDto {
            address: addr.to_string(),
            address_hex: addr.to_string(),
            owned_items,
            active_listings,
            active_offers,
            active_collection_offers,
            pending_market_bbc: format_bbc(pending_market),
            pending_market_base: pending_market.to_string(),
            pending_offers_bbc: format_bbc(pending_offers),
            pending_offers_base: pending_offers.to_string(),
            activity,
        })
    }

    fn item_market_key(coll_id: &str, item_id: u64) -> String {
        format!("{coll_id}:{}", item_key(item_id))
    }

    fn map_listing_row(r: &rusqlite::Row<'_>) -> Result<ListingDto, rusqlite::Error> {
        let price_base: String = r.get(7)?;
        let image_uri: String = r.get(10).unwrap_or_default();
        Ok(ListingDto {
            id: u64::try_from(r.get::<_, i64>(0)?).unwrap_or(0),
            coll_id: r.get(1)?,
            coll_name: r.get(2)?,
            item_id: parse_item_key(&r.get::<_, String>(3)?),
            item_name: r.get(4)?,
            art_seed: r.get(5)?,
            seller: r.get(6)?,
            price_bbc: format_bbc(parse_base_or_zero(&price_base)),
            price_base,
            status: r.get(8)?,
            created_height: u64::try_from(r.get::<_, i64>(9)?).unwrap_or(0),
            image_url: media_proxy_url(&image_uri).unwrap_or_default(),
        })
    }

    fn map_auction_row(r: &rusqlite::Row<'_>, head: u64) -> Result<AuctionDto, rusqlite::Error> {
        let reserve_base: String = r.get(7)?;
        let end_height = u64::try_from(r.get::<_, i64>(10)?).unwrap_or(0);
        let highest_bid_base: String = r.get(13)?;
        Ok(AuctionDto {
            id: u64::try_from(r.get::<_, i64>(0)?).unwrap_or(0),
            coll_id: r.get(1)?,
            coll_name: r.get(2)?,
            item_id: parse_item_key(&r.get::<_, String>(3)?),
            item_name: r.get(4)?,
            art_seed: r.get(5)?,
            seller: r.get(6)?,
            reserve_bbc: format_bbc(parse_base_or_zero(&reserve_base)),
            reserve_base,
            min_increment_bps: u16::try_from(r.get::<_, i64>(8)?).unwrap_or(0),
            start_height: u64::try_from(r.get::<_, i64>(9)?).unwrap_or(0),
            end_height,
            blocks_remaining: end_height.saturating_sub(head),
            extended_blocks: u64::try_from(r.get::<_, i64>(11)?).unwrap_or(0),
            highest_bidder: r.get(12)?,
            highest_bid_bbc: format_bbc(parse_base_or_zero(&highest_bid_base)),
            highest_bid_base,
            status: r.get(14)?,
            image_url: media_proxy_url(&r.get::<_, String>(15).unwrap_or_default())
                .unwrap_or_default(),
        })
    }

    fn map_offer_row(r: &rusqlite::Row<'_>) -> Result<OfferDto, rusqlite::Error> {
        let amount_base: String = r.get(4)?;
        Ok(OfferDto {
            id: u64::try_from(r.get::<_, i64>(0)?).unwrap_or(0),
            coll_id: r.get(1)?,
            item_id: parse_item_key(&r.get::<_, String>(2)?),
            buyer: r.get(3)?,
            amount_bbc: format_bbc(parse_base_or_zero(&amount_base)),
            amount_base,
            expires_at: u64::try_from(r.get::<_, i64>(5)?).unwrap_or(0),
            status: r.get(6)?,
        })
    }

    fn map_collection_offer_row(
        r: &rusqlite::Row<'_>,
    ) -> Result<CollectionOfferDto, rusqlite::Error> {
        let price_base: String = r.get(4)?;
        Ok(CollectionOfferDto {
            id: u64::try_from(r.get::<_, i64>(0)?).unwrap_or(0),
            coll_id: r.get(1)?,
            coll_name: r.get(2)?,
            buyer: r.get(3)?,
            price_bbc: format_bbc(parse_base_or_zero(&price_base)),
            price_base,
            quantity: u64::try_from(r.get::<_, i64>(5)?).unwrap_or(0),
            remaining: u64::try_from(r.get::<_, i64>(6)?).unwrap_or(0),
            expires_at: u64::try_from(r.get::<_, i64>(7)?).unwrap_or(0),
            status: r.get(8)?,
            created_height: u64::try_from(r.get::<_, i64>(9)?).unwrap_or(0),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn item_dto_with_market(
        &self,
        coll_id: String,
        coll_name: String,
        item_id: u64,
        name: String,
        owner: String,
        creator: String,
        supply: String,
        metadata_hash: String,
        frozen: bool,
        royalty_bps: u16,
        traits_json: String,
        art_seed: String,
        minted_height: u64,
        metadata_uri: String,
        image_uri: String,
        listing: Option<ListingDto>,
        auction: Option<AuctionDto>,
    ) -> ItemDto {
        let head = self.indexed_height();
        let confirmations = head.saturating_sub(minted_height).saturating_add(1);
        let traits = serde_json::from_str(&traits_json).unwrap_or_else(|_| serde_json::json!([]));
        let image_url = media_proxy_url(&image_uri).unwrap_or_default();
        let preview_url = self.item_preview_url(&coll_id, item_id);
        ItemDto {
            coll_id,
            coll_name,
            item_id,
            name,
            owner,
            creator,
            supply,
            metadata_hash,
            frozen,
            royalty_bps,
            enforced_royalty_bps: royalty_bps.min(2500),
            traits,
            art_seed,
            minted_height,
            confirmations,
            metadata_uri,
            image_url,
            preview_url,
            listing,
            auction,
        }
    }

    /// Wallet profile: owned NFTs, listings, offers made/received, and pending BBC.
    /// Uses a constant number of SQL queries (no per-item lookups).
    pub fn get_profile(
        &self,
        addr: &str,
        coll_filter: Option<&str>,
    ) -> Result<ProfileDto, rusqlite::Error> {
        if addr.is_empty() {
            return Ok(ProfileDto::empty(""));
        }

        let mut coll_stmt = self.conn.prepare(
            "SELECT i.coll_id, COALESCE(c.name, 'Collection ' || substr(i.coll_id, 1, 8)), COUNT(*)
             FROM items i LEFT JOIN collections c ON c.id = i.coll_id
             WHERE i.owner = ?1
             GROUP BY i.coll_id
             ORDER BY 2 ASC, i.coll_id ASC",
        )?;
        let collections: Vec<ProfileCollectionDto> = coll_stmt
            .query_map(params![addr], |r| {
                Ok(ProfileCollectionDto {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    items_count: r.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let nfts_owned: i64 = collections.iter().map(|c| c.items_count).sum();
        let collections_held = i64::try_from(collections.len()).unwrap_or(i64::MAX);

        let mut item_stmt = self.conn.prepare(
            "SELECT i.coll_id, COALESCE(c.name, 'Collection ' || substr(i.coll_id, 1, 8)), i.item_id, i.name, i.owner, i.creator, i.supply, i.metadata_hash, i.frozen, COALESCE(c.royalty_bps, 0), i.traits_json, i.art_seed, i.minted_height, COALESCE(i.metadata_uri, ''), COALESCE(i.image_uri, '')
             FROM items i LEFT JOIN collections c ON c.id = i.coll_id
             WHERE i.owner = ?1 AND (?2 IS NULL OR i.coll_id = ?2)
             ORDER BY i.minted_height DESC, i.coll_id ASC, length(i.item_id) ASC, i.item_id ASC
             LIMIT ?3",
        )?;
        let item_rows: Vec<_> = item_stmt
            .query_map(params![addr, coll_filter, MAX_LIST_LIMIT], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    parse_item_key(&r.get::<_, String>(2)?),
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)? != 0,
                    u16::try_from(r.get::<_, i64>(9)?).unwrap_or(0),
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                    u64::try_from(r.get::<_, i64>(12)?).unwrap_or(0),
                    r.get::<_, String>(13)?,
                    r.get::<_, String>(14)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut listing_stmt = self.conn.prepare(
            "SELECT l.id, l.coll_id, COALESCE(c.name, 'Collection ' || substr(l.coll_id, 1, 8)), l.item_id, COALESCE(i.name, 'Item #' || l.item_id), COALESCE(i.art_seed, ''), l.seller, l.price_base, l.status, l.created_height, COALESCE(NULLIF(i.preview_uri, ''), i.image_uri, '')
             FROM listings l
             LEFT JOIN collections c ON c.id = l.coll_id
             LEFT JOIN items i ON i.coll_id = l.coll_id AND i.item_id = l.item_id
             WHERE l.seller = ?1 AND l.status IN ('pending', 'active')
             ORDER BY l.created_height DESC, l.id DESC LIMIT ?2",
        )?;
        let active_listings: Vec<ListingDto> = listing_stmt
            .query_map(params![addr, MAX_LIST_LIMIT], Self::map_listing_row)?
            .collect::<Result<Vec<_>, _>>()?;
        let mut listings_by_item: HashMap<String, ListingDto> = HashMap::new();
        for listing in &active_listings {
            listings_by_item
                .entry(Self::item_market_key(&listing.coll_id, listing.item_id))
                .or_insert_with(|| listing.clone());
        }

        let head = self.indexed_height();
        let mut auction_stmt = self.conn.prepare(
            "SELECT a.id, a.coll_id, COALESCE(c.name, 'Collection ' || substr(a.coll_id, 1, 8)), a.item_id, COALESCE(i.name, 'Item #' || a.item_id), COALESCE(i.art_seed, ''), a.seller, a.reserve_base, a.min_increment_bps, a.start_height, a.end_height, a.extended_blocks, a.highest_bidder, a.highest_bid_base, a.status, COALESCE(NULLIF(i.preview_uri, ''), i.image_uri, '')
             FROM auctions a
             LEFT JOIN collections c ON c.id = a.coll_id
             LEFT JOIN items i ON i.coll_id = a.coll_id AND i.item_id = a.item_id
             WHERE i.owner = ?1 AND a.status IN ('pending', 'active')
             ORDER BY a.id DESC",
        )?;
        let auction_rows: Vec<AuctionDto> = auction_stmt
            .query_map(params![addr], |r| Self::map_auction_row(r, head))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut auctions_by_item: HashMap<String, AuctionDto> = HashMap::new();
        for auction in auction_rows {
            auctions_by_item
                .entry(Self::item_market_key(&auction.coll_id, auction.item_id))
                .or_insert(auction);
        }

        let mut owned_offer_stmt = self.conn.prepare(
            "SELECT o.id, o.coll_id, o.item_id, o.buyer, o.amount_base, o.expires_at, o.status,
                    COALESCE(c.name, 'Collection ' || substr(o.coll_id, 1, 8)),
                    COALESCE(i.name, 'Item #' || o.item_id)
             FROM offers o
             INNER JOIN items i ON i.coll_id = o.coll_id AND i.item_id = o.item_id
             LEFT JOIN collections c ON c.id = o.coll_id
             WHERE i.owner = ?1 AND o.status = 'active' AND o.expires_at >= ?2
             ORDER BY o.id DESC",
        )?;
        let owned_item_offers: Vec<ProfileOfferDto> = owned_offer_stmt
            .query_map(
                params![
                    addr,
                    i64::try_from(self.indexed_height()).unwrap_or(i64::MAX)
                ],
                |r| {
                    Ok(ProfileOfferDto {
                        offer: Self::map_offer_row(r)?,
                        coll_name: r.get(7)?,
                        item_name: r.get(8)?,
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let mut top_offer_by_item: HashMap<String, OfferDto> = HashMap::new();
        let mut offers_received = Vec::new();
        for row in owned_item_offers {
            if row.offer.buyer != addr {
                offers_received.push(row.clone());
            }
            let key = Self::item_market_key(&row.offer.coll_id, row.offer.item_id);
            match top_offer_by_item.get(&key) {
                Some(existing)
                    if parse_base_or_zero(&existing.amount_base)
                        >= parse_base_or_zero(&row.offer.amount_base) => {}
                _ => {
                    top_offer_by_item.insert(key, row.offer);
                }
            }
        }
        offers_received.sort_by(|a, b| {
            parse_base_or_zero(&b.offer.amount_base)
                .cmp(&parse_base_or_zero(&a.offer.amount_base))
                .then(b.offer.id.cmp(&a.offer.id))
        });
        offers_received.truncate(usize::try_from(MAX_LIST_LIMIT).unwrap_or(500));

        let mut made_offer_stmt = self.conn.prepare(
            "SELECT o.id, o.coll_id, o.item_id, o.buyer, o.amount_base, o.expires_at, o.status,
                    COALESCE(c.name, 'Collection ' || substr(o.coll_id, 1, 8)),
                    COALESCE(i.name, 'Item #' || o.item_id)
             FROM offers o
             LEFT JOIN collections c ON c.id = o.coll_id
             LEFT JOIN items i ON i.coll_id = o.coll_id AND i.item_id = o.item_id
             WHERE o.buyer = ?1 AND o.status = 'active'
             ORDER BY o.id DESC LIMIT ?2",
        )?;
        let head_u = self.indexed_height();
        let mut offers_made: Vec<ProfileOfferDto> = made_offer_stmt
            .query_map(params![addr, MAX_LIST_LIMIT], |r| {
                Ok(ProfileOfferDto {
                    offer: Self::map_offer_row(r)?,
                    coll_name: r.get(7)?,
                    item_name: r.get(8)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for row in &mut offers_made {
            if row.offer.expires_at < head_u {
                row.offer.status = "expired".to_string();
            }
        }

        let mut coll_made_stmt = self.conn.prepare(
            "SELECT o.id, o.coll_id, COALESCE(c.name, 'Collection ' || substr(o.coll_id, 1, 8)), o.buyer, o.price_base, o.quantity, o.remaining, o.expires_at, o.status, o.created_height
             FROM collection_offers o
             LEFT JOIN collections c ON c.id = o.coll_id
             WHERE o.buyer = ?1 AND o.status = 'active' AND o.remaining > 0
             ORDER BY o.id DESC LIMIT ?2",
        )?;
        let mut collection_offers_made: Vec<CollectionOfferDto> = coll_made_stmt
            .query_map(
                params![addr, MAX_LIST_LIMIT],
                Self::map_collection_offer_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        for offer in &mut collection_offers_made {
            if offer.expires_at < head_u {
                offer.status = "expired".to_string();
            }
        }

        let mut coll_recv_stmt = self.conn.prepare(
            "SELECT o.id, o.coll_id, COALESCE(c.name, 'Collection ' || substr(o.coll_id, 1, 8)), o.buyer, o.price_base, o.quantity, o.remaining, o.expires_at, o.status, o.created_height
             FROM collection_offers o
             LEFT JOIN collections c ON c.id = o.coll_id
             WHERE o.status = 'active' AND o.remaining > 0
               AND o.expires_at >= ?3
               AND o.buyer != ?1
               AND o.coll_id IN (SELECT DISTINCT coll_id FROM items WHERE owner = ?1)
             ORDER BY o.id DESC LIMIT ?2",
        )?;
        let mut collection_offers_received: Vec<CollectionOfferDto> = coll_recv_stmt
            .query_map(
                params![
                    addr,
                    MAX_LIST_LIMIT,
                    i64::try_from(head_u).unwrap_or(i64::MAX)
                ],
                Self::map_collection_offer_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        collection_offers_received.sort_by(|a, b| {
            parse_base_or_zero(&b.price_base)
                .cmp(&parse_base_or_zero(&a.price_base))
                .then(b.id.cmp(&a.id))
        });

        let mut best_coll_offer: HashMap<String, CollectionOfferDto> = HashMap::new();
        let mut best_stmt = self.conn.prepare(
            "SELECT o.id, o.coll_id, COALESCE(c.name, 'Collection ' || substr(o.coll_id, 1, 8)), o.buyer, o.price_base, o.quantity, o.remaining, o.expires_at, o.status, o.created_height
             FROM collection_offers o
             LEFT JOIN collections c ON c.id = o.coll_id
             WHERE o.status = 'active' AND o.remaining > 0
               AND o.expires_at >= ?2
               AND o.coll_id IN (SELECT DISTINCT coll_id FROM items WHERE owner = ?1)",
        )?;
        let best_rows: Vec<CollectionOfferDto> = best_stmt
            .query_map(
                params![addr, i64::try_from(head_u).unwrap_or(i64::MAX)],
                Self::map_collection_offer_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        for offer in best_rows {
            match best_coll_offer.get(&offer.coll_id) {
                Some(existing)
                    if parse_base_or_zero(&existing.price_base)
                        >= parse_base_or_zero(&offer.price_base) => {}
                _ => {
                    best_coll_offer.insert(offer.coll_id.clone(), offer);
                }
            }
        }

        let mut owned_items = Vec::with_capacity(item_rows.len());
        for (
            cid,
            cname,
            iid,
            name,
            owner,
            creator,
            supply,
            mhash,
            frozen,
            roy,
            tjson,
            seed,
            mh,
            muri,
            iuri,
        ) in item_rows
        {
            let key = Self::item_market_key(&cid, iid);
            let listing = listings_by_item.get(&key).cloned();
            let auction = auctions_by_item.get(&key).cloned();
            let item = self.item_dto_with_market(
                cid.clone(),
                cname,
                iid,
                name,
                owner,
                creator,
                supply,
                mhash,
                frozen,
                roy,
                tjson,
                seed,
                mh,
                muri,
                iuri,
                listing,
                auction,
            );
            owned_items.push(ProfileItemDto {
                top_offer: top_offer_by_item.get(&key).cloned(),
                best_collection_offer: best_coll_offer.get(&cid).cloned(),
                item,
            });
        }

        let pending_market = self.pending_of("market", addr)?;
        let pending_offers = self.pending_of("offers", addr)?;
        let offers_made_count = i64::try_from(offers_made.len())
            .unwrap_or(i64::MAX)
            .saturating_add(i64::try_from(collection_offers_made.len()).unwrap_or(i64::MAX));
        let offers_received_count = i64::try_from(offers_received.len())
            .unwrap_or(i64::MAX)
            .saturating_add(i64::try_from(collection_offers_received.len()).unwrap_or(i64::MAX));

        Ok(ProfileDto {
            address: addr.to_string(),
            address_hex: addr.to_string(),
            summary: ProfileSummaryDto {
                nfts_owned,
                collections_held,
                active_listings: i64::try_from(active_listings.len()).unwrap_or(i64::MAX),
                offers_received: offers_received_count,
                offers_made: offers_made_count,
            },
            collections,
            owned_items,
            active_listings,
            offers_made,
            collection_offers_made,
            offers_received,
            collection_offers_received,
            pending_market_bbc: format_bbc(pending_market),
            pending_market_base: pending_market.to_string(),
            pending_offers_bbc: format_bbc(pending_offers),
            pending_offers_base: pending_offers.to_string(),
        })
    }

    #[cfg(test)]
    pub fn conn_insert_collection_for_test(
        &self,
        coll_id: &str,
        creator: &str,
    ) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO collections(id, creator, name, description, metadata_hash, created_height)
             VALUES(?1, ?2, 'Claim Test', 'original', '', 1)",
            params![coll_id, creator],
        )?;
        Ok(())
    }

    #[cfg(test)]
    pub fn expire_profile_challenge_for_test(&self, nonce: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "UPDATE collection_profile_challenges SET expires_at = 1 WHERE nonce = ?1",
            params![nonce],
        )?;
        Ok(())
    }

    #[cfg(test)]
    pub fn insert_test_item(
        &self,
        coll_id: &str,
        item_id: u64,
        owner: &str,
    ) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT OR IGNORE INTO collections(id, creator, name, metadata_hash) VALUES(?1, ?2, 'test', '')",
            params![coll_id, owner],
        )?;
        self.conn.execute(
            "INSERT INTO items(coll_id, item_id, name, owner, creator, metadata_hash, base_owner)
             VALUES(?1, ?2, 'test item', ?3, ?3, '', ?3)",
            params![coll_id, item_key(item_id), owner],
        )?;
        Ok(())
    }

    fn mint_meta(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT v FROM mint_state WHERE k = ?1", params![key], |r| {
                r.get::<_, String>(0)
            })
            .optional()
            .ok()
            .flatten()
    }

    pub fn mint_status(&self, mint_contract: &str) -> Result<MintStatusDto, rusqlite::Error> {
        let max_supply = self
            .mint_meta("max_supply")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(crate::codec::IMPERIAL_MAX_SUPPLY);
        let minted = self
            .mint_meta("minted")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let remaining = self
            .mint_meta("remaining")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or_else(|| max_supply.saturating_sub(minted));
        let price_base = self
            .mint_meta("price_base")
            .unwrap_or_else(|| crate::codec::MINT_PRICE_BASE.to_string());
        let sale_active = self
            .mint_meta("sale_active")
            .unwrap_or_else(|| "1".to_string())
            != "0";
        let collection_id = self.mint_meta("collection_id").unwrap_or_default();
        let collection_name = if collection_id.is_empty() {
            crate::codec::IMPERIAL_NAME.to_string()
        } else {
            self.conn
                .query_row(
                    "SELECT name FROM collections WHERE id = ?1",
                    params![collection_id],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .unwrap_or_else(|| crate::codec::IMPERIAL_NAME.to_string())
        };
        let recent = self.recent_mints(12)?;
        Ok(MintStatusDto {
            collection_id,
            collection_name,
            mint_contract: mint_contract.to_string(),
            price_bbc: format_bbc(parse_base_or_zero(&price_base)),
            price_base,
            minted,
            max_supply,
            remaining,
            sale_active,
            base_uri: self
                .mint_meta("base_uri")
                .unwrap_or_else(|| crate::codec::IMPERIAL_BASE_URI.to_string()),
            provenance: crate::codec::IMPERIAL_PROVENANCE.to_string(),
            mint_code_hash: crate::codec::MINT_CODE_HASH,
            recent_mints: recent,
            explorer_base_url: String::new(),
        })
    }

    pub fn recent_mints(&self, limit: i64) -> Result<Vec<MintRecentDto>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT i.coll_id, i.item_id, i.name, i.owner, COALESCE(i.image_uri, ''), COALESCE(i.metadata_uri, ''), i.traits_json, i.minted_height,
                    COALESCE((SELECT a.txid FROM activity a WHERE a.event_type = 'Mint' AND a.coll_id = i.coll_id AND a.item_id = i.item_id ORDER BY a.id DESC LIMIT 1), '')
             FROM items i WHERE i.origin = 'mint' OR i.origin = 'demo-mint'
             ORDER BY i.minted_height DESC, length(i.item_id) DESC, i.item_id DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![clamp_list_limit(Some(limit))], |r| {
                let image_uri: String = r.get(4)?;
                let traits_json: String = r.get(6)?;
                Ok(MintRecentDto {
                    coll_id: r.get(0)?,
                    token_id: parse_item_key(&r.get::<_, String>(1)?),
                    name: r.get(2)?,
                    owner: r.get(3)?,
                    image_url: media_proxy_url(&image_uri).unwrap_or_default(),
                    metadata_uri: r.get(5)?,
                    traits: serde_json::from_str(&traits_json)
                        .unwrap_or_else(|_| serde_json::json!([])),
                    minted_height: u64::try_from(r.get::<_, i64>(7)?).unwrap_or(0),
                    txid: r.get(8)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_recent_items(&self, limit: i64) -> Result<Vec<ItemDto>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT i.coll_id, COALESCE(c.name, 'Collection ' || substr(i.coll_id, 1, 8)), i.item_id, i.name, i.owner, i.creator, i.supply, i.metadata_hash, i.frozen, COALESCE(c.royalty_bps, 0), i.traits_json, i.art_seed, i.minted_height, COALESCE(i.metadata_uri, ''), COALESCE(i.image_uri, '')
             FROM items i LEFT JOIN collections c ON c.id = i.coll_id
             ORDER BY i.minted_height DESC LIMIT ?1",
        )?;
        let rows: Vec<_> = stmt
            .query_map(params![clamp_list_limit(Some(limit))], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    parse_item_key(&r.get::<_, String>(2)?),
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)? != 0,
                    u16::try_from(r.get::<_, i64>(9)?).unwrap_or(0),
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                    u64::try_from(r.get::<_, i64>(12)?).unwrap_or(0),
                    r.get::<_, String>(13)?,
                    r.get::<_, String>(14)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (
            cid,
            cname,
            iid,
            name,
            owner,
            creator,
            supply,
            mhash,
            frozen,
            roy,
            tjson,
            seed,
            mh,
            muri,
            iuri,
        ) in rows
        {
            out.push(self.build_item_dto(
                cid, cname, iid, name, owner, creator, supply, mhash, frozen, roy, tjson, seed, mh,
                muri, iuri,
            )?);
        }
        Ok(out)
    }

    pub fn cache_get(&self, uri: &str) -> Result<Option<(Vec<u8>, String)>, rusqlite::Error> {
        self.conn
            .query_row(
                "SELECT body, content_type FROM ipfs_cache WHERE uri = ?1",
                params![uri],
                |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
    }

    pub fn cache_put(
        &self,
        uri: &str,
        body: &[u8],
        content_type: &str,
    ) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO ipfs_cache(uri, body, content_type, fetched_at) VALUES(?1, ?2, ?3, strftime('%s','now'))
             ON CONFLICT(uri) DO UPDATE SET body = excluded.body, content_type = excluded.content_type, fetched_at = excluded.fetched_at",
            params![uri, body, content_type],
        )?;
        Ok(())
    }

    pub fn apply_resolved_metadata(
        &self,
        coll_id: &str,
        item_id: u64,
        name: &str,
        traits_json: &str,
        image_uri: &str,
        preview_uri: &str,
    ) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "UPDATE items SET name = CASE WHEN ?1 <> '' THEN ?1 ELSE name END,
                              traits_json = ?2,
                              image_uri = CASE WHEN ?3 <> '' THEN ?3 ELSE image_uri END,
                              preview_uri = CASE WHEN ?4 <> '' THEN ?4 ELSE preview_uri END
             WHERE coll_id = ?5 AND item_id = ?6",
            params![
                name,
                traits_json,
                image_uri,
                preview_uri,
                coll_id,
                item_key(item_id)
            ],
        )?;
        Ok(())
    }

    pub fn pending_metadata_uris(
        &self,
        limit: i64,
    ) -> Result<Vec<(String, u64, String)>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT coll_id, item_id, metadata_uri FROM items
             WHERE metadata_uri <> '' AND origin <> 'launch' AND origin <> 'demo-launch'
               AND (traits_json = '[]' OR name LIKE 'Imperial Tesserae%')
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    parse_item_key(&r.get::<_, String>(1)?),
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    fn load_collection_profile(
        &self,
        coll_id: &str,
    ) -> Result<Option<StoredCollectionProfile>, rusqlite::Error> {
        self.conn
            .query_row(
                "SELECT description, banner_url, banner_blob IS NOT NULL AND length(banner_blob) > 0,
                        avatar_url, avatar_blob IS NOT NULL AND length(avatar_blob) > 0,
                        accent_color, website_url, twitter_url, discord_url, claimed_at, claimed_by
                 FROM collection_profiles WHERE coll_id = ?1",
                params![coll_id],
                |r| {
                    Ok(StoredCollectionProfile {
                        description: r.get(0)?,
                        banner_url: r.get(1)?,
                        has_banner_blob: r.get::<_, i64>(2)? != 0,
                        avatar_url: r.get(3)?,
                        has_avatar_blob: r.get::<_, i64>(4)? != 0,
                        accent_color: r.get(5)?,
                        website_url: r.get(6)?,
                        twitter_url: r.get(7)?,
                        discord_url: r.get(8)?,
                        claimed_at: u64::try_from(r.get::<_, i64>(9)?).unwrap_or(0),
                        claimed_by: r.get(10)?,
                    })
                },
            )
            .optional()
    }

    /// Load a stored banner or avatar blob, if the creator uploaded one.
    pub fn profile_media_blob(
        &self,
        coll_id: &str,
        kind: &str,
    ) -> Result<Option<(Vec<u8>, String)>, rusqlite::Error> {
        let sql = match kind {
            "banner" => {
                "SELECT banner_blob, banner_content_type FROM collection_profiles WHERE coll_id = ?1"
            }
            "avatar" => {
                "SELECT avatar_blob, avatar_content_type FROM collection_profiles WHERE coll_id = ?1"
            }
            _ => return Ok(None),
        };
        let row: Option<(Option<Vec<u8>>, String)> = self
            .conn
            .query_row(sql, params![coll_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        Ok(row.and_then(|(blob, ctype)| blob.filter(|b| !b.is_empty()).map(|b| (b, ctype))))
    }

    /// Stored remote banner/avatar URL, if any.
    pub fn profile_media_url(
        &self,
        coll_id: &str,
        kind: &str,
    ) -> Result<Option<String>, rusqlite::Error> {
        let sql = match kind {
            "banner" => "SELECT banner_url FROM collection_profiles WHERE coll_id = ?1",
            "avatar" => "SELECT avatar_url FROM collection_profiles WHERE coll_id = ?1",
            _ => return Ok(None),
        };
        let url: Option<String> = self
            .conn
            .query_row(sql, params![coll_id], |r| r.get(0))
            .optional()?;
        Ok(url.filter(|u| !u.is_empty()))
    }

    /// Collection creator hex identity, if the collection exists.
    pub fn collection_creator(&self, coll_id: &str) -> Result<Option<String>, rusqlite::Error> {
        self.conn
            .query_row(
                "SELECT creator FROM collections WHERE id = ?1",
                params![coll_id],
                |r| r.get(0),
            )
            .optional()
    }

    /// Insert a single-use profile challenge.
    pub fn insert_profile_challenge(
        &self,
        nonce: &str,
        coll_id: &str,
        creator: &str,
        message: &str,
        expires_at: u64,
        created_at: u64,
    ) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "DELETE FROM collection_profile_challenges WHERE expires_at < ?1 OR used = 1",
            params![i64::try_from(created_at).unwrap_or(i64::MAX)],
        )?;
        self.conn.execute(
            "INSERT INTO collection_profile_challenges(nonce, coll_id, creator, message, expires_at, used, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, 0, ?6)",
            params![
                nonce,
                coll_id,
                creator,
                message,
                i64::try_from(expires_at).unwrap_or(i64::MAX),
                i64::try_from(created_at).unwrap_or(0)
            ],
        )?;
        Ok(())
    }

    /// Load an unused challenge by nonce.
    pub fn load_profile_challenge(
        &self,
        nonce: &str,
    ) -> Result<Option<ProfileChallengeRow>, rusqlite::Error> {
        self.conn
            .query_row(
                "SELECT coll_id, creator, message, expires_at, used
                 FROM collection_profile_challenges WHERE nonce = ?1",
                params![nonce],
                |r| {
                    Ok(ProfileChallengeRow {
                        coll_id: r.get(0)?,
                        creator: r.get(1)?,
                        message: r.get(2)?,
                        expires_at: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
                        used: r.get::<_, i64>(4)? != 0,
                    })
                },
            )
            .optional()
    }

    /// Mark a challenge used. Returns false if it was already consumed.
    pub fn consume_profile_challenge(&self, nonce: &str) -> Result<bool, rusqlite::Error> {
        let n = self.conn.execute(
            "UPDATE collection_profile_challenges SET used = 1 WHERE nonce = ?1 AND used = 0",
            params![nonce],
        )?;
        Ok(n == 1)
    }

    /// Persist a verified creator profile update.
    pub fn save_collection_profile(
        &self,
        coll_id: &str,
        profile: &CollectionProfileWrite,
    ) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO collection_profiles(
                coll_id, description, banner_url, banner_blob, banner_content_type,
                avatar_url, avatar_blob, avatar_content_type, accent_color,
                website_url, twitter_url, discord_url, claimed_at, claimed_by, updated_at
             ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(coll_id) DO UPDATE SET
                description = excluded.description,
                banner_url = excluded.banner_url,
                banner_blob = excluded.banner_blob,
                banner_content_type = excluded.banner_content_type,
                avatar_url = excluded.avatar_url,
                avatar_blob = excluded.avatar_blob,
                avatar_content_type = excluded.avatar_content_type,
                accent_color = excluded.accent_color,
                website_url = excluded.website_url,
                twitter_url = excluded.twitter_url,
                discord_url = excluded.discord_url,
                claimed_at = CASE WHEN collection_profiles.claimed_at = 0 THEN excluded.claimed_at ELSE collection_profiles.claimed_at END,
                claimed_by = CASE WHEN collection_profiles.claimed_by = '' THEN excluded.claimed_by ELSE collection_profiles.claimed_by END,
                updated_at = excluded.updated_at",
            params![
                coll_id,
                profile.description,
                profile.banner_url,
                profile.banner_blob,
                profile.banner_content_type,
                profile.avatar_url,
                profile.avatar_blob,
                profile.avatar_content_type,
                profile.accent_color,
                profile.website_url,
                profile.twitter_url,
                profile.discord_url,
                i64::try_from(profile.claimed_at).unwrap_or(0),
                profile.claimed_by,
                i64::try_from(profile.updated_at).unwrap_or(0)
            ],
        )?;
        Ok(())
    }

    /// Drop customizations so collection defaults show again. Claim metadata is kept.
    pub fn reset_collection_profile(
        &self,
        coll_id: &str,
        claimed_by: &str,
        now: u64,
    ) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO collection_profiles(coll_id, claimed_at, claimed_by, updated_at)
             VALUES(?1, ?2, ?3, ?2)
             ON CONFLICT(coll_id) DO UPDATE SET
                description = '',
                banner_url = '',
                banner_blob = NULL,
                banner_content_type = '',
                avatar_url = '',
                avatar_blob = NULL,
                avatar_content_type = '',
                accent_color = '',
                website_url = '',
                twitter_url = '',
                discord_url = '',
                claimed_at = CASE WHEN collection_profiles.claimed_at = 0 THEN excluded.claimed_at ELSE collection_profiles.claimed_at END,
                claimed_by = CASE WHEN collection_profiles.claimed_by = '' THEN excluded.claimed_by ELSE collection_profiles.claimed_by END,
                updated_at = excluded.updated_at",
            params![
                coll_id,
                i64::try_from(now).unwrap_or(0),
                claimed_by
            ],
        )?;
        Ok(())
    }

    /// Deterministic dump of every derived projection (tests compare states across reorgs).
    #[cfg(test)]
    pub fn projection_snapshot(&self) -> Result<String, rusqlite::Error> {
        let mut out = String::new();
        let mut dump = |sql: &str, tag: &str| -> Result<(), rusqlite::Error> {
            let mut stmt = self.conn.prepare(sql)?;
            let cols = stmt.column_count();
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                out.push_str(tag);
                for i in 0..cols {
                    let v: rusqlite::types::Value = r.get(i)?;
                    out.push_str(&format!("{}|", value_text(&v)));
                }
                out.push('\n');
            }
            Ok(())
        };
        dump(
            "SELECT id, coll_id, item_id, seller, price_base, status FROM listings ORDER BY id",
            "L|",
        )?;
        dump(
            "SELECT id, coll_id, item_id, seller, reserve_base, end_height, highest_bidder, highest_bid_base, status FROM auctions ORDER BY id",
            "A|",
        )?;
        dump(
            "SELECT id, coll_id, item_id, buyer, amount_base, status FROM offers ORDER BY id",
            "O|",
        )?;
        dump(
            "SELECT coll_id, item_id, owner FROM items ORDER BY coll_id, item_id",
            "I|",
        )?;
        dump(
            "SELECT event_type, coll_id, item_id, from_addr, to_addr, amount_base, block_height FROM activity ORDER BY id",
            "X|",
        )?;
        Ok(out)
    }

    /// Populate deterministic demo dataset for local UI & API testing when `--demo` is enabled.
    pub fn seed_demo_data(&self) -> Result<(), rusqlite::Error> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM collections", [], |r| r.get(0))?;
        if count > 0 {
            return Ok(());
        }
        self.set_meta("indexed_height", "24850")?;
        self.set_meta("recommended_confirmations", "120")?;

        let c1 = "1111111111111111111111111111111111111111111111111111111111111111";
        let c2 = "2222222222222222222222222222222222222222222222222222222222222222";
        let c3 = "3333333333333333333333333333333333333333333333333333333333333333";
        let c4 = "4444444444444444444444444444444444444444444444444444444444444444";

        let creator1 = "a000000000000000000000000000000000000000000000000000000000000001";
        let creator2 = "a000000000000000000000000000000000000000000000000000000000000002";
        let alice = "b100000000000000000000000000000000000000000000000000000000000001";
        let bob = "b200000000000000000000000000000000000000000000000000000000000002";
        let carol = "b300000000000000000000000000000000000000000000000000000000000003";

        let colls = [
            (
                c1,
                creator1,
                "Blazar Genesis Nodes",
                "Commemorative Layer-1 node artifacts minted on BBC Module 2 with frozen SHA3-256 metadata.",
                0i64,
                500i64,
                "9f1a000000000000000000000000000000000000000000000000000000000001",
                "cobalt-prism",
                22100i64,
            ),
            (
                c2,
                creator2,
                "Post-Quantum Punks",
                "1-of-1 ML-DSA-65 signed pixel collectibles secured by native BBC Module-2 ownership.",
                0,
                750,
                "9f1a000000000000000000000000000000000000000000000000000000000002",
                "cyber-violet",
                22450,
            ),
            (
                c3,
                creator1,
                "Lattice Relics",
                "Geometric cryptographic sculptures with on-chain enforced creator royalties.",
                0,
                500,
                "9f1a000000000000000000000000000000000000000000000000000000000003",
                "amber-forge",
                23100,
            ),
            (
                c4,
                creator2,
                "Agent Keycards",
                "Transferable identity passes for autonomous bots and agents operating on Blazar Bot Chain.",
                0,
                250,
                "9f1a000000000000000000000000000000000000000000000000000000000004",
                "emerald-grid",
                23900,
            ),
        ];
        for (id, cr, name, desc, flags, roy, mhash, seed, h) in colls {
            self.conn.execute(
                "INSERT INTO collections(id, creator, name, description, flags, royalty_bps, metadata_hash, art_seed, created_height)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![id, cr, name, desc, flags, roy, mhash, seed, h],
            )?;
        }

        let items = [
            (
                c1,
                1i64,
                "Genesis Node #001",
                alice,
                creator1,
                1i64,
                r#"[{"trait_type":"Epoch","value":"Genesis"},{"trait_type":"Core","value":"Cobalt"},{"trait_type":"Signature","value":"ML-DSA-65"}]"#,
                "cobalt-1",
                22105i64,
            ),
            (
                c1,
                2,
                "Genesis Node #002",
                bob,
                creator1,
                1,
                r#"[{"trait_type":"Epoch","value":"Genesis"},{"trait_type":"Core","value":"Obsidian"},{"trait_type":"Signature","value":"ML-DSA-65"}]"#,
                "cobalt-2",
                22110,
            ),
            (
                c1,
                3,
                "Genesis Node #003",
                carol,
                creator1,
                1,
                r#"[{"trait_type":"Epoch","value":"Genesis"},{"trait_type":"Core","value":"Solar"},{"trait_type":"Signature","value":"ML-DSA-65"}]"#,
                "cobalt-3",
                22120,
            ),
            (
                c2,
                101,
                "PQ Punk #101",
                alice,
                creator2,
                1,
                r#"[{"trait_type":"Visor","value":"SHA3 Laser"},{"trait_type":"Background","value":"Deep Space"}]"#,
                "violet-1",
                22460,
            ),
            (
                c2,
                102,
                "PQ Punk #102",
                bob,
                creator2,
                1,
                r#"[{"trait_type":"Visor","value":"Lattice Glass"},{"trait_type":"Background","value":"Nebula"}]"#,
                "violet-2",
                22475,
            ),
            (
                c2,
                103,
                "PQ Punk #103",
                carol,
                creator2,
                0,
                r#"[{"trait_type":"Visor","value":"Matrix HUD"},{"trait_type":"Background","value":"Midnight"}]"#,
                "violet-3",
                22510,
            ),
            (
                c3,
                7,
                "Lattice Relic VII",
                alice,
                creator1,
                1,
                r#"[{"trait_type":"Material","value":"Titanium"},{"trait_type":"Symmetry","value":"Octahedral"}]"#,
                "amber-1",
                23120,
            ),
            (
                c3,
                8,
                "Lattice Relic VIII",
                bob,
                creator1,
                1,
                r#"[{"trait_type":"Material","value":"Gold Mesh"},{"trait_type":"Symmetry","value":"Icosahedral"}]"#,
                "amber-2",
                23150,
            ),
            (
                c3,
                9,
                "Lattice Relic IX",
                carol,
                creator1,
                1,
                r#"[{"trait_type":"Material","value":"Basalt"},{"trait_type":"Symmetry","value":"Cubic"}]"#,
                "amber-3",
                23200,
            ),
            (
                c4,
                1,
                "Agent Keycard #01",
                alice,
                creator2,
                1,
                r#"[{"trait_type":"Clearance","value":"Operator"},{"trait_type":"Protocol","value":"BBC-M2"}]"#,
                "emerald-1",
                23910,
            ),
            (
                c4,
                2,
                "Agent Keycard #02",
                bob,
                creator2,
                1,
                r#"[{"trait_type":"Clearance","value":"Relayer"},{"trait_type":"Protocol","value":"BBC-M2"}]"#,
                "emerald-2",
                23920,
            ),
            (
                c4,
                3,
                "Agent Keycard #03",
                carol,
                creator2,
                0,
                r#"[{"trait_type":"Clearance","value":"Indexer"},{"trait_type":"Protocol","value":"BBC-M2"}]"#,
                "emerald-3",
                23940,
            ),
        ];
        for (cid, iid, name, owner, cr, frozen, traits, seed, h) in items {
            let mhash = format!(
                "{:0>64x}",
                u64::try_from(h).unwrap_or(1).saturating_mul(997)
            );
            self.conn.execute(
                "INSERT INTO items(coll_id, item_id, name, owner, creator, supply, metadata_hash, frozen, traits_json, art_seed, minted_height, base_owner)
                 VALUES(?1, ?2, ?3, ?4, ?5, '1', ?6, ?7, ?8, ?9, ?10, ?4)",
                params![cid, iid, name, owner, cr, mhash, frozen, traits, seed, h],
            )?;
        }

        // Fixed-price listings
        let listings = [
            (
                1i64,
                c1,
                1i64,
                alice,
                (12u128.saturating_mul(ONE_BBC)).to_string(),
                24600i64,
            ),
            (
                2,
                c1,
                3,
                carol,
                (18u128.saturating_mul(ONE_BBC)).to_string(),
                24620,
            ),
            (
                3,
                c2,
                102,
                bob,
                (6u128.saturating_mul(ONE_BBC)).to_string(),
                24650,
            ),
            (
                4,
                c2,
                103,
                carol,
                (9u128.saturating_mul(ONE_BBC)).to_string(),
                24700,
            ),
            (
                5,
                c3,
                8,
                bob,
                (25u128.saturating_mul(ONE_BBC)).to_string(),
                24710,
            ),
            (
                6,
                c4,
                1,
                alice,
                (3u128.saturating_mul(ONE_BBC)).to_string(),
                24750,
            ),
            (
                7,
                c4,
                3,
                carol,
                (4u128.saturating_mul(ONE_BBC)).to_string(),
                24810,
            ),
        ];
        for (id, cid, iid, seller, price, h) in listings {
            self.conn.execute(
                "INSERT INTO listings(id, coll_id, item_id, seller, price_base, status, created_height)
                 VALUES(?1, ?2, ?3, ?4, ?5, 'active', ?6)",
                params![id, cid, iid, seller, price, h],
            )?;
        }

        // Live English auctions (ending soon relative to indexed_height 24850)
        let auctions = [
            (
                1i64,
                c1,
                2i64,
                bob,
                (10u128.saturating_mul(ONE_BBC)).to_string(),
                500i64,
                24700i64,
                24886i64,
                alice,
                (14u128.saturating_mul(ONE_BBC)).to_string(),
            ),
            (
                2,
                c2,
                101,
                alice,
                (5u128.saturating_mul(ONE_BBC)).to_string(),
                500,
                24720,
                24910,
                carol,
                (8u128.saturating_mul(ONE_BBC)).to_string(),
            ),
            (
                3,
                c3,
                7,
                alice,
                (20u128.saturating_mul(ONE_BBC)).to_string(),
                500,
                24750,
                24960,
                bob,
                (22u128.saturating_mul(ONE_BBC)).to_string(),
            ),
            (
                4,
                c4,
                2,
                bob,
                (2u128.saturating_mul(ONE_BBC)).to_string(),
                500,
                24800,
                25040,
                "",
                "0".to_string(),
            ),
        ];
        for (id, cid, iid, seller, res, inc, sh, eh, hb, hbid) in auctions {
            self.conn.execute(
                "INSERT INTO auctions(id, coll_id, item_id, seller, reserve_base, min_increment_bps, start_height, end_height, highest_bidder, highest_bid_base, status, created_height)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'active', ?7)",
                params![id, cid, iid, seller, res, inc, sh, eh, hb, hbid],
            )?;
        }

        // Escrowed buy offers
        let offers = [
            (
                1i64,
                c1,
                1i64,
                bob,
                (10u128.saturating_mul(ONE_BBC)).to_string(),
                25500i64,
            ),
            (
                2,
                c1,
                1,
                carol,
                (11u128.saturating_mul(ONE_BBC)).to_string(),
                25600,
            ),
            (
                3,
                c2,
                102,
                alice,
                (5u128.saturating_mul(ONE_BBC)).to_string(),
                25400,
            ),
            (
                4,
                c3,
                9,
                bob,
                (15u128.saturating_mul(ONE_BBC)).to_string(),
                25800,
            ),
        ];
        for (id, cid, iid, buyer, amt, exp) in offers {
            self.conn.execute(
                "INSERT INTO offers(id, coll_id, item_id, buyer, amount_base, expires_at, status, created_height)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, 'active', 24800)",
                params![id, cid, iid, buyer, amt, exp],
            )?;
        }

        // Historical activity
        let acts = [
            (
                "Sale",
                c1,
                1i64,
                creator1,
                alice,
                10u128,
                5u128,
                24410i64,
                "tx_demo_sale_01",
            ),
            (
                "AuctionSale",
                c2,
                101,
                creator2,
                alice,
                7,
                5,
                24480,
                "tx_demo_auction_02",
            ),
            (
                "Sale",
                c3,
                7,
                creator1,
                alice,
                19,
                9,
                24520,
                "tx_demo_sale_03",
            ),
            (
                "OfferSale",
                c4,
                1,
                creator2,
                alice,
                3,
                1,
                24590,
                "tx_demo_offer_04",
            ),
            ("Listing", c1, 1, alice, "", 12, 0, 24600, "tx_demo_list_05"),
            ("Bid", c1, 2, alice, "", 14, 0, 24820, "tx_demo_bid_06"),
            ("Bid", c2, 101, carol, "", 8, 0, 24835, "tx_demo_bid_07"),
            ("Offer", c1, 1, carol, "", 11, 0, 24840, "tx_demo_offer_08"),
            (
                "CollectionOffer",
                c1,
                0,
                bob,
                "",
                8,
                0,
                24842,
                "tx_demo_coll_offer_09",
            ),
        ];
        for (ev, cid, iid, from, to, amt_bbc, roy_tenths, h, txid) in acts {
            let amt = amt_bbc.saturating_mul(ONE_BBC).to_string();
            let roy = roy_tenths.saturating_mul(ONE_BBC / 10).to_string();
            self.conn.execute(
                "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, royalty_base, block_height, txid)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![ev, cid, iid, from, to, amt, roy, h, txid],
            )?;
        }
        // Collection-wide offers (price per item, remaining quantity).
        let coll_offers = [
            (
                1i64,
                c1,
                bob,
                (8u128.saturating_mul(ONE_BBC)).to_string(),
                2i64,
                2i64,
                25600i64,
            ),
            (
                2,
                c1,
                carol,
                (9u128.saturating_mul(ONE_BBC)).to_string(),
                1,
                1,
                25700,
            ),
            (
                3,
                c2,
                alice,
                (4u128.saturating_mul(ONE_BBC)).to_string(),
                3,
                3,
                25550,
            ),
            (
                4,
                "5555555555555555555555555555555555555555555555555555555555555555",
                carol,
                (2u128.saturating_mul(ONE_BBC)).to_string(),
                1,
                1,
                25850,
            ),
        ];
        for (id, cid, buyer, price, qty, rem, exp) in coll_offers {
            self.conn.execute(
                "INSERT INTO collection_offers(id, coll_id, buyer, price_base, quantity, remaining, expires_at, status, created_height)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, 'active', 24820)",
                params![id, cid, buyer, price, qty, rem, exp],
            )?;
        }

        self.seed_imperial_tesserae_demo()?;

        // Individual offer on an unlisted Imperial Tesserae NFT.
        self.conn.execute(
            "INSERT INTO offers(id, coll_id, item_id, buyer, amount_base, expires_at, status, created_height)
             VALUES(5, ?1, '17', ?2, ?3, 25900, 'active', 24844)",
            params![
                "5555555555555555555555555555555555555555555555555555555555555555",
                carol,
                (3u128.saturating_mul(ONE_BBC)).to_string()
            ],
        )?;

        // Demo withdrawable balances.
        self.conn.execute(
            "INSERT INTO pending_balances(contract, addr, amount_base) VALUES
             ('market', ?1, ?2),
             ('offers', ?1, ?3),
             ('offers', ?4, ?5)",
            params![
                alice,
                (2u128.saturating_mul(ONE_BBC)).to_string(),
                (ONE_BBC + ONE_BBC / 2).to_string(),
                bob,
                (8u128.saturating_mul(ONE_BBC)).to_string()
            ],
        )?;
        Ok(())
    }

    fn seed_imperial_tesserae_demo(&self) -> Result<(), rusqlite::Error> {
        let coll = "5555555555555555555555555555555555555555555555555555555555555555";
        let treasury = "a000000000000000000000000000000000000000000000000000000000000099";
        let alice = "b100000000000000000000000000000000000000000000000000000000000001";
        let bob = "b200000000000000000000000000000000000000000000000000000000000002";
        let carol = "b300000000000000000000000000000000000000000000000000000000000003";
        self.conn.execute(
            "INSERT INTO collections(id, creator, name, description, flags, royalty_bps, metadata_hash, art_seed, created_height, origin, base_uri)
             VALUES(?1, ?2, ?3, ?4, 0, 500, ?5, 'imperial-gold', 24820, 'demo-mint', ?6)",
            params![
                coll,
                treasury,
                crate::codec::IMPERIAL_NAME,
                "Byzantine Gold-Leaf Mosaics. 321 generative 10-trait mosaics and 12 Mythic 1-of-1 Roman Gods. Mint 1 NFT for 1 BBC.",
                crate::codec::IMPERIAL_PROVENANCE,
                crate::codec::IMPERIAL_BASE_URI
            ],
        )?;
        let samples = [
            (
                17u64,
                "Gold Leaf Pantokrator Study",
                alice,
                r#"[{"trait_type":"Ground","value":"Gold Leaf"},{"trait_type":"Palette","value":"Imperial Purple"},{"trait_type":"Halo","value":"Radiate"},{"trait_type":"Border","value":"Guilloche"},{"trait_type":"Tessera","value":"Smalti"},{"trait_type":"Motif","value":"Christogram"},{"trait_type":"Age","value":"Justinianic"},{"trait_type":"Light","value":"Candle"},{"trait_type":"Rank","value":"Generative"},{"trait_type":"Edition","value":"17"}]"#,
                24822i64,
            ),
            (
                88,
                "Theodora Procession",
                bob,
                r#"[{"trait_type":"Ground","value":"Lapis"},{"trait_type":"Palette","value":"Tyrian"},{"trait_type":"Halo","value":"None"},{"trait_type":"Border","value":"Pearl"},{"trait_type":"Tessera","value":"Gold Glass"},{"trait_type":"Motif","value":"Court"},{"trait_type":"Age","value":"Ravenna"},{"trait_type":"Light","value":"Dawn"},{"trait_type":"Rank","value":"Generative"},{"trait_type":"Edition","value":"88"}]"#,
                24828,
            ),
            (
                204,
                "Hagia Sophia Dome Fragment",
                carol,
                r#"[{"trait_type":"Ground","value":"Gold Leaf"},{"trait_type":"Palette","value":"Emerald"},{"trait_type":"Halo","value":"Cross"},{"trait_type":"Border","value":"Ivy"},{"trait_type":"Tessera","value":"Smalti"},{"trait_type":"Motif","value":"Dome"},{"trait_type":"Age","value":"Macedonian"},{"trait_type":"Light","value":"Oculus"},{"trait_type":"Rank","value":"Generative"},{"trait_type":"Edition","value":"204"}]"#,
                24833,
            ),
            (
                322,
                "Jupiter Optimus Maximus",
                alice,
                r#"[{"trait_type":"Rank","value":"Mythic"},{"trait_type":"God","value":"Jupiter"},{"trait_type":"Domain","value":"Sky"},{"trait_type":"Attribute","value":"Thunderbolt"},{"trait_type":"Metal","value":"Gold Leaf"}]"#,
                24841,
            ),
            (
                327,
                "Minerva of the Aventine",
                bob,
                r#"[{"trait_type":"Rank","value":"Mythic"},{"trait_type":"God","value":"Minerva"},{"trait_type":"Domain","value":"Wisdom"},{"trait_type":"Attribute","value":"Aegis"},{"trait_type":"Metal","value":"Gold Leaf"}]"#,
                24846,
            ),
        ];
        for (id, name, owner, traits, h) in samples {
            let metadata_uri =
                crate::codec::token_metadata_uri(crate::codec::IMPERIAL_BASE_URI, id);
            let image_uri = format!("{}{id}.jpg", crate::codec::IMPERIAL_IMAGE_BASE);
            self.conn.execute(
                "INSERT INTO items(coll_id, item_id, name, owner, creator, supply, metadata_hash, frozen, traits_json, art_seed, minted_height, base_owner, origin, metadata_uri, image_uri)
                 VALUES(?1, ?2, ?3, ?4, ?5, '1', ?6, 1, ?7, ?8, ?9, ?4, 'demo-mint', ?10, ?11)",
                params![
                    coll,
                    id.to_string(),
                    name,
                    owner,
                    treasury,
                    crate::codec::IMPERIAL_PROVENANCE,
                    traits,
                    format!("tesserae-{id}"),
                    h,
                    metadata_uri,
                    image_uri
                ],
            )?;
            self.conn.execute(
                "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, block_height, txid)
                 VALUES('Mint', ?1, ?2, '', ?3, ?4, ?5, ?6)",
                params![
                    coll,
                    id.to_string(),
                    owner,
                    ONE_BBC.to_string(),
                    h,
                    format!("tx_demo_mint_{id}")
                ],
            )?;
        }
        self.conn.execute(
            "INSERT INTO mint_state(k, v) VALUES
             ('collection_id', ?1),
             ('treasury', ?2),
             ('price_base', ?3),
             ('max_supply', '333'),
             ('minted', '5'),
             ('remaining', '328'),
             ('sale_active', '1'),
             ('base_uri', ?4),
             ('royalty_bps', '500')",
            params![
                coll,
                treasury,
                ONE_BBC.to_string(),
                crate::codec::IMPERIAL_BASE_URI
            ],
        )?;
        Ok(())
    }

    pub fn search(&self, query: &str, limit: i64) -> Result<SearchResultDto, rusqlite::Error> {
        let q = query.trim();
        let take = clamp_list_limit(Some(limit));
        let like = format!("%{q}%");
        let mut collections = Vec::new();
        if !q.is_empty() {
            let mut stmt = self.conn.prepare(
                "SELECT id FROM collections
                 WHERE name LIKE ?1 OR id LIKE ?1 OR creator LIKE ?1
                 LIMIT ?2",
            )?;
            let ids: Vec<String> = stmt
                .query_map(params![like, take], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let ranked = self.list_collections(MAX_LIST_LIMIT)?;
            for coll in ranked {
                if ids.iter().any(|id| id == &coll.id) {
                    collections.push(coll);
                }
            }
        }
        let mut items = Vec::new();
        if !q.is_empty() {
            let mut stmt = self.conn.prepare(
                "SELECT i.coll_id, COALESCE(c.name, 'Collection ' || substr(i.coll_id, 1, 8)), i.item_id, i.name, i.owner, i.creator, i.supply, i.metadata_hash, i.frozen, COALESCE(c.royalty_bps, 0), i.traits_json, i.art_seed, i.minted_height, COALESCE(i.metadata_uri, ''), COALESCE(i.image_uri, '')
                 FROM items i LEFT JOIN collections c ON c.id = i.coll_id
                 WHERE i.name LIKE ?1 OR i.item_id = ?2 OR i.owner LIKE ?1 OR i.coll_id LIKE ?1
                 ORDER BY i.minted_height DESC LIMIT ?3",
            )?;
            let rows: Vec<_> = stmt
                .query_map(params![like, q, take], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        parse_item_key(&r.get::<_, String>(2)?),
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, i64>(8)? != 0,
                        u16::try_from(r.get::<_, i64>(9)?).unwrap_or(0),
                        r.get::<_, String>(10)?,
                        r.get::<_, String>(11)?,
                        u64::try_from(r.get::<_, i64>(12)?).unwrap_or(0),
                        r.get::<_, String>(13)?,
                        r.get::<_, String>(14)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for (
                cid,
                cname,
                iid,
                name,
                owner,
                creator,
                supply,
                mhash,
                frozen,
                roy,
                tjson,
                seed,
                mh,
                muri,
                iuri,
            ) in rows
            {
                items.push(self.build_item_dto(
                    cid, cname, iid, name, owner, creator, supply, mhash, frozen, roy, tjson, seed,
                    mh, muri, iuri,
                )?);
            }
        }
        let listings = if q.is_empty() {
            Vec::new()
        } else {
            self.list_listings(None, MAX_LIST_LIMIT)?
                .into_iter()
                .filter(|l| {
                    l.item_name.to_lowercase().contains(&q.to_lowercase())
                        || l.coll_name.to_lowercase().contains(&q.to_lowercase())
                        || l.seller.contains(q)
                        || l.coll_id.contains(q)
                })
                .take(usize::try_from(take).unwrap_or(100))
                .collect()
        };
        Ok(SearchResultDto {
            query: q.to_string(),
            collections,
            items,
            listings,
        })
    }
}

#[cfg(test)]
fn value_text(v: &rusqlite::types::Value) -> String {
    match v {
        rusqlite::types::Value::Null => "null".to_string(),
        rusqlite::types::Value::Integer(i) => i.to_string(),
        rusqlite::types::Value::Real(f) => f.to_string(),
        rusqlite::types::Value::Text(t) => t.clone(),
        rusqlite::types::Value::Blob(b) => hex::encode(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{CollectionOfferEvent, MarketEvent, MintEvent};

    fn coll() -> String {
        hex::encode([0xc1; 32])
    }

    #[test]
    fn l3_new_listing_or_auction_supersedes_prior_rows_for_item() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let c = coll();
        let mk_listing = |id: u64| MarketEvent::ListingCreated {
            listing_id: id,
            seller: hex::encode([0xa1; 32]),
            coll_id: c.clone(),
            item_id: 7,
            price_base: "5000000000000000".to_string(),
        };
        assert!(db.apply_market_event(&mk_listing(1), 10, "t1").is_ok());
        assert!(db.apply_market_event(&mk_listing(2), 11, "t2").is_ok());
        let snap = db.projection_snapshot().unwrap_or_default();
        assert!(
            snap.lines()
                .any(|l| l.starts_with("L|1|") && l.ends_with("|superseded|")),
            "{snap}"
        );
        assert!(
            snap.lines()
                .any(|l| l.starts_with("L|2|") && l.ends_with("|pending|")),
            "{snap}"
        );

        let mk_auction = |id: u64| MarketEvent::AuctionCreated {
            auction_id: id,
            seller: hex::encode([0xa1; 32]),
            coll_id: c.clone(),
            item_id: 8,
            reserve_base: "5000000000000000".to_string(),
            min_increment_bps: 500,
            start_height: 10,
            end_height: 100,
        };
        assert!(db.apply_market_event(&mk_auction(1), 12, "t3").is_ok());
        assert!(db.apply_market_event(&mk_auction(2), 13, "t4").is_ok());
        let snap = db.projection_snapshot().unwrap_or_default();
        assert!(
            snap.lines()
                .any(|l| l.starts_with("A|1|") && l.ends_with("|superseded|")),
            "{snap}"
        );
        assert!(
            snap.lines()
                .any(|l| l.starts_with("A|2|") && l.ends_with("|pending|")),
            "{snap}"
        );
    }

    #[test]
    fn l6_item_id_above_i64_max_is_lossless() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let c = coll();
        let big = u64::MAX;
        assert!(
            db.insert_test_item(&c, big, &hex::encode([0xa1; 32]))
                .is_ok()
        );
        assert!(db.insert_test_item(&c, 0, &hex::encode([0xa2; 32])).is_ok());
        assert!(
            db.apply_market_event(
                &MarketEvent::ListingCreated {
                    listing_id: 1,
                    seller: hex::encode([0xa1; 32]),
                    coll_id: c.clone(),
                    item_id: big,
                    price_base: "5000000000000000".to_string(),
                },
                10,
                "t1",
            )
            .is_ok()
        );
        let item = db.get_item(&c, big).ok().flatten();
        assert_eq!(item.as_ref().map(|d| d.item.item_id), Some(big));
        assert!(
            item.and_then(|d| d.item.listing)
                .is_some_and(|l| l.item_id == big)
        );
        let zero = db.get_item(&c, 0).ok().flatten();
        assert!(zero.is_some_and(|d| d.item.listing.is_none()));
        let offers = db.list_listings(Some(&c), 10).unwrap_or_default();
        assert_eq!(offers.first().map(|l| l.item_id), Some(big));
    }

    #[test]
    fn collection_offer_events_project_and_fill() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let coll = hex::encode([0x11; 32]);
        let buyer = hex::encode([0xb1; 32]);
        let seller = hex::encode([0xa1; 32]);
        assert!(db.insert_test_item(&coll, 7, &seller).is_ok());
        assert!(
            db.apply_collection_offer_event(
                &CollectionOfferEvent::Made {
                    offer_id: 1,
                    buyer: buyer.clone(),
                    coll_id: coll.clone(),
                    price_base: "2000000000000000000".to_string(),
                    quantity: 1,
                    expires_at: 300,
                },
                20,
                "t-made",
            )
            .is_ok()
        );
        let listed = db
            .list_collection_offers(Some(&coll), None, 10)
            .unwrap_or_default();
        assert_eq!(listed.first().map(|o| o.id), Some(1));
        assert!(
            db.apply_collection_offer_event(
                &CollectionOfferEvent::Filled {
                    offer_id: 1,
                    seller: seller.clone(),
                    buyer: buyer.clone(),
                    coll_id: coll.clone(),
                    item_id: 7,
                    price_base: "2000000000000000000".to_string(),
                    royalty_base: "0".to_string(),
                    fee_base: "0".to_string(),
                    creator: String::new(),
                    remaining: 0,
                },
                21,
                "t-fill",
            )
            .is_ok()
        );
        assert!(
            db.list_collection_offers(Some(&coll), None, 10)
                .unwrap_or_default()
                .is_empty()
        );
        let item = db.get_item(&coll, 7).ok().flatten();
        assert_eq!(item.map(|d| d.item.owner), Some(buyer.clone()));
        let acct = db.get_account(&seller).ok();
        assert_eq!(
            acct.map(|a| a.pending_offers_base),
            Some("2000000000000000000".to_string())
        );
    }

    #[test]
    fn l5_list_limits_are_clamped() {
        assert_eq!(clamp_list_limit(None), 100);
        assert_eq!(clamp_list_limit(Some(0)), 1);
        assert_eq!(clamp_list_limit(Some(-5)), 1);
        assert_eq!(clamp_list_limit(Some(10_000)), 500);
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        assert!(db.seed_demo_data().is_ok());
        assert_eq!(db.list_listings(None, 3).map(|v| v.len()).ok(), Some(3));
        assert_eq!(db.list_auctions(None, 2).map(|v| v.len()).ok(), Some(2));
        assert_eq!(db.list_collections(1).map(|v| v.len()).ok(), Some(1));
        let coll = "1111111111111111111111111111111111111111111111111111111111111111";
        let offers = db
            .list_collection_offers(Some(coll), None, 10)
            .unwrap_or_default();
        assert!(offers.len() >= 2);
        let first = offers.first().map(|o| parse_base_or_zero(&o.price_base));
        let second = offers.get(1).map(|o| parse_base_or_zero(&o.price_base));
        assert!(first.is_some() && second.is_some() && first >= second);
        let tesserae = db
            .get_item(
                "5555555555555555555555555555555555555555555555555555555555555555",
                17,
            )
            .ok()
            .flatten();
        assert!(tesserae.as_ref().is_some_and(|d| !d.offers.is_empty()));
        assert!(
            tesserae
                .as_ref()
                .is_some_and(|d| d.best_collection_offer.is_some())
        );
        assert!(tesserae.as_ref().is_some_and(|d| d.item.listing.is_none()));
    }
    fn listing_status(db: &Db, id: u64) -> Option<String> {
        db.conn
            .query_row(
                "SELECT status FROM listings WHERE id = ?1",
                params![i64::try_from(id).unwrap_or(0)],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    fn auction_status(db: &Db, id: u64) -> Option<String> {
        db.conn
            .query_row(
                "SELECT status FROM auctions WHERE id = ?1",
                params![i64::try_from(id).unwrap_or(0)],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    fn mk_listing(c: &str, id: u64, item: u64) -> MarketEvent {
        MarketEvent::ListingCreated {
            listing_id: id,
            seller: hex::encode([0xa1; 32]),
            coll_id: c.to_string(),
            item_id: item,
            price_base: "5000000000000000".to_string(),
        }
    }

    fn mk_auction(c: &str, id: u64, item: u64) -> MarketEvent {
        MarketEvent::AuctionCreated {
            auction_id: id,
            seller: hex::encode([0xa1; 32]),
            coll_id: c.to_string(),
            item_id: item,
            reserve_base: "5000000000000000".to_string(),
            min_increment_bps: 500,
            start_height: 10,
            end_height: 100,
        }
    }

    #[test]
    fn n2_superseding_crosses_listings_and_auctions_and_created_is_pending() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let c = coll();
        // Listing then auction on the same item: the listing is superseded.
        assert!(
            db.apply_market_event(&mk_listing(&c, 1, 7), 10, "t1")
                .is_ok()
        );
        assert_eq!(listing_status(&db, 1).as_deref(), Some("pending"));
        assert!(
            db.apply_market_event(&mk_auction(&c, 1, 7), 11, "t2")
                .is_ok()
        );
        assert_eq!(listing_status(&db, 1).as_deref(), Some("superseded"));
        assert_eq!(auction_status(&db, 1).as_deref(), Some("pending"));
        // Auction then listing on another item: the auction is superseded.
        assert!(
            db.apply_market_event(&mk_auction(&c, 2, 8), 12, "t3")
                .is_ok()
        );
        assert!(
            db.apply_market_event(&MarketEvent::AuctionActivated { auction_id: 2 }, 13, "t4")
                .is_ok()
        );
        assert_eq!(auction_status(&db, 2).as_deref(), Some("active"));
        assert!(
            db.apply_market_event(&mk_listing(&c, 2, 8), 14, "t5")
                .is_ok()
        );
        assert_eq!(auction_status(&db, 2).as_deref(), Some("superseded"));
        assert_eq!(listing_status(&db, 2).as_deref(), Some("pending"));
        // Activation moves pending -> active; a late activation never revives a superseded row.
        assert!(
            db.apply_market_event(&MarketEvent::ListingActivated { listing_id: 2 }, 15, "t6")
                .is_ok()
        );
        assert_eq!(listing_status(&db, 2).as_deref(), Some("active"));
        assert!(
            db.apply_market_event(&MarketEvent::ListingActivated { listing_id: 1 }, 16, "t7")
                .is_ok()
        );
        assert_eq!(listing_status(&db, 1).as_deref(), Some("superseded"));
        // A different item is untouched by superseding.
        assert!(
            db.apply_market_event(&mk_listing(&c, 3, 9), 17, "t8")
                .is_ok()
        );
        assert!(
            db.apply_market_event(&mk_auction(&c, 3, 10), 18, "t9")
                .is_ok()
        );
        assert_eq!(listing_status(&db, 3).as_deref(), Some("pending"));
        // Pending and active rows are both listed by the API queries.
        let listed = db.list_listings(None, 10).unwrap_or_default();
        assert!(listed.iter().any(|l| l.id == 2 && l.status == "active"));
        assert!(listed.iter().any(|l| l.id == 3 && l.status == "pending"));
        assert!(!listed.iter().any(|l| l.id == 1));
    }

    #[test]
    fn n4_get_collection_finds_collections_beyond_first_500() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        for i in 0..505u32 {
            let id = format!("{i:064x}");
            assert!(
                db.conn
                    .execute(
                        "INSERT INTO collections(id, creator, name, metadata_hash, created_height)
                         VALUES(?1, '', ?2, '', ?3)",
                        params![id, format!("c{i}"), i64::from(i)],
                    )
                    .is_ok()
            );
        }
        let last = format!("{:064x}", 504u32);
        let got = db.get_collection(&last).ok().flatten();
        assert_eq!(got.map(|d| d.collection.name), Some("c504".to_string()));
        assert!(db.get_collection("missing").ok().flatten().is_none());
    }

    #[test]
    fn mint_events_create_items_and_reorg_replay_removes_them() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let coll = hex::encode([0x55; 32]);
        let minter = hex::encode([0xa1; 32]);
        let uri = "ipfs://bafyexample/7.json";
        assert!(
            db.apply_mint_event(
                &MintEvent::CollectionCreated {
                    coll_id: coll.clone(),
                    name: "Imperial Tesserae".to_string(),
                    base_uri: crate::codec::IMPERIAL_BASE_URI.to_string(),
                },
                10,
                "t0",
            )
            .is_ok()
        );
        assert!(
            db.apply_mint_event(
                &MintEvent::Minted {
                    coll_id: coll.clone(),
                    token_id: 7,
                    minter: minter.clone(),
                    price_base: ONE_BBC.to_string(),
                    remaining: 332,
                    metadata_uri: uri.to_string(),
                },
                11,
                "t1",
            )
            .is_ok()
        );
        let item = db.get_item(&coll, 7).ok().flatten();
        assert_eq!(item.as_ref().map(|d| d.item.owner.clone()), Some(minter));
        assert!(
            item.as_ref()
                .is_some_and(|d| d.item.metadata_uri == uri && !d.item.image_url.is_empty())
        );
        let status = db.mint_status("rbbc1qmint").ok();
        assert_eq!(status.as_ref().map(|s| s.minted), Some(1));
        // Rebuild from empty raw events drops mint-derived rows.
        assert!(db.rollback_to_ancestor(None).is_ok());
        assert!(db.get_item(&coll, 7).ok().flatten().is_none());
    }

    #[test]
    fn n1_market_events_create_placeholder_collection_and_item_rows() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let c = coll();
        let seller = hex::encode([0xa1; 32]);
        assert!(
            db.apply_market_event(&mk_listing(&c, 1, 7), 10, "t1")
                .is_ok()
        );
        let colls = db.list_collections(10).unwrap_or_default();
        assert_eq!(colls.len(), 1);
        assert!(
            colls
                .first()
                .is_some_and(|x| x.id == c && x.name.starts_with("Collection "))
        );
        let item = db.get_item(&c, 7).ok().flatten();
        assert_eq!(
            item.as_ref().map(|d| d.item.owner.clone()),
            Some(seller.clone())
        );
        assert!(
            item.as_ref()
                .and_then(|d| d.item.listing.as_ref())
                .is_some_and(|l| l.status == "pending")
        );
        // Sale moves ownership to the buyer.
        let buyer = hex::encode([0xb1; 32]);
        assert!(
            db.apply_market_event(
                &MarketEvent::ItemSold {
                    listing_id: 1,
                    seller: seller.clone(),
                    buyer: buyer.clone(),
                    coll_id: c.clone(),
                    item_id: 7,
                    price_base: "5000000000000000".to_string(),
                    royalty_base: "0".to_string(),
                    fee_base: "0".to_string(),
                    creator: hex::encode([0xcc; 32]),
                },
                11,
                "t2",
            )
            .is_ok()
        );
        let item = db.get_item(&c, 7).ok().flatten();
        assert_eq!(item.map(|d| d.item.owner), Some(buyer));
        let colls = db.list_collections(10).unwrap_or_default();
        assert_eq!(
            colls.first().map(|x| x.creator.clone()),
            Some(hex::encode([0xcc; 32]))
        );
    }

    #[test]
    fn profile_demo_owned_items_listings_and_offers() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        assert!(db.seed_demo_data().is_ok());
        let alice = "b100000000000000000000000000000000000000000000000000000000000001";
        let Ok(profile) = db.get_profile(alice, None) else {
            return;
        };
        assert_eq!(profile.address, alice);
        assert!(profile.summary.nfts_owned >= 4);
        assert!(profile.summary.collections_held >= 4);
        assert!(!profile.owned_items.is_empty());
        assert!(
            profile
                .owned_items
                .iter()
                .any(|it| it.item.listing.is_some())
        );
        assert!(
            profile
                .owned_items
                .iter()
                .any(|it| it.top_offer.is_some() || it.best_collection_offer.is_some())
        );
        assert!(!profile.active_listings.is_empty());
        assert!(profile.active_listings.iter().all(|l| l.seller == alice));
        assert!(!profile.offers_made.is_empty() || !profile.collection_offers_made.is_empty());
        assert!(!profile.offers_received.is_empty());
        assert!(
            profile
                .offers_received
                .iter()
                .all(|o| o.offer.buyer != alice && !o.item_name.is_empty())
        );
        assert!(
            profile
                .offers_made
                .iter()
                .all(|o| !o.item_name.is_empty() && !o.coll_name.is_empty())
        );
        assert!(!profile.collection_offers_received.is_empty());
        assert!(
            profile
                .collection_offers_received
                .iter()
                .all(|o| o.buyer != alice)
        );
        assert_eq!(profile.pending_market_bbc, "2");
        assert_ne!(profile.pending_offers_base, "0");

        let c1 = "1111111111111111111111111111111111111111111111111111111111111111";
        let Ok(filtered) = db.get_profile(alice, Some(c1)) else {
            return;
        };
        assert!(!filtered.owned_items.is_empty());
        assert!(filtered.owned_items.iter().all(|it| it.item.coll_id == c1));
        assert_eq!(filtered.summary.nfts_owned, profile.summary.nfts_owned);

        let unknown = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let Ok(empty) = db.get_profile(unknown, None) else {
            return;
        };
        assert!(empty.owned_items.is_empty());
        assert!(empty.active_listings.is_empty());
        assert!(empty.offers_made.is_empty());
        assert!(empty.offers_received.is_empty());
        assert!(empty.collection_offers_made.is_empty());
        assert!(empty.collection_offers_received.is_empty());
        assert_eq!(empty.summary.nfts_owned, 0);

        let blank = db.get_profile("", None).ok();
        assert!(blank.as_ref().is_some_and(|p| p.owned_items.is_empty()));
    }

    fn item_ids(detail: &CollectionDetailDto) -> Vec<u64> {
        detail.items.iter().map(|it| it.item_id).collect()
    }

    fn bbc_amount(whole: u128) -> String {
        whole.saturating_mul(ONE_BBC).to_string()
    }

    fn half_bbc() -> String {
        (ONE_BBC / 2).to_string()
    }

    fn seed_listed_item(db: &Db, coll: &str, listing_id: u64, item_id: u64, price_base: &str) {
        let seller = hex::encode([0xa1; 32]);
        assert!(db.insert_test_item(coll, item_id, &seller).is_ok());
        assert!(
            db.apply_market_event(
                &MarketEvent::ListingCreated {
                    listing_id,
                    seller,
                    coll_id: coll.to_string(),
                    item_id,
                    price_base: price_base.to_string(),
                },
                10,
                "list",
            )
            .is_ok()
        );
        assert!(
            db.apply_market_event(&MarketEvent::ListingActivated { listing_id }, 11, "act")
                .is_ok()
        );
    }

    #[test]
    fn collection_default_sort_lists_lowest_price_first_then_unlisted() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let c = coll();
        let owner = hex::encode([0xa1; 32]);
        for id in [1u64, 3, 5] {
            assert!(db.insert_test_item(&c, id, &owner).is_ok());
        }
        seed_listed_item(&db, &c, 1, 4, &bbc_amount(10));
        seed_listed_item(&db, &c, 2, 2, &bbc_amount(2));
        seed_listed_item(&db, &c, 3, 6, &half_bbc());
        let detail = db.get_collection(&c).ok().flatten();
        assert_eq!(
            detail.as_ref().map(item_ids),
            Some(vec![6, 2, 4, 1, 3, 5]),
            "listed cheapest-first, then unlisted in item-id order"
        );
        assert_eq!(
            detail.as_ref().map(|d| d.items_sort.as_str()),
            Some("price_asc")
        );
        assert_eq!(detail.as_ref().map(|d| d.items_total), Some(6));
    }

    #[test]
    fn collection_price_sort_compares_base_units_numerically() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let c = coll();
        seed_listed_item(&db, &c, 1, 1, &bbc_amount(100));
        seed_listed_item(&db, &c, 2, 2, &bbc_amount(2));
        seed_listed_item(&db, &c, 3, 3, &bbc_amount(10));
        seed_listed_item(&db, &c, 4, 4, &half_bbc());
        // Lexicographic order of these decimal strings is 10, 100, 2, 0.5 — numeric order is required.
        let prices: Vec<String> = db
            .get_collection(&c)
            .ok()
            .flatten()
            .map(|d| {
                d.items
                    .iter()
                    .filter_map(|it| it.listing.as_ref().map(|l| l.price_bbc.clone()))
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(prices, vec!["0.5", "2", "10", "100"]);
        let ids = db
            .get_collection(&c)
            .ok()
            .flatten()
            .map(|d| item_ids(&d))
            .unwrap_or_default();
        assert_eq!(ids, vec![4, 2, 3, 1]);
    }

    #[test]
    fn collection_pagination_crosses_listed_to_unlisted_boundary() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let c = coll();
        let owner = hex::encode([0xa1; 32]);
        for id in [1u64, 3, 5] {
            assert!(db.insert_test_item(&c, id, &owner).is_ok());
        }
        seed_listed_item(&db, &c, 1, 4, &bbc_amount(10));
        seed_listed_item(&db, &c, 2, 2, &bbc_amount(2));
        seed_listed_item(&db, &c, 3, 6, &half_bbc());

        let page1 = db
            .get_collection_items(&c, CollectionItemSort::PriceAsc, 2, 0)
            .ok()
            .flatten();
        assert_eq!(page1.as_ref().map(item_ids), Some(vec![6, 2]));
        assert_eq!(page1.as_ref().map(|d| d.items_total), Some(6));
        assert_eq!(page1.as_ref().map(|d| d.items_limit), Some(2));
        assert_eq!(page1.as_ref().map(|d| d.items_offset), Some(0));

        let page2 = db
            .get_collection_items(&c, CollectionItemSort::PriceAsc, 2, 2)
            .ok()
            .flatten();
        assert_eq!(
            page2.as_ref().map(item_ids),
            Some(vec![4, 1]),
            "page 2 starts with the last listed NFT and continues into unlisted items"
        );

        let page3 = db
            .get_collection_items(&c, CollectionItemSort::PriceAsc, 2, 4)
            .ok()
            .flatten();
        assert_eq!(page3.as_ref().map(item_ids), Some(vec![3, 5]));
    }

    #[test]
    fn collection_explicit_sort_modes_and_price_ties() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let c = coll();
        let owner = hex::encode([0xa1; 32]);
        assert!(db.insert_test_item(&c, 2, &owner).is_ok());
        seed_listed_item(&db, &c, 1, 3, &bbc_amount(5));
        seed_listed_item(&db, &c, 2, 1, &bbc_amount(5));
        seed_listed_item(&db, &c, 3, 4, &bbc_amount(9));

        let tied = db
            .get_collection_items(&c, CollectionItemSort::PriceAsc, 10, 0)
            .ok()
            .flatten();
        assert_eq!(
            tied.as_ref().map(item_ids),
            Some(vec![1, 3, 4, 2]),
            "equal listing prices keep item-id order"
        );

        let by_id = db
            .get_collection_items(&c, CollectionItemSort::Id, 10, 0)
            .ok()
            .flatten();
        assert_eq!(by_id.as_ref().map(item_ids), Some(vec![1, 2, 3, 4]));
        assert_eq!(by_id.as_ref().map(|d| d.items_sort.as_str()), Some("id"));

        let desc = db
            .get_collection_items(&c, CollectionItemSort::PriceDesc, 10, 0)
            .ok()
            .flatten();
        assert_eq!(desc.as_ref().map(item_ids), Some(vec![4, 1, 3, 2]));
        assert_eq!(
            desc.as_ref().map(|d| d.items_sort.as_str()),
            Some("price_desc")
        );
    }

    #[test]
    fn collection_sort_treats_pending_listings_as_listed_and_auctions_as_unlisted() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let c = coll();
        let owner = hex::encode([0xa1; 32]);
        assert!(db.insert_test_item(&c, 2, &owner).is_ok());
        assert!(db.insert_test_item(&c, 3, &owner).is_ok());
        assert!(
            db.apply_market_event(
                &MarketEvent::ListingCreated {
                    listing_id: 1,
                    seller: owner.clone(),
                    coll_id: c.clone(),
                    item_id: 3,
                    price_base: bbc_amount(2),
                },
                10,
                "pending",
            )
            .is_ok()
        );
        assert!(
            db.apply_market_event(&mk_auction(&c, 1, 1), 11, "auction")
                .is_ok()
        );
        let ids = db
            .get_collection(&c)
            .ok()
            .flatten()
            .map(|d| item_ids(&d))
            .unwrap_or_default();
        assert_eq!(
            ids,
            vec![3, 1, 2],
            "pending listing is featured first; auction-only and unlisted keep item-id order"
        );
    }

    #[test]
    fn collection_item_sort_query_parsing() {
        assert_eq!(
            CollectionItemSort::parse(None),
            Some(CollectionItemSort::PriceAsc)
        );
        assert_eq!(
            CollectionItemSort::parse(Some("")),
            Some(CollectionItemSort::PriceAsc)
        );
        assert_eq!(
            CollectionItemSort::parse(Some("price_asc")),
            Some(CollectionItemSort::PriceAsc)
        );
        assert_eq!(
            CollectionItemSort::parse(Some("id")),
            Some(CollectionItemSort::Id)
        );
        assert_eq!(
            CollectionItemSort::parse(Some("price_desc")),
            Some(CollectionItemSort::PriceDesc)
        );
        assert_eq!(CollectionItemSort::parse(Some("nope")), None);
        assert_eq!(clamp_collection_items_limit(None), MAX_LIST_LIMIT);
        assert_eq!(clamp_collection_items_offset(Some(-3)), 0);
    }

    #[test]
    fn native_transfer_to_market_escrow_activates_pending_listing_and_auction() {
        let mut db = Db::open(":memory:").unwrap();
        let market_bech32 = "bbc1qprvyfjg42js69gmz4pm44apf4shkth3zwvra2x2nedp4na45muecf0aqxr";
        let market_hex = "46c22648aaa50d151b1543bad7a14d617b2ef113983ea8ca9e5a1acfb5a6f99c";
        let other_hex = "bb".repeat(32);
        let seller = "aa".repeat(32);
        let coll = "11".repeat(32);
        db.set_market_contract(market_bech32);

        // Create pending listing #1 for item 31 and pending auction #1 for item 8
        db.apply_market_event(
            &MarketEvent::ListingCreated {
                listing_id: 1,
                seller: seller.clone(),
                coll_id: coll.clone(),
                item_id: 31,
                price_base: "150000000000000000000".to_string(),
            },
            10,
            "tx_list",
        )
        .unwrap();
        db.apply_market_event(
            &MarketEvent::AuctionCreated {
                auction_id: 1,
                seller: seller.clone(),
                coll_id: coll.clone(),
                item_id: 8,
                reserve_base: "5000000000000000000".to_string(),
                min_increment_bps: 500,
                start_height: 10,
                end_height: 100,
            },
            10,
            "tx_auc",
        )
        .unwrap();
        // Also create listing #2 for item 9 and cancel it (non-pending must stay untouched)
        db.apply_market_event(
            &MarketEvent::ListingCreated {
                listing_id: 2,
                seller: seller.clone(),
                coll_id: coll.clone(),
                item_id: 9,
                price_base: "10000000000000000000".to_string(),
            },
            10,
            "tx_list2",
        )
        .unwrap();
        db.apply_market_event(
            &MarketEvent::ListingCancelled { listing_id: 2 },
            11,
            "tx_cancel2",
        )
        .unwrap();

        assert_eq!(listing_status(&db, 1).as_deref(), Some("pending"));
        assert_eq!(listing_status(&db, 2).as_deref(), Some("cancelled"));

        // Transfer item 31 to a NON-escrow address -> listing #1 MUST stay pending
        db.commit_block_range(
            &[IndexedBlock {
                height: 12,
                block_id: "b12".to_string(),
            }],
            &[],
            &[crate::native::NativeNftOp {
                height: 12,
                block_id: "b12".to_string(),
                txid: "tx_non_escrow".to_string(),
                tx_index: 0,
                kind: crate::native::NativeNftKind::Transfer,
                coll_id: coll.clone(),
                item_id: 31,
                from_addr: seller.clone(),
                to_addr: other_hex.clone(),
            }],
            12,
        )
        .unwrap();
        assert_eq!(listing_status(&db, 1).as_deref(), Some("pending"));

        // Transfer items 31, 8, and 9 to market escrow -> listing #1 & auction #1 activate; cancelled listing #2 stays cancelled
        db.commit_block_range(
            &[IndexedBlock {
                height: 13,
                block_id: "b13".to_string(),
            }],
            &[],
            &[
                crate::native::NativeNftOp {
                    height: 13,
                    block_id: "b13".to_string(),
                    txid: "tx_dep31".to_string(),
                    tx_index: 0,
                    kind: crate::native::NativeNftKind::Transfer,
                    coll_id: coll.clone(),
                    item_id: 31,
                    from_addr: other_hex.clone(),
                    to_addr: market_hex.to_string(),
                },
                crate::native::NativeNftOp {
                    height: 13,
                    block_id: "b13".to_string(),
                    txid: "tx_dep8".to_string(),
                    tx_index: 1,
                    kind: crate::native::NativeNftKind::Transfer,
                    coll_id: coll.clone(),
                    item_id: 8,
                    from_addr: seller.clone(),
                    to_addr: market_hex.to_string(),
                },
                crate::native::NativeNftOp {
                    height: 13,
                    block_id: "b13".to_string(),
                    txid: "tx_dep9".to_string(),
                    tx_index: 2,
                    kind: crate::native::NativeNftKind::Transfer,
                    coll_id: coll.clone(),
                    item_id: 9,
                    from_addr: seller.clone(),
                    to_addr: market_hex.to_string(),
                },
            ],
            13,
        )
        .unwrap();

        assert_eq!(listing_status(&db, 1).as_deref(), Some("active"));
        assert_eq!(listing_status(&db, 2).as_deref(), Some("cancelled"));
        let auc_status: String = db
            .conn
            .query_row("SELECT status FROM auctions WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(auc_status, "active");

        // Index schema remains 2 (no rebuild required)
        assert_eq!(db.get_meta("index_schema").as_deref(), Some("2"));
    }

    #[test]
    fn list_collections_sorts_by_total_volume_desc_numeric() {
        let db = Db::open(":memory:").unwrap();
        let low = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let high = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let mid = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
        let tie_a = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
        let tie_b = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
        for (id, height, name) in [
            (low, 10i64, "Low Volume"),
            (high, 20, "High Volume"),
            (mid, 30, "Mid Volume"),
            (tie_a, 40, "Tie A"),
            (tie_b, 50, "Tie B"),
        ] {
            db.conn
                .execute(
                    "INSERT INTO collections(id, creator, name, metadata_hash, created_height)
                     VALUES(?1, 'aa', ?2, '', ?3)",
                    params![id, name, height],
                )
                .unwrap();
        }
        db.insert_test_item(low, 1, "aa").unwrap();
        db.insert_test_item(high, 1, "aa").unwrap();
        db.insert_test_item(mid, 1, "aa").unwrap();
        db.insert_test_item(tie_a, 1, "aa").unwrap();
        db.insert_test_item(tie_a, 2, "aa").unwrap();
        db.insert_test_item(tie_b, 1, "aa").unwrap();

        // 9 BBC vs 10 BBC must not sort lexicographically ("9..." > "10...").
        let nine = (9u128.saturating_mul(ONE_BBC)).to_string();
        let ten = (10u128.saturating_mul(ONE_BBC)).to_string();
        let two = (2u128.saturating_mul(ONE_BBC)).to_string();
        for (coll, amount, txid) in [
            (low, nine.as_str(), "t-low"),
            (high, ten.as_str(), "t-high"),
            (mid, two.as_str(), "t-mid"),
            (tie_a, two.as_str(), "t-tie-a"),
            (tie_b, two.as_str(), "t-tie-b"),
        ] {
            db.conn
                .execute(
                    "INSERT INTO activity(event_type, coll_id, item_id, from_addr, to_addr, amount_base, block_height, txid)
                     VALUES('Sale', ?1, '1', 'aa', 'bb', ?2, 11, ?3)",
                    params![coll, amount, txid],
                )
                .unwrap();
        }

        let listed = db.list_collections(100).unwrap();
        let ids: Vec<&str> = listed.iter().map(|c| c.id.as_str()).collect();
        // Volume desc, then items_count desc, then created_height asc.
        assert_eq!(ids, vec![high, low, tie_a, mid, tie_b]);
        assert_eq!(listed[0].volume_base, ten);
        assert_eq!(listed[1].volume_base, nine);
        // Numeric check: 10e18 > 9e18 even though "9..." > "10..." as strings.
        assert!(
            parse_base_or_zero(&listed[0].volume_base) > parse_base_or_zero(&listed[1].volume_base)
        );
        assert!(listed[1].volume_base.as_str() > listed[0].volume_base.as_str());
    }

    #[test]
    fn imperial_bio_overlays_existing_rows_until_customized() {
        let db = Db::open(":memory:").unwrap();
        let coll = crate::profile::IMPERIAL_COLLECTION_ID;
        db.conn
            .execute(
                "INSERT INTO collections(id, creator, name, description, metadata_hash, created_height)
                 VALUES(?1, 'aa', 'Imperial Tesserae', 'old short bio', '', 1)",
                params![coll],
            )
            .unwrap();
        let before = db.get_collection(coll).unwrap().unwrap();
        assert_eq!(before.collection.description, crate::profile::IMPERIAL_BIO);
        assert_eq!(
            before.collection.banner_url,
            crate::profile::IMPERIAL_BANNER_PATH
        );
        assert!(before.collection.imperial);

        db.save_collection_profile(
            coll,
            &CollectionProfileWrite {
                description: "Creator bio override".to_string(),
                claimed_at: 10,
                claimed_by: "aa".to_string(),
                updated_at: 10,
                ..CollectionProfileWrite::default()
            },
        )
        .unwrap();
        let after = db.get_collection(coll).unwrap().unwrap();
        assert_eq!(after.collection.description, "Creator bio override");
        assert!(after.collection.claimed);
        assert_eq!(
            after.collection.banner_url,
            crate::profile::IMPERIAL_BANNER_PATH
        );
    }

    #[test]
    fn expired_offers_are_excluded_from_active_counts() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let c = coll();
        let owner = hex::encode([0xa1; 32]);
        let buyer = hex::encode([0xb2; 32]);
        assert!(db.insert_test_item(&c, 7, &owner).is_ok());
        assert!(db.set_meta("indexed_height", "100").is_ok());
        assert!(
            db.apply_market_event(
                &MarketEvent::OfferMade {
                    offer_id: 1,
                    buyer: buyer.clone(),
                    coll_id: c.clone(),
                    item_id: 7,
                    amount_base: "1000".to_string(),
                    expires_at: 50,
                },
                10,
                "offer-expired",
            )
            .is_ok()
        );
        assert!(
            db.apply_market_event(
                &MarketEvent::OfferMade {
                    offer_id: 2,
                    buyer,
                    coll_id: c.clone(),
                    item_id: 7,
                    amount_base: "2000".to_string(),
                    expires_at: 150,
                },
                11,
                "offer-live",
            )
            .is_ok()
        );
        let active = db.list_offers(Some(&c), Some(7), 10).unwrap_or_default();
        assert_eq!(active.len(), 1);
        assert_eq!(active.first().map(|o| o.id), Some(2));
        let expired = db
            .list_expired_offers(Some(&c), Some(7), 10)
            .unwrap_or_default();
        assert_eq!(expired.len(), 1);
        assert_eq!(expired.first().map(|o| o.status.as_str()), Some("expired"));
        let stats = db.get_stats().ok();
        assert_eq!(stats.map(|s| s.active_offers), Some(1));
        let detail = db.get_item(&c, 7).ok().flatten();
        assert_eq!(detail.as_ref().map(|d| d.offers.len()), Some(1));
        assert_eq!(detail.as_ref().map(|d| d.expired_offers.len()), Some(1));
    }

    #[test]
    fn listings_include_image_url_from_item_media() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        let c = coll();
        let seller = hex::encode([0xa1; 32]);
        assert!(db.insert_test_item(&c, 7, &seller).is_ok());
        assert!(
            db.apply_resolved_metadata(
                &c,
                7,
                "Painted item",
                "[]",
                "ipfs://bafyimage/7.jpg",
                "ipfs://bafyimage/7-preview.jpg",
            )
            .is_ok()
        );
        assert!(
            db.apply_market_event(
                &MarketEvent::ListingCreated {
                    listing_id: 1,
                    seller,
                    coll_id: c.clone(),
                    item_id: 7,
                    price_base: "5000000000000000".to_string(),
                },
                10,
                "list-1",
            )
            .is_ok()
        );
        let listings = db.list_listings(Some(&c), 10).unwrap_or_default();
        assert_eq!(
            listings.first().map(|l| l.image_url.as_str()),
            Some("/api/v1/ipfs/bafyimage/7-preview.jpg")
        );
    }

    #[test]
    fn activity_pagination_and_event_filter() {
        let Ok(db) = Db::open(":memory:") else {
            return;
        };
        assert!(db.seed_demo_data().is_ok());
        let first = db
            .list_activity_filtered(None, None, None, None, None, 3)
            .unwrap_or_default();
        assert_eq!(first.len(), 3);
        let before = first.last().map(|a| a.id);
        let next = db
            .list_activity_filtered(None, None, None, None, before, 3)
            .unwrap_or_default();
        assert!(!next.is_empty());
        assert!(next.iter().all(|a| Some(a.id) < before));
        let sales = db
            .list_activity_filtered(None, None, Some("Sale"), None, None, 20)
            .unwrap_or_default();
        assert!(sales.iter().all(|a| a.event_type == "Sale"));
        assert!(!sales.is_empty());
    }
}
