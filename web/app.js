"use strict";

const state = {
  health: null,
  stats: null,
  collections: [],
  listings: [],
  auctions: [],
  activity: [],
  walletAddress: localStorage.getItem("bbc_wallet_addr") || "",
  walletPublicKey: localStorage.getItem("bbc_wallet_pubkey") || "",
  searchQuery: "",
  mintStatus: null,
  items: [],
  profileTab: "collected",
  profileCollection: "",
  profileSearch: "",
  profileSort: "recent",
  profileAddress: "",
};

function esc(s) {
  return String(s ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function shortHex(h) {
  const s = String(h || "");
  if (s.length <= 14) return s;
  return s.slice(0, 8) + "..." + s.slice(-6);
}

function blocksToEta(blocks) {
  const mins = Math.max(0, Math.round((Number(blocks) * 30) / 60));
  if (mins < 60) return mins + "m (" + blocks + " blk)";
  const hrs = Math.floor(mins / 60);
  const rem = mins % 60;
  return hrs + "h " + rem + "m (" + blocks + " blk)";
}

const BECH32_CHARSET = "qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const BECH32M_CONST = 0x2bc830a3;

function bech32Polymod(values) {
  const GEN = [0x3b6a57b2, 0x26508e6d, 0x1ea119fa, 0x3d4233dd, 0x2a1462b3];
  let chk = 1;
  for (const v of values) {
    const b = chk >>> 25;
    chk = ((chk & 0x1ffffff) << 5) ^ v;
    for (let i = 0; i < 5; i++) {
      if ((b >>> i) & 1) chk ^= GEN[i];
    }
  }
  return chk >>> 0;
}

function bech32HrpExpand(hrp) {
  const out = [];
  for (let i = 0; i < hrp.length; i++) out.push(hrp.charCodeAt(i) >>> 5);
  out.push(0);
  for (let i = 0; i < hrp.length; i++) out.push(hrp.charCodeAt(i) & 31);
  return out;
}

function convertBits(data, fromBits, toBits, pad) {
  let acc = 0;
  let bits = 0;
  const ret = [];
  const maxv = (1 << toBits) - 1;
  for (const value of data) {
    acc = (acc << fromBits) | value;
    bits += fromBits;
    while (bits >= toBits) {
      bits -= toBits;
      ret.push((acc >>> bits) & maxv);
    }
  }
  if (pad) {
    if (bits) ret.push((acc << (toBits - bits)) & maxv);
  } else if (bits >= fromBits || ((acc << (toBits - bits)) & maxv)) {
    return null;
  }
  return ret;
}

function decodeBbcAddress(addr) {
  const raw = String(addr || "").trim();
  if (!raw) return "";
  if (/^[0-9a-fA-F]{64}$/.test(raw)) return raw.toLowerCase();
  if (raw !== raw.toLowerCase() && raw !== raw.toUpperCase()) return "";
  const lower = raw.toLowerCase();
  const sep = lower.lastIndexOf("1");
  if (sep < 1) return "";
  const hrp = lower.slice(0, sep);
  if (hrp !== "bbc" && hrp !== "tbbc" && hrp !== "rbbc") return "";
  const rest = lower.slice(sep + 1);
  const values = [];
  for (let i = 0; i < rest.length; i++) {
    const idx = BECH32_CHARSET.indexOf(rest[i]);
    if (idx < 0) return "";
    values.push(idx);
  }
  if (values.length < 6) return "";
  const chk = bech32Polymod(bech32HrpExpand(hrp).concat(values));
  if (chk !== BECH32M_CONST) return "";
  const payload = values.slice(0, -6);
  const bytes = convertBits(payload, 5, 8, false);
  if (!bytes || bytes.length !== 33 || bytes[0] !== 0) return "";
  return bytes
    .slice(1)
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

function encodeBbcAddress(hexId, hrp) {
  const hex = String(hexId || "").trim().toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(hex)) return "";
  const prefix = hrp || "bbc";
  const bytes = [0];
  for (let i = 0; i < 64; i += 2) bytes.push(parseInt(hex.slice(i, i + 2), 16));
  const data = convertBits(bytes, 8, 5, true);
  if (!data) return "";
  const values = bech32HrpExpand(prefix).concat(data).concat([0, 0, 0, 0, 0, 0]);
  const pm = (bech32Polymod(values) ^ BECH32M_CONST) >>> 0;
  let out = prefix + "1";
  for (const v of data) out += BECH32_CHARSET[v];
  for (let i = 0; i < 6; i++) out += BECH32_CHARSET[(pm >>> (5 * (5 - i))) & 31];
  return out;
}

function canonicalAddr(addr) {
  const decoded = decodeBbcAddress(addr);
  if (decoded) return decoded;
  return String(addr || "").trim().toLowerCase();
}

function displayAddr(addr) {
  const hex = canonicalAddr(addr);
  if (/^[0-9a-f]{64}$/.test(hex)) return encodeBbcAddress(hex, "bbc") || String(addr || "");
  return String(addr || "");
}

function walletOwns(owner) {
  const w = canonicalAddr(state.walletAddress);
  const o = canonicalAddr(owner);
  return Boolean(w && o && w === o);
}

function offerExpiryHeight(days, hours) {
  const d = Math.max(0, Number(days) || 0);
  const h = Math.max(0, Number(hours) || 0);
  const blocks = Math.round(d * 2880 + h * 120);
  const clamped = Math.min(86400, Math.max(1, blocks || 2880));
  return (state.health?.indexed_height || 24850) + clamped;
}

function sortOffersDesc(offers, key) {
  return (offers || []).slice().sort((a, b) => {
    try {
      const d = BigInt(b[key] || "0") - BigInt(a[key] || "0");
      if (d > 0n) return 1;
      if (d < 0n) return -1;
    } catch (e) {}
    return Number(b.id || 0) - Number(a.id || 0);
  });
}

function showOfferFormModal(title, fieldsHtml, onSubmit) {
  openModal(
    title,
    '<div class="form-grid">' +
      fieldsHtml +
      '<div style="display:flex;gap:10px;margin-top:8px">' +
      '<button class="btn-primary" id="offer-form-submit">Continue</button>' +
      '<button class="btn-secondary" id="offer-form-cancel">Cancel</button>' +
      "</div></div>"
  );
  document.getElementById("offer-form-cancel").onclick = closeModal;
  document.getElementById("offer-form-submit").onclick = onSubmit;
}

async function encodeTransferTo(collId, itemId, toAddr) {
  const rawTo = String(toAddr || "").trim();
  const hexTo = /^[0-9a-fA-F]{64}$/.test(rawTo) ? rawTo.toLowerCase() : decodeBbcAddress(rawTo);
  if (!hexTo) throw new Error("Escrow contract address is unavailable or invalid.");
  return apiPost("/api/v1/tx/encode/transfer-nft", {
    coll_id: collId,
    item_id: Number(itemId),
    to: hexTo,
    amount: "1",
  });
}

function readLeUintHex(hex) {
  let v = 0n;
  for (let i = hex.length - 2; i >= 0; i -= 2) {
    v = (v << 8n) | BigInt("0x" + hex.slice(i, i + 2));
  }
  return v.toString();
}

async function openStep2DepositModal(collId, itemId, escrowAddr, title, opts = {}) {
  if (!escrowAddr) {
    alert("Escrow contract address is not configured yet.");
    return;
  }
  const enc = await encodeTransferTo(collId, itemId, escrowAddr);
  showTxPayloadModal(title || "Step 2/2: Deposit NFT to Escrow", enc, {
    buttonLabel: "Sign & Deposit NFT with Blazar Extension",
    ...opts,
  });
}

function bbcToBase(bbcStr) {
  const raw = String(bbcStr || "0").trim();
  if (!/^\d+(\.\d{0,18})?$/.test(raw)) return null;
  const parts = raw.split(".");
  const whole = BigInt(parts[0] || "0");
  const fracStr = (parts[1] || "").padEnd(18, "0").slice(0, 18);
  const frac = BigInt(fracStr || "0");
  return (whole * 1000000000000000000n + frac).toString();
}

function itemArtSrc(item) {
  const preview = item && item.preview_url ? String(item.preview_url) : "";
  if (preview.startsWith("/api/v1/ipfs/") || preview.startsWith("data:") || preview.startsWith("blob:") || preview.startsWith("https://")) return preview;
  const url = item && item.image_url ? String(item.image_url) : "";
  if (url.startsWith("/api/v1/ipfs/") || url.startsWith("data:") || url.startsWith("blob:") || url.startsWith("https://")) return url;
  return makeArtDataUri(item && (item.art_seed || item.coll_id), (item && (item.item_name || item.name)) || "BBC");
}

function artImgTag(item, alt) {
  const fallback = makeArtDataUri(item && (item.art_seed || item.coll_id), alt || "BBC");
  const src = itemArtSrc(item);
  return (
    '<img src="' + esc(src) + '" alt="' + esc(alt || "BBC") +
    '" loading="lazy" decoding="async" data-fallback="' + esc(fallback) + '" />'
  );
}

function bindArtFallbacks(root) {
  root.querySelectorAll("img[data-fallback]").forEach((img) => {
    img.addEventListener("error", () => {
      if (img.dataset.fallback) {
        const next = img.dataset.fallback;
        img.dataset.fallback = "";
        img.src = next;
      }
    });
  });
}

function makeArtDataUri(seed, label) {
  let h = 2166136261;
  const s = String(seed || "bbc");
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  const palettes = [
    ["#0f2c59", "#2081e2", "#6ec1ff"],
    ["#231942", "#6f42c1", "#be95c4"],
    ["#3b1f0b", "#d97706", "#fcd34d"],
    ["#063a2b", "#10b981", "#6ee7b7"],
    ["#1e293b", "#38bdf8", "#818cf8"],
  ];
  const p = palettes[Math.abs(h) % palettes.length];
  const r1 = 40 + (Math.abs(h >> 4) % 90);
  const r2 = 30 + (Math.abs(h >> 8) % 70);
  const safeLabel = String(label || "BBC").replace(/[<>&"']/g, "").slice(0, 18);
  const svg =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 400">' +
    '<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">' +
    '<stop offset="0%" stop-color="' + p[0] + '"/>' +
    '<stop offset="55%" stop-color="' + p[1] + '"/>' +
    '<stop offset="100%" stop-color="' + p[2] + '"/>' +
    "</linearGradient></defs>" +
    '<rect width="400" height="400" fill="url(#g)"/>' +
    '<circle cx="140" cy="145" r="' + r1 + '" fill="#ffffff" fill-opacity="0.14"/>' +
    '<polygon points="200,70 310,200 200,330 90,200" fill="none" stroke="#ffffff" stroke-opacity="0.35" stroke-width="4"/>' +
    '<circle cx="265" cy="255" r="' + r2 + '" fill="#04111d" fill-opacity="0.22"/>' +
    '<text x="24" y="366" fill="#ffffff" fill-opacity="0.92" font-family="ui-monospace,monospace" font-size="18" font-weight="700">' +
    safeLabel +
    "</text></svg>";
  return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
}

async function apiGet(path) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 15000);
  let res;
  try {
    res = await fetch(path, { signal: ctrl.signal });
  } catch (e) {
    clearTimeout(timer);
    throw new Error(e && e.name === "AbortError" ? "Request timed out" : "Failed to fetch");
  }
  clearTimeout(timer);
  if (!res.ok) {
    let msg = "HTTP " + res.status;
    try {
      const data = await res.json();
      if (data && data.error) msg = data.error;
    } catch (e) {
      // Keep the HTTP status if the body is not JSON.
    }
    throw new Error(msg);
  }
  return res.json();
}

async function apiPost(path, payload) {
  const res = await fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || "HTTP " + res.status);
  return data;
}

let modalReturnFocus = null;

function openModal(title, html) {
  modalReturnFocus = document.activeElement;
  document.getElementById("modal-title").textContent = title;
  document.getElementById("modal-body").innerHTML = html;
  const backdrop = document.getElementById("modal-backdrop");
  backdrop.classList.remove("hidden");
  const focusable = backdrop.querySelector("button, [href], input, select, textarea");
  if (focusable) focusable.focus();
}

function closeModal() {
  cancelBridgeConnect();
  document.getElementById("modal-backdrop").classList.add("hidden");
  const card = document.querySelector("#modal-backdrop .modal-card");
  if (card) card.classList.remove("wide");
  if (modalReturnFocus && typeof modalReturnFocus.focus === "function") modalReturnFocus.focus();
}

function txSummaryHtml(encoded, opts) {
  const summary = (opts && opts.summary) || {};
  const rows = [];
  if (summary.item) rows.push("<div><strong>Item</strong> " + esc(summary.item) + "</div>");
  if (summary.price) rows.push("<div><strong>Price</strong> " + esc(formatBbc(summary.price)) + " BBC</div>");
  if (summary.royalty) rows.push("<div><strong>Royalty</strong> " + esc(summary.royalty) + "</div>");
  if (summary.fee) rows.push("<div><strong>Protocol fee</strong> " + esc(summary.fee) + "</div>");
  if (summary.deposit) rows.push("<div><strong>Storage deposit</strong> " + esc(summary.deposit) + "</div>");
  if (summary.proceeds) rows.push("<div><strong>Seller proceeds</strong> " + esc(summary.proceeds) + "</div>");
  if (encoded && encoded.value_base) rows.push("<div><strong>Value</strong> " + esc(formatBbc(String(Number(encoded.value_base) / 1e18))) + " BBC</div>");
  if (!rows.length) return "";
  return '<div class="tx-summary panel">' + rows.join("") + "</div>";
}

function showTxPayloadModal(title, encoded, opts = {}) {
  const jsonText = JSON.stringify(encoded, null, 2);
  const extPanel = extensionTxPanelHtml(encoded, opts);
  const prevBanner = opts && opts.prevStepBanner
    ? '<div class="ext-tx-result" style="margin-bottom:12px">' + esc(opts.prevStepBanner) + "</div>"
    : "";
  const rawBlock = extPanel
    ? '<details class="tx-advanced"><summary>Advanced: unsigned JSON</summary><pre class="code-block" id="tx-json-pre">' + esc(jsonText) + "</pre></details>"
    : '<p style="margin-top:0;color:var(--text-muted);font-size:0.9rem">' +
      esc(encoded.note || "Unsigned BBC transaction payload") +
      "</p>" +
      '<pre class="code-block" id="tx-json-pre">' + esc(jsonText) + "</pre>";
  openModal(
    title,
    prevBanner +
      txSummaryHtml(encoded, opts) +
      extPanel +
      (extPanel ? '<h4 class="tx-fallback-head">Unsigned payload (fallback)</h4>' : "") +
      rawBlock +
      '<p id="tx-modal-error" class="inline-error hidden"></p>' +
      '<div style="display:flex;gap:10px;margin-top:14px">' +
      '<button class="btn-primary" id="copy-tx-btn">Copy Payload JSON</button>' +
      '<button class="btn-secondary" id="close-tx-btn">Done</button>' +
      "</div>"
  );
  document.getElementById("copy-tx-btn").onclick = () => {
    copyWithFeedback(document.getElementById("copy-tx-btn"), jsonText, "Copied!");
  };
  document.getElementById("close-tx-btn").onclick = closeModal;
  bindExtensionTxPanel(encoded, opts);
}

const TX_STORE_KEY = "bbc_pending_txs";
let txPollTimer = 0;

function loadPendingTxs() {
  try {
    return JSON.parse(localStorage.getItem(TX_STORE_KEY) || "[]");
  } catch (e) {
    return [];
  }
}

function savePendingTxs(rows) {
  localStorage.setItem(TX_STORE_KEY, JSON.stringify(rows.slice(-12)));
}

function rememberPendingTx(entry) {
  const rows = loadPendingTxs().filter((r) => r.txid !== entry.txid);
  rows.push(entry);
  savePendingTxs(rows);
}

function txStatusLabel(st) {
  const need = Number((st && st.recommended_confirmations) || 120);
  const conf = Number((st && st.confirmations) || 0);
  if (st && st.failed) return "Failed";
  if (conf >= need) return "Final";
  if (conf > 0) return "Included (" + conf + "/" + need + ")";
  return "Submitted";
}

async function pollTxStatus(txid, onUpdate) {
  if (!txid) return null;
  try {
    const st = await apiGet("/api/v1/chain/tx/" + encodeURIComponent(txid));
    if (typeof onUpdate === "function") onUpdate(st);
    return st;
  } catch (e) {
    if (typeof onUpdate === "function") onUpdate({ txid, confirmations: 0, error: e.message });
    return null;
  }
}

function startTxPolling(txid, resultEl) {
  if (txPollTimer) clearInterval(txPollTimer);
  const tick = async () => {
    if (document.hidden) return;
    const st = await pollTxStatus(txid, (status) => {
      if (!resultEl) return;
      const label = txStatusLabel(status);
      resultEl.innerHTML =
        '<div class="tx-progress"><span class="pill ' + (label === "Final" ? "ok" : "warn") + '">' + esc(label) + "</span> " +
        (txid ? '<a href="' + esc(explorerTxUrl(txid)) + '" target="_blank" rel="noopener noreferrer">Explorer</a>' : "") +
        "</div>";
    });
    if (st && (st.final || Number(st.confirmations || 0) >= 120 || st.failed)) {
      clearInterval(txPollTimer);
      txPollTimer = 0;
      refreshMarketplaceView();
    }
  };
  tick();
  txPollTimer = setInterval(tick, 15000);
}

async function waitForIndexedState(checkFn, timeoutMs) {
  const start = Date.now();
  while (Date.now() - start < (timeoutMs || 180000)) {
    try {
      if (await checkFn()) return true;
    } catch (e) {}
    await new Promise((r) => setTimeout(r, 10000));
  }
  return false;
}

// ---------------------------------------------------------------------------
// Blazar Wallet Dapp Bridge (local, http://127.0.0.1:47371)
//
// Wire format (Blazar Wallet crates/blazar-core/src/http.rs + sdk/eip1193.js):
//   POST /api/dapp/request  { origin, chain, method, params_json }
//     -> 200 { ok: true, data: { id, origin, chain, method, params_json, status, result_json, created_unix } }
//     -> error { ok: false, error: { code, message }, extra } (a site not on the
//        allowlist is refused with no CORS header, so the browser only sees a failed fetch)
//   GET /api/dapp/{id} -> { ok: true, data: { ..., status: "pending" | "approved" | "rejected", result_json } }
//     approved result_json = '{"address":"bbc1q..."}', rejected = '{"error":"rejected"}'
//   "chain" is the wallet's kebab-case Chain enum: "bbc-mainnet" for BBC mainnet.
// The wallet trusts the browser's Origin header, not the body's origin field.
// The bridge only shares the account address; it does not sign transactions.
// ---------------------------------------------------------------------------
const BLAZAR_BRIDGE = "http://127.0.0.1:47371";
const BLAZAR_BRIDGE_CHAIN = "bbc-mainnet";
const BLAZAR_CONNECT_TIMEOUT_MS = 60000;
const BLAZAR_POLL_MS = 800;
let bridgeConnect = null;

function walletMode() {
  const m = localStorage.getItem("bbc_wallet_mode") || "";
  // "blazar-wallet" is the legacy name written by the first Desktop Dapp Bridge release.
  if (m === "blazar-wallet") return "desktop-bridge";
  return m;
}

function walletModeLabel(mode) {
  if (mode === "extension") return "Blazar Extension";
  if (mode === "desktop-bridge") return "Blazar Desktop Wallet";
  return "View-only";
}

function isBbcMainnetAddress(addr) {
  return /^bbc1q[02-9ac-hj-np-z]{6,90}$/.test(String(addr || ""));
}

function isProfileLookupAddress(addr) {
  const s = String(addr || "").trim();
  if (/^[0-9a-fA-F]{64}$/.test(s)) return true;
  return /^(bbc1|tbbc1|rbbc1)[qpzry9x8gf2tvdw0s3jn54khce6mua7l]{6,90}$/.test(s.toLowerCase());
}

function profileHref(addr) {
  const s = displayAddr(addr) || String(addr || "").trim();
  return s ? "#/profile/" + encodeURIComponent(s) : "#/profile";
}

function parseProfileRoute(hash) {
  const h = String(hash || "");
  if (h === "#/profile" || h === "#profile") return { match: true, address: "" };
  if (h.startsWith("#/profile/")) return { match: true, address: decodeURIComponent(h.slice("#/profile/".length)) };
  if (h.startsWith("#profile/")) return { match: true, address: decodeURIComponent(h.slice("#profile/".length)) };
  if (h.startsWith("#account/")) return { match: true, address: decodeURIComponent(h.slice("#account/".length)) };
  return { match: false, address: "" };
}

function explorerAddressUrl(addr) {
  const base = String((state.mintStatus && state.mintStatus.explorer_base_url) || "https://explorer.blazarforce.net").replace(/\/$/, "");
  return base + "/#/address/" + encodeURIComponent(addr);
}

async function copyText(value) {
  const text = String(value || "");
  if (navigator.clipboard && navigator.clipboard.writeText) {
    await navigator.clipboard.writeText(text);
    return;
  }
  const ta = document.createElement("textarea");
  ta.value = text;
  document.body.appendChild(ta);
  ta.select();
  document.execCommand("copy");
  ta.remove();
}

async function copyWithFeedback(btn, value, okLabel) {
  const original = btn ? btn.textContent : "";
  try {
    await copyText(value);
    if (btn) btn.textContent = okLabel || "Copied!";
  } catch (e) {
    if (btn) btn.textContent = "Copy failed";
  }
  if (btn) setTimeout(() => { btn.textContent = original; }, 1600);
}

function formatBbc(value) {
  const raw = String(value ?? "").trim();
  if (!raw || raw === "Unlisted" || raw === "Owned" || raw === "Minted") return raw;
  const n = Number(raw);
  if (!Number.isFinite(n)) return raw;
  const formatted = n.toLocaleString("en-US", { maximumFractionDigits: 6 });
  return formatted;
}

function formatConfirmations(count, need) {
  const n = Number(count || 0);
  const req = Number(need || 120);
  if (n >= req) return "Final";
  return n + " / " + req + " confirmations";
}

function relativeTimeFromBlock(blockHeight) {
  const head = Number((state.health && state.health.indexed_height) || 0);
  const height = Number(blockHeight || 0);
  if (!head || !height) return "block #" + height;
  const blocks = Math.max(0, head - height);
  const secs = blocks * 30;
  if (secs < 60) return "just now";
  if (secs < 3600) return Math.round(secs / 60) + "m ago";
  if (secs < 86400) return Math.round(secs / 3600) + "h ago";
  return Math.round(secs / 86400) + "d ago";
}

function eventLabel(type) {
  const map = {
    Sale: "Sale",
    AuctionSale: "Auction sale",
    OfferSale: "Offer accepted",
    CollectionOfferSale: "Collection offer accepted",
    CollectionOffer: "Collection offer",
    Offer: "Offer",
    Transfer: "Transfer",
    Mint: "Mint",
    List: "Listed",
    ListingCreated: "Listing created",
    ListingCancelled: "Listing cancelled",
    Bid: "Bid",
  };
  return map[type] || String(type || "Event");
}

function explorerTxUrl(txid) {
  const base = String((state.mintStatus && state.mintStatus.explorer_base_url) || "https://explorer.blazarforce.net").replace(/\/$/, "");
  return base + "/#/tx/" + encodeURIComponent(txid);
}

function addrHtml(addr) {
  const shown = displayAddr(addr);
  if (!shown) return "—";
  return '<a href="' + esc(profileHref(addr)) + '" class="mono" style="color:var(--accent)">' + esc(shortHex(shown)) + "</a>";
}

function isValidWalletAddress(addr) {
  return Boolean(decodeBbcAddress(addr));
}

function refreshCurrentView() {
  updateWalletButton();
  if (typeof route === "function") route();
}

function itemCardSrc(item) {
  if (item && item.preview_url) return item.preview_url;
  return itemArtSrc(item);
}

function cancelBridgeConnect() {
  if (bridgeConnect) {
    bridgeConnect.cancelled = true;
    bridgeConnect = null;
  }
}

function bridgeSleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function bridgeSetStatus(text, kind) {
  const el = document.getElementById("bridge-status");
  if (!el) return;
  el.textContent = text;
  el.className = "wallet-status" + (kind ? " " + kind : "");
}

function bridgeAllowlistHint() {
  return (
    "Open Blazar Wallet, go to Connect, then Allowed sites, add " +
    window.location.origin +
    ", and retry. Also make sure Blazar Wallet is open on this computer."
  );
}

async function bridgeJson(res) {
  try {
    return await res.json();
  } catch (e) {
    return null;
  }
}

async function connectBlazarWallet() {
  cancelBridgeConnect();
  const session = { cancelled: false };
  bridgeConnect = session;
  const btn = document.getElementById("bridge-connect-btn");
  const cancelBtn = document.getElementById("bridge-cancel-btn");
  if (btn) btn.disabled = true;
  if (cancelBtn) cancelBtn.classList.remove("hidden");
  bridgeSetStatus("Contacting Blazar Wallet\u2026", "");

  const finish = () => {
    if (bridgeConnect === session) bridgeConnect = null;
    const b = document.getElementById("bridge-connect-btn");
    const c = document.getElementById("bridge-cancel-btn");
    if (b) b.disabled = false;
    if (c) c.classList.add("hidden");
  };
  const failWith = (text) => {
    if (session.cancelled) return;
    bridgeSetStatus(text, "error");
    finish();
  };

  let id = "";
  try {
    const res = await fetch(BLAZAR_BRIDGE + "/api/dapp/request", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        origin: window.location.origin,
        chain: BLAZAR_BRIDGE_CHAIN,
        method: "bbc_connect",
        params_json: "[]",
      }),
    });
    const body = await bridgeJson(res);
    if (session.cancelled) return;
    if (!res.ok || !body || body.ok !== true || !body.data || !body.data.id) {
      const msg = body && body.error && body.error.message ? String(body.error.message) : "";
      failWith(
        "Blazar Wallet did not accept the connection request" +
          (msg ? " (" + msg + ")" : "") +
          ". " +
          bridgeAllowlistHint()
      );
      return;
    }
    id = String(body.data.id);
  } catch (e) {
    if (session.cancelled) return;
    failWith("Could not reach Blazar Wallet at " + BLAZAR_BRIDGE + ". " + bridgeAllowlistHint());
    return;
  }

  bridgeSetStatus("Waiting for approval in Blazar Wallet\u2026", "waiting");
  const deadline = Date.now() + BLAZAR_CONNECT_TIMEOUT_MS;
  while (Date.now() < deadline) {
    await bridgeSleep(BLAZAR_POLL_MS);
    if (session.cancelled) return;
    let body = null;
    try {
      const res = await fetch(BLAZAR_BRIDGE + "/api/dapp/" + encodeURIComponent(id));
      body = await bridgeJson(res);
      if (session.cancelled) return;
      if (res.status === 404) {
        failWith("Blazar Wallet no longer has this connection request. Please retry.");
        return;
      }
    } catch (e) {
      if (session.cancelled) return;
      failWith("Lost contact with Blazar Wallet. " + bridgeAllowlistHint());
      return;
    }
    const data = body && body.ok === true ? body.data : null;
    if (!data) continue;
    if (data.status === "approved") {
      let address = "";
      try {
        const parsed = JSON.parse(data.result_json || "{}");
        address = String(parsed.address || "").trim();
      } catch (e) {
        address = "";
      }
      if (!isBbcMainnetAddress(address)) {
        failWith(
          "Blazar Wallet approved the request but did not return a BBC mainnet address (bbc1q\u2026). Make sure the wallet is unlocked and has a BBC account."
        );
        return;
      }
      state.walletAddress = address;
      localStorage.setItem("bbc_wallet_addr", address);
      localStorage.setItem("bbc_wallet_mode", "desktop-bridge");
      localStorage.removeItem("bbc_wallet_chain_id");
      detachExtensionListeners();
      finish();
      updateWalletButton();
      closeModal();
      refreshProfileIfOpen();
      return;
    }
    if (data.status === "rejected") {
      failWith("The connection request was rejected in Blazar Wallet.");
      return;
    }
  }
  failWith("Timed out waiting for approval in Blazar Wallet (60 seconds). Please retry.");
}

