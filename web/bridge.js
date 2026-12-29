"use strict";

(function () {
  const ONE = 10n ** 18n;
  const MAX_TX = 100n * ONE;
  const POLL_MS = 15000;

  const ui = {
    cfg: null,
    status: null,
    baseAccount: "",
    bbcAccount: "",
    locks: [],
    burns: [],
    claims: [],
    pollTimer: null,
    lastError: "",
  };

  function $(id) {
    return document.getElementById(id);
  }

  function esc(s) {
    return String(s ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function bbcText(base) {
    try {
      const v = BigInt(String(base));
      const whole = v / ONE;
      const frac = (v % ONE).toString().padStart(18, "0").replace(/0+$/, "");
      return frac ? whole.toString() + "." + frac : whole.toString();
    } catch (e) {
      return String(base || "0");
    }
  }

  function parseBbcAmount(text) {
    const raw = String(text || "").trim();
    if (!/^\d+(\.\d{1,18})?$/.test(raw)) throw new Error("Enter an amount in BBC with up to 18 decimals.");
    const [w, f = ""] = raw.split(".");
    return BigInt(w) * ONE + BigInt((f + "0".repeat(18)).slice(0, 18));
  }

  function apiErrorMessage(data, status) {
    const err = data && data.error;
    if (typeof err === "string" && err) return err;
    if (err && typeof err.message === "string" && err.message) return err.message;
    return "HTTP " + status;
  }

  async function apiGet(path) {
    const res = await fetch(path);
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(apiErrorMessage(data, res.status));
    return data;
  }

  async function apiPost(path, payload) {
    const res = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload || {}),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(apiErrorMessage(data, res.status));
    return data;
  }

  async function baseRpc(method, params) {
    const body = await apiPost("/api/v1/bridge/base-rpc", { method, params: params || [] });
    if (body.error) throw new Error(body.error.message || "Base RPC error");
    return body.result;
  }

  async function ethCall(dataHex) {
    const token = ui.cfg.base.token;
    return baseRpc("eth_call", [{ to: token, data: dataHex }, "latest"]);
  }

  function decodeBool(hex) {
    return BigInt(hex || "0x0") !== 0n;
  }

  function decodeUint(hex) {
    return BigInt(hex || "0x0");
  }

  function explorerTx(txid) {
    const base = (ui.cfg && ui.cfg.explorerBaseUrl) || "https://explorer.blazarforce.net";
    const id = String(txid || "").replace(/^0x/, "");
    return base.replace(/\/$/, "") + "/#/tx/" + encodeURIComponent(id);
  }

  function installMockWallets() {
    if (!ui.cfg || !ui.cfg.mock) return;
    if (!window.ethereum) {
      const mockEth = {
        isMock: true,
        request: async ({ method, params }) => {
          if (method === "eth_requestAccounts" || method === "eth_accounts") {
            return ["0x2222222222222222222222222222222222222222"];
          }
          if (method === "eth_chainId") return "0x14a34";
          if (method === "wallet_switchEthereumChain") return null;
          if (method === "eth_sendTransaction") {
            const tx = (params && params[0]) || {};
            const data = String(tx.data || "");
            if (data.startsWith("0x" + window.BridgeCrypto.bytesToHex(window.BridgeCrypto.selector("burnToBBC(bytes32,uint256)")))) {
              const bbcTo = "0x" + data.slice(10, 74);
              const amount = BigInt("0x" + data.slice(74, 138)).toString();
              const rec = await apiPost("/api/v1/bridge/mock/burn", {
                from: tx.from,
                bbc_to: bbcTo,
                amount,
              });
              return rec.txHash;
            }
            if (data.startsWith("0x" + window.BridgeCrypto.bytesToHex(window.BridgeCrypto.selector("claim(bytes32,uint32,uint64,address,uint256,bytes[])")))) {
              const lockNonce = BigInt("0x" + data.slice(10 + 64 + 64, 10 + 64 + 64 + 64)).toString();
              const rec = await apiPost("/api/v1/bridge/mock/claim", { lock_nonce: lockNonce });
              return rec.txHash;
            }
            throw new Error("Mock wallet cannot send this transaction.");
          }
          throw new Error("Unsupported mock method " + method);
        },
      };
      window.ethereum = mockEth;
    }
    if (!window.blazar) {
      window.blazar = {
        isBlazar: true,
        version: "mock",
        connect: async () => ({
          address: "bbc1qrcgwaf4skmthcj3yp5u3prmz9tmyyt6z4m0zh2rn9pm8l6augv4suhrq46",
          publicKeyHex: null,
          chainId: 3149922305,
          network: "mainnet",
        }),
        isConnected: async () => true,
        getAccount: async () => ({
          address: "bbc1qrcgwaf4skmthcj3yp5u3prmz9tmyyt6z4m0zh2rn9pm8l6augv4suhrq46",
          publicKeyHex: null,
          locked: false,
        }),
        signAndSendTransaction: async (tx) => {
          const rec = await apiPost("/api/v1/bridge/mock/lock", {
            to: ui.baseAccount || "0x2222222222222222222222222222222222222222",
            amount: String(tx.valueBase || "0"),
          });
          return { txid: rec.txid, simulation: rec.simulation };
        },
      };
    }
  }

  async function connectBase() {
    installMockWallets();
    if (!window.ethereum || typeof window.ethereum.request !== "function") {
      throw new Error("No Base wallet found. Install MetaMask or Coinbase Wallet.");
    }
    const accounts = await window.ethereum.request({ method: "eth_requestAccounts" });
    const chainId = await window.ethereum.request({ method: "eth_chainId" });
    const want = "0x" + Number(ui.cfg.base.chainId).toString(16);
    if (String(chainId).toLowerCase() !== want && !ui.cfg.mock) {
      try {
        await window.ethereum.request({
          method: "wallet_switchEthereumChain",
          params: [{ chainId: want }],
        });
      } catch (e) {
        throw new Error("Switch the Base wallet to chain " + ui.cfg.base.chainId + " (Base Sepolia).");
      }
    }
    ui.baseAccount = String((accounts && accounts[0]) || "").toLowerCase();
    if (!/^0x[0-9a-f]{40}$/.test(ui.baseAccount)) throw new Error("Base wallet returned an invalid account.");
    sessionStorage.setItem("bbc_bridge_base", ui.baseAccount);
  }

  async function connectBbc() {
    installMockWallets();
    const p = window.blazar;
    if (!p || p.isBlazar !== true || typeof p.connect !== "function") {
      if (window.state && window.state.walletAddress) {
        ui.bbcAccount = window.state.walletAddress;
        return;
      }
      throw new Error("Connect Blazar Wallet (extension) to use a BBC address.");
    }
    const acct = await p.connect();
    ui.bbcAccount = String((acct && acct.address) || "").trim();
    if (!ui.bbcAccount) throw new Error("Blazar Wallet did not return an address.");
    sessionStorage.setItem("bbc_bridge_bbc", ui.bbcAccount);
  }

  async function readVaultViews() {
    try {
      const views = await apiGet("/api/v1/bridge/vault-state");
      if (views && views.ok) {
        return {
          vaultPaused: views.paused === true,
          releaseRemaining: views.dailyRemaining != null ? BigInt(views.dailyRemaining) : null,
          dayIndex: views.dayIndex,
          source: views.source || "bbc_call",
        };
      }
    } catch (e) {
      // Fall back to the advisory status API if the vault view call fails.
    }
    return { vaultPaused: null, releaseRemaining: null, dayIndex: null, source: "fallback" };
  }

  async function readOnChainState() {
    const C = window.BridgeCrypto;
    const pausedHex = await ethCall("0x" + C.bytesToHex(C.encodeCall("paused()", [])));
    const mintLimitHex = await ethCall("0x" + C.bytesToHex(C.encodeCall("DAILY_MINT_LIMIT()", [])));
    const day = BigInt(Math.floor(Date.now() / 1000 / 86400));
    const mintedHex = await ethCall(
      "0x" + C.bytesToHex(C.concat ? C.encodeCall("mintedOnDay(uint256)", [day]) : C.encodeCall("mintedOnDay(uint256)", [day]))
    );
    const maxClaimHex = await ethCall("0x" + C.bytesToHex(C.encodeCall("MAX_CLAIM()", [])));
    const maxBurnHex = await ethCall("0x" + C.bytesToHex(C.encodeCall("MAX_BURN()", [])));
    const paused = decodeBool(pausedHex);
    const mintLimit = decodeUint(mintLimitHex);
    const minted = decodeUint(mintedHex);
    const remainingClaim = mintLimit > minted ? mintLimit - minted : 0n;
    const vault = await readVaultViews();
    return {
      tokenPaused: paused,
      mintLimit,
      minted,
      remainingClaim,
      maxClaim: decodeUint(maxClaimHex),
      maxBurn: decodeUint(maxBurnHex),
      vaultPaused: vault.vaultPaused,
      releaseRemaining: vault.releaseRemaining,
      dayIndex: vault.dayIndex,
      vaultSource: vault.source,
    };
  }

  function statusPaused(status) {
    const vault = status && status.data && status.data.contracts && status.data.contracts.vault;
    const token = status && status.data && status.data.contracts && status.data.contracts.token;
    return {
      vault: vault ? vault.paused : null,
      token: token ? token.paused : null,
    };
  }

  function remainingFromStatus(status, direction) {
    const d = status && status.data && status.data.bridges && status.data.bridges[direction];
    if (!d || !d.daily || d.daily.remaining == null) return null;
    try {
      return BigInt(d.daily.remaining);
    } catch (e) {
      return null;
    }
  }

  function blockReason(direction, amount, chain, status) {
    if (amount <= 0n) return "Amount must be greater than zero.";
    if (amount > MAX_TX) return "Amount exceeds the 100 BBC per-transaction cap.";
    const pauses = statusPaused(status);
    const vaultPaused = chain.vaultPaused != null ? chain.vaultPaused : pauses.vault;
    if (direction === "bbcToBase") {
      if (chain.tokenPaused === true || vaultPaused === true) return "Bridge is paused. New claims and locks are blocked.";
      if (chain.tokenPaused == null || vaultPaused == null) return "Pause state is unknown; refusing to proceed.";
      if (chain.remainingClaim != null && amount > chain.remainingClaim) {
        return "Amount exceeds the remaining daily claim allowance on the token.";
      }
    } else {
      if (chain.tokenPaused === true || vaultPaused === true) return "Bridge is paused. Burns and releases are blocked.";
      if (chain.tokenPaused == null || vaultPaused == null) return "Pause state is unknown; refusing to proceed.";
      const left = chain.releaseRemaining != null ? chain.releaseRemaining : remainingFromStatus(status, "baseToBbc");
      if (left != null && amount > left) {
        return "Amount exceeds the remaining daily release allowance on the vault. The burn can wait for the next day's release window.";
      }
    }
    return "";
  }

  function setStatus(text, kind) {
    const el = $("bridge-status");
    if (!el) return;
    el.textContent = text;
    el.className = "wallet-status" + (kind ? " " + kind : "");
  }

  function limitsHtml(chain, status) {
    const bbcToBase = remainingFromStatus(status, "bbcToBase");
    const baseToBbc = chain.releaseRemaining != null ? chain.releaseRemaining : remainingFromStatus(status, "baseToBbc");
    const pauses = statusPaused(status);
    const vaultPaused = chain.vaultPaused != null ? chain.vaultPaused : pauses.vault;
    return (
      '<div class="stats-grid bridge-limits">' +
      '<div class="stat-box"><div class="label">Per-tx cap</div><div class="val">100 BBC</div></div>' +
      '<div class="stat-box"><div class="label">Daily cap</div><div class="val">1,000 BBC</div></div>' +
      '<div class="stat-box"><div class="label">Claim allowance left</div><div class="val">' +
      esc(bbcToBase == null ? bbcText(chain.remainingClaim) : bbcText(bbcToBase)) +
      " BBC</div></div>" +
      '<div class="stat-box"><div class="label">Release allowance left</div><div class="val">' +
      esc(baseToBbc == null ? "unknown" : bbcText(baseToBbc)) +
      " BBC</div></div>" +
      "</div>" +
      '<p class="wallet-help">Daily caps cover different directions: the BBC vault caps <strong>releases</strong> (Base → BBC), and the Base token caps <strong>claims</strong> (BBC → Base). A burn can succeed on Base and still wait for the next vault release window.</p>' +
      '<div class="kv-row"><span>Token paused</span><span>' +
      esc(chain.tokenPaused == null ? "unknown" : chain.tokenPaused ? "yes" : "no") +
      "</span></div>" +
      '<div class="kv-row"><span>Vault paused</span><span>' +
      esc(vaultPaused == null ? "unknown" : vaultPaused ? "yes" : "no") +
      (chain.vaultSource === "fallback" ? " (status API fallback)" : "") +
      "</span></div>" +
      (chain.dayIndex != null
        ? '<div class="kv-row"><span>Vault day index</span><span>' + esc(chain.dayIndex) + "</span></div>"
        : "")
    );
  }

  function buyHtml() {
    const buy = (ui.cfg && ui.cfg.buy) || {};
    const dex = String(buy.dexUrl || "").trim();
    const pool = String(buy.poolAddress || "").trim();
    let extra = "<p>Buying wBBC on Base is coming soon. There is no wBBC liquidity pool on Base yet.</p>";
    if (dex && /^https:\/\//.test(dex)) {
      extra += '<p><a class="btn-secondary" href="' + esc(dex) + '" rel="noopener noreferrer">Open DEX</a></p>';
    }
    if (pool) extra += '<p class="mono">Pool: ' + esc(pool) + "</p>";
    return '<div class="panel" id="bridge-buy"><h3>Buy BBC</h3>' + extra + "</div>";
  }

  function locksHtml() {
    if (!ui.locks.length) return "<p class=\"wallet-help\">No locks yet.</p>";
    return ui.locks
      .map((l) => {
        const conf = l.confirmations || {};
        const tx = l.lock && l.lock.txHash;
        return (
          '<div class="bridge-track">' +
          "<strong>Lock #" +
          esc(l.lockNonce) +
          "</strong> · " +
          esc(bbcText(l.amount)) +
          " BBC · " +
          esc(l.state) +
          "<div>Confirmations: " +
          esc(conf.current) +
          " / " +
          esc(conf.required) +
          "</div>" +
          (tx ? '<div><a href="' + esc(explorerTx(tx)) + '">BBC lock tx</a></div>' : "") +
          (l.state === "claimable"
            ? '<button class="btn-primary" data-claim="' + esc(l.lockNonce) + '">Claim wBBC on Base</button>'
            : "") +
          "</div>"
        );
      })
      .join("");
  }

  function releaseLabel(state) {
    switch (state) {
      case "pending":
        return "Release is queued. Operators have not submitted a payout yet.";
      case "sent":
        return "A release transaction was sent and is waiting for a BBC receipt.";
      case "confirmed":
        return "Release confirmed on BBC.";
      case "failed_retryable":
        return "The last release attempt failed and will be retried. Your burn is still waiting.";
      case "final_already_released":
        return "This burn was already released on BBC.";
      case "manual_review":
        return "This release needs operator review before BBC can be paid out. Do not burn again for the same funds.";
      default:
        return "Release state is unknown.";
    }
  }

  function burnsHtml() {
    if (!ui.burns.length) return "<p class=\"wallet-help\">No burns yet.</p>";
    return ui.burns
      .map((b) => {
        const votes = (b.releaseVotes && b.releaseVotes.count) || 0;
        const releaseState = b.releaseState || "";
        const verified =
          (releaseState === "confirmed" || releaseState === "final_already_released") &&
          b.onchainReleased === true;
        const rel =
          (b.releaseTxids && b.releaseTxids[0]) ||
          (b.release && b.release.transaction && b.release.transaction.txHash) ||
          "";
        return (
          '<div class="bridge-track">' +
          "<strong>Burn #" +
          esc(b.burnNonce) +
          "</strong> · " +
          esc(bbcText(b.amount)) +
          " BBC · " +
          esc(verified ? "released" : b.state) +
          "<div>Burned on Base: " +
          esc((b.burn && b.burn.txHash) || "") +
          "</div>" +
          "<div>Finalized on Base: " +
          esc(b.baseFinalized ? "yes" : "waiting") +
          "</div>" +
          "<div>Release votes: " +
          esc(votes) +
          " / 2</div>" +
          "<div>Release state: " +
          esc(releaseState || "unknown") +
          "</div>" +
          "<div>" +
          esc(releaseLabel(releaseState)) +
          "</div>" +
          (b.receiptStatus
            ? "<div>Receipt: " + esc(b.receiptStatus) + "</div>"
            : "") +
          (verified && rel
            ? '<div>Released: <a href="' + esc(explorerTx(rel)) + '">' + esc(rel) + "</a></div>"
            : "") +
          "</div>"
        );
      })
      .join("");
  }

    async function refreshLists() {
    try {
      ui.status = await apiGet("/api/v1/bridge/status");
    } catch (e) {
      // Keep the last advisory snapshot; on-chain checks still run before actions.
    }
    try {
      const locks = await apiGet("/api/v1/bridge/locks");
      ui.locks = (locks.items || (locks.data && locks.data.items) || []).slice();
    } catch (e) {
      ui.locks = [];
    }
    try {
      const burns = await apiGet("/api/v1/bridge/burns");
      ui.burns = (burns.items || (burns.data && burns.data.items) || []).slice();
      const releases = (ui.status && ui.status.releases) || [];
      for (const burn of ui.burns) {
        const rel = releases.find((r) => String(r.burnId || "").toLowerCase() === String(burn.burnId || "").toLowerCase());
        if (rel) {
          burn.releaseState = rel.state || burn.releaseState;
          burn.releaseTxids = rel.releaseTxids || burn.releaseTxids;
          burn.receiptStatus = rel.receiptStatus || burn.receiptStatus;
          burn.submitted = rel.submitted === true;
        }
        if (burn.burnId) {
          try {
            const votes = await apiGet("/api/v1/bridge/vault-votes?burn_id=" + encodeURIComponent(burn.burnId));
            if (votes && votes.ok) burn.releaseVotes = { count: votes.count, required: votes.required || 2 };
          } catch (e) {
            // Keep the advisory vote count if the vault log read fails.
          }
          try {
            const check = await apiGet("/api/v1/bridge/release-check?burn_id=" + encodeURIComponent(burn.burnId));
            if (check && check.ok) burn.onchainReleased = check.released === true;
          } catch (e) {
            burn.onchainReleased = false;
          }
        }
      }
    } catch (e) {
      ui.burns = [];
    }
    ui.claims = [];
    if (ui.baseAccount) {
      try {
        let cursor = "";
        for (let page = 0; page < 5; page++) {
          const qs = "limit=20" + (cursor ? "&cursor=" + encodeURIComponent(cursor) : "");
          const payload = await apiGet(
            "/api/v1/bridge/claims/" + encodeURIComponent(ui.baseAccount) + "?" + qs
          );
          const parsed = window.BridgeCrypto.parseBoardClaimsPage(payload);
          ui.claims = ui.claims.concat(parsed.items);
          if (!parsed.nextCursor) break;
          cursor = parsed.nextCursor;
        }
      } catch (e) {
        ui.claims = [];
      }
    }
    const lockBox = $("bridge-locks");
    const burnBox = $("bridge-burns");
    const claimBox = $("bridge-claims");
    const reviewBox = $("bridge-manual-review");
    if (lockBox) lockBox.innerHTML = locksHtml();
    if (burnBox) burnBox.innerHTML = burnsHtml();
    if (claimBox) claimBox.innerHTML = claimsHtml();
    if (reviewBox) reviewBox.innerHTML = manualReviewHtml();
    bindClaimButtons();
  }

  function manualReviewCount(status) {
    const value = status && (status.manualReview || (status.data && status.data.manualReview));
    if (typeof value === "number") return value;
    if (value && typeof value.count === "number") return value.count;
    return 0;
  }

  function manualReviewHtml() {
    const held = ui.burns.filter((b) => {
      if (b.releaseState !== "manual_review") return false;
      if (!ui.baseAccount) return false;
      return String(b.from || "").toLowerCase() === String(ui.baseAccount).toLowerCase();
    });
    if (!held.length) return "";
    const count = manualReviewCount(ui.status);
    return (
      '<div class="panel" id="bridge-manual-review-notice"><h3>Manual review</h3><p>' +
      esc(
        "A burn of yours is held for operator review and will not be released until that review finishes. Do not burn again for the same funds."
      ) +
      (count ? " Relayer manual-review count: " + esc(count) + "." : "") +
      "</p></div>"
    );
  }

  function claimsHtml() {
    if (!ui.baseAccount) return "";
    if (!ui.claims.length) return '<p class="wallet-help">No signature-board claims for this Base address yet.</p>';
    return ui.claims
      .map((c) => {
        return (
          '<div class="bridge-track">' +
          "<strong>Claim " +
          esc(c.lockNonce) +
          "</strong> · " +
          esc(c.status) +
          "<div>Confirmations: " +
          esc(c.confirmations.current == null ? "unknown" : c.confirmations.current) +
          " / " +
          esc(c.confirmations.required) +
          "</div>" +
          (c.claimedTx ? "<div>Claimed tx: " + esc(c.claimedTx) + "</div>" : "") +
          "</div>"
        );
      })
      .join("");
  }

  function bindClaimButtons() {
    document.querySelectorAll("[data-claim]").forEach((btn) => {
      btn.onclick = () => claimLock(btn.getAttribute("data-claim"));
    });
  }

  async function claimLock(lockNonce) {
    try {
      if (!ui.baseAccount) await connectBase();
      const lock = ui.locks.find((l) => String(l.lockNonce) === String(lockNonce));
      if (!lock) throw new Error("Lock not found.");
      const chain = await apiGet("/api/v1/bridge/bbc-chain");
      const need =
        (chain.finality && (chain.finality.recommended_confirmations || chain.finality.recommendedConfirmations)) ||
        120;
      const best = chain.best_height || chain.bestHeight || 0;
      const height = (lock.lock && lock.lock.blockHeight) || 0;
      const current = Math.max(0, Number(best) - Number(height));
      if (current < Number(need)) {
        throw new Error("Lock has " + current + " / " + need + " confirmations.");
      }
      const recent = (ui.status && ui.status.recentLocks) || [];
      const recentHit =
        recent.find((item) => String(item.lockNonce || "") === String(lockNonce)) ||
        recent.find(
          (item) =>
            !item.lockNonce &&
            String(item.to || "").toLowerCase() === String(lock.to || ui.baseAccount).toLowerCase()
        );
      const claimTx =
        (recentHit && (recentHit.txid || recentHit.txHash)) ||
        (lock.lock && lock.lock.txHash) ||
        "";
      const claimIndex =
        (recentHit && recentHit.eventIndex != null ? recentHit.eventIndex : null) ??
        ((lock.lock && lock.lock.eventIndex) || 0);
      const claimId = window.BridgeCrypto.claimId(claimTx, claimIndex);
      const C = window.BridgeCrypto;
      const boardPayload = await apiGet("/api/v1/bridge/claim/" + encodeURIComponent(claimId));
      const claim = C.parseBoardClaim(boardPayload);
      C.validateBoardClaim(claim, {
        chainId: ui.cfg.base.chainId,
        verifyingContract: ui.cfg.base.token,
        bbcChainId: ui.cfg.bbc.chainId,
        bbcVault: ui.cfg.bbc.vaultHex,
      });
      if (claim.status === "claimed") throw new Error("This lock is already claimed.");
      if (claim.status !== "ready") throw new Error("Claim signatures are not ready yet.");
      const operators = [];
      for (const item of claim.signatures) {
        const data =
          "0x" +
          C.bytesToHex(C.encodeCall("isOperator(address)", [C.pad32(C.addressBytes(item.signer))]));
        const ok = decodeBool(await ethCall(data));
        if (ok) operators.push(item.signer);
      }
      const sorted = C.submitBoardSignatures(claim, operators);
      const claimedData =
        "0x" +
        C.bytesToHex(
          C.encodeCall("isClaimed(bytes32,uint32)", [C.bytes32(claim.bbcTxId), Number(claim.bbcEventIndex)])
        );
      if (decodeBool(await ethCall(claimedData))) throw new Error("This lock is already claimed.");
      const call = C.encodeClaim(
        claim.bbcTxId,
        claim.bbcEventIndex,
        claim.lockNonce,
        claim.to,
        claim.amount,
        sorted.map((s) => s.signature)
      );
      setStatus("Confirm the claim transaction in your Base wallet. The wallet does not sign a claim message.", "waiting");
      const txHash = await window.ethereum.request({
        method: "eth_sendTransaction",
        params: [
          {
            from: ui.baseAccount,
            to: ui.cfg.base.token,
            data: "0x" + C.bytesToHex(call),
          },
        ],
      });
      setStatus("Claim submitted: " + txHash, "ok");
      await refreshLists();
    } catch (err) {
      setStatus(err.message || String(err), "error");
    }
  }

  async function submitBurn() {
    try {
      if (!ui.cfg.configured) throw new Error("Bridge not configured.");
      if (!ui.baseAccount) await connectBase();
      const dest = $("bridge-bbc-to").value.trim();
      const amount = parseBbcAmount($("bridge-burn-amount").value);
      const decoded = window.decodeBbcAddress ? window.decodeBbcAddress(dest) : "";
      if (!decoded) throw new Error("Enter a valid BBC bech32m address.");
      const checked = await apiPost("/api/v1/bridge/validate-burn", { bbc_to: dest });
      const chain = await readOnChainState();
      const reason = blockReason("baseToBbc", amount, chain, ui.status);
      if (reason) throw new Error(reason);
      const C = window.BridgeCrypto;
      const data = "0x" + C.bytesToHex(C.encodeBurnToBBC(checked.bbcToHex, amount));
      setStatus("Confirm burnToBBC in your Base wallet. Burns are irreversible.", "waiting");
      const txHash = await window.ethereum.request({
        method: "eth_sendTransaction",
        params: [{ from: ui.baseAccount, to: ui.cfg.base.token, data }],
      });
      setStatus("Burn submitted: " + txHash + ". Tracking finality, release votes, and release state.", "ok");
      await refreshLists();
    } catch (err) {
      setStatus(err.message || String(err), "error");
    }
  }

  async function submitLock() {
    try {
      if (!ui.cfg.configured) throw new Error("Bridge not configured.");
      if (!ui.bbcAccount) await connectBbc();
      if (!ui.baseAccount) await connectBase();
      const amount = parseBbcAmount($("bridge-lock-amount").value);
      const chain = await readOnChainState();
      const reason = blockReason("bbcToBase", amount, chain, ui.status);
      if (reason) throw new Error(reason);
      const quote = await apiPost("/api/v1/bridge/simulate-lock", {});
      $("bridge-lock-gas").textContent =
        "Simulation " +
        (quote.ok ? "ok" : "failed") +
        ". Estimated gas " +
        (quote.gas_used || "?") +
        ", fee " +
        bbcText(quote.fee_base || "0") +
        " BBC.";
      if (!quote.ok) throw new Error("bbc_simulate failed.");
      const evm = ui.baseAccount.replace(/^0x/, "");
      const p = window.blazar;
      if (!p || typeof p.signAndSendTransaction !== "function") {
        throw new Error("Blazar Wallet is required to lock BBC.");
      }
      setStatus("Approve the vault lock in Blazar Wallet.", "waiting");
      const res = await p.signAndSendTransaction({
        type: "contractCall",
        contract: ui.cfg.bbc.vault,
        entry: "lock",
        argsHex: evm,
        valueBase: amount.toString(),
        maxStorageDeposit: "1000000000000000000",
      });
      setStatus("Lock submitted: " + (res.txid || "") + ". Waiting for confirmations.", "ok");
      await refreshLists();
    } catch (err) {
      setStatus(err.message || String(err), "error");
    }
  }

  function startPoll() {
    stopPoll();
    ui.pollTimer = setInterval(() => {
      if (document.hidden) return;
      refreshLists().catch(() => {});
    }, POLL_MS);
  }

  function stopPoll() {
    if (ui.pollTimer) clearInterval(ui.pollTimer);
    ui.pollTimer = null;
  }

  async function renderBridge() {
    if (typeof window.setActiveNav === "function") window.setActiveNav("bridge");
    const app = $("app");
    app.innerHTML = '<div class="loading-box">Loading Get BBC...</div>';
    try {
      ui.cfg = await apiGet("/api/v1/bridge/config");
    } catch (e) {
      app.innerHTML = '<div class="panel"><h3>Get BBC unavailable</h3><p>' + esc(e.message) + "</p></div>";
      return;
    }
    if (!ui.cfg.enabled) {
      location.hash = "#explore";
      return;
    }
    installMockWallets();
    if (!ui.baseAccount) ui.baseAccount = sessionStorage.getItem("bbc_bridge_base") || "";
    if (!ui.bbcAccount) ui.bbcAccount = sessionStorage.getItem("bbc_bridge_bbc") || "";
    if (window.state && window.state.walletAddress && !ui.bbcAccount) {
      ui.bbcAccount = window.state.walletAddress;
    }
    if (!ui.cfg.configured) {
      app.innerHTML =
        '<section class="hero"><div><p class="mint-kicker">Testnet bridge</p><h1>Get BBC</h1>' +
        "<p>Bridge not configured. Contract addresses and relayer endpoints are empty until an operator sets them. This page stays on Base Sepolia and is unlisted.</p></div></section>" +
        buyHtml();
      return;
    }
    let chain = {
      tokenPaused: null,
      remainingClaim: 0n,
    };
    try {
      ui.status = await apiGet("/api/v1/bridge/status");
    } catch (e) {
      ui.status = null;
    }
    try {
      chain = await readOnChainState();
    } catch (e) {
      const vault = await readVaultViews();
      chain = {
        tokenPaused: null,
        remainingClaim: 0n,
        vaultPaused: vault.vaultPaused,
        releaseRemaining: vault.releaseRemaining,
        dayIndex: vault.dayIndex,
        vaultSource: vault.source,
      };
    }
    const defaultBbc = ui.bbcAccount || "";
    app.innerHTML =
      '<section class="hero"><div><p class="mint-kicker">Base Sepolia · unlisted</p><h1>Get BBC</h1>' +
      "<p>Move BBC between Blazar Bot Chain and Base, then use it in the Bazaar. The relayer API is advisory; this page checks pause, caps, confirmations, and claim signatures itself.</p>" +
      '<div class="hero-actions">' +
      '<button class="btn-primary" id="bridge-connect-base">Connect Base wallet</button>' +
      '<button class="btn-secondary" id="bridge-connect-bbc">Connect Blazar Wallet</button>' +
      "</div>" +
      '<p class="wallet-help" id="bridge-who">Base: ' +
      esc(ui.baseAccount || "not connected") +
      " · BBC: " +
      esc(ui.bbcAccount || "not connected") +
      "</p></div></section>" +
      '<div class="panel"><h3>Limits and pause state</h3>' +
      limitsHtml(chain, ui.status) +
      "</div>" +
      '<div id="bridge-manual-review"></div>' +
      '<div class="bridge-grid">' +
      '<div class="panel"><h3>Base → BBC</h3>' +
      "<p>Burn wBBC on Base with <code>burnToBBC</code>. BBC is released from the vault after 2-of-3 operator votes.</p>" +
      '<div class="field"><label for="bridge-bbc-to">BBC destination</label>' +
      '<input id="bridge-bbc-to" value="' +
      esc(defaultBbc) +
      '" placeholder="bbc1..." autocomplete="off" /></div>' +
      '<div class="field"><label for="bridge-burn-amount">Amount (wBBC)</label>' +
      '<input id="bridge-burn-amount" inputmode="decimal" placeholder="10" /></div>' +
      '<button class="btn-primary" id="bridge-burn-btn">Burn to BBC</button>' +
      '<div id="bridge-burns">' +
      burnsHtml() +
      "</div></div>" +
      '<div class="panel"><h3>BBC → Base</h3>' +
      "<p>Lock BBC on the vault, wait for confirmations, then submit a 2-of-3 claim. Your wallet never signs a claim message.</p>" +
      '<div class="field"><label for="bridge-lock-amount">Amount (BBC)</label>' +
      '<input id="bridge-lock-amount" inputmode="decimal" placeholder="10" /></div>' +
      '<p class="wallet-help" id="bridge-lock-gas"></p>' +
      '<button class="btn-primary" id="bridge-lock-btn">Simulate and lock BBC</button>' +
      '<div id="bridge-locks">' +
      locksHtml() +
      '</div><div id="bridge-claims"></div></div></div>' +
      buyHtml() +
      '<p id="bridge-status" class="wallet-status" role="status"></p>';

    $("bridge-connect-base").onclick = async () => {
      try {
        await connectBase();
        $("bridge-who").textContent = "Base: " + ui.baseAccount + " · BBC: " + (ui.bbcAccount || "not connected");
        await refreshLists();
      } catch (err) {
        setStatus(err.message, "error");
      }
    };
    $("bridge-connect-bbc").onclick = async () => {
      try {
        await connectBbc();
        $("bridge-who").textContent = "Base: " + (ui.baseAccount || "not connected") + " · BBC: " + ui.bbcAccount;
        if ($("bridge-bbc-to") && !$("bridge-bbc-to").value) $("bridge-bbc-to").value = ui.bbcAccount;
      } catch (err) {
        setStatus(err.message, "error");
      }
    };
    $("bridge-burn-btn").onclick = submitBurn;
    $("bridge-lock-btn").onclick = submitLock;
    bindClaimButtons();
    await refreshLists();
    startPoll();
  }

  window.renderBridge = renderBridge;
  window.stopBridgePoll = stopPoll;

  window.loadBridgeNav = async function loadBridgeNav() {
    try {
      const cfg = await apiGet("/api/v1/bridge/config");
      const link = document.getElementById("nav-bridge");
      if (link) link.classList.toggle("hidden", !cfg.enabled);
      return cfg;
    } catch (e) {
      return { enabled: false };
    }
  };
})();