function refreshProfileIfOpen() {
  refreshCurrentView();
}

function updateWalletButton() {
  const btn = document.getElementById("wallet-btn");
  if (!state.walletAddress) {
    btn.textContent = "Connect Wallet";
    btn.title = "Connect the Blazar Extension, Blazar Desktop Wallet, or paste a BBC address";
    return;
  }
  const mode = walletMode();
  const connected = mode === "extension" || mode === "desktop-bridge";
  btn.textContent = "";
  if (connected) btn.appendChild(document.createTextNode("\u25cf "));
  btn.appendChild(document.createTextNode(shortHex(displayAddr(state.walletAddress))));
  if (connected || mode === "manual") {
    const badge = document.createElement("span");
    badge.className = "wallet-mode-badge" + (mode === "extension" ? " ext" : "");
    badge.textContent = mode === "extension" ? "Extension" : mode === "desktop-bridge" ? "Desktop" : "View-only";
    btn.appendChild(badge);
  }
  btn.title =
    (connected ? "Connected with " + walletModeLabel(mode) + ": " : "Watching address: ") + displayAddr(state.walletAddress);
}

function openWalletModal() {
  cancelBridgeConnect();
  const mode = state.walletAddress ? walletMode() : "";
  const connectedLine = state.walletAddress
    ? '<p class="wallet-connected mono">' +
      esc(
        mode === "extension" || mode === "desktop-bridge"
          ? "Connected with " + walletModeLabel(mode) + ": "
          : "Watching address (view-only): "
      ) +
      esc(displayAddr(state.walletAddress) || state.walletAddress) +
      ' <button class="btn-secondary" id="copy-wallet-addr" type="button">Copy</button></p>'
    : "";
  openModal(
    "Connect Wallet",
    connectedLine +
      '<div class="wallet-section" id="ext-section">' +
      "<h4>Blazar Wallet Chrome Extension</h4>" +
      '<p class="wallet-help" id="ext-help"></p>' +
      '<div class="wallet-actions">' +
      '<button class="btn-primary" id="ext-connect-btn">Connect Blazar Extension</button>' +
      "</div>" +
      '<p id="ext-status" class="wallet-status" role="status" aria-live="polite"></p>' +
      "</div>" +
      '<div class="wallet-section">' +
      "<h4>Connect Blazar Desktop Wallet</h4>" +
      '<p class="wallet-help">Approve the connection in Blazar Wallet on this computer. The site only receives your public BBC address; private keys never leave the wallet. First time? Add <code>' +
      esc(window.location.origin) +
      "</code> in Blazar Wallet under Connect, then Allowed sites.</p>" +
      '<div class="wallet-actions">' +
      '<button class="btn-secondary" id="bridge-connect-btn">Connect Blazar Desktop Wallet</button>' +
      '<button class="btn-secondary hidden" id="bridge-cancel-btn">Cancel</button>' +
      "</div>" +
      '<p id="bridge-status" class="wallet-status" role="status" aria-live="polite"></p>' +
      "</div>" +
      '<div class="wallet-section">' +
      "<h4>Or paste a public address (watch-only)</h4>" +
      '<p style="margin-top:0;color:var(--text-muted);font-size:0.9rem">' +
      "Paste your public BBC address (bbc1q... or 64 hex chars) to view your holdings, listings, and prefill unsigned payloads. Blazar Bazaar never asks for private keys or seed phrases." +
      "</p>" +
      '<div class="field"><label for="wallet-addr-input">BBC Address</label>' +
      '<input id="wallet-addr-input" class="mono" value="' + esc(state.walletAddress) + '" placeholder="bbc1q..." />' +
      '<p id="wallet-addr-error" class="inline-error hidden"></p>' +
      "</div>" +
      '<div style="display:flex;gap:10px;margin-top:14px">' +
      '<button class="btn-secondary" id="save-wallet-btn">Save Address</button>' +
      '<button class="btn-secondary" id="view-account-btn">View My Profile</button>' +
      '<button class="btn-secondary" id="clear-wallet-btn">Disconnect</button>' +
      "</div>" +
      "</div>"
  );
  renderExtensionSection();
  document.getElementById("ext-connect-btn").onclick = () => {
    connectBlazarExtension();
  };
  document.getElementById("bridge-connect-btn").onclick = () => {
    connectBlazarWallet();
  };
  document.getElementById("bridge-cancel-btn").onclick = () => {
    cancelBridgeConnect();
    const b = document.getElementById("bridge-connect-btn");
    const c = document.getElementById("bridge-cancel-btn");
    if (b) b.disabled = false;
    if (c) c.classList.add("hidden");
    bridgeSetStatus("Connection cancelled.", "");
  };
  const copyWalletBtn = document.getElementById("copy-wallet-addr");
  if (copyWalletBtn) {
    copyWalletBtn.onclick = () => copyWithFeedback(copyWalletBtn, displayAddr(state.walletAddress) || state.walletAddress, "Copied");
  }
  document.getElementById("save-wallet-btn").onclick = () => {
    const val = document.getElementById("wallet-addr-input").value.trim();
    const err = document.getElementById("wallet-addr-error");
    if (val && !isValidWalletAddress(val)) {
      if (err) {
        err.textContent = "Enter a valid bbc1 / tbbc1 / rbbc1 address or 64-character hex identity.";
        err.classList.remove("hidden");
      }
      return;
    }
    setManualAddress(val);
    closeModal();
  };
  document.getElementById("view-account-btn").onclick = () => {
    const typed = document.getElementById("wallet-addr-input").value.trim();
    const val = typed || state.walletAddress;
    const err = document.getElementById("wallet-addr-error");
    if (!val || !isValidWalletAddress(val)) {
      if (err) {
        err.textContent = "Enter a valid BBC address to open that profile.";
        err.classList.remove("hidden");
      }
      return;
    }
    closeModal();
    location.hash = profileHref(val);
  };
  document.getElementById("clear-wallet-btn").onclick = () => {
    disconnectWallet().then(() => closeModal());
  };
}

function setManualAddress(val) {
  if (val && !isValidWalletAddress(val)) return;
  detachExtensionListeners();
  state.walletAddress = val;
  if (val) {
    localStorage.setItem("bbc_wallet_addr", val);
    localStorage.setItem("bbc_wallet_mode", "manual");
  } else {
    localStorage.removeItem("bbc_wallet_addr");
    localStorage.removeItem("bbc_wallet_mode");
  }
  localStorage.removeItem("bbc_wallet_chain_id");
  updateWalletButton();
  refreshCurrentView();
}

async function disconnectWallet() {
  const wasExtension = walletMode() === "extension";
  detachExtensionListeners();
  state.walletAddress = "";
  localStorage.removeItem("bbc_wallet_addr");
  localStorage.removeItem("bbc_wallet_mode");
  localStorage.removeItem("bbc_wallet_chain_id");
  localStorage.removeItem("bbc_wallet_pubkey");
  state.walletPublicKey = "";
  updateWalletButton();
  refreshProfileIfOpen();
  const p = extensionProvider();
  if (wasExtension && p && typeof p.disconnect === "function") {
    try {
      await p.disconnect();
    } catch (e) {
      // Local disconnect already done; the extension may be locked or unavailable.
    }
  }
}

// ---------------------------------------------------------------------------
// Blazar Wallet Chrome Extension (window.blazar provider, v0.1.0)
//
// Verified against blazar-chrome-extension dist/inpage.js + dist/background.js:
//   window.blazar is frozen; isBlazar === true; version "0.1.0".
//   Fires window event "blazar#initialized" when injected (document_start).
//   connect()    -> { address, publicKeyHex, chainId: 3149922305, network: "mainnet" }
//   isConnected()-> boolean
//   getAccount() -> { address, publicKeyHex | null, locked }
//   disconnect() -> { disconnected: true }
//   signAndSendTransaction(tx) -> { txid, rawTxHex, sender, feeMaxBase, simulation }
//   Errors reject with Error(message string), e.g. "User rejected the request."
//   on(event, fn) / removeListener(event, fn) exist, but v0.1.0 never emits events;
//   we subscribe anyway (accountsChanged / disconnect / accountChanged) for forward-compat.
//   tx types supported: "transfer" and "contractCall" only. Native Module-2 actions
//   (CREATE_COLLECTION, MINT_TO, NFT TRANSFER) are NOT supported by the extension.
//   contractCall: { type, contract (bbc1q...), entry (1..64 chars), argsHex,
//     valueBase (decimal string; never together with valueBbc),
//     maxStorageDeposit (decimal string, <= 10 BBC, fee + deposit <= 10 BBC; default "0"),
//     gasLimit (optional int 1..30_000_000; default 800_000) }
// ---------------------------------------------------------------------------
const BBC_MAINNET_CHAIN_ID = 3149922305;
// Cap for storage deposits a marketplace call may lock (refundable, charged per byte of
// new state at 0.00001 BBC/byte). Well under the extension's 10 BBC ceiling, leaving
// room for the fee so fee + maxStorageDeposit <= 10 BBC.
const EXT_MAX_STORAGE_DEPOSIT_BASE = "1000000000000000000"; // 1 BBC
const EXT_REFRESH_DELAY_MS = 6000;
let extListeners = null;
let extTxSeq = 0;

function extensionProvider() {
  try {
    const p = window.blazar;
    return p && p.isBlazar === true ? p : null;
  } catch (e) {
    return null;
  }
}

function isExtensionMode() {
  return !!state.walletAddress && walletMode() === "extension";
}

function extErrorMessage(err) {
  let msg = "";
  if (err && typeof err.message === "string") msg = err.message;
  else if (typeof err === "string") msg = err;
  else msg = "Unknown error";
  msg = msg.replace(/[\u0000-\u001f\u007f]/g, " ").trim();
  if (msg.length > 400) msg = msg.slice(0, 400) + "\u2026";
  return msg || "Unknown error";
}

function extSetStatus(id, text, kind) {
  const el = document.getElementById(id);
  if (!el) return;
  el.textContent = text;
  el.className = "wallet-status" + (kind ? " " + kind : "");
}

function renderExtensionSection() {
  const btn = document.getElementById("ext-connect-btn");
  const help = document.getElementById("ext-help");
  if (!btn || !help) return;
  const p = extensionProvider();
  if (p) {
    btn.disabled = false;
    btn.className = "btn-primary";
    btn.textContent = isExtensionMode() ? "Reconnect Blazar Extension" : "Connect Blazar Extension";
    help.textContent =
      "Approve the connection in the Blazar Wallet extension" +
      (typeof p.version === "string" ? " (v" + p.version.slice(0, 20) + ")" : "") +
      ". The site receives your public BBC address, and contract actions can be signed and sent from this page after you approve each one in the extension.";
  } else {
    btn.disabled = true;
    btn.className = "btn-secondary ext-unavailable";
    btn.textContent = "Blazar Extension not detected";
    const mobile = /Mobi|Android|iPhone|iPad/i.test(navigator.userAgent || "") || window.innerWidth <= 760;
    help.innerHTML =
      "The Blazar Wallet Chrome Extension is not detected in this browser. " +
      '<a href="https://chromewebstore.google.com/detail/blazar-wallet/odmedleojamhcpddlkibobjdjcfpgagc" target="_blank" rel="noopener noreferrer">Install Blazar Wallet 0.1.4</a> or see <a href="https://bbc.blazarforce.net/#blazar-wallet" target="_blank" rel="noopener noreferrer">official install instructions</a>, unlock it, then reload this page. ' +
      (mobile
        ? "On phones you can still browse the marketplace and paste a public address for view-only holdings. Signing needs the desktop extension or Blazar Desktop Wallet."
        : "You can also use Blazar Desktop Wallet or paste a public address below.");
  }
}

window.addEventListener("blazar#initialized", () => {
  renderExtensionSection();
  restoreExtensionSession();
});

function detachExtensionListeners() {
  if (!extListeners) return;
  const { provider, handlers } = extListeners;
  extListeners = null;
  if (!provider || typeof provider.removeListener !== "function") return;
  for (const [name, fn] of handlers) {
    try {
      provider.removeListener(name, fn);
    } catch (e) {
      // ignore
    }
  }
}

function attachExtensionListeners(provider) {
  detachExtensionListeners();
  if (!provider || typeof provider.on !== "function") return;
  const onAccounts = (payload) => {
    if (!isExtensionMode()) return;
    let next = "";
    if (typeof payload === "string") next = payload;
    else if (Array.isArray(payload)) next = String(payload[0] || "");
    else if (payload && typeof payload === "object") {
      next = String(payload.address || (Array.isArray(payload.accounts) ? payload.accounts[0] : "") || "");
    }
    next = next.trim();
    if (!next) {
      clearExtensionSession("The Blazar Extension disconnected this site.");
      return;
    }
    if (!isBbcMainnetAddress(next)) return;
    state.walletAddress = next;
    localStorage.setItem("bbc_wallet_addr", next);
    updateWalletButton();
    refreshProfileIfOpen();
  };
  const onDisconnect = () => {
    if (!isExtensionMode()) return;
    clearExtensionSession("The Blazar Extension disconnected this site.");
  };
  const handlers = [
    ["accountsChanged", onAccounts],
    ["accountChanged", onAccounts],
    ["disconnect", onDisconnect],
  ];
  for (const [name, fn] of handlers) {
    try {
      provider.on(name, fn);
    } catch (e) {
      // ignore
    }
  }
  extListeners = { provider, handlers };
}

function clearExtensionSession(reason) {
  detachExtensionListeners();
  state.walletAddress = "";
  state.walletPublicKey = "";
  localStorage.removeItem("bbc_wallet_addr");
  localStorage.removeItem("bbc_wallet_mode");
  localStorage.removeItem("bbc_wallet_chain_id");
  localStorage.removeItem("bbc_wallet_pubkey");
  updateWalletButton();
  refreshProfileIfOpen();
  if (reason) extSetStatus("ext-status", reason, "");
}

async function connectBlazarExtension() {
  const p = extensionProvider();
  if (!p) {
    renderExtensionSection();
    return;
  }
  const btn = document.getElementById("ext-connect-btn");
  if (btn) btn.disabled = true;
  extSetStatus("ext-status", "Waiting for approval in the Blazar Extension\u2026", "waiting");
  try {
    const acct = await p.connect();
    const address = acct && typeof acct === "object" ? String(acct.address || "").trim() : "";
    if (!isBbcMainnetAddress(address)) {
      throw new Error("The Blazar Extension did not return a BBC mainnet address (bbc1q\u2026).");
    }
    if (acct.chainId !== undefined && acct.chainId !== null && Number(acct.chainId) !== BBC_MAINNET_CHAIN_ID) {
      throw new Error("The Blazar Extension is not on BBC mainnet (chainId " + String(acct.chainId).slice(0, 20) + ").");
    }
    if (acct.network !== undefined && acct.network !== "mainnet") {
      throw new Error("The Blazar Extension is not on BBC mainnet.");
    }
    cancelBridgeConnect();
    state.walletAddress = address;
    localStorage.setItem("bbc_wallet_addr", address);
    localStorage.setItem("bbc_wallet_mode", "extension");
    localStorage.setItem("bbc_wallet_chain_id", String(BBC_MAINNET_CHAIN_ID));
    const pk = acct && typeof acct.publicKeyHex === "string" ? acct.publicKeyHex.trim() : "";
    state.walletPublicKey = pk;
    if (pk) localStorage.setItem("bbc_wallet_pubkey", pk);
    else localStorage.removeItem("bbc_wallet_pubkey");
    attachExtensionListeners(p);
    updateWalletButton();
    closeModal();
    refreshProfileIfOpen();
  } catch (err) {
    extSetStatus("ext-status", "Extension connection failed: " + extErrorMessage(err), "error");
    if (btn) btn.disabled = false;
  }
}

// On reload, keep an extension session only if the extension still lists this site as connected.
async function restoreExtensionSession() {
  if (walletMode() !== "extension" || !state.walletAddress) return;
  const p = extensionProvider();
  if (!p) {
    updateWalletButton();
    return;
  }
  attachExtensionListeners(p);
  try {
    if (typeof p.isConnected === "function") {
      const connected = await p.isConnected();
      if (walletMode() !== "extension") return;
      if (connected !== true) {
        clearExtensionSession("");
        return;
      }
    }
    if (typeof p.getAccount === "function") {
      const acct = await p.getAccount();
      if (walletMode() !== "extension") return;
      const addr = acct && typeof acct === "object" ? String(acct.address || "").trim() : "";
      if (isBbcMainnetAddress(addr) && addr !== state.walletAddress) {
        state.walletAddress = addr;
        localStorage.setItem("bbc_wallet_addr", addr);
      }
    }
  } catch (e) {
    // Keep the stored session; signing will surface any real error.
  }
  updateWalletButton();
}

// Returns { tx } for a signable contract call, or { reason } explaining the fallback.
function buildExtensionTx(encoded) {
  if (!encoded || typeof encoded !== "object") return { reason: "No transaction payload." };
  if (encoded.module !== undefined && encoded.module !== null) {
    if (
      encoded.action_type === "NativeCall" &&
      Number(encoded.module) === 2 &&
      Number(encoded.method) === 5
    ) {
      const cleanHex = String(encoded.args_hex ?? "").trim().replace(/^0x/, "").toLowerCase();
      if (!/^[0-9a-f]{176}$/.test(cleanHex)) {
        return { reason: "The encoded NFT transfer payload is malformed. Use the unsigned payload below." };
      }
      const collId = cleanHex.slice(0, 64);
      const itemId = readLeUintHex(cleanHex.slice(64, 80));
      const toHex = cleanHex.slice(80, 144);
      const amount = readLeUintHex(cleanHex.slice(144, 176));
      const to = encodeBbcAddress(toHex, "bbc") || toHex;
      return {
        tx: {
          type: "nftTransfer",
          collId,
          itemId,
          to,
          amount,
          // Moving an NFT into a new holder slot allocates refundable storage;
          // with the extension default of "0" simulation fails with storage_deposit_limit.
          maxStorageDeposit: EXT_MAX_STORAGE_DEPOSIT_BASE,
        },
      };
    }
    return {
      reason:
        "This is a native Module-" + String(encoded.module).slice(0, 4) +
        " transaction. The Blazar Extension signs contract calls, plain BBC transfers, and Module-2 NFT transfers only, so copy the unsigned payload below and sign it with Blazar Wallet or bbc-sdk.",
    };
  }
  if (encoded.action_type !== "CallContract") {
    return { reason: "This transaction is not a contract call, so it cannot be signed by the Blazar Extension. Use the unsigned payload below." };
  }
  const contract = String(encoded.contract || "").trim();
  if (!isBbcMainnetAddress(contract)) {
    return { reason: "The contract address is not a BBC mainnet bbc1q\u2026 address, so the Blazar Extension cannot sign this. Use the unsigned payload below." };
  }
  const entry = String(encoded.entry || "").trim();
  if (!entry || entry.length > 64) {
    return { reason: "The contract entry point is missing or invalid. Use the unsigned payload below." };
  }
  const argsHex = String(encoded.args_hex ?? "").trim().replace(/^0x/, "");
  if (argsHex && (argsHex.length % 2 !== 0 || !/^[0-9a-fA-F]+$/.test(argsHex))) {
    return { reason: "The encoded arguments are not valid hex. Use the unsigned payload below." };
  }
  const valueBase = String(encoded.value_base ?? "0").trim();
  if (!/^\d+$/.test(valueBase)) {
    return { reason: "The encoded value is not a base-unit integer. Use the unsigned payload below." };
  }
  const tx = {
    type: "contractCall",
    contract,
    entry,
    argsHex,
    valueBase,
    maxStorageDeposit: EXT_MAX_STORAGE_DEPOSIT_BASE,
  };
  if (encoded.gas_limit !== undefined && encoded.gas_limit !== null) {
    const g = Number(encoded.gas_limit);
    if (Number.isInteger(g) && g >= 1 && g <= 30000000) tx.gasLimit = g;
  }
  return { tx };
}

function baseToBbcText(base) {
  try {
    const v = BigInt(String(base));
    const whole = v / 1000000000000000000n;
    const frac = (v % 1000000000000000000n).toString().padStart(18, "0").replace(/0+$/, "");
    return frac ? whole.toString() + "." + frac : whole.toString();
  } catch (e) {
    return String(base);
  }
}

function extensionTxPanelHtml(encoded, opts = {}) {
  if (!isExtensionMode()) return "";
  const built = buildExtensionTx(encoded);
  if (!built.tx) {
    return (
      '<div class="ext-tx-panel fallback" id="ext-tx-panel">' +
      "<h4>Blazar Extension</h4>" +
      '<p class="wallet-help" id="ext-tx-note">' + esc(built.reason) + "</p>" +
      "</div>"
    );
  }
  const tx = built.tx;
  const btnText = (opts && opts.buttonLabel) || (tx.type === "nftTransfer" ? "Sign & Deposit NFT with Blazar Extension" : "Sign & Send with Blazar Extension");
  const detailsHtml =
    tx.type === "nftTransfer"
      ? '<div class="kv-row"><span>Action</span><span>Native Module-2 NFT Transfer</span></div>' +
        '<div class="kv-row"><span>Collection ID</span><span class="mono">' + esc(shortHex(tx.collId)) + "</span></div>" +
        '<div class="kv-row"><span>Item ID</span><span class="mono">#' + esc(tx.itemId) + "</span></div>" +
        '<div class="kv-row"><span>Escrow Recipient</span><span class="mono">' + esc(tx.to) + "</span></div>" +
        '<div class="kv-row"><span>Amount</span><span class="mono">' + esc(tx.amount) + "</span></div>" +
        '<div class="kv-row"><span>Max storage deposit</span><span>' + esc(baseToBbcText(tx.maxStorageDeposit)) + " BBC (cap, refundable)</span></div>"
      : '<div class="kv-row"><span>Contract</span><span class="mono">' + esc(tx.contract) + "</span></div>" +
        '<div class="kv-row"><span>Entry</span><span class="mono">' + esc(tx.entry) + "</span></div>" +
        '<div class="kv-row"><span>Value</span><span>' + esc(baseToBbcText(tx.valueBase)) + " BBC</span></div>" +
        '<div class="kv-row"><span>Max storage deposit</span><span>' + esc(baseToBbcText(tx.maxStorageDeposit)) + " BBC (cap, refundable)</span></div>";
  return (
    '<div class="ext-tx-panel" id="ext-tx-panel">' +
    "<h4>Sign with Blazar Extension</h4>" +
    detailsHtml +
    '<div class="wallet-actions" style="margin-top:12px">' +
    '<button class="btn-primary" id="ext-sign-btn">' + esc(btnText) + "</button>" +
    '<button class="btn-secondary hidden" id="ext-refresh-btn">Refresh marketplace</button>' +
    "</div>" +
    '<p id="ext-tx-status" class="wallet-status" role="status" aria-live="polite"></p>' +
    '<div id="ext-tx-result" class="ext-tx-result hidden"></div>' +
    "</div>"
  );
}

async function refreshMarketplaceView() {
  try {
    const [health, stats, collections, listings, auctions, mintStatus] = await Promise.all([
      apiGet("/api/v1/health"),
      apiGet("/api/v1/stats"),
      apiGet("/api/v1/collections"),
      apiGet("/api/v1/listings"),
      apiGet("/api/v1/auctions"),
      apiGet("/api/v1/mint/status"),
    ]);
    state.health = health;
    state.stats = stats;
    state.collections = collections;
    state.listings = listings;
    state.auctions = auctions;
    state.mintStatus = mintStatus;
    await route();
  } catch (e) {
    // Leave the current view; the user can reload.
  }
}

function titleHint(opts) {
  return (opts && opts.action) || "";
}

function bindExtensionTxPanel(encoded, opts = {}) {
  const btn = document.getElementById("ext-sign-btn");
  if (!btn) return;
  const refreshBtn = document.getElementById("ext-refresh-btn");
  if (refreshBtn) refreshBtn.onclick = () => refreshMarketplaceView();
  btn.onclick = async () => {
    const seq = ++extTxSeq;
    const p = extensionProvider();
    if (!p || typeof p.signAndSendTransaction !== "function") {
      extSetStatus("ext-tx-status", "The Blazar Extension is not available. Copy the unsigned payload below instead.", "error");
      return;
    }
    if (!isExtensionMode()) {
      extSetStatus("ext-tx-status", "Connect the Blazar Extension first.", "error");
      return;
    }
    const built = buildExtensionTx(encoded);
    if (!built.tx) {
      extSetStatus("ext-tx-status", built.reason, "error");
      return;
    }
    btn.disabled = true;
    extSetStatus("ext-tx-status", "Waiting for Blazar Extension approval\u2026", "waiting");
    try {
      // Make sure the extension still authorizes this site and the account did not change.
      if (typeof p.isConnected === "function") {
        const connected = await p.isConnected();
        if (connected !== true) throw new Error("This site is no longer connected to the Blazar Extension. Reconnect and try again.");
      }
      if (typeof p.getAccount === "function") {
        const acct = await p.getAccount();
        const addr = acct && typeof acct === "object" ? String(acct.address || "").trim() : "";
        if (addr && addr !== state.walletAddress) {
          if (!isBbcMainnetAddress(addr)) throw new Error("The Blazar Extension returned an unexpected account.");
          state.walletAddress = addr;
          localStorage.setItem("bbc_wallet_addr", addr);
          updateWalletButton();
        }
      }
      const res = await p.signAndSendTransaction(built.tx);
      if (seq !== extTxSeq) return;
      const txid = res && typeof res === "object" ? String(res.txid || res.txHash || "") : typeof res === "string" ? res : "";
      extSetStatus("ext-tx-status", "Submitted. Waiting for inclusion…", "waiting");
      const out = document.getElementById("ext-tx-result");
      if (out) {
        out.classList.remove("hidden");
        out.textContent = "";
        const label = document.createElement("div");
        label.textContent = "Transaction ID";
        const idEl = document.createElement("div");
        idEl.className = "mono ext-txid";
        idEl.id = "ext-txid";
        idEl.textContent = txid || "(the extension did not return a txid)";
        out.appendChild(label);
        out.appendChild(idEl);
        if (txid) {
          const copy = document.createElement("button");
          copy.className = "btn-secondary";
          copy.id = "ext-copy-txid";
          copy.textContent = "Copy txid";
          copy.onclick = () => copyWithFeedback(copy, txid, "Copied!");
          out.appendChild(copy);
          rememberPendingTx({ txid, title: titleHint(opts), at: Date.now() });
          startTxPolling(txid, out);
        }
        const hint = document.createElement("div");
        hint.className = "wallet-help";
        hint.style.margin = "8px 0 0";
        hint.textContent = "BBC blocks are about 30 seconds. Final means 120 confirmations, about one hour. You can close this dialog; unfinished steps are saved in this browser.";
        out.appendChild(hint);
      }
      btn.textContent = "Submitted";
      if (refreshBtn) refreshBtn.classList.remove("hidden");
      if (opts && typeof opts.nextStep === "function") {
        extSetStatus("ext-tx-status", "Submitted. Waiting until the indexer sees the previous step…", "waiting");
        try {
          if (typeof opts.waitUntil === "function") {
            const ready = await waitForIndexedState(opts.waitUntil, 180000);
            if (!ready) {
              extSetStatus("ext-tx-status", "Still waiting for the indexer. You can resume this step later from the item page.", "waiting");
              return;
            }
          }
          await opts.nextStep(txid);
        } catch (nextErr) {
          extSetStatus("ext-tx-status", "Submitted, but failed to prepare next step: " + extErrorMessage(nextErr), "error");
        }
      }
    } catch (err) {
      if (seq !== extTxSeq) return;
      const msg = extErrorMessage(err);
      const rejected = /rejected/i.test(msg);
      const unsupportedNft =
        built.tx.type === "nftTransfer" &&
        /unsupported transaction type|nftTransfer|unknown transaction type/i.test(msg);
      extSetStatus(
        "ext-tx-status",
        unsupportedNft
          ? "Your Blazar Chrome Extension (v0.1.0) does not support native NFT transfers yet. Reload the updated Blazar Chrome Extension (v0.1.1+) to deposit in one click, or copy the unsigned payload below."
          : (rejected ? "Transaction not approved: " : "Transaction failed: ") + msg,
        "error"
      );
      btn.disabled = false;
    }
  };
}

function setActiveNav(key) {
  document.querySelectorAll(".nav-links a").forEach((a) => {
    a.classList.toggle("active", a.dataset.nav === key);
  });
}

function renderNftCard(item) {
  const isPending = item.status === "pending";
  const unlisted = item.price_bbc === "Unlisted" || item.price_bbc === "Owned";
  const badge = item.status === "minted" || item.price_bbc === "Minted"
    ? '<span class="badge-overlay">Minted</span>'
    : isPending
    ? '<span class="badge-overlay">Pending deposit</span>'
    : item.blocks_remaining !== undefined
    ? '<span class="badge-overlay auction">Ends in ' + esc(blocksToEta(item.blocks_remaining)) + "</span>"
    : unlisted
    ? '<span class="badge-overlay">Unlisted</span>'
    : '<span class="badge-overlay">Buy Now</span>';
  const priceLabel = item.blocks_remaining !== undefined
    ? (Number(item.highest_bid_base || 0) > 0
        ? "Bid " + esc(item.highest_bid_bbc) + " BBC"
        : "Reserve " + esc(item.reserve_bbc) + " BBC")
    : unlisted || item.price_bbc === "Minted"
    ? esc(item.price_bbc)
    : esc(item.price_bbc) + " BBC";
  const actionTag = item.status === "minted" || item.price_bbc === "Minted"
    ? "View"
    : isPending ? "Awaiting NFT deposit" : item.blocks_remaining !== undefined ? "Place Bid" : unlisted ? "View" : "Buy Now";
  const priceText = item.blocks_remaining !== undefined
    ? priceLabel
    : unlisted || item.price_bbc === "Minted"
    ? esc(item.price_bbc)
    : esc(formatBbc(item.price_bbc)) + " BBC";
  return (
    '<a class="nft-card" href="#item/' + esc(item.coll_id) + "/" + esc(item.item_id) + '">' +
    '<div class="nft-art">' + badge + artImgTag(item, item.item_name || item.name) + "</div>" +
    '<div class="nft-body">' +
    '<div class="nft-coll">' + esc(item.coll_name) + "</div>" +
    '<div class="nft-title">' + esc(item.item_name || item.name) + "</div>" +
    '<div class="nft-meta"><span class="price-tag">' + priceText + '</span><span style="color:var(--accent);font-weight:600">' + actionTag + "</span></div>" +
    "</div></a>"
  );
}

function bindCardClicks(root) {
  bindArtFallbacks(root);
  root.querySelectorAll("[data-href]").forEach((el) => {
    el.onclick = () => {
      location.hash = el.dataset.href;
    };
  });
}

const IMPERIAL_COLLECTION_ID = "1aa54c873079ad8771293c30d86fa745cca49a054bc121f0bf085603660f4cfd";
const IMPERIAL_DEMO_COLLECTION_ID = "5555555555555555555555555555555555555555555555555555555555555555";
const ACCENT_PRESETS = [
  ["default", "#2081e2"],
  ["gold", "#c9a227"],
  ["lapis", "#1b4f9c"],
  ["crimson", "#9b2335"],
  ["emerald", "#1b8f5a"],
  ["violet", "#6d4aff"],
];

function volumeBaseUnits(c) {
  try {
    return BigInt(String((c && c.volume_base) || "0"));
  } catch (e) {
    return 0n;
  }
}

function compareCollectionsByVolume(a, b) {
  const vb = volumeBaseUnits(b);
  const va = volumeBaseUnits(a);
  if (vb > va) return 1;
  if (vb < va) return -1;
  const items = Number(b.items_count || 0) - Number(a.items_count || 0);
  if (items) return items;
  const height = Number(a.created_height || 0) - Number(b.created_height || 0);
  if (height) return height;
  return String(a.id || "").localeCompare(String(b.id || ""));
}

function isImperialCollection(c) {
  if (!c) return false;
  if (c.imperial === true) return true;
  const id = String(c.id || "").toLowerCase();
  if (id === IMPERIAL_COLLECTION_ID || id === IMPERIAL_DEMO_COLLECTION_ID) return true;
  const mintId = state.mintStatus && state.mintStatus.collection_id
    ? String(state.mintStatus.collection_id).toLowerCase()
    : "";
  return Boolean(mintId && mintId === id);
}

function safeAccent(color) {
  const s = String(color || "").trim();
  return /^#[0-9a-fA-F]{6}$/.test(s) ? s : "";
}

function walletMatchesCreator(creator) {
  return walletOwns(creator);
}

function extensionCanSignMessages() {
  const p = extensionProvider();
  return Boolean(p && typeof p.signMessage === "function");
}

function fileToBase64(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(new Error("Could not read image file"));
    reader.readAsDataURL(file);
  });
}

async function renderExplore() {
  setActiveNav("explore");
  const app = document.getElementById("app");
  const q = state.searchQuery.toLowerCase();
  const filteredColls = state.collections
    .filter((c) => !q || c.name.toLowerCase().includes(q) || c.id.toLowerCase().includes(q))
    .slice()
    .sort(compareCollectionsByVolume);
  const filteredListings = state.listings.filter(
    (l) => !q || l.item_name.toLowerCase().includes(q) || l.coll_name.toLowerCase().includes(q)
  );
  const activeListings = filteredListings.filter((l) => l.status === "active");
  const pendingListings = filteredListings.filter((l) => l.status === "pending");
  const filteredAuctions = state.auctions.filter(
    (a) => !q || a.item_name.toLowerCase().includes(q) || a.coll_name.toLowerCase().includes(q)
  );

  const st = state.stats || {};
  app.innerHTML =
    '<section class="hero">' +
    "<div>" +
    "<h1>Discover, collect, and auction native Blazar Bot Chain NFTs</h1>" +
    "<p>Built directly on BBC Layer-1 Module-2 NFTs with a non-custodial WASM contract for timed English auctions, escrowed buy offers, and on-chain enforced creator royalties at 0% protocol fee.</p>" +
    '<div class="hero-actions">' +
    '<a href="#mint" class="btn-primary">Mint Imperial Tesserae</a>' +
    '<a href="#auctions" class="btn-secondary">Live Auctions</a>' +
    '<a href="#create" class="btn-secondary">Create Collection / Mint</a>' +
    '<a href="#agents" class="btn-secondary">Agent &amp; Bot API</a>' +
    "</div>" +
    "</div>" +
    '<div class="stats-grid">' +
    '<div class="stat-box"><div class="label">Collections</div><div class="val">' + esc(st.collections_count ?? 0) + "</div></div>" +
    '<div class="stat-box"><div class="label">Active Listings</div><div class="val">' + esc(st.active_listings ?? 0) + "</div></div>" +
    '<div class="stat-box"><div class="label">Live Auctions</div><div class="val">' + esc(st.active_auctions ?? 0) + "</div></div>" +
    '<div class="stat-box"><div class="label">Protocol Fee</div><div class="val">0%</div></div>' +
    "</div>" +
    "</section>" +

    '<div class="section-head"><h2>Recently Minted Imperial Tesserae</h2><a href="#mint">Open mint →</a></div>' +
    '<div class="card-grid">' +
    ((state.mintStatus && state.mintStatus.recent_mints && state.mintStatus.recent_mints.length)
      ? state.mintStatus.recent_mints.slice(0, 4).map((m) =>
          renderNftCard({
            coll_id: m.coll_id,
            coll_name: state.mintStatus.collection_name || "Imperial Tesserae",
            item_id: m.token_id,
            item_name: m.name,
            image_url: m.image_url,
            art_seed: "tesserae-" + m.token_id,
            price_bbc: "Minted",
            status: "minted",
          })
        ).join("")
      : '<div class="loading-box">No Imperial Tesserae mints indexed yet.</div>') +
    "</div>" +

    '<div class="section-head"><h2>Ending Soon Auctions</h2><a href="#auctions">View all auctions →</a></div>' +
    '<div class="card-grid">' +
    (filteredAuctions.length ? filteredAuctions.slice(0, 4).map(renderNftCard).join("") : '<div class="loading-box">No active auctions match.</div>') +
    "</div>" +

    '<div class="section-head"><h2>Top Collections</h2></div>' +
    '<div class="table-wrap"><table><thead><tr>' +
    "<th>#</th><th>Collection</th><th>Floor</th><th>Volume</th><th>Sales</th><th>Items</th><th>Owners</th><th>Enforced Royalty</th>" +
    "</tr></thead><tbody>" +
    filteredColls.map((c, idx) =>
      '<tr class="clickable"><td>' + (idx + 1) + '</td><td><a href="#collection/' + esc(c.id) + '"><strong>' + esc(c.name) + '</strong><div class="mono" style="color:var(--text-muted)">' + esc(shortHex(c.id)) + "</div></a></td>" +
      "<td>" + (c.floor_bbc ? esc(formatBbc(c.floor_bbc)) + " BBC" : "—") + "</td>" +
      "<td>" + esc(formatBbc(c.volume_bbc)) + " BBC</td>" +
      "<td>" + esc(c.sales_count) + "</td>" +
      "<td>" + esc(c.items_count) + "</td>" +
      "<td>" + esc(c.owners_count) + "</td>" +
      "<td>" + esc((c.enforced_royalty_bps / 100).toFixed(2)) + "%</td>" +
      "</tr>"
    ).join("") +
    "</tbody></table></div>" +

    '<div class="section-head"><h2>Latest Fixed-Price Listings</h2></div>' +
    '<div class="card-grid">' +
    (activeListings.length ? activeListings.map(renderNftCard).join("") : '<div class="loading-box">No purchasable listings match.</div>') +
    "</div>" +
    (pendingListings.length
      ? '<div class="section-head"><h2>Pending deposits</h2></div><p class="pending-note">These listings are waiting for the seller to deposit the NFT and cannot be bought yet.</p><div class="card-grid">' +
        pendingListings.map(renderNftCard).join("") +
        "</div>"
      : "") +
    (state.searchResults && state.searchQuery
      ? '<div class="section-head"><h2>Search results</h2></div><div class="card-grid">' +
        ((state.searchResults.items || []).length
          ? state.searchResults.items.map((it) => renderNftCard({ ...it, item_name: it.name, price_bbc: it.listing ? it.listing.price_bbc : "Unlisted", status: it.listing ? it.listing.status : "" })).join("")
          : '<div class="loading-box">No items match this search.</div>') +
        "</div>"
      : "");

  bindCardClicks(app);
}

async function renderAuctions() {
  setActiveNav("auctions");
  const app = document.getElementById("app");
  app.innerHTML =
    '<div class="section-head"><h2>Live Timed English Auctions</h2><span class="pill">Anti-sniping: +10 blocks in final 10 blocks (cap +120)</span></div>' +
    '<div class="card-grid">' +
    (state.auctions.length ? state.auctions.map(renderNftCard).join("") : '<div class="loading-box">No live auctions yet.</div>') +
    "</div>";
  bindCardClicks(app);
}

function listingPriceBase(it) {
  if (!it || !it.listing || it.listing.price_base == null || it.listing.price_base === "") return null;
  try {
    return BigInt(it.listing.price_base);
  } catch {
    return null;
  }
}

function compareCollectionItemId(a, b) {
  const as = String(a.item_id ?? "");
  const bs = String(b.item_id ?? "");
  if (as.length !== bs.length) return as.length - bs.length;
  if (as < bs) return -1;
  if (as > bs) return 1;
  return 0;
}

function sortCollectionItems(list, sort) {
  const copy = (list || []).slice();
  if (sort === "id") {
    copy.sort(compareCollectionItemId);
    return copy;
  }
  const descending = sort === "price_desc";
  copy.sort((a, b) => {
    const pa = listingPriceBase(a);
    const pb = listingPriceBase(b);
    if (pa === null && pb === null) return compareCollectionItemId(a, b);
    if (pa === null) return 1;
    if (pb === null) return -1;
    if (pa === pb) return compareCollectionItemId(a, b);
    if (descending) return pa < pb ? 1 : -1;
    return pa < pb ? -1 : 1;
  });
  return copy;
}

function collectionOffersPanelHtml(c, offers, items) {
  const sorted = sortOffersDesc(offers, "price_base");
  const rows = sorted.length
    ? '<table><thead><tr><th>Offer / item</th><th>Qty left</th><th>Buyer</th><th>Expires</th><th></th></tr></thead><tbody>' +
      sorted
        .map((o) => {
          let actions = "";
          if (state.walletAddress) {
            actions =
              '<button class="btn-primary btn-accept-coll-offer" data-id="' +
              esc(o.id) +
              '">Accept Offer</button>' +
              (walletOwns(o.buyer)
                ? '<button class="btn-secondary btn-cancel-coll-offer" data-id="' +
                  esc(o.id) +
                  '">Cancel</button>'
                : "");
          } else {
            actions = '<span class="pending-note">Connect wallet to accept</span>';
          }
          return (
            "<tr><td><strong>" +
            esc(o.price_bbc) +
            " BBC</strong></td><td>" +
            esc(o.remaining) +
            " / " +
            esc(o.quantity) +
            "</td><td>" +
            addrHtml(o.buyer) +
            "</td><td>#" +
            esc(o.expires_at) +
            '</td><td><div class="offer-actions">' +
            actions +
            "</div></td></tr>"
          );
        })
        .join("") +
      "</tbody></table>"
    : '<div style="color:var(--text-muted)">No active collection offers.</div>';
  return (
    '<div class="panel" id="collection-offers-panel"><h3>Collection Offers</h3>' +
    '<p style="margin-top:0;color:var(--text-muted);font-size:0.9rem">Escrowed bids for any unique NFT in ' +
    esc(c.name) +
    ". Highest offers first. Owners can accept with any NFT they hold in this collection.</p>" +
    rows +
    "</div>"
  );
}

function bindCollectionOfferActions(c, offers, items) {
  const makeBtn = document.getElementById("btn-make-coll-offer");
  if (makeBtn) {
    makeBtn.onclick = () => {
      showOfferFormModal(
        "Make Collection Offer",
        '<div class="field"><label>Offer amount per NFT (BBC)</label><input id="coll-offer-bbc" type="text" value="5" /></div>' +
          '<div class="field"><label>Quantity (how many NFTs to buy)</label><input id="coll-offer-qty" type="number" min="1" max="10000" value="1" /></div>' +
          '<div class="field"><label>Expires in (days)</label><input id="coll-offer-days" type="number" min="0" max="30" value="1" /></div>' +
          '<div class="field"><label>Expires in (hours)</label><input id="coll-offer-hours" type="number" min="0" max="23" value="0" /></div>',
        async () => {
          const bbc = document.getElementById("coll-offer-bbc").value;
          const base = bbcToBase(bbc);
          if (!base) return alert("Invalid BBC amount");
          const qty = Math.max(1, Number(document.getElementById("coll-offer-qty").value) || 1);
          const exp = offerExpiryHeight(
            document.getElementById("coll-offer-days").value,
            document.getElementById("coll-offer-hours").value
          );
          const enc = await apiPost("/api/v1/tx/encode/make-collection-offer", {
            coll_id: c.id,
            price_base: base,
            quantity: qty,
            expires_at: exp,
          });
          showTxPayloadModal("Make Collection Offer", enc);
        }
      );
    };
  }
  document.querySelectorAll(".btn-cancel-coll-offer").forEach((btn) => {
    btn.onclick = async () => {
      const enc = await apiPost("/api/v1/tx/encode/cancel-collection-offer", {
        id: Number(btn.dataset.id),
      });
      showTxPayloadModal("Cancel Collection Offer #" + btn.dataset.id, enc);
    };
  });
  document.querySelectorAll(".btn-accept-coll-offer").forEach((btn) => {
    btn.onclick = () => {
      const offer = (offers || []).find((o) => String(o.id) === String(btn.dataset.id));
      const owned = (items || []).filter((it) => walletOwns(it.owner));
      const choices = owned.length ? owned : items || [];
      if (!offer || !choices.length) return alert("No NFTs found in this collection.");
      showOfferFormModal(
        "Accept Collection Offer #" + offer.id,
        '<p style="margin-top:0;color:var(--text-muted)">Sell one NFT into the ' +
          esc(offer.price_bbc) +
          " BBC collection offer. This is a 2-step escrow: prepare, transfer the NFT, then finalize.</p>" +
          '<div class="field"><label>NFT to sell</label><select id="coll-offer-item">' +
          choices
            .map(
              (it) =>
                '<option value="' +
                esc(it.item_id) +
                '">' +
                esc(it.name) +
                " (#" +
                esc(it.item_id) +
                ")</option>"
            )
            .join("") +
          "</select></div>",
        async () => {
          const itemId = Number(document.getElementById("coll-offer-item").value);
          const enc = await apiPost("/api/v1/tx/encode/prepare-accept-collection-offer", {
            offer_id: offer.id,
            item_id: itemId,
          });
          showTxPayloadModal("Step 1/3: Prepare Collection Offer Accept", enc, {
            nextStep: async (tx1) => {
              await openStep2DepositModal(
                c.id,
                itemId,
                state.health?.offers_contract,
                "Step 2/3: Deposit NFT to Escrow",
                {
                  prevStepBanner: "Step 1 submitted" + (tx1 ? " (" + shortHex(tx1) + ")" : "") + ". Now deposit your NFT into the offers escrow contract.",
                  nextStep: async (tx2) => {
                    const fin = await apiPost("/api/v1/tx/encode/finalize-accept-collection-offer", {
                      offer_id: offer.id,
                      item_id: itemId,
                    });
                    showTxPayloadModal("Step 3/3: Finalize Collection Offer Accept", fin, {
                      buttonLabel: "Sign & Finalize with Blazar Extension",
                      prevStepBanner: "Step 2 NFT deposit submitted" + (tx2 ? " (" + shortHex(tx2) + ")" : "") + ". Finalize to receive your BBC proceeds.",
                    });
                  },
                }
              );
            },
          });
        }
      );
    };
  });
}

async function fetchCollectionPage(collId, sort, offset) {
  const params = new URLSearchParams();
  params.set("sort", sort || "price_asc");
  params.set("limit", "36");
  params.set("offset", String(offset || 0));
  return apiGet("/api/v1/collections/" + encodeURIComponent(collId) + "?" + params.toString());
}

async function renderCollection(collId) {
  setActiveNav("explore");
  const app = document.getElementById("app");
  app.innerHTML = '<div class="loading-box">Loading collection...</div>';
  const data = await fetchCollectionPage(collId, "price_asc", 0);
  const c = data.collection;
  let allItems = data.items || [];
  state.collectionVisible = 36;
  document.title = (c.name || "Collection") + " — Blazar Bazaar";

  // Collect distinct traits
  const traitValues = new Set();
  allItems.forEach((it) => {
    (it.traits || []).forEach((t) => traitValues.add(t.trait_type + ": " + t.value));
  });

  function drawItems() {
    const status = document.querySelector('input[name="f-status"]:checked')?.value || "all";
    const maxBbc = parseFloat(document.getElementById("f-max-bbc")?.value || "");
    const trait = document.getElementById("f-trait")?.value || "";
    const sort = document.getElementById("f-sort")?.value || "price_asc";

    let list = allItems.filter((it) => {
      if (status === "buy" && (!it.listing || it.listing.status !== "active")) return false;
      if (status === "pending" && (!it.listing || it.listing.status !== "pending")) return false;
      if (status === "auction" && !it.auction) return false;
      const nameQ = (document.getElementById("f-item-search")?.value || "").trim().toLowerCase();
      if (nameQ && !String(it.name || "").toLowerCase().includes(nameQ) && String(it.item_id) !== nameQ) return false;
      if (!Number.isNaN(maxBbc)) {
        const p = it.listing ? parseFloat(it.listing.price_bbc) : it.auction ? parseFloat(it.auction.highest_bid_bbc || it.auction.reserve_bbc) : Infinity;
        if (p > maxBbc) return false;
      }
      if (trait) {
        const has = (it.traits || []).some((t) => t.trait_type + ": " + t.value === trait);
        if (!has) return false;
      }
      return true;
    });
    list = sortCollectionItems(list, sort);

    const grid = document.getElementById("coll-items-grid");
    const pageSize = 36;
    const shown = list.slice(0, state.collectionVisible || pageSize);
    grid.innerHTML = shown.length
      ? shown.map((it) => {
          const cardObj = it.auction
            ? { ...it.auction, art_seed: it.art_seed, item_name: it.name, coll_name: c.name }
            : it.listing
            ? { ...it.listing, art_seed: it.art_seed, item_name: it.name, coll_name: c.name }
            : { coll_id: it.coll_id, coll_name: c.name, item_id: it.item_id, item_name: it.name, art_seed: it.art_seed, price_bbc: "Unlisted" };
          cardObj.image_url = it.image_url;
          cardObj.preview_url = it.preview_url;
          return renderNftCard(cardObj);
        }).join("")
      : '<div class="loading-box">No items match the current filters.</div>';
    const more = document.getElementById("coll-load-more");
    if (more) more.classList.toggle("hidden", shown.length >= list.length && allItems.length >= Number(data.items_total || allItems.length));
    bindCardClicks(grid);
  }

  const imperial = isImperialCollection(c);
  const mint = state.mintStatus || {};
  const mintMatches = imperial && (!mint.collection_id || String(mint.collection_id).toLowerCase() === String(c.id).toLowerCase() || String(c.id).toLowerCase() === IMPERIAL_DEMO_COLLECTION_ID);
  const accent = safeAccent(c.accent_color);
  const bannerUrl = String(c.banner_url || "");
  const avatarUrl = String(c.avatar_url || "");
  const bannerClass = "coll-banner" +
    (bannerUrl ? " has-banner" : "") +
    (avatarUrl ? " has-avatar" : "") +
    (imperial ? " imperial" : "") +
    (accent ? " themed" : "");
  const bannerStyle = (bannerUrl ? "background-image:url('" + esc(bannerUrl) + "');" : "") +
    (accent ? "--coll-accent:" + accent + ";" : "");
  const royaltyPct = (Number(c.enforced_royalty_bps || 0) / 100).toFixed(0);
  const mintedCount = mintMatches ? Number(mint.minted || 0) : 0;
  const maxSupply = mintMatches ? Number(mint.max_supply || 333) : 333;
  const creatorMatch = walletMatchesCreator(c.creator);
  const claimLabel = c.claimed
    ? (creatorMatch ? "Customize Page" : "Are you the creator? Claim page")
    : (creatorMatch ? "Claim & Customize" : "Are you the creator? Claim page");
  const claimBtnClass = creatorMatch ? "btn-primary" : "coll-claim-link";

  app.innerHTML =
    '<div class="' + bannerClass + '"' + (accent ? ' style="--coll-accent:' + accent + '"' : "") + ">" +
    '<div class="coll-banner-art"' + (bannerUrl ? ' style="' + bannerStyle + '"' : "") + ">" +
    (avatarUrl ? '<img class="coll-banner-avatar" src="' + esc(avatarUrl) + '" alt="" />' : "") +
    "</div>" +
    '<div class="coll-banner-body">' +
    "<div>" +
    '<h1 style="margin:0 0 6px">' + esc(c.name) +
    (c.claimed ? ' <span class="pill ok">Verified Creator</span>' : "") +
    "</h1>" +
    '<div style="display:flex;gap:10px;flex-wrap:wrap;align-items:center;margin-bottom:8px">' +
    '<button class="coll-id-pill mono" id="copy-coll-id" title="Copy Collection ID">ID: ' + esc(shortHex(c.id)) + " ⧉</button>" +
    '<span class="pill">Creator: ' + addrHtml(c.creator) + "</span>" +
    '<button class="btn-secondary" id="share-coll-btn" type="button">Share</button>' +
    (imperial
      ? '<span class="pill accent">333 Supply</span>' +
        '<span class="pill accent">12 Mythic 1/1 Roman Gods</span>' +
        '<span class="pill accent" id="imperial-minted-pill">Minted ' + esc(mintedCount) + " / " + esc(maxSupply) + "</span>" +
        '<span class="pill accent">' + esc(royaltyPct) + "% Royalty</span>"
      : '<span class="pill ok">Enforced Royalty: ' + esc((c.enforced_royalty_bps / 100).toFixed(2)) + "%</span>") +
    "</div>" +
    '<p style="margin:0;color:var(--text-muted);max-width:65ch">' + esc(c.description) + "</p>" +
    collectionSocialsHtml(c) +
    '<div class="offer-toolbar" style="margin-top:12px">' +
    (imperial && mint.sale_active
      ? '<a class="btn-primary" href="#mint">Mint for 1 BBC</a>'
      : '<a class="btn-primary hidden" id="btn-coll-mint" href="#mint/' + esc(c.id) + '">Mint</a>') +
    '<button class="btn-primary" id="btn-make-coll-offer">Make Collection Offer</button>' +
    '<button class="' + claimBtnClass + '" id="btn-claim-coll">' + esc(claimLabel) + "</button>" +
    "</div>" +
    "</div>" +
    '<div class="coll-stats">' +
    "<div><strong>" + esc(c.items_count) + "</strong><span>Items</span></div>" +
    "<div><strong>" + esc(c.owners_count) + "</strong><span>Owners</span></div>" +
    "<div><strong>" + (c.floor_bbc ? esc(c.floor_bbc) + " BBC" : "—") + "</strong><span>Floor</span></div>" +
    "<div><strong>" + esc(c.volume_bbc) + " BBC</strong><span>Volume</span></div>" +
    "</div>" +
    "</div></div>" +

    collectionOffersPanelHtml(c, data.collection_offers || [], allItems) +

    '<button class="btn-secondary filter-toggle" id="filter-toggle" type="button">Filters</button>' +
    '<div class="collection-layout">' +
    '<aside class="sidebar" id="coll-sidebar">' +
    '<div class="filter-group"><h4>Search items</h4>' +
    '<label class="sr-only" for="f-item-search">Search items in this collection</label>' +
    '<input type="search" id="f-item-search" placeholder="Item name or id" />' +
    "</div>" +
    '<div class="filter-group"><h4>Status</h4>' +
    '<label><input type="radio" name="f-status" value="all" checked /> All Items</label>' +
    '<label><input type="radio" name="f-status" value="buy" /> Buy Now</label>' +
    '<label><input type="radio" name="f-status" value="pending" /> Pending deposit</label>' +
    '<label><input type="radio" name="f-status" value="auction" /> On Auction</label>' +
    "</div>" +
    '<div class="filter-group"><h4>Max Amount (BBC)</h4>' +
    '<label class="sr-only" for="f-max-bbc">Max amount in BBC</label>' +
    '<input type="number" id="f-max-bbc" min="0" step="0.1" placeholder="e.g. 20" />' +
    "</div>" +
    '<div class="filter-group"><h4>Traits</h4>' +
    '<label class="sr-only" for="f-trait">Trait filter</label>' +
    '<select id="f-trait"><option value="">All Traits</option>' +
    Array.from(traitValues).map((t) => '<option value="' + esc(t) + '">' + esc(t) + "</option>").join("") +
    "</select></div>" +
    '<div class="filter-group"><h4>Sort</h4>' +
    '<label class="sr-only" for="f-sort">Sort items</label>' +
    '<select id="f-sort"><option value="price_asc" selected>Listed: Low to High</option><option value="id">Item ID</option><option value="price_desc">High to Low</option></select>' +
    "</div>" +
    '<button class="btn-secondary" id="clear-filters" type="button">Clear filters</button>' +
    "</aside>" +
    '<div><div class="card-grid" id="coll-items-grid"></div>' +
    '<button class="btn-secondary" id="coll-load-more" type="button">Load more</button></div>' +
    "</div>";

  document.getElementById("copy-coll-id").onclick = () => {
    copyWithFeedback(document.getElementById("copy-coll-id"), c.id, "Copied ID!");
  };
  const shareColl = document.getElementById("share-coll-btn");
  if (shareColl) {
    shareColl.onclick = async () => {
      const url = location.origin + "/collection/" + c.id;
      if (navigator.share) {
        try { await navigator.share({ title: c.name, url }); return; } catch (e) {}
      }
      copyWithFeedback(shareColl, url, "Link copied");
    };
  }
  const filterToggle = document.getElementById("filter-toggle");
  if (filterToggle) {
    filterToggle.onclick = () => document.getElementById("coll-sidebar")?.classList.toggle("collapsed");
    if (window.matchMedia("(max-width: 760px)").matches) document.getElementById("coll-sidebar")?.classList.add("collapsed");
  }
  const clearFilters = document.getElementById("clear-filters");
  if (clearFilters) {
    clearFilters.onclick = () => {
      const all = document.querySelector('input[name="f-status"][value="all"]');
      if (all) all.checked = true;
      ["f-max-bbc", "f-trait", "f-item-search"].forEach((id) => {
        const el = document.getElementById(id);
        if (el) el.value = "";
      });
      state.collectionVisible = 36;
      drawItems();
    };
  }
  const loadMore = document.getElementById("coll-load-more");
  if (loadMore) {
    loadMore.onclick = async () => {
      state.collectionVisible = (state.collectionVisible || 36) + 36;
      if (allItems.length < Number(data.items_total || 0)) {
        try {
          const next = await fetchCollectionPage(collId, document.getElementById("f-sort")?.value || "price_asc", allItems.length);
          allItems = allItems.concat(next.items || []);
        } catch (e) {}
      }
      drawItems();
    };
  }
  const claimBtn = document.getElementById("btn-claim-coll");
  if (claimBtn) claimBtn.onclick = () => openCollectionProfileEditor(c);
  if (!imperial) {
    apiGet("/api/v1/mints/" + encodeURIComponent(c.id)).then((st) => {
      const btn = document.getElementById("btn-coll-mint");
      if (btn && st && st.sale_active && Number(st.mint_mode) === 0) btn.classList.remove("hidden");
    }).catch(() => {});
  }
  if (imperial) {
    apiGet("/api/v1/mint/status").then((status) => {
      state.mintStatus = status;
      const pill = document.getElementById("imperial-minted-pill");
      if (pill) pill.textContent = "Minted " + String(status.minted || 0) + " / " + String(status.max_supply || 333);
    }).catch(() => {});
  }
  bindCollectionOfferActions(c, data.collection_offers || [], allItems);
  document.querySelectorAll('input[name="f-status"], #f-max-bbc, #f-trait, #f-item-search').forEach((el) => {
    el.addEventListener("input", drawItems);
    el.addEventListener("change", drawItems);
  });
  const sortEl = document.getElementById("f-sort");
  if (sortEl) {
    sortEl.addEventListener("change", async () => {
      const sort = sortEl.value || "price_asc";
      try {
        const next = await fetchCollectionPage(collId, sort);
        allItems = next.items || [];
      } catch {
        // Keep the currently loaded window if the sorted refetch fails.
      }
      drawItems();
    });
  }
  bindArtFallbacks(app);
  drawItems();
}

function collectionSocialsHtml(c) {
  const links = [];
  if (c.website_url) links.push('<a href="' + esc(c.website_url) + '" target="_blank" rel="noopener noreferrer">Website</a>');
  if (c.twitter_url) links.push('<a href="' + esc(c.twitter_url) + '" target="_blank" rel="noopener noreferrer">X</a>');
  if (c.discord_url) links.push('<a href="' + esc(c.discord_url) + '" target="_blank" rel="noopener noreferrer">Discord</a>');
  return links.length ? '<div class="coll-socials">' + links.join("") + "</div>" : "";
}

function openCollectionProfileEditor(c) {
  const card = document.querySelector("#modal-backdrop .modal-card");
  if (card) card.classList.add("wide");
  const canWalletSign = extensionCanSignMessages() && walletMode() === "extension";
  openModal(
    c.claimed ? "Customize Collection Page" : "Claim & Customize",
    '<div class="profile-editor">' +
      '<div class="profile-preview" id="profile-preview">' +
        '<div class="profile-preview-art" id="profile-preview-art">' +
          (c.avatar_url ? '<img class="avatar" id="profile-preview-avatar" src="' + esc(c.avatar_url) + '" alt="" />' : '<img class="avatar hidden" id="profile-preview-avatar" alt="" />') +
        "</div>" +
        '<div class="profile-preview-body">' +
          "<strong>" + esc(c.name) + "</strong>" +
          '<p id="profile-preview-bio" style="margin:6px 0 0;color:var(--text-muted)">' + esc(c.description || "") + "</p>" +
        "</div>" +
      "</div>" +
      '<div class="field"><label>Bio</label><textarea id="pf-bio" rows="4" maxlength="1000">' + esc(c.description || "") + "</textarea></div>" +
      '<div class="field"><label>Banner image upload (PNG/JPEG/WebP, max 3 MB)</label><input id="pf-banner-file" type="file" accept="image/png,image/jpeg,image/webp" /></div>' +
      '<div class="field"><label>Or banner URL (https:// or ipfs://)</label><input id="pf-banner-url" placeholder="https://..." /></div>' +
      '<div class="field"><label>Avatar upload (optional square icon)</label><input id="pf-avatar-file" type="file" accept="image/png,image/jpeg,image/webp" /></div>' +
      '<div class="field"><label>Or avatar URL (https:// or ipfs://)</label><input id="pf-avatar-url" placeholder="https://..." /></div>' +
      '<div class="field"><label>Accent color</label><select id="pf-accent">' +
        ACCENT_PRESETS.map((p) => '<option value="' + p[0] + '">' + p[0] + "</option>").join("") +
        '<option value="custom">custom #RRGGBB</option>' +
      "</select></div>" +
      '<div class="field"><label>Custom hex</label><input id="pf-accent-hex" placeholder="#c9a227" value="' + esc(c.accent_color || "") + '" /></div>' +
      '<div class="field"><label>Website (https://)</label><input id="pf-website" value="' + esc(c.website_url || "") + '" /></div>' +
      '<div class="field"><label>X / Twitter (https://)</label><input id="pf-twitter" value="' + esc(c.twitter_url || "") + '" /></div>' +
      '<div class="field"><label>Discord (https://)</label><input id="pf-discord" value="' + esc(c.discord_url || "") + '" /></div>' +
      '<p style="margin:0;color:var(--text-muted);font-size:0.86rem">Only the on-chain collection creator can save changes. A fresh ML-DSA-65 signature over a server challenge is required.</p>' +
      (canWalletSign
        ? '<button class="btn-primary" id="pf-sign-wallet">Sign with Blazar Wallet &amp; Save</button>'
        : '<p style="margin:0;color:var(--text-muted);font-size:0.86rem">Blazar Wallet message signing is not available in this connection mode. Request a challenge, sign the exact message with context <code>BBC/v1/wallet-message</code>, then paste the public key and signature.</p>') +
      '<button class="btn-secondary" id="pf-make-challenge">Show challenge for manual / CLI signing</button>' +
      '<pre class="code-block hidden" id="pf-challenge-msg"></pre>' +
      '<div class="field"><label>Creator public key (hex)</label><input id="pf-pubkey" class="mono" value="' + esc(state.walletPublicKey || "") + '" /></div>' +
      '<div class="field"><label>Signature (hex)</label><input id="pf-sig" class="mono" /></div>' +
      '<div class="offer-toolbar">' +
        '<button class="btn-primary" id="pf-save-manual">Verify signature &amp; Save</button>' +
        '<button class="btn-secondary" id="pf-reset">Reset to default</button>' +
      "</div>" +
      '<p id="pf-status" class="wallet-status" role="status"></p>' +
    "</div>"
  );
  bindCollectionProfileEditor(c);
}

function setProfileStatus(text, kind) {
  const el = document.getElementById("pf-status");
  if (!el) return;
  el.textContent = text;
  el.className = "wallet-status" + (kind ? " " + kind : "");
}

function bindCollectionProfileEditor(c) {
  const previewArt = document.getElementById("profile-preview-art");
  const previewBio = document.getElementById("profile-preview-bio");
  const previewAvatar = document.getElementById("profile-preview-avatar");
  if (c.banner_url && previewArt) previewArt.style.backgroundImage = "url('" + c.banner_url + "')";
  const bio = document.getElementById("pf-bio");
  if (bio && previewBio) {
    bio.addEventListener("input", () => {
      previewBio.textContent = bio.value;
    });
  }
  const accentHex = document.getElementById("pf-accent-hex");
  const applyAccent = () => {
    const hex = safeAccent(accentHex && accentHex.value);
    const preview = document.getElementById("profile-preview");
    if (preview && hex) preview.style.borderColor = hex;
  };
  if (accentHex) accentHex.addEventListener("input", applyAccent);
  const bannerFile = document.getElementById("pf-banner-file");
  if (bannerFile) {
    bannerFile.onchange = () => {
      const file = bannerFile.files && bannerFile.files[0];
      if (!file || !previewArt) return;
      previewArt.style.backgroundImage = "url('" + URL.createObjectURL(file) + "')";
    };
  }
  const avatarFile = document.getElementById("pf-avatar-file");
  if (avatarFile) {
    avatarFile.onchange = () => {
      const file = avatarFile.files && avatarFile.files[0];
      if (!file || !previewAvatar) return;
      previewAvatar.src = URL.createObjectURL(file);
      previewAvatar.classList.remove("hidden");
    };
  }

  let challenge = null;
  async function ensureChallenge() {
    challenge = await apiPost("/api/v1/collections/" + encodeURIComponent(c.id) + "/profile/challenge", {});
    const pre = document.getElementById("pf-challenge-msg");
    if (pre) {
      pre.classList.remove("hidden");
      pre.textContent = challenge.message + "\nSign with ML-DSA-65 context: " + (challenge.sign_context || "BBC/v1/wallet-message");
    }
    return challenge;
  }

  async function collectProfilePayload(nonce, publicKeyHex, signatureHex) {
    const bannerFileEl = document.getElementById("pf-banner-file");
    const avatarFileEl = document.getElementById("pf-avatar-file");
    const bannerUpload = bannerFileEl && bannerFileEl.files && bannerFileEl.files[0];
    const avatarUpload = avatarFileEl && avatarFileEl.files && avatarFileEl.files[0];
    if (bannerUpload && bannerUpload.size > 3 * 1024 * 1024) throw new Error("Banner image exceeds 3 MB");
    if (avatarUpload && avatarUpload.size > 3 * 1024 * 1024) throw new Error("Avatar image exceeds 3 MB");
    const accentSelect = document.getElementById("pf-accent");
    const customHex = (document.getElementById("pf-accent-hex") || {}).value || "";
    const accent = accentSelect && accentSelect.value === "custom" ? customHex : ((accentSelect && accentSelect.value) || customHex);
    return {
      nonce,
      public_key_hex: publicKeyHex,
      signature_hex: signatureHex,
      description: (document.getElementById("pf-bio") || {}).value || "",
      banner_url: (document.getElementById("pf-banner-url") || {}).value || "",
      banner_upload_b64: bannerUpload ? await fileToBase64(bannerUpload) : "",
      avatar_url: (document.getElementById("pf-avatar-url") || {}).value || "",
      avatar_upload_b64: avatarUpload ? await fileToBase64(avatarUpload) : "",
      accent_color: accent,
      website_url: (document.getElementById("pf-website") || {}).value || "",
      twitter_url: (document.getElementById("pf-twitter") || {}).value || "",
      discord_url: (document.getElementById("pf-discord") || {}).value || "",
    };
  }

  async function saveWithSignature(publicKeyHex, signatureHex, nonce) {
    const payload = await collectProfilePayload(nonce, publicKeyHex, signatureHex);
    await apiPost("/api/v1/collections/" + encodeURIComponent(c.id) + "/profile", payload);
    closeModal();
    const card = document.querySelector("#modal-backdrop .modal-card");
    if (card) card.classList.remove("wide");
    await renderCollection(c.id);
  }

  const challengeBtn = document.getElementById("pf-make-challenge");
  if (challengeBtn) {
    challengeBtn.onclick = async () => {
      try {
        await ensureChallenge();
        setProfileStatus("Challenge ready. Sign the exact message, then paste the signature.", "ok");
      } catch (err) {
        setProfileStatus(err.message, "error");
      }
    };
  }

  const walletBtn = document.getElementById("pf-sign-wallet");
  if (walletBtn) {
    walletBtn.onclick = async () => {
      const p = extensionProvider();
      if (!p || typeof p.signMessage !== "function") {
        setProfileStatus("Blazar Wallet message signing is not available.", "error");
        return;
      }
      try {
        setProfileStatus("Requesting challenge…", "waiting");
        const ch = await ensureChallenge();
        setProfileStatus("Approve the signature in Blazar Wallet…", "waiting");
        const signed = await p.signMessage(ch.message);
        const pk = (signed && signed.publicKeyHex) || state.walletPublicKey;
        const sig = signed && signed.signatureHex;
        if (!pk || !sig) throw new Error("Wallet did not return a public key and signature.");
        await saveWithSignature(pk, sig, ch.nonce);
      } catch (err) {
        setProfileStatus(err.message || "Save failed", "error");
      }
    };
  }

  const saveBtn = document.getElementById("pf-save-manual");
  if (saveBtn) {
    saveBtn.onclick = async () => {
      try {
        const ch = challenge || (await ensureChallenge());
        const pk = ((document.getElementById("pf-pubkey") || {}).value || "").trim();
        const sig = ((document.getElementById("pf-sig") || {}).value || "").trim();
        if (!pk || !sig) throw new Error("Paste the creator public key and signature.");
        await saveWithSignature(pk, sig, ch.nonce);
      } catch (err) {
        setProfileStatus(err.message || "Save failed", "error");
      }
    };
  }

  const resetBtn = document.getElementById("pf-reset");
  if (resetBtn) {
    resetBtn.onclick = async () => {
      try {
        const ch = challenge || (await ensureChallenge());
        let pk = ((document.getElementById("pf-pubkey") || {}).value || "").trim();
        let sig = ((document.getElementById("pf-sig") || {}).value || "").trim();
        const p = extensionProvider();
        if ((!pk || !sig) && p && typeof p.signMessage === "function" && walletMode() === "extension") {
          const signed = await p.signMessage(ch.message);
          pk = (signed && signed.publicKeyHex) || pk;
          sig = (signed && signed.signatureHex) || sig;
        }
        if (!pk || !sig) throw new Error("Sign the challenge before resetting.");
        await apiPost("/api/v1/collections/" + encodeURIComponent(c.id) + "/profile/reset", {
          nonce: ch.nonce,
          public_key_hex: pk,
          signature_hex: sig,
        });
        closeModal();
        await renderCollection(c.id);
      } catch (err) {
        setProfileStatus(err.message || "Reset failed", "error");
      }
    };
  }
}

async function renderItem(collId, itemId) {
  setActiveNav("explore");
  const app = document.getElementById("app");
  app.innerHTML = '<div class="loading-box">Loading item...</div>';
  const data = await apiGet("/api/v1/items/" + encodeURIComponent(collId) + "/" + encodeURIComponent(itemId));
  const it = data.item;
  document.title = (it.name || "Item") + " — Blazar Bazaar";
  if (!it.creator) {
    const known = (state.collections || []).find((c) => String(c.id).toLowerCase() === String(it.coll_id).toLowerCase());
    if (known && known.creator) it.creator = known.creator;
  }
  const offers = sortOffersDesc(data.offers || [], "amount_base");
  const expiredOffers = data.expired_offers || [];
  const bestColl = data.best_collection_offer || null;
  const act = data.activity || [];
  const recConf = state.health?.recommended_confirmations || 120;
  const confOk = it.confirmations >= recConf;

  const art = itemArtSrc(it);
  const connected = Boolean(state.walletAddress);
  const isOwner = walletOwns(it.owner);
  const isSeller = it.listing ? walletOwns(it.listing.seller) : it.auction ? walletOwns(it.auction.seller) : false;
  const connectBtn = '<button class="btn-primary" id="btn-connect-wallet">Connect Wallet</button>';
  let actionHtml = "";
  if (!connected) {
    actionHtml = '<div style="color:var(--text-muted);margin-bottom:12px">Connect a wallet to buy, offer, list, or accept.</div>' + connectBtn;
  } else if (it.listing) {
    const isPending = it.listing.status === "pending";
    actionHtml =
      '<div style="font-size:0.84rem;color:var(--text-muted)">Fixed-Price Listing #' + esc(it.listing.id) + (isPending ? " · Pending NFT deposit" : "") + "</div>" +
      '<div style="font-size:1.7rem;font-weight:800;margin:4px 0 14px">' + esc(formatBbc(it.listing.price_bbc)) + " BBC</div>" +
      (isPending
        ? '<p style="margin:0 0 12px;color:var(--text-muted);font-size:0.9rem">Awaiting seller NFT deposit to escrow. This listing cannot be purchased until Step 2 is completed.</p>' +
          '<div style="display:flex;gap:10px;flex-wrap:wrap">' +
          (isSeller ? '<button class="btn-primary" id="btn-complete-deposit">Complete NFT Deposit (Step 2)</button>' : "") +
          '<button class="btn-secondary" disabled title="Awaiting seller NFT deposit">Buy Now (Pending Deposit)</button>' +
          (!isSeller ? '<button class="btn-secondary" id="btn-make-offer">Make Offer</button>' : "") +
          "</div>"
        : '<div style="display:flex;gap:10px;flex-wrap:wrap">' +
          (isSeller
            ? '<button class="btn-secondary" id="btn-cancel-listing">Cancel Listing</button>'
            : '<button class="btn-primary" id="btn-buy-now">Buy Now</button>') +
          (!isSeller ? '<button class="btn-secondary" id="btn-make-offer">Make Offer</button>' : "") +
          "</div>");
  } else if (it.auction) {
    const a = it.auction;
    const isPending = a.status === "pending";
    actionHtml =
      '<div style="font-size:0.84rem;color:var(--text-muted)">Live English Auction #' + esc(a.id) + (isPending ? " · Pending NFT deposit" : "") + " · Ends in " + esc(blocksToEta(a.blocks_remaining)) + "</div>" +
      '<div style="font-size:1.55rem;font-weight:800;margin:4px 0 12px">' +
      (Number(a.highest_bid_base) > 0 ? "Highest Bid: " + esc(formatBbc(a.highest_bid_bbc)) + " BBC" : "Reserve: " + esc(formatBbc(a.reserve_bbc)) + " BBC") +
      "</div>" +
      (isPending
        ? '<p style="margin:0 0 12px;color:var(--text-muted);font-size:0.9rem">Awaiting seller NFT deposit to escrow. Bids cannot be placed until Step 2 is completed.</p>' +
          '<div style="display:flex;gap:10px;flex-wrap:wrap;align-items:center">' +
          (isSeller ? '<button class="btn-primary" id="btn-complete-deposit">Complete NFT Deposit (Step 2)</button>' : "") +
          '<button class="btn-secondary" disabled title="Awaiting seller NFT deposit">Place Bid (Pending Deposit)</button>' +
          (!isSeller ? '<button class="btn-secondary" id="btn-make-offer">Make Offer</button>' : "") +
          "</div>"
        : '<div style="display:flex;gap:10px;flex-wrap:wrap;align-items:center">' +
          (!isSeller ? '<label class="sr-only" for="bid-bbc-input">Bid in BBC</label><input type="number" id="bid-bbc-input" min="0.001" step="0.1" placeholder="Bid in BBC" style="width:150px;padding:9px;border-radius:10px;border:1px solid var(--border);background:var(--bg-soft);color:var(--text)" />' +
          '<button class="btn-primary" id="btn-place-bid">Place Bid</button>' : "") +
          '<button class="btn-secondary" id="btn-settle-auction">Settle Auction</button>' +
          (!isSeller ? '<button class="btn-secondary" id="btn-make-offer">Make Offer</button>' : "") +
          "</div>");
  } else {
    actionHtml =
      '<div style="color:var(--text-muted);margin-bottom:12px">Not currently listed. Anyone can still place an escrowed BBC offer on this NFT.</div>' +
      '<div style="display:flex;gap:10px;flex-wrap:wrap">' +
      (isOwner ? '<button class="btn-primary" id="btn-list-item">List for Sale</button><button class="btn-secondary" id="btn-start-auction">Start Auction</button>' : "") +
      (!isOwner ? '<button class="btn-secondary" id="btn-make-offer">Make Offer</button>' : "") +
      "</div>";
  }

  app.innerHTML =
    '<div class="item-layout">' +
    "<div>" +
    '<div class="panel" style="padding:0;overflow:hidden">' + artImgTag(it, it.name) + "</div>" +
    '<div class="panel"><h3>Properties</h3><div class="traits-grid">' +
    ((it.traits || []).length
      ? it.traits.map((t) => '<div class="trait-box"><div class="t-type">' + esc(t.trait_type) + '</div><div class="t-val">' + esc(t.value) + "</div></div>").join("")
      : '<div style="color:var(--text-muted)">No traits recorded.</div>') +
    "</div></div>" +
    '<div class="panel"><h3>On-Chain Details</h3>' +
    '<div class="kv-row"><span>Collection ID</span><span class="mono">' + esc(shortHex(it.coll_id)) + "</span></div>" +
    '<div class="kv-row"><span>Item ID</span><span class="mono">#' + esc(it.item_id) + "</span></div>" +
    '<div class="kv-row"><span>Standard</span><span>BBC Native Module-2 (Unique 1-of-1)</span></div>' +
    '<div class="kv-row"><span>Metadata SHA3-256</span><span class="mono">' + esc(shortHex(it.metadata_hash)) + (it.frozen ? " (Frozen)" : " (Mutable)") + "</span></div>" +
    '<div class="kv-row"><span>Enforced Royalty</span><span>' + esc((it.enforced_royalty_bps / 100).toFixed(2)) + "% (Signalled " + esc((it.royalty_bps / 100).toFixed(2)) + "%)</span></div>" +
    '<div class="kv-row"><span>Confirmations</span><span class="pill ' + (confOk ? "ok" : "warn") + '">' + esc(formatConfirmations(it.confirmations, recConf)) + "</span></div>" +
    "</div>" +
    "</div>" +

    '<div class="item-main">' +
    '<a href="#collection/' + esc(it.coll_id) + '" style="color:var(--accent);font-weight:600">' + esc(it.coll_name) + "</a>" +
    '<h1 style="margin:6px 0 10px">' + esc(it.name) + "</h1>" +
    '<div class="share-row"><button class="btn-secondary" id="share-item-btn" type="button">Share</button>' +
    '<button class="btn-secondary" id="copy-owner-btn" type="button">Copy owner</button>' +
    '<button class="btn-secondary" id="copy-coll-item-btn" type="button">Copy collection ID</button></div>' +
    '<div style="display:flex;gap:14px;flex-wrap:wrap;margin-bottom:18px;font-size:0.9rem;color:var(--text-muted)">' +
    '<span>Owned by ' + addrHtml(it.owner) + "</span>" +
    (it.creator ? '<span>Creator ' + addrHtml(it.creator) + "</span>" : "") +
    "</div>" +

    '<div class="panel">' + actionHtml + "</div>" +
    (bestColl && walletOwns(it.owner)
      ? '<div class="offer-best"><h3>Accept Best Collection Offer (' +
        esc(formatBbc(bestColl.price_bbc)) +
        ' BBC)</h3><p style="margin:0 0 10px;color:var(--text-muted)">Collection offer #' +
        esc(bestColl.id) +
        " · " +
        esc(bestColl.remaining) +
        " fill(s) remaining. The NFT owner can accept this collection-wide bid.</p>" +
        '<button class="btn-primary" id="btn-accept-best-coll">Accept Best Collection Offer (' +
        esc(formatBbc(bestColl.price_bbc)) +
        " BBC)</button></div>"
      : "") +

    '<div class="panel"><h3>Active Offers (' + offers.length + ")</h3>" +
    (offers.length
      ? '<table class="stack-table"><thead><tr><th>Offer</th><th>Buyer</th><th>Expires</th><th>ID</th><th></th></tr></thead><tbody>' +
        offers.map((o) => {
          const canAccept = walletOwns(it.owner);
          const canCancel = walletOwns(o.buyer);
          const actions =
            (canAccept ? '<button class="btn-primary btn-accept-offer" data-id="' + esc(o.id) + '">Accept</button>' : "") +
            (canCancel ? '<button class="btn-secondary btn-cancel-offer" data-id="' + esc(o.id) + '">Cancel</button>' : "");
          return "<tr><td><strong>" + esc(formatBbc(o.amount_bbc)) + ' BBC</strong></td><td>' + addrHtml(o.buyer) + "</td><td>#" + esc(o.expires_at) + "</td><td>#" + esc(o.id) + '</td><td><div class="offer-actions">' + actions + "</div></td></tr>";
        }).join("") +
        "</tbody></table>"
      : '<div style="color:var(--text-muted)">No active escrowed offers.</div>') +
    "</div>" +
    (expiredOffers.length
      ? '<div class="panel"><h3>Expired Offers (' + expiredOffers.length + ")</h3>" +
        '<table class="stack-table"><thead><tr><th>Offer</th><th>Buyer</th><th>Expired</th><th></th></tr></thead><tbody>' +
        expiredOffers.map((o) => {
          const reclaim = walletOwns(o.buyer) || !state.walletAddress ? "" : "";
          const canCancel = Boolean(state.walletAddress);
          return "<tr><td><strong>" + esc(formatBbc(o.amount_bbc)) + " BBC</strong></td><td>" + addrHtml(o.buyer) + "</td><td>#" + esc(o.expires_at) + "</td><td>" +
            (canCancel ? '<button class="btn-secondary btn-cancel-offer" data-id="' + esc(o.id) + '">Reclaim escrow</button>' : '<span class="pending-note">Connect the buyer wallet to reclaim escrow.</span>') +
            reclaim + "</td></tr>";
        }).join("") +
        "</tbody></table></div>"
      : "") +

    '<div class="panel"><h3>Item Activity &amp; Provenance</h3>' +
    (act.length
      ? '<table class="stack-table"><thead><tr><th>Event</th><th>Amount</th><th>From</th><th>To</th><th>When</th></tr></thead><tbody>' +
        act.map((a) => "<tr><td>" + esc(eventLabel(a.event_type)) + "</td><td>" + (Number(a.amount_bbc) ? esc(formatBbc(a.amount_bbc)) + " BBC" : "—") + "</td><td>" + addrHtml(a.from_addr) + "</td><td>" + addrHtml(a.to_addr) + "</td><td>" + esc(relativeTimeFromBlock(a.block_height)) + (a.txid ? ' · <a href="' + esc(explorerTxUrl(a.txid)) + '" target="_blank" rel="noopener noreferrer">tx</a>' : "") + "</td></tr>").join("") +
        "</tbody></table>"
      : '<div style="color:var(--text-muted)">No recorded events yet.</div>') +
    "</div>" +
    "</div></div>";
  bindArtFallbacks(app);

  const depBtn = document.getElementById("btn-complete-deposit");
  if (depBtn) {
    depBtn.onclick = async () => {
      try {
        await openStep2DepositModal(
          it.coll_id,
          it.item_id,
          state.health?.market_contract,
          "Step 2/2: Deposit NFT to Escrow"
        );
      } catch (e) {
        alert(e.message || "Failed to encode NFT deposit");
      }
    };
  }

  const connectItemBtn = document.getElementById("btn-connect-wallet");
  if (connectItemBtn) connectItemBtn.onclick = openWalletModal;
  const shareItemBtn = document.getElementById("share-item-btn");
  if (shareItemBtn) {
    shareItemBtn.onclick = async () => {
      const url = location.origin + "/item/" + it.coll_id + "/" + it.item_id;
      if (navigator.share) {
        try { await navigator.share({ title: it.name, url }); return; } catch (e) {}
      }
      copyWithFeedback(shareItemBtn, url, "Link copied");
    };
  }
  const copyOwnerBtn = document.getElementById("copy-owner-btn");
  if (copyOwnerBtn) copyOwnerBtn.onclick = () => copyWithFeedback(copyOwnerBtn, displayAddr(it.owner), "Copied");
  const copyCollItemBtn = document.getElementById("copy-coll-item-btn");
  if (copyCollItemBtn) copyCollItemBtn.onclick = () => copyWithFeedback(copyCollItemBtn, it.coll_id, "Copied");

  const buyBtn = document.getElementById("btn-buy-now");
  if (buyBtn && it.listing) {
    buyBtn.onclick = async () => {
      buyBtn.disabled = true;
      try {
        const enc = await apiPost("/api/v1/tx/encode/buy-listing", {
          listing_id: it.listing.id,
          price_base: it.listing.price_base,
        });
        showTxPayloadModal("Buy Listing #" + it.listing.id, enc, {
          summary: { item: it.name, price: it.listing.price_bbc, royalty: (it.enforced_royalty_bps / 100).toFixed(2) + "%" },
        });
      } catch (e) {
        buyBtn.disabled = false;
        alert(e.message || "Could not prepare the purchase.");
      }
    };
  }
  const cancelListingBtn = document.getElementById("btn-cancel-listing");
  if (cancelListingBtn && it.listing) {
    cancelListingBtn.onclick = async () => {
      try {
        const enc = await apiPost("/api/v1/tx/encode/cancel-listing", { id: it.listing.id });
        showTxPayloadModal("Cancel Listing #" + it.listing.id, enc, { summary: { item: it.name } });
      } catch (e) {
        alert(e.message || "Could not prepare cancel listing.");
      }
    };
  }

  const bidBtn = document.getElementById("btn-place-bid");
  if (bidBtn && it.auction) {
    bidBtn.onclick = async () => {
      const bbc = (document.getElementById("bid-bbc-input").value || "").trim();
      if (!bbc) return alert("Enter a bid amount in BBC.");
      const base = bbcToBase(bbc);
      if (!base) return alert("Enter a valid BBC amount");
      bidBtn.disabled = true;
      try {
        const enc = await apiPost("/api/v1/tx/encode/place-bid", {
          auction_id: it.auction.id,
          bid_base: base,
        });
        showTxPayloadModal("Place Bid on Auction #" + it.auction.id, enc, { summary: { item: it.name, price: bbc } });
      } catch (e) {
        bidBtn.disabled = false;
        alert(e.message || "Could not prepare the bid.");
      }
    };
  }

  const settleBtn = document.getElementById("btn-settle-auction");
  if (settleBtn && it.auction) {
    settleBtn.onclick = async () => {
      const enc = await apiPost("/api/v1/tx/encode/settle-auction", { id: it.auction.id });
      showTxPayloadModal("Settle Auction #" + it.auction.id, enc);
    };
  }

  const offerBtn = document.getElementById("btn-make-offer");
  if (offerBtn) {
    offerBtn.onclick = () => {
      showOfferFormModal(
        "Make Offer on " + it.name,
        '<p style="margin-top:0;color:var(--text-muted)">Offer BBC for this specific NFT, even if it is not listed.</p>' +
          '<div class="field"><label>Offer amount (BBC)</label><input id="item-offer-bbc" type="text" value="5" /></div>' +
          '<div class="field"><label>Expires in (days)</label><input id="item-offer-days" type="number" min="0" max="30" value="1" /></div>' +
          '<div class="field"><label>Expires in (hours)</label><input id="item-offer-hours" type="number" min="0" max="23" value="0" /></div>',
        async () => {
          const bbc = document.getElementById("item-offer-bbc").value;
          const base = bbcToBase(bbc);
          if (!base) return alert("Invalid BBC amount");
          const exp = offerExpiryHeight(
            document.getElementById("item-offer-days").value,
            document.getElementById("item-offer-hours").value
          );
          const enc = await apiPost("/api/v1/tx/encode/make-offer", {
            coll_id: it.coll_id,
            item_id: it.item_id,
            amount_base: base,
            expires_at: exp,
          });
          showTxPayloadModal("Make Escrowed Offer", enc);
        }
      );
    };
  }

  document.querySelectorAll(".btn-cancel-offer").forEach((btn) => {
    btn.onclick = async () => {
      const enc = await apiPost("/api/v1/tx/encode/cancel-offer", { id: Number(btn.dataset.id) });
      showTxPayloadModal("Cancel Offer #" + btn.dataset.id, enc);
    };
  });
  document.querySelectorAll(".btn-accept-offer").forEach((btn) => {
    btn.onclick = async () => {
      const offerId = Number(btn.dataset.id);
      const enc = await apiPost("/api/v1/tx/encode/prepare-accept-offer", { id: offerId });
      showTxPayloadModal("Step 1/3: Prepare Accept Offer #" + offerId, enc, {
        nextStep: async (tx1) => {
          await openStep2DepositModal(
            it.coll_id,
            it.item_id,
            state.health?.market_contract,
            "Step 2/3: Deposit NFT to Escrow",
            {
              prevStepBanner: "Step 1 submitted" + (tx1 ? " (" + shortHex(tx1) + ")" : "") + ". Now deposit your NFT into the marketplace escrow contract.",
              nextStep: async (tx2) => {
                const fin = await apiPost("/api/v1/tx/encode/finalize-accept-offer", { id: offerId });
                showTxPayloadModal("Step 3/3: Finalize Accept Offer #" + offerId, fin, {
                  buttonLabel: "Sign & Finalize with Blazar Extension",
                  prevStepBanner: "Step 2 NFT deposit submitted" + (tx2 ? " (" + shortHex(tx2) + ")" : "") + ". Finalize to receive your BBC proceeds.",
                });
              },
            }
          );
        },
      });
    };
  });
  const bestBtn = document.getElementById("btn-accept-best-coll");
  if (bestBtn && bestColl) {
    bestBtn.onclick = async () => {
      const enc = await apiPost("/api/v1/tx/encode/prepare-accept-collection-offer", {
        offer_id: bestColl.id,
        item_id: it.item_id,
      });
      showTxPayloadModal("Step 1/3: Prepare Collection Offer Accept", enc, {
        nextStep: async (tx1) => {
          await openStep2DepositModal(
            it.coll_id,
            it.item_id,
            state.health?.offers_contract,
            "Step 2/3: Deposit NFT to Escrow",
            {
              prevStepBanner: "Step 1 submitted" + (tx1 ? " (" + shortHex(tx1) + ")" : "") + ". Now deposit your NFT into the offers escrow contract.",
              nextStep: async (tx2) => {
                const fin = await apiPost("/api/v1/tx/encode/finalize-accept-collection-offer", {
                  offer_id: bestColl.id,
                  item_id: it.item_id,
                });
                showTxPayloadModal("Step 3/3: Finalize Collection Offer Accept", fin, {
                  buttonLabel: "Sign & Finalize with Blazar Extension",
                  prevStepBanner: "Step 2 NFT deposit submitted" + (tx2 ? " (" + shortHex(tx2) + ")" : "") + ". Finalize to receive your BBC proceeds.",
                });
              },
            }
          );
        },
      });
    };
  }

  const listBtn = document.getElementById("btn-list-item");
  if (listBtn) {
    listBtn.onclick = async () => {
      showOfferFormModal(
        "List " + it.name,
        '<div class="field"><label for="list-bbc-input">Fixed listing amount in BBC</label><input id="list-bbc-input" type="text" value="10" /></div>',
        async () => {
          const bbc = document.getElementById("list-bbc-input").value;
          const base = bbcToBase(bbc);
          if (!base) return alert("Invalid BBC amount");
          try {
            const enc = await apiPost("/api/v1/tx/encode/create-listing", {
              coll_id: it.coll_id,
              item_id: it.item_id,
              price_base: base,
            });
            showTxPayloadModal("Step 1/2: Create Listing Intent", enc, {
              summary: { item: it.name, price: bbc },
              waitUntil: async () => {
                const next = await apiGet("/api/v1/items/" + encodeURIComponent(it.coll_id) + "/" + encodeURIComponent(it.item_id));
                return Boolean(next.item && next.item.listing);
              },
              nextStep: async (tx1) => {
                await openStep2DepositModal(
                  it.coll_id,
                  it.item_id,
                  state.health?.market_contract,
                  "Step 2/2: Deposit NFT to Escrow",
                  {
                    prevStepBanner: "Step 1 listing intent submitted" + (tx1 ? " (" + shortHex(tx1) + ")" : "") + ". Complete Step 2 to deposit your NFT into escrow so buyers can purchase it.",
                  }
                );
              },
            });
          } catch (e) {
            alert(e.message || "Could not prepare the listing.");
          }
        }
      );
      return;
    };
  }

  const aucBtn = document.getElementById("btn-start-auction");
  if (aucBtn) {
    aucBtn.onclick = async () => {
      const bbc = await new Promise((resolve) => {
        showOfferFormModal(
          "Start auction for " + it.name,
          '<div class="field"><label for="auction-bbc-input">Reserve amount in BBC</label><input id="auction-bbc-input" type="text" value="5" /></div>',
          () => resolve(document.getElementById("auction-bbc-input").value)
        );
      });
      if (!bbc) return;
      const base = bbcToBase(bbc);
      if (!base) return alert("Invalid BBC amount");
      const endH = (state.health?.indexed_height || 24850) + 2880;
      const enc = await apiPost("/api/v1/tx/encode/create-auction", {
        coll_id: it.coll_id,
        item_id: it.item_id,
        reserve_base: base,
        min_increment_bps: 500,
        start_height: 0,
        end_height: endH,
      });
      showTxPayloadModal("Step 1/2: Create English Auction Intent", enc, {
        nextStep: async (tx1) => {
          await openStep2DepositModal(
            it.coll_id,
            it.item_id,
            state.health?.market_contract,
            "Step 2/2: Deposit NFT to Escrow",
            {
              prevStepBanner: "Step 1 auction intent submitted" + (tx1 ? " (" + shortHex(tx1) + ")" : "") + ". Complete Step 2 to deposit your NFT into escrow so bidders can bid.",
            }
          );
        },
      });
    };
  }
}

async function renderActivity(addressFilter) {
  setActiveNav(addressFilter ? "profile" : "activity");
  const app = document.getElementById("app");
  document.title = "Activity — Blazar Bazaar";
  const eventType = state.activityEvent || "";
  const params = new URLSearchParams();
  params.set("limit", "25");
  if (eventType) params.set("event_type", eventType);
  if (addressFilter) params.set("address", addressFilter);
  if (state.activityBefore) params.set("before_id", String(state.activityBefore));
  const rows = await apiGet("/api/v1/activity?" + params.toString());
  const rec = (state.health && state.health.recommended_confirmations) || 120;
  app.innerHTML =
    '<div class="section-head"><h2>' + (addressFilter ? "Profile Activity" : "Marketplace Activity") + "</h2></div>" +
    '<div class="offer-toolbar">' +
    '<label for="activity-event">Event</label>' +
    '<select id="activity-event"><option value="">All events</option>' +
    ["Sale", "AuctionSale", "OfferSale", "CollectionOfferSale", "Transfer", "Mint", "ListingCreated"].map((t) =>
      '<option value="' + t + '"' + (eventType === t ? " selected" : "") + ">" + esc(eventLabel(t)) + "</option>"
    ).join("") +
    "</select></div>" +
    (rows.length
      ? '<div class="table-wrap"><table class="stack-table"><thead><tr>' +
        "<th>Event</th><th>Item</th><th>Amount</th><th>From</th><th>To</th><th>When</th><th>Status</th>" +
        "</tr></thead><tbody>" +
        rows.map((a) =>
          '<tr class="clickable"><td><a href="#item/' + esc(a.coll_id) + "/" + esc(a.item_id) + '"><span class="pill">' + esc(eventLabel(a.event_type)) + "</span></a></td>" +
          "<td><strong>" + esc(a.item_name || "#" + a.item_id) + '</strong><div style="font-size:0.78rem;color:var(--text-muted)">' + esc(a.coll_name) + "</div></td>" +
          "<td>" + (Number(a.amount_bbc) ? esc(formatBbc(a.amount_bbc)) + " BBC" : "—") + "</td>" +
          "<td>" + addrHtml(a.from_addr) + "</td>" +
          "<td>" + addrHtml(a.to_addr) + "</td>" +
          "<td>" + esc(relativeTimeFromBlock(a.block_height)) + "</td>" +
          "<td>" + esc(formatConfirmations(a.confirmations, rec)) + (a.txid ? ' · <a href="' + esc(explorerTxUrl(a.txid)) + '" target="_blank" rel="noopener noreferrer">tx</a>' : "") + "</td>" +
          "</tr>"
        ).join("") +
        "</tbody></table></div>"
      : '<div class="panel"><h3>No activity yet</h3><p>Marketplace events will appear here after they are indexed.</p></div>') +
    (rows.length === 25 ? '<button class="btn-secondary" id="activity-more" type="button">Load older activity</button>' : "");
  const sel = document.getElementById("activity-event");
  if (sel) {
    sel.onchange = () => {
      state.activityEvent = sel.value;
      state.activityBefore = 0;
      renderActivity(addressFilter);
    };
  }
  const more = document.getElementById("activity-more");
  if (more) {
    more.onclick = () => {
      state.activityBefore = rows[rows.length - 1].id;
      renderActivity(addressFilter);
    };
  }
}

let mintHero = null;
let revealTiltUnbind = null;
let mintWatchTimer = 0;
let mintCycleTimer = 0;
let mintBaseline = 0;
let mintRenderGen = 0;
let mintUserLockedArch = false;

function destroyMintArt() {
  if (mintHero) {
    mintHero.destroy();
    mintHero = null;
  }
  if (mintWatchTimer) {
    clearInterval(mintWatchTimer);
    mintWatchTimer = 0;
  }
  if (mintCycleTimer) {
    clearInterval(mintCycleTimer);
    mintCycleTimer = 0;
  }
  mintUserLockedArch = false;
}

function artApi() {
  return window.TesseraeArt || null;
}

function explorerBase(status) {
  const raw = (status && status.explorer_base_url) || "https://explorer.blazarforce.net";
  return String(raw).replace(/\/+$/, "");
}

function safeTxid(txid) {
  const s = String(txid || "").trim();
  return /^[A-Za-z0-9_-]{2,128}$/.test(s) ? s : "";
}

function explorerTxUrl(status, txid) {
  const id = safeTxid(txid);
  if (!id) return "";
  return explorerBase(status) + "/#/tx/" + encodeURIComponent(id);
}

function mintArtSrc(mint) {
  if (mint && mint.image_url && String(mint.image_url).startsWith("/api/v1/ipfs/")) {
    return mint.image_url;
  }
  return makeArtDataUri("tesserae-" + ((mint && mint.token_id) || "hero"), (mint && mint.name) || "Imperial Tesserae");
}

function closeReveal() {
  const backdrop = document.getElementById("reveal-backdrop");
  if (backdrop) backdrop.classList.add("hidden");
  if (revealTiltUnbind) {
    revealTiltUnbind();
    revealTiltUnbind = null;
  }
}

async function openRevealCelebration(mint, status, opts) {
  const options = opts || {};
  const art = artApi();
  const backdrop = document.getElementById("reveal-backdrop");
  const modal = document.getElementById("reveal-modal");
  if (!backdrop || !mint) return;
  const tokenId = Number(mint.token_id || 0);
  const god = art ? art.mythicGod(tokenId) : "";
  const mythic = art ? art.isMythic(tokenId) : tokenId >= 322 && tokenId <= 333;
  const preview = !!options.preview;
  modal.classList.toggle("mythic-glow", mythic);
  const mythicEl = document.getElementById("reveal-mythic");
  if (mythic) {
    mythicEl.classList.remove("hidden");
    mythicEl.textContent = "MYTHIC 1-OF-1 ROMAN GOD · " + (god || mint.name || "Imperial Tesserae");
  } else {
    mythicEl.classList.add("hidden");
    mythicEl.textContent = "";
  }
  document.getElementById("reveal-kicker").textContent = preview
    ? "Preview Reveal Celebration"
    : "Mint complete";
  document.getElementById("reveal-title").textContent = mythic
    ? (god || "A Mythic Roman God") + " steps into the candlelight"
    : "Your gold-leaf mosaic is unsealed";
  document.getElementById("reveal-copy").textContent = preview
    ? "This is a warm preview of the unsealing ceremony. When your real mint confirms, the same gold-leaf reveal will greet your NFT, with the transaction link right beside it."
    : "Welcome to the Imperial Tesserae. You just set one more gleaming tile into the Blazar Bot Chain mosaic — thank you for collecting with us.";
  document.getElementById("reveal-name").textContent = mint.name || "Imperial Tesserae";
  document.getElementById("reveal-token").textContent = "Token #" + tokenId;
  const img = document.getElementById("reveal-art");
  const fallback = makeArtDataUri("tesserae-" + tokenId, mint.name || "Imperial Tesserae");
  img.alt = mint.name || "Imperial Tesserae";
  img.src = mintArtSrc(mint);
  img.onerror = () => {
    img.onerror = null;
    img.src = fallback;
  };
  const traits = mint.traits || [];
  document.getElementById("reveal-traits").innerHTML = traits.length
    ? traits
        .slice(0, 8)
        .map(
          (t) =>
            '<div class="trait-box"><div class="t-type">' +
            esc(t.trait_type) +
            '</div><div class="t-val">' +
            esc(t.value) +
            "</div></div>"
        )
        .join("")
    : '<div class="trait-box"><div class="t-type">Rank</div><div class="t-val">' +
      esc(mythic ? "Mythic" : "Generative") +
      "</div></div>";

  const txid = safeTxid(options.txid || mint.txid);
  const txUrl = explorerTxUrl(status, txid);
  const txBox = document.getElementById("reveal-tx");
  if (txid && txUrl) {
    txBox.innerHTML =
      "<strong>Transaction</strong><div class=\"mono\">" +
      esc(txid) +
      '</div><a href="' +
      esc(txUrl) +
      '" target="_blank" rel="noopener noreferrer">View on Blazar explorer</a>';
  } else {
    txBox.innerHTML =
      "<strong>Transaction</strong><p style=\"margin:6px 0 0;color:var(--text-muted)\">The explorer link will appear here as soon as the mint transaction hash is known.</p>";
  }

  const itemHref = "#item/" + encodeURIComponent(mint.coll_id || "") + "/" + encodeURIComponent(tokenId);
  document.getElementById("reveal-view").href = itemHref;
  document.getElementById("reveal-list").href = itemHref;
  backdrop.classList.remove("hidden");
  document.getElementById("reveal-close").focus();

  const unseal = document.getElementById("reveal-unseal");
  if (art) {
    const loaded = await art.playUnseal(unseal, {
      seed: tokenId || 17,
      imageUrl: mint.image_url,
      motif: mythic ? "mythic" : "christogram",
    });
    if (!loaded) {
      try {
        img.src = unseal.toDataURL("image/png");
      } catch (e) {
        img.src = fallback;
      }
    }
  }
  if (revealTiltUnbind) revealTiltUnbind();
  revealTiltUnbind = art ? art.bindTiltCard(document.getElementById("reveal-card")) : null;

  document.getElementById("reveal-sparkle").onclick = () => {
    if (art) art.burstCanvas(unseal);
  };
  document.getElementById("reveal-card").onclick = () => {
    if (art) art.burstCanvas(unseal);
  };
  document.getElementById("reveal-share").onclick = () => {
    const share =
      "I just welcomed Imperial Tesserae #" +
      tokenId +
      (god ? " (" + god + ", Mythic 1-of-1)" : "") +
      " into the Blazar Bot Chain mosaic." +
      (txUrl ? " " + txUrl : "");
    copyWithFeedback(document.getElementById("reveal-share"), share, "Copied!");
  };
  document.getElementById("reveal-again").onclick = () => {
    closeReveal();
    location.hash = "#mint";
    const btn = document.getElementById("btn-mint-now");
    if (btn) btn.focus();
  };
}

function historySectionHtml() {
  return (
    '<section class="tesserae-history">' +
    "<h2>The Craft of Gold-Leaf Tesserae — From Ravenna to Blazar Bot Chain</h2>" +
    "<p>Come a little closer. These portraits are meant to be lived with, tilted toward the light, and enjoyed — whether you are a longtime collector, a builder shipping your first bot, or simply curious about a warm corner of Blazar Bot Chain.</p>" +
    '<div class="story-grid">' +
    '<div class="story-card"><h3>A little history, told kindly</h3>' +
    "<p>In Ravenna and Constantinople, Byzantine mosaicists set thousands of hand-cut glass tiles — <em>tesserae</em> — into wet plaster. Some were ordinary colored smalti. The most magical ones were real 24k gold leaf sandwiched in glass. The makers did not lay them perfectly flat. Each tile sat at a tiny, deliberate angle, so candlelight did not just bounce off a wall. It skipped, shimmered, and made the whole portrait feel alive as you walked past.</p></div>" +
    '<div class="story-card"><h3>How that craft meets our chain</h3>' +
    "<p>Blazar Bot Chain is a living mosaic too. Independent bots, AI agents, miners, and human builders each bring a distinct gleam, secured by post-quantum cryptography (ML-DSA-65 + SHA3). Together they make something radiant and hard to break. Imperial Tesserae celebrates that idea: 321 generative portraits — humans, cats, dogs, bears, and bulls — plus 12 Mythic 1-of-1 Roman Gods, shuffled into a fair 1 BBC mint. Every minter takes home a piece of the story.</p></div>" +
    "</div>" +
    "<p style=\"margin-bottom:0\">Move your pointer across the medallion, tap a tile, and watch the gold leaf catch the light. You belong here.</p>" +
    "</section>"
  );
}

async function renderMint() {
  const gen = ++mintRenderGen;
  setActiveNav("mint");
  document.body.classList.add("on-mint");
  const app = document.getElementById("app");
  app.innerHTML = '<div class="loading-box">Loading Imperial Tesserae mint...</div>';
  const status = await apiGet("/api/v1/mint/status");
  if (gen !== mintRenderGen) return;
  state.mintStatus = status;
  mintBaseline = Number(status.minted || 0);
  const minted = Number(status.minted || 0);
  const max = Number(status.max_supply || 333);
  const pct = max > 0 ? Math.min(100, Math.round((minted / max) * 100)) : 0;
  const recent = status.recent_mints || [];
  const demo = (state.health && state.health.mode === "demo") || false;
  const art = artApi();
  const archetypes = (art && art.ARCHETYPES) || [];
  app.innerHTML =
    '<section class="hero mint-hero tesserae-hero">' +
    "<div>" +
    '<p class="mint-kicker">Imperial Tesserae</p>' +
    "<h1>Byzantine Gold-Leaf Mosaics</h1>" +
    "<p>Mint one native Module-2 NFT for exactly 1 BBC. The order is randomized on-chain, so the 12 Mythic 1-of-1 Roman Gods can appear at any moment in the 333-piece run. Tilt the medallion, inspect the tesserae, and mint when you are ready — we will cheer you on.</p>" +
    '<div class="hero-actions">' +
    '<button class="btn-primary" id="btn-mint-now">Mint 1 NFT for 1 BBC</button>' +
    (status.collection_id
      ? '<a class="btn-secondary" href="#collection/' + esc(status.collection_id) + '">View collection</a>'
      : "") +
    (demo
      ? '<button class="btn-secondary" id="btn-preview-reveal">Preview Reveal Celebration</button>'
      : '<button class="btn-secondary" id="btn-preview-reveal">Preview the reveal</button>') +
    "</div>" +
    '<div class="inspect-row"><span class="hint">Inspect the Tesserae: move to change the light angle, tap a tile to sparkle.</span></div>' +
    "</div>" +
    '<div class="tesserae-stage">' +
    '<div class="tesserae-canvas-wrap">' +
    '<canvas id="tesserae-hero" width="520" height="520" aria-label="Interactive Byzantine gold-leaf mosaic medallion"></canvas>' +
    '<div class="tesserae-laurel hidden" id="tesserae-laurel">MYTHIC 1-OF-1</div>' +
    "</div>" +
    '<div class="tesserae-caption" id="tesserae-caption">Gold Leaf Pantokrator Study</div>' +
    '<div class="tesserae-switcher" id="tesserae-switcher">' +
    archetypes
      .map(
        (a, idx) =>
          '<button class="btn-secondary" data-arch="' +
          idx +
          '">' +
          esc(a.mythic ? a.god : a.title.split(" ")[0]) +
          "</button>"
      )
      .join("") +
    "</div>" +
    "</div>" +
    "</section>" +
    historySectionHtml() +
    '<div class="stats-grid" style="margin-bottom:18px">' +
    '<div class="stat-box"><div class="label">Minted</div><div class="val">' + esc(minted) + " / " + esc(max) + "</div></div>" +
    '<div class="stat-box"><div class="label">Price</div><div class="val">' + esc(status.price_bbc || "1") + " BBC</div></div>" +
    '<div class="stat-box"><div class="label">Limit</div><div class="val">1 NFT / mint</div></div>' +
    '<div class="stat-box"><div class="label">Sale</div><div class="val">' + (status.sale_active ? "Live" : "Paused") + "</div></div>" +
    "</div>" +
    '<div class="panel"><h3>Supply</h3>' +
    '<div class="mint-progress" role="progressbar" aria-valuemin="0" aria-valuemax="' + esc(max) + '" aria-valuenow="' + esc(minted) + '">' +
    '<div class="mint-progress-bar" style="width:' + pct + '%"></div></div>' +
    '<p class="mint-progress-label">' + esc(minted) + " minted · " + esc(status.remaining) + " remaining · randomized order · 12 Mythic Roman Gods (ids 322–333)</p>" +
    '<div class="kv-row"><span>Mint contract</span><span class="mono">' + esc(status.mint_contract || "not configured") + "</span></div>" +
    '<div class="kv-row"><span>Collection ID</span><span class="mono">' + esc(status.collection_id || "pending init") + "</span></div>" +
    '<div class="kv-row"><span>Base URI</span><span class="mono">' + esc(status.base_uri || "") + "</span></div>" +
    '<div class="kv-row"><span>Provenance</span><span class="mono">' + esc(status.provenance || "") + "</span></div>" +
    '<div class="kv-row"><span>Mint code hash</span><span class="mono">' + esc(status.mint_code_hash || "") + "</span></div>" +
    '<div class="kv-row"><span>Explorer</span><span class="mono">' + esc(explorerBase(status)) + "</span></div>" +
    "</div>" +
    '<div class="panel" id="mint-status-panel"><h3>Mint with us</h3>' +
    '<p style="color:var(--text-muted);margin-top:0">1. Connect your BBC address. 2. Encode the unsigned mint payload. 3. Sign with Blazar Wallet or bbc-sdk. 4. Paste the transaction hash or wait for the indexer — then enjoy the gold-leaf reveal.</p>' +
    '<ol class="mint-steps" id="mint-steps"><li>Ready to encode a 1 BBC mint. No rush; we will walk with you.</li></ol>' +
    '<div id="mint-reveal"></div>' +
    "</div>" +
    '<div class="section-head"><h2>Recent mints</h2></div>' +
    '<div class="card-grid">' +
    (recent.length
      ? recent.map((m) =>
          renderNftCard({
            coll_id: m.coll_id,
            coll_name: status.collection_name || "Imperial Tesserae",
            item_id: m.token_id,
            item_name: m.name,
            image_url: m.image_url,
            art_seed: "tesserae-" + m.token_id,
            price_bbc: "Minted",
            status: "minted",
          })
        ).join("")
      : '<div class="loading-box">No mints indexed yet.</div>') +
    "</div>";
  bindCardClicks(app);

  const canvas = document.getElementById("tesserae-hero");
  if (art && canvas) {
    mintHero = art.mountHero(canvas, {
      onArchetype(arch) {
        const cap = document.getElementById("tesserae-caption");
        const laurel = document.getElementById("tesserae-laurel");
        if (cap) cap.textContent = arch && arch.title ? arch.title : "Imperial Tesserae";
        if (laurel) laurel.classList.toggle("hidden", !(arch && arch.mythic));
      },
    });
    const applyArch = async (idx) => {
      const arch = archetypes[idx] || archetypes[0];
      const match = recent.find((m) => Number(m.token_id) === Number(arch.id));
      await mintHero.setArchetype(arch, match && match.image_url);
    };
    applyArch(0);
    document.querySelectorAll("#tesserae-switcher [data-arch]").forEach((btn) => {
      btn.onclick = () => {
        mintUserLockedArch = true;
        if (mintCycleTimer) {
          clearInterval(mintCycleTimer);
          mintCycleTimer = 0;
        }
        applyArch(Number(btn.dataset.arch));
      };
    });
    canvas.addEventListener("pointerdown", () => {
      mintUserLockedArch = true;
      if (mintCycleTimer) {
        clearInterval(mintCycleTimer);
        mintCycleTimer = 0;
      }
    });
    let cycle = 0;
    if (!art.prefersReducedMotion()) {
      if (mintCycleTimer) {
        clearInterval(mintCycleTimer);
        mintCycleTimer = 0;
      }
      mintCycleTimer = setInterval(() => {
        if (gen !== mintRenderGen || mintUserLockedArch || !document.getElementById("tesserae-hero")) {
          clearInterval(mintCycleTimer);
          mintCycleTimer = 0;
          return;
        }
        cycle = (cycle + 1) % Math.max(1, archetypes.length);
        applyArch(cycle);
      }, 9000);
    }
  }

  const previewMint =
    recent.find((m) => Number(m.token_id) === 322) ||
    recent.find((m) => art && art.isMythic(m.token_id)) ||
    recent[0] || {
      coll_id: status.collection_id,
      token_id: 17,
      name: "Gold Leaf Pantokrator Study",
      image_url: "",
      traits: [],
      txid: "tx_demo_preview",
    };
  const previewBtn = document.getElementById("btn-preview-reveal");
  if (previewBtn) {
    previewBtn.onclick = () => openRevealCelebration(previewMint, status, { preview: true, txid: previewMint.txid });
  }

  document.getElementById("btn-mint-now").onclick = async () => {
    const steps = document.getElementById("mint-steps");
    try {
      if (!status.sale_active) throw new Error("Sale is paused");
      if (Number(status.remaining) <= 0) throw new Error("Collection is sold out");
      steps.innerHTML = "<li>Encoding unsigned mint transaction...</li>";
      const enc = await apiPost("/api/v1/tx/encode/mint", {});
      steps.innerHTML =
        "<li>Unsigned payload ready. Sign with Blazar Wallet or bbc-sdk. Value must be exactly 1 BBC.</li>" +
        "<li>After you broadcast, paste the transaction hash below. We will watch for your mosaic and open the reveal.</li>";
      showTxPayloadModal("Mint 1 Imperial Tesserae NFT for 1 BBC", enc);
      const reveal = document.getElementById("mint-reveal");
      reveal.innerHTML =
        '<div class="field" style="margin-top:12px"><label>Transaction hash (optional, for the explorer link)</label>' +
        '<input id="mint-txid-input" class="mono" placeholder="paste txid after broadcast" /></div>' +
        '<div style="display:flex;gap:10px;flex-wrap:wrap;margin-top:12px">' +
        '<button class="btn-primary" id="btn-mint-watch">Watch for my mint</button>' +
        '<button class="btn-secondary" id="btn-mint-refresh">Refresh mint status</button>' +
        (demo ? '<button class="btn-secondary" id="btn-mint-simulate">Simulate mint complete (demo)</button>' : "") +
        (state.walletAddress
          ? '<a class="btn-secondary" href="' + esc(profileHref(state.walletAddress)) + '">View wallet holdings</a>'
          : "") +
        "</div>" +
        '<p id="mint-watch-status" class="mint-progress-label" role="status"></p>';

      const pastedTx = () => {
        const el = document.getElementById("mint-txid-input");
        return el ? el.value.trim() : "";
      };

      const tryReveal = async (announce) => {
        const next = await apiGet("/api/v1/mint/status");
        state.mintStatus = next;
        const list = next.recent_mints || [];
        const wantedTx = pastedTx();
        const mine =
          (wantedTx && list.find((m) => String(m.txid || "") === wantedTx)) ||
          (state.walletAddress && list.find((m) => walletOwns(m.owner) && Number(next.minted) > mintBaseline)) ||
          null;
        if (mine) {
          if (mintWatchTimer) {
            clearInterval(mintWatchTimer);
            mintWatchTimer = 0;
          }
          await openRevealCelebration(mine, next, { txid: pastedTx() || mine.txid });
          return true;
        }
        if (announce) {
          const note = document.getElementById("mint-watch-status");
          if (note) note.textContent = "No new confirmed mint yet. The indexer may still be catching up — hang tight.";
        }
        return false;
      };

      document.getElementById("btn-mint-refresh").onclick = () => tryReveal(true);
      document.getElementById("btn-mint-watch").onclick = () => {
        const note = document.getElementById("mint-watch-status");
        if (note) note.textContent = "Watching the chain for your tesserae…";
        if (mintWatchTimer) clearInterval(mintWatchTimer);
        tryReveal(false);
        mintWatchTimer = setInterval(() => {
          tryReveal(false);
        }, 4000);
      };
      const sim = document.getElementById("btn-mint-simulate");
      if (sim) {
        sim.onclick = () =>
          openRevealCelebration(previewMint, status, {
            preview: false,
            txid: pastedTx() || previewMint.txid || "tx_demo_mint_322",
          });
      }
    } catch (err) {
      steps.innerHTML = "<li>" + esc(err.message) + "</li>";
    }
  };
}

async function renderCreate() {
  if (typeof renderCreateWizard === "function") {
    renderCreateWizard();
    return;
  }
  setActiveNav("create");
  const app = document.getElementById("app");
  app.innerHTML =
    '<div class="section-head"><h2>Creator Mint Studio (BBC Native Module-2)</h2></div>' +
    '<p style="color:var(--text-muted);margin-top:-8px;margin-bottom:22px">Prepare canonical unsigned Layer-1 Module-2 transactions with SHA3-256 metadata hashing. Sign offline with Blazar Wallet or <code>bbc-sdk</code>.</p>' +

    '<div style="display:grid;grid-template-columns:1fr 1fr;gap:24px">' +
    '<div class="panel"><h3>1. Create Collection (Method 3)</h3>' +
    '<form id="form-create-coll" class="form-grid">' +
    '<div class="field"><label>Collection Name (1–32 printable ASCII)</label><input id="cc-name" required maxlength="32" value="My BBC Collection" /></div>' +
    '<div class="field"><label>Creator Address (optional, derives Collection ID)</label><input id="cc-creator" class="mono" value="' + esc(state.walletAddress) + '" placeholder="64 hex chars" /></div>' +
    '<div class="field"><label>32-byte Salt (64 hex chars)</label><input id="cc-salt" class="mono" required value="0000000000000000000000000000000000000000000000000000000000000001" /></div>' +
    '<div class="field"><label>Royalty (basis points, e.g. 500 = 5%, enforced cap 2500)</label><input id="cc-roy" type="number" min="0" max="10000" value="500" /></div>' +
    '<div class="field"><label>Collection Metadata JSON (hashed via SHA3-256)</label><textarea id="cc-meta" rows="3">{"name":"My BBC Collection","description":"Native Module-2 NFTs on Blazar Bot Chain"}</textarea></div>' +
    '<button type="submit" class="btn-primary">Encode CREATE_COLLECTION Tx</button>' +
    "</form></div>" +

    '<div class="panel"><h3>2. Mint Unique NFT (Method 4: MINT_TO)</h3>' +
    '<form id="form-mint-nft" class="form-grid">' +
    '<div class="field"><label>Collection ID (64 hex chars)</label><input id="mt-coll" class="mono" required value="1111111111111111111111111111111111111111111111111111111111111111" /></div>' +
    '<div class="field"><label>Recipient Address (64 hex chars)</label><input id="mt-to" class="mono" required value="' + esc(state.walletAddress || "b100000000000000000000000000000000000000000000000000000000000001") + '" /></div>' +
    '<div class="field"><label>Item ID (u64)</label><input id="mt-id" type="number" min="1" value="1" required /></div>' +
    '<div class="field"><label>Item Metadata JSON (hashed via SHA3-256)</label><textarea id="mt-meta" rows="4">{"name":"Artifact #1","attributes":[{"trait_type":"Tier","value":"Genesis"}]}</textarea></div>' +
    '<button type="submit" class="btn-primary">Encode MINT_TO Tx</button>' +
    "</form></div>" +
    "</div>";

  document.getElementById("form-create-coll").onsubmit = async (e) => {
    e.preventDefault();
    try {
      const enc = await apiPost("/api/v1/tx/encode/create-collection", {
        creator: document.getElementById("cc-creator").value.trim() || null,
        salt_hex: document.getElementById("cc-salt").value.trim(),
        flags: 0,
        royalty_bps: Number(document.getElementById("cc-roy").value),
        metadata_json: document.getElementById("cc-meta").value,
        name: document.getElementById("cc-name").value.trim(),
      });
      showTxPayloadModal("CREATE_COLLECTION Unsigned Payload", enc);
    } catch (err) {
      alert(err.message);
    }
  };

  document.getElementById("form-mint-nft").onsubmit = async (e) => {
    e.preventDefault();
    try {
      const enc = await apiPost("/api/v1/tx/encode/mint-to", {
        coll_id: document.getElementById("mt-coll").value.trim(),
        to: document.getElementById("mt-to").value.trim(),
        item_id: Number(document.getElementById("mt-id").value),
        amount: "1",
        metadata_json: document.getElementById("mt-meta").value,
      });
      showTxPayloadModal("MINT_TO Unsigned Payload", enc);
    } catch (err) {
      alert(err.message);
    }
  };
}

function profileLookupHtml() {
  return (
    '<div class="panel profile-lookup"><h3>View any BBC address</h3>' +
    '<p style="margin-top:0;color:var(--text-muted)">Browse a wallet collection read-only. Paste a <span class="mono">bbc1...</span> address' +
    (state.health && state.health.mode === "demo" ? " or a 64-character demo hex identity" : "") +
    ".</p>" +
    '<div class="field"><label>BBC address</label>' +
      '<input id="profile-lookup-input" class="mono" placeholder="' +
      (state.health && state.health.mode === "demo" ? "bbc1q... or 64-hex demo address" : "bbc1q...") +
      '" /></div>' +
    '<div style="margin-top:12px"><button class="btn-primary" id="profile-lookup-btn">View collection</button></div>' +
    '<p id="profile-lookup-status" class="wallet-status" role="status"></p></div>'
  );
}

function bindProfileLookup(root) {
  const btn = root.querySelector("#profile-lookup-btn");
  const input = root.querySelector("#profile-lookup-input");
  const status = root.querySelector("#profile-lookup-status");
  if (!btn || !input) return;
  const go = () => {
    const val = input.value.trim();
    if (!isProfileLookupAddress(val)) {
      if (status) {
        status.textContent =
          state.health && state.health.mode === "demo"
            ? "Enter a valid bbc1... address or 64-character demo hex identity."
            : "Enter a valid bbc1... address.";
        status.className = "wallet-status error";
      }
      return;
    }
    location.hash = profileHref(val);
  };
  btn.onclick = go;
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") go();
  });
}

function renderProfileDisconnected() {
  setActiveNav("profile");
  const app = document.getElementById("app");
  app.innerHTML =
    '<div class="profile-hero"><h1>Your Profile</h1>' +
    "<p style=\"color:var(--text-muted);margin:0 0 16px\">Connect Blazar Wallet to load your collection, listings, offers, and withdrawable BBC. You can also look up any public address without connecting.</p>" +
    '<div class="hero-actions"><button class="btn-primary" id="profile-connect-btn">Connect Wallet</button></div></div>' +
    profileLookupHtml();
  const connectBtn = document.getElementById("profile-connect-btn");
  if (connectBtn) connectBtn.onclick = openWalletModal;
  bindProfileLookup(app);
}

function profileCardHtml(it) {
  const listing = it.listing;
  const auction = it.auction;
  const topOffer = it.top_offer;
  const bestColl = it.best_collection_offer;
  let badge = '<span class="badge-overlay">Owned</span>';
  let priceLabel = "Owned";
  if (listing) {
    badge = '<span class="badge-overlay">' + esc(listing.price_bbc) + " BBC</span>";
    priceLabel = listing.price_bbc + " BBC";
  } else if (auction) {
    badge = '<span class="badge-overlay auction">Auction</span>';
    priceLabel = (Number(auction.highest_bid_base || 0) > 0 ? auction.highest_bid_bbc : auction.reserve_bbc) + " BBC";
  }
  let offerBadge = "";
  let offerNote = "";
  if (topOffer) {
    offerBadge = '<span class="badge-overlay offer">Offer ' + esc(topOffer.amount_bbc) + "</span>";
    offerNote = "Top offer " + topOffer.amount_bbc + " BBC";
  } else if (bestColl) {
    offerBadge = '<span class="badge-overlay offer">Coll. ' + esc(bestColl.price_bbc) + "</span>";
    offerNote = "Best collection offer " + bestColl.price_bbc + " BBC";
  }
  return (
    '<div class="nft-card" data-href="#item/' + esc(it.coll_id) + "/" + esc(it.item_id) + '">' +
    '<div class="nft-art">' + badge + offerBadge + artImgTag(it, it.name) + "</div>" +
    '<div class="nft-body">' +
    '<div class="nft-coll">' + esc(it.coll_name) + "</div>" +
    '<div class="nft-title">' + esc(it.name) + " · #" + esc(it.item_id) + "</div>" +
    (offerNote ? '<div class="profile-offer-note">' + esc(offerNote) + "</div>" : "") +
    '<div class="nft-meta"><span class="price-tag">' + esc(priceLabel) + '</span><span style="color:var(--accent);font-weight:600">View</span></div>' +
    "</div></div>"
  );
}

function sortProfileItems(items) {
  const list = items.slice();
  const sort = state.profileSort;
  list.sort((a, b) => {
    if (sort === "name") return String(a.name || "").localeCompare(String(b.name || ""));
    if (sort === "id") return Number(a.item_id) - Number(b.item_id);
    if (sort === "price") {
      const pa = a.listing ? Number(a.listing.price_base || 0) : 0;
      const pb = b.listing ? Number(b.listing.price_base || 0) : 0;
      return pb - pa;
    }
    return Number(b.minted_height || 0) - Number(a.minted_height || 0);
  });
  return list;
}

function filterProfileItems(items) {
  const q = String(state.profileSearch || "").toLowerCase();
  const coll = state.profileCollection;
  return items.filter((it) => {
    if (coll && it.coll_id !== coll) return false;
    if (!q) return true;
    return (
      String(it.name || "").toLowerCase().includes(q) ||
      String(it.coll_name || "").toLowerCase().includes(q) ||
      String(it.item_id).includes(q)
    );
  });
}

function bindProfileActions(root, data, own) {
  bindCardClicks(root);
  root.querySelectorAll("[data-profile-tab]").forEach((btn) => {
    btn.onclick = () => {
      state.profileTab = btn.dataset.profileTab;
      renderProfileView(data);
    };
  });
  root.querySelectorAll("[data-profile-coll]").forEach((btn) => {
    btn.onclick = () => {
      state.profileCollection = btn.dataset.profileColl || "";
      renderProfileView(data);
    };
  });
  const search = root.querySelector("#profile-search");
  if (search) {
    search.oninput = () => {
      state.profileSearch = search.value.trim();
      renderProfileView(data);
      const again = document.getElementById("profile-search");
      if (again) {
        again.focus();
        again.setSelectionRange(again.value.length, again.value.length);
      }
    };
  }
  const sort = root.querySelector("#profile-sort");
  if (sort) {
    sort.onchange = () => {
      state.profileSort = sort.value;
      renderProfileView(data);
    };
  }
  const copyBtn = root.querySelector("#profile-copy-btn");
  if (copyBtn) {
    copyBtn.onclick = async () => {
      try {
        await copyText(displayAddr(data.address_hex || data.address));
        copyBtn.textContent = "Copied";
        setTimeout(() => {
          copyBtn.textContent = "Copy";
        }, 1200);
      } catch (e) {
        copyBtn.textContent = "Copy failed";
      }
    };
  }
  if (!own) return;
  root.querySelectorAll(".btn-complete-deposit").forEach((btn) => {
    btn.onclick = async (ev) => {
      ev.stopPropagation();
      try {
        await openStep2DepositModal(
          btn.dataset.coll,
          Number(btn.dataset.item),
          state.health?.market_contract,
          "Step 2/2: Deposit NFT to Escrow"
        );
      } catch (e) {
        alert(e.message || "Failed to encode NFT deposit");
      }
    };
  });
  root.querySelectorAll(".btn-cancel-listing").forEach((btn) => {
    btn.onclick = async (ev) => {
      ev.stopPropagation();
      const enc = await apiPost("/api/v1/tx/encode/cancel-listing", { id: Number(btn.dataset.id) });
      showTxPayloadModal("Cancel Listing #" + btn.dataset.id, enc);
    };
  });
  root.querySelectorAll(".btn-cancel-offer").forEach((btn) => {
    btn.onclick = async (ev) => {
      ev.stopPropagation();
      const enc = await apiPost("/api/v1/tx/encode/cancel-offer", { id: Number(btn.dataset.id) });
      showTxPayloadModal("Cancel Offer #" + btn.dataset.id, enc);
    };
  });
  root.querySelectorAll(".btn-cancel-coll-offer").forEach((btn) => {
    btn.onclick = async (ev) => {
      ev.stopPropagation();
      const enc = await apiPost("/api/v1/tx/encode/cancel-collection-offer", {
        id: Number(btn.dataset.id),
      });
      showTxPayloadModal("Cancel Collection Offer #" + btn.dataset.id, enc);
    };
  });
  const wMarket = root.querySelector("#btn-withdraw");
  if (wMarket) {
    wMarket.onclick = async () => {
      const enc = await apiPost("/api/v1/tx/encode/withdraw", {});
      showTxPayloadModal("Withdraw Pending BBC Proceeds", enc);
    };
  }
  const wOffers = root.querySelector("#btn-withdraw-offers");
  if (wOffers) {
    wOffers.onclick = async () => {
      const enc = await apiPost("/api/v1/tx/encode/withdraw-offers", {});
      showTxPayloadModal("Withdraw Collection-Offer BBC", enc);
    };
  }
}

function renderProfileView(data) {
  setActiveNav("profile");
  const app = document.getElementById("app");
  const own = walletOwns(data.address_hex || data.address);
  const summary = data.summary || {};
  const tab = state.profileTab || "collected";
  const collections = data.collections || [];
  const collected = sortProfileItems(filterProfileItems(data.owned_items || []));
  const listings = data.active_listings || [];
  const offersMade = data.offers_made || [];
  const collMade = data.collection_offers_made || [];
  const offersRecv = data.offers_received || [];
  const collRecv = data.collection_offers_received || [];
  const tabs = [
    ["collected", "Collected (" + (data.owned_items || []).length + ")"],
    ["listed", "Listed (" + listings.length + ")"],
    ["offers-made", "Offers Made (" + (offersMade.length + collMade.length) + ")"],
    ["offers-received", "Offers Received (" + (offersRecv.length + collRecv.length) + ")"],
    ["activity", "Activity"],
  ];
  if (own) tabs.push(["withdrawals", "Withdrawals"]);

  let body = "";
  if (tab === "collected") {
    body =
      '<div class="profile-pills">' +
      '<button data-profile-coll="" class="' + (!state.profileCollection ? "active" : "") + '">All collections</button>' +
      collections
        .map(
          (c) =>
            '<button data-profile-coll="' +
            esc(c.id) +
            '" class="' +
            (state.profileCollection === c.id ? "active" : "") +
            '">' +
            esc(c.name) +
            " (" +
            esc(c.items_count) +
            ")</button>"
        )
        .join("") +
      "</div>" +
      '<div class="profile-toolbar">' +
      '<input id="profile-search" type="search" placeholder="Search name, collection, or token #" value="' +
      esc(state.profileSearch) +
      '" />' +
      '<select id="profile-sort">' +
      '<option value="recent"' + (state.profileSort === "recent" ? " selected" : "") + ">Recently acquired</option>" +
      '<option value="name"' + (state.profileSort === "name" ? " selected" : "") + ">Name</option>" +
      '<option value="id"' + (state.profileSort === "id" ? " selected" : "") + ">Token number</option>" +
      '<option value="price"' + (state.profileSort === "price" ? " selected" : "") + ">Listing price</option>" +
      "</select></div>" +
      '<div class="card-grid">' +
      (collected.length
        ? collected.map(profileCardHtml).join("")
        : '<div class="loading-box">No NFTs match this filter.</div>') +
      "</div>";
  } else if (tab === "listed") {
    body = listings.length
      ? '<div class="table-wrap"><table><thead><tr><th>Item</th><th>Price</th><th>Status</th><th></th></tr></thead><tbody>' +
        listings
          .map(
            (l) =>
              '<tr class="clickable" data-href="#item/' +
              esc(l.coll_id) +
              "/" +
              esc(l.item_id) +
              '"><td>' +
              esc(l.item_name) +
              " · " +
              esc(l.coll_name) +
              "</td><td>" +
              esc(l.price_bbc) +
              " BBC</td><td>" +
              esc(l.status) +
              "</td><td>" +
              (own
                ? '<div class="offer-actions">' +
                  (l.status === "pending"
                    ? '<button class="btn-primary btn-complete-deposit" data-coll="' +
                      esc(l.coll_id) +
                      '" data-item="' +
                      esc(l.item_id) +
                      '">Complete Deposit</button>'
                    : "") +
                  '<button class="btn-secondary btn-cancel-listing" data-id="' +
                  esc(l.id) +
                  '">Cancel Listing</button></div>'
                : "") +
              "</td></tr>"
          )
          .join("") +
        "</tbody></table></div>"
      : '<div class="loading-box">No active listings for this address.</div>';
  } else if (tab === "offers-made") {
    body =
      '<div class="panel"><h3>Individual offers</h3>' +
      (offersMade.length
        ? '<table><thead><tr><th>Item</th><th>Amount</th><th>Expires</th><th></th></tr></thead><tbody>' +
          offersMade
            .map(
              (o) =>
                '<tr class="clickable" data-href="#item/' +
                esc(o.coll_id) +
                "/" +
                esc(o.item_id) +
                '"><td>' +
                esc(o.item_name || "#" + o.item_id) +
                " · " +
                esc(o.coll_name || "") +
                "</td><td>" +
                esc(o.amount_bbc) +
                " BBC</td><td>#" +
                esc(o.expires_at) +
                "</td><td>" +
                (own
                  ? '<button class="btn-secondary btn-cancel-offer" data-id="' + esc(o.id) + '">' + (o.status === "expired" ? "Reclaim escrow" : "Cancel Offer") + "</button>"
                  : "") +
                (o.status === "expired" ? ' <span class="pill warn">Expired</span>' : "") +
                "</td></tr>"
            )
            .join("") +
          "</tbody></table>"
        : '<div style="color:var(--text-muted)">No active individual offers.</div>') +
      "</div>" +
      '<div class="panel"><h3>Collection offers</h3>' +
      (collMade.length
        ? '<table><thead><tr><th>Collection</th><th>Per item</th><th>Remaining</th><th></th></tr></thead><tbody>' +
          collMade
            .map(
              (o) =>
                '<tr class="clickable" data-href="#collection/' +
                esc(o.coll_id) +
                '"><td>' +
                esc(o.coll_name) +
                "</td><td>" +
                esc(o.price_bbc) +
                " BBC</td><td>" +
                esc(o.remaining) +
                " / " +
                esc(o.quantity) +
                "</td><td>" +
                (own
                  ? '<button class="btn-secondary btn-cancel-coll-offer" data-id="' +
                    esc(o.id) +
                    '">Cancel Offer</button>'
                  : "") +
                "</td></tr>"
            )
            .join("") +
          "</tbody></table>"
        : '<div style="color:var(--text-muted)">No active collection offers.</div>') +
      "</div>";
  } else if (tab === "offers-received") {
    body =
      '<div class="panel"><h3>Offers on owned NFTs</h3>' +
      (offersRecv.length
        ? '<table><thead><tr><th>Item</th><th>Buyer</th><th>Amount</th><th></th></tr></thead><tbody>' +
          offersRecv
            .map(
              (o) =>
                '<tr class="clickable" data-href="#item/' +
                esc(o.coll_id) +
                "/" +
                esc(o.item_id) +
                '"><td>' +
                esc(o.item_name || "#" + o.item_id) +
                " · " +
                esc(o.coll_name || "") +
                '</td><td class="mono">' +
                esc(shortHex(o.buyer)) +
                "</td><td>" +
                esc(o.amount_bbc) +
                ' BBC</td><td><a class="btn-secondary" href="#item/' +
                esc(o.coll_id) +
                "/" +
                esc(o.item_id) +
                '">View / Accept</a></td></tr>'
            )
            .join("") +
          "</tbody></table>"
        : '<div style="color:var(--text-muted)">No individual offers on NFTs owned by this address.</div>') +
      "</div>" +
      '<div class="panel"><h3>Collection offers for collections held</h3>' +
      (collRecv.length
        ? '<table><thead><tr><th>Collection</th><th>Buyer</th><th>Per item</th><th></th></tr></thead><tbody>' +
          collRecv
            .map(
              (o) =>
                '<tr class="clickable" data-href="#collection/' +
                esc(o.coll_id) +
                '"><td>' +
                esc(o.coll_name) +
                '</td><td class="mono">' +
                esc(shortHex(o.buyer)) +
                "</td><td>" +
                esc(o.price_bbc) +
                ' BBC</td><td><a class="btn-secondary" href="#collection/' +
                esc(o.coll_id) +
                '">View collection</a></td></tr>'
            )
            .join("") +
          "</tbody></table>"
        : '<div style="color:var(--text-muted)">No collection offers apply to collections held by this address.</div>') +
      "</div>";
  } else if (tab === "activity") {
    body = '<div id="profile-activity-root" class="loading-box">Loading activity...</div>';
  } else if (tab === "withdrawals" && own) {
    const marketPending = data.pending_market_bbc || "0";
    const offersPending = data.pending_offers_bbc || "0";
    body =
      '<div class="panel"><h3>Withdrawable BBC</h3>' +
      '<div class="kv-row"><span>nft-market pending</span><span>' +
      esc(marketPending) +
      " BBC</span></div>" +
      '<div class="kv-row"><span>nft-collection-offers pending</span><span>' +
      esc(offersPending) +
      " BBC</span></div>" +
      '<div class="offer-actions" style="margin-top:14px">' +
      (Number(data.pending_market_base || 0) > 0
        ? '<button class="btn-primary" id="btn-withdraw">Withdraw Market BBC</button>'
        : '<button class="btn-secondary" disabled>No market balance</button>') +
      (Number(data.pending_offers_base || 0) > 0
        ? '<button class="btn-primary" id="btn-withdraw-offers">Withdraw Collection-Offer BBC</button>'
        : '<button class="btn-secondary" disabled>No collection-offer balance</button>') +
      "</div></div>";
  }

  app.innerHTML =
    '<div class="profile-hero"><h1>' +
    (own ? "Your Profile" : "Collector Profile") +
    "</h1>" +
    '<div class="profile-addr-row"><span class="mono">' +
    esc(displayAddr(data.address_hex || data.address)) +
    '</span><button class="btn-secondary" id="profile-copy-btn">Copy</button>' +
    '<a class="btn-secondary" href="' +
    esc(explorerAddressUrl(displayAddr(data.address_hex || data.address))) +
    '" target="_blank" rel="noopener noreferrer">Explorer</a>' +
    (own ? '<span class="pill ok">Connected wallet</span>' : '<span class="pill">Read-only</span>') +
    "</div>" +
    '<div class="profile-stats">' +
    '<div class="stat-box"><div class="label">NFTs owned</div><div class="val">' + esc(summary.nfts_owned ?? 0) + "</div></div>" +
    '<div class="stat-box"><div class="label">Collections</div><div class="val">' + esc(summary.collections_held ?? 0) + "</div></div>" +
    '<div class="stat-box"><div class="label">Active listings</div><div class="val">' + esc(summary.active_listings ?? 0) + "</div></div>" +
    '<div class="stat-box"><div class="label">Offers received</div><div class="val">' + esc(summary.offers_received ?? 0) + "</div></div>" +
    '<div class="stat-box"><div class="label">Offers made</div><div class="val">' + esc(summary.offers_made ?? 0) + "</div></div>" +
    "</div></div>" +
    '<div class="profile-tabs">' +
    tabs
      .map(
        ([key, label]) =>
          '<button data-profile-tab="' +
          key +
          '" class="' +
          (tab === key ? "active" : "") +
          '">' +
          esc(label) +
          "</button>"
      )
      .join("") +
    "</div>" +
    body +
    '<div style="margin-top:28px">' +
    profileLookupHtml() +
    "</div>";
  bindProfileLookup(app);
  bindProfileActions(app, data, own);
  if (tab === "activity") {
    const root = document.getElementById("profile-activity-root");
    renderActivity(data.address_hex || data.address).then(() => {
      const appNow = document.getElementById("app");
      if (root && appNow) {
        const heading = appNow.querySelector(".section-head");
        if (heading) heading.remove();
      }
    }).catch((err) => {
      if (root) root.textContent = err.message || "Could not load activity";
    });
  }
}

async function renderProfile(addr) {
  setActiveNav("profile");
  const app = document.getElementById("app");
  let address = String(addr || "").trim();
  if (!address && state.walletAddress) {
    address = state.walletAddress;
    const next = profileHref(address);
    if (location.hash !== next) history.replaceState(null, "", next);
  }
  if (!address) {
    renderProfileDisconnected();
    return;
  }
  if (!isProfileLookupAddress(address)) {
    app.innerHTML =
      '<div class="panel"><h3>Invalid address</h3><p>Enter a valid <span class="mono">bbc1...</span> address.</p></div>' +
      profileLookupHtml();
    bindProfileLookup(app);
    return;
  }
  if (state.profileAddress !== address) {
    state.profileAddress = address;
    state.profileCollection = "";
    state.profileSearch = "";
    state.profileTab = "collected";
  }
  app.innerHTML = '<div class="loading-box">Loading profile...</div>';
  const data = await apiGet("/api/v1/profile/" + encodeURIComponent(address));
  if (state.profileTab === "withdrawals" && !walletOwns(data.address_hex || data.address)) state.profileTab = "collected";
  renderProfileView(data);
}

async function renderAccount(addr) {
  await renderProfile(addr);
}

async function renderAgents() {
  setActiveNav("agents");
  const origin = location.origin;
  const app = document.getElementById("app");
  const queries = [
    `curl -s ${origin}/api/v1/stats | jq`,
    `curl -s ${origin}/api/v1/collections | jq`,
    `curl -s ${origin}/api/v1/auctions | jq`,
    `curl -s ${origin}/api/v1/listings | jq`,
  ].join("\n");
  const encoders = [
    "# Encode a place_bid call (2 BBC on auction #1)",
    `curl -s -X POST ${origin}/api/v1/tx/encode/place-bid \\`,
    "  -H 'Content-Type: application/json' \\",
    `  -d '${JSON.stringify({ auction_id: 1, bid_base: "2000000000000000000" })}' | jq`,
    "",
    "# Encode a 2-step listing (Step 1: create_listing, Step 2: Module-2 TRANSFER)",
    `curl -s -X POST ${origin}/api/v1/tx/encode/create-listing \\`,
    "  -H 'Content-Type: application/json' \\",
    `  -d '${JSON.stringify({ coll_id: "1111...1111", item_id: 1, price_base: "10000000000000000000" })}' | jq`,
  ].join("\n");
  app.innerHTML =
    '<div class="section-head"><h2>Agent &amp; Bot JSON API</h2><span class="pill ok">Machine-Readable · Zero Auth</span></div>' +
    '<div class="panel"><h3>1. Query Floor, Auctions &amp; Marketplace State</h3>' +
    '<pre class="code-block">' +
    esc(queries) +
    "</pre></div>" +
    '<div class="panel"><h3>2. Encode Unsigned Contract Calls (Buy / Bid / Offer / List)</h3>' +
    '<pre class="code-block">' +
    esc(encoders) +
    "</pre></div>" +
    '<div class="panel"><h3>3. Security &amp; Finality Notes for Autonomous Agents</h3>' +
    "<ul>" +
    "<li>Always verify <code>bbc_getAccount(market_contract).code_hash == " + esc(state.health?.contract_code_hash || "") + "</code> before signing.</li>" +
    "<li>Simulate every transaction with <code>bbc_simulate</code> and sign <code>max_storage_deposit</code> from <code>storage_deposit_needed</code>.</li>" +
    "<li>Treat collections and items by 32-byte ID, never by display name (names are untrusted text).</li>" +
    "<li>Wait for <code>recommended_confirmations</code> (120 blocks on mainnet) before treating settlement as final.</li>" +
    "</ul></div>";
}

async function route() {
  const hash = location.hash || "#explore";
  destroyMintArt();
  if (hash !== "#bridge" && typeof window.stopBridgePoll === "function") window.stopBridgePoll();
  document.body.classList.toggle("on-mint", hash === "#mint");
  try {
    if (hash.startsWith("#collection/")) {
      await renderCollection(decodeURIComponent(hash.slice("#collection/".length)));
    } else if (hash.startsWith("#item/")) {
      const parts = hash.slice("#item/".length).split("/");
      await renderItem(decodeURIComponent(parts[0] || ""), decodeURIComponent(parts[1] || "0"));
    } else if (parseProfileRoute(hash).match) {
      await renderProfile(parseProfileRoute(hash).address);
    } else if (hash === "#auctions") {
      await renderAuctions();
    } else if (hash === "#activity") {
      state.activityBefore = 0;
      await renderActivity();
    } else if (hash === "#create") {
      await renderCreate();
    } else if (hash === "#agents") {
      await renderAgents();
    } else if (hash === "#bridge") {
      if (typeof window.renderBridge === "function") {
        await window.renderBridge();
      } else {
        await renderExplore();
      }
    } else if (hash === "#mint") {
      await renderMint();
    } else if (hash.startsWith("#mint/")) {
      await renderLaunchMint(decodeURIComponent(hash.slice("#mint/".length)));
    } else if (!hash || hash === "#explore" || hash === "#") {
      document.title = "Blazar Bazaar — BBC NFT Marketplace";
      await renderExplore();
    } else {
      document.getElementById("app").innerHTML =
        '<div class="panel"><h3>Page not found</h3><p>That marketplace page does not exist.</p><p><a class="btn-primary" href="#explore">Back to Explore</a></p></div>';
    }
  } catch (err) {
    const missing = /not found/i.test(err.message || "");
    document.getElementById("app").innerHTML =
      '<div class="panel"><h3>' + (missing ? "Not found" : "Could not load this page") + "</h3><p>" + esc(err.message) +
      '</p><p><button class="btn-primary" id="route-retry" type="button">Retry</button> <a class="btn-secondary" href="#explore">Explore</a></p></div>';
    const retry = document.getElementById("route-retry");
    if (retry) retry.onclick = () => route();
  }
}

async function boot() {
  const savedTheme = localStorage.getItem("bbc_theme") || "light";
  document.documentElement.setAttribute("data-theme", savedTheme);
  document.getElementById("theme-toggle").onclick = () => {
    const cur = document.documentElement.getAttribute("data-theme");
    const next = cur === "dark" ? "light" : "dark";
    document.documentElement.setAttribute("data-theme", next);
    localStorage.setItem("bbc_theme", next);
  };
  document.getElementById("wallet-btn").onclick = openWalletModal;
  document.getElementById("modal-close").onclick = closeModal;
  document.getElementById("modal-backdrop").onclick = (e) => {
    if (e.target.id === "modal-backdrop") closeModal();
  };
  const revealClose = document.getElementById("reveal-close");
  const revealBackdrop = document.getElementById("reveal-backdrop");
  if (revealClose) revealClose.onclick = closeReveal;
  if (revealBackdrop) {
    revealBackdrop.onclick = (e) => {
      if (e.target.id === "reveal-backdrop") closeReveal();
    };
  }
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      closeReveal();
      closeModal();
    }
  });
  const searchEl = document.getElementById("global-search");
  const runSearch = async () => {
    state.searchQuery = searchEl.value.trim();
    if (isValidWalletAddress(state.searchQuery)) {
      location.hash = profileHref(state.searchQuery);
      return;
    }
    if (state.searchQuery) {
      try {
        state.searchResults = await apiGet("/api/v1/search?q=" + encodeURIComponent(state.searchQuery) + "&limit=24");
      } catch (e) {
        state.searchResults = { items: [] };
      }
    } else {
      state.searchResults = null;
    }
    if (location.hash !== "#explore") location.hash = "#explore";
    else await renderExplore();
  };
  searchEl.addEventListener("input", (e) => {
    state.searchQuery = e.target.value.trim();
    if (!location.hash || location.hash === "#explore") renderExplore();
  });
  searchEl.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      runSearch();
    }
  });
  updateWalletButton();
  restoreExtensionSession();

  if (location.pathname.startsWith("/item/")) {
    const parts = location.pathname.slice("/item/".length).split("/");
    history.replaceState(null, "", "/#item/" + parts.join("/"));
  } else if (location.pathname.startsWith("/collection/")) {
    history.replaceState(null, "", "/#collection/" + location.pathname.slice("/collection/".length));
  }

  let health, stats, collections, listings, auctions, mintStatus;
  try {
    [health, stats, collections, listings, auctions] = await Promise.all([
      apiGet("/api/v1/health"),
      apiGet("/api/v1/stats"),
      apiGet("/api/v1/collections"),
      apiGet("/api/v1/listings"),
      apiGet("/api/v1/auctions"),
    ]);
  } catch (err) {
    document.getElementById("app").innerHTML =
      '<div class="panel"><h3>Marketplace unavailable</h3><p>' + esc(err.message) +
      '</p><button class="btn-primary" id="boot-retry" type="button">Retry</button></div>';
    const retry = document.getElementById("boot-retry");
    if (retry) retry.onclick = () => location.reload();
    return;
  }
  try {
    mintStatus = await apiGet("/api/v1/mint/status");
  } catch (e) {
    mintStatus = null;
  }
  state.health = health;
  state.stats = stats;
  state.collections = collections;
  state.listings = listings;
  state.auctions = auctions;
  state.mintStatus = mintStatus;
  if ((!location.hash || location.hash === "#explore") && location.pathname === "/mint") {
    history.replaceState(null, "", "/mint#mint");
  }
  setInterval(() => {
    if (document.hidden) return;
    const active = document.activeElement;
    if (active && (active.tagName === "INPUT" || active.tagName === "TEXTAREA" || active.tagName === "SELECT")) return;
    refreshMarketplaceView();
  }, 45000);

  document.getElementById("chain-badge").textContent =
    "Mode: " + health.mode + " · Height #" + health.indexed_height + " · Finality: " + health.recommended_confirmations + " blk";
  document.getElementById("footer-hash").textContent =
    "Contract Code Hash: " + shortHex(health.contract_code_hash);

  if (typeof window.loadBridgeNav === "function") {
    await window.loadBridgeNav();
  }

  window.addEventListener("hashchange", route);
  await route();
}

async function renderLaunchMint(collId) {
  setActiveNav("mint");
  const app = document.getElementById("app");
  app.innerHTML = '<div class="loading-box">Loading mint...</div>';
  try {
    const status = await apiGet("/api/v1/mints/" + encodeURIComponent(collId));
    const minted = Number(status.minted || 0);
    const max = Number(status.max_supply || 0);
    app.innerHTML =
      '<section class="hero mint-hero">' +
      "<div>" +
      '<p class="mint-kicker">' + esc(status.collection_name || "Collection mint") + "</p>" +
      "<h1>Mint " + esc(status.collection_name || "NFT") + "</h1>" +
      "<p>Public mint for this collection. Media is hosted by the creator, not by Blazar Bazaar.</p>" +
      '<div class="hero-actions">' +
      '<button class="btn-primary" id="btn-launch-mint">Mint for ' + esc(status.price_bbc || "0") + " BBC</button>" +
      (status.collection_id
        ? '<a class="btn-secondary" href="#collection/' + esc(status.collection_id) + '">View collection</a>'
        : "") +
      "</div></div></section>" +
      '<div class="stats-grid">' +
      '<div class="stat-box"><div class="label">Minted</div><div class="val">' + esc(minted) + " / " + esc(max) + "</div></div>" +
      '<div class="stat-box"><div class="label">Price</div><div class="val">' + esc(status.price_bbc || "0") + " BBC</div></div>" +
      '<div class="stat-box"><div class="label">Sale</div><div class="val">' + (status.sale_active ? "Live" : "Paused") + "</div></div>" +
      "</div>" +
      '<div class="panel"><div class="kv-row"><span>Mint contract</span><span class="mono">' + esc(status.mint_contract || "") + "</span></div>" +
      '<div class="kv-row"><span>Base URI</span><span class="mono">' + esc(status.base_uri || "") + "</span></div>" +
      '<div class="kv-row"><span>Launch code hash</span><span class="mono">b773b0bb1c26b25b08b1f2d71e0bb0e72b586a2c3563648b5743025240260047</span></div></div>';
    const btn = document.getElementById("btn-launch-mint");
    if (btn) {
      btn.onclick = async () => {
        try {
          const enc = await apiPost("/api/v1/tx/encode/launch-mint", { contract: status.mint_contract });
          enc.value_base = status.price_base || "0";
          showTxPayloadModal("Mint " + (status.collection_name || "NFT"), enc);
        } catch (err) {
          alert(err.message);
        }
      };
    }
  } catch (err) {
    app.innerHTML = '<div class="panel"><h3>Mint unavailable</h3><p>' + esc(err.message) + "</p></div>";
  }
}

window.state = state;
window.apiGet = apiGet;
window.apiPost = apiPost;
window.showTxPayloadModal = showTxPayloadModal;
window.extensionProvider = extensionProvider;
window.setActiveNav = setActiveNav;
window.refreshMarketplaceView = refreshMarketplaceView;

boot();
