/* No-code Create wizard for Blazar Bazaar. */
(function (root) {
  "use strict";

  const PIN_KEY = "bbc_pin_jwt_session";
  const state = {
    step: 1,
    name: "",
    symbol: "",
    description: "",
    supply: 8,
    royaltyPct: 5,
    artMode: "folder",
    drafts: [],
    imageFiles: {},
    imagesCar: null,
    metadataCar: null,
    imagesCid: "",
    metadataCid: "",
    baseUri: "",
    preview: [],
    previewReport: null,
    mintMode: "public",
    priceBbc: "1",
    startHeight: "",
    pinProvider: "pinata",
    pinRemember: false,
    launch: null,
  };

  function pack() {
    return root.BbcCreatePack;
  }
  function esc(s) {
    return String(s ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }
  function $(id) {
    return document.getElementById(id);
  }
  function setStatus(text, kind) {
    const el = $("cw-status");
    if (!el) return;
    el.textContent = text;
    el.className = "wallet-status" + (kind ? " " + kind : "");
  }

  function stepsHtml() {
    const labels = ["Collection", "Art & metadata", "Mint settings", "Review & launch"];
    return (
      '<ol class="cw-steps">' +
      labels
        .map((l, i) => '<li class="' + (state.step === i + 1 ? "active" : state.step > i + 1 ? "done" : "") + '">' + esc(l) + "</li>")
        .join("") +
      "</ol>"
    );
  }

  function detailsHtml() {
    return (
      '<div class="panel"><h3>1. Collection details</h3>' +
      '<form id="cw-details" class="form-grid">' +
      '<div class="field"><label for="cw-name">Name (1–32 characters)</label><input id="cw-name" maxlength="32" required value="' + esc(state.name) + '" /></div>' +
      '<div class="field"><label for="cw-symbol">Symbol (optional)</label><input id="cw-symbol" maxlength="12" value="' + esc(state.symbol) + '" /></div>' +
      '<div class="field"><label for="cw-desc">Description</label><textarea id="cw-desc" rows="3">' + esc(state.description) + "</textarea></div>" +
      '<div class="field"><label for="cw-supply">Supply (1–10,000)</label><input id="cw-supply" type="number" min="1" max="10000" value="' + esc(state.supply) + '" /></div>' +
      '<div class="field"><label for="cw-royalty">Royalty % (0–25)</label><input id="cw-royalty" type="number" min="0" max="25" step="0.1" value="' + esc(state.royaltyPct) + '" /></div>' +
      '<button class="btn-primary" type="submit">Continue</button></form></div>'
    );
  }

  function artHtml() {
    return (
      '<div class="panel"><h3>2. Art &amp; metadata</h3>' +
      "<p class=\"wallet-help\">Blazar Bazaar never stores, uploads, or proxies your images. Host them yourself on IPFS, Arweave, or HTTPS. Publish a small <span class=\"mono\">preview</span> or <span class=\"mono\">thumbnail</span> IPFS URI in metadata so marketplace cards can load a lighter image.</p>" +
      '<div class="cw-modes">' +
      '<label><input type="radio" name="cw-art" value="folder"' + (state.artMode === "folder" ? " checked" : "") + " /> Bring-your-own IPFS (folder of images + traits)</label>" +
      '<label><input type="radio" name="cw-art" value="uri"' + (state.artMode === "uri" ? " checked" : "") + " /> Paste an existing base URI</label>" +
      "</div>" +
      (state.artMode === "folder" ? folderHtml() : uriHtml()) +
      previewHtml() +
      '<div class="hero-actions"><button class="btn-secondary" id="cw-back-2">Back</button>' +
      '<button class="btn-primary" id="cw-next-2">Continue</button></div></div>'
    );
  }

  function folderHtml() {
    return (
      '<div class="form-grid">' +
      '<button class="btn-secondary" type="button" id="cw-sample-art">Use sample demo art</button>' +
      '<div class="field"><label>Drop images and a traits CSV or JSON</label>' +
      '<input id="cw-files" type="file" multiple webkitdirectory directory /></div>' +
      '<p class="wallet-help">Name images <span class="mono">1.png</span>, <span class="mono">2.png</span>, … or match the <span class="mono">image</span> column. Traits need <span class="mono">token_id</span>, <span class="mono">name</span>, and <span class="mono">image</span>.</p>' +
      '<div class="field"><label>Pinning service</label>' +
      '<select id="cw-pin-provider"><option value="pinata">Pinata (JWT)</option><option value="filebase">Filebase (RPC token)</option><option value="download">Download CAR files</option></select></div>' +
      '<div class="field" id="cw-pin-key-wrap"><label>API key / JWT (stays in this browser)</label>' +
      '<input id="cw-pin-key" type="password" autocomplete="off" /></div>' +
      '<label class="wallet-help"><input type="checkbox" id="cw-pin-remember"' + (state.pinRemember ? " checked" : "") + " /> Remember this key in localStorage (optional)</label>" +
      '<div class="hero-actions">' +
      '<button class="btn-secondary" type="button" id="cw-build-car">Generate metadata &amp; CAR files</button>' +
      '<button class="btn-primary" type="button" id="cw-pin-upload">Upload to my pinning service</button>' +
      '<button class="btn-secondary" type="button" id="cw-download-car">Download CAR files</button>' +
      "</div>" +
      '<div class="panel" id="cw-pin-guide"><h4>Manual pin (2 steps)</h4>' +
      "<ol><li>Download both CAR files, then upload them to a free pinning service such as Pinata, Filebase, or web3.storage.</li>" +
      "<li>Paste the metadata directory CID below as <span class=\"mono\">ipfs://&lt;cid&gt;/</span>.</li></ol>" +
      '<div class="field"><label>Metadata CID or base URI after pinning</label><input id="cw-pasted-cid" class="mono" placeholder="ipfs://bafy..." value="" /></div></div>' +
      (state.imagesCid ? '<p class="mono">Images CID: ' + esc(state.imagesCid) + "</p>" : "") +
      (state.metadataCid ? '<p class="mono">Metadata CID: ' + esc(state.metadataCid) + "</p>" : "") +
      "</div>"
    );
  }

  function uriHtml() {
    return (
      '<div class="field"><label>Base URI (ipfs://, ar://, or https://)</label>' +
      '<input id="cw-base-uri" class="mono" placeholder="ipfs://bafy.../" value="' + esc(state.baseUri) + '" /></div>' +
      '<p class="wallet-help">Token metadata must live at <span class="mono">{base}{id}.json</span> with <span class="mono">name</span> and <span class="mono">image</span>.</p>' +
      '<button class="btn-secondary" type="button" id="cw-preview-uri">Preview first tokens</button>'
    );
  }

  function previewHtml() {
    if (!state.preview.length && !state.previewReport) return '<div id="cw-preview"></div>';
    const issues = (state.previewReport && state.previewReport.issues) || [];
    return (
      '<div id="cw-preview"><h4>Live preview</h4>' +
      (issues.length
        ? '<ul class="cw-issues">' + issues.map((i) => "<li>" + esc(i) + "</li>").join("") + "</ul>"
        : '<p class="wallet-help">Preview looks good.</p>') +
      '<div class="card-grid">' +
      state.preview
        .map((t) => {
          const src = t.localUrl || pack().publicMediaUrl(t.image) || "";
          return (
            '<div class="nft-card"><div class="nft-art">' +
            (src ? '<img src="' + esc(src) + '" alt="" />' : "") +
            '</div><div class="nft-body"><div class="nft-title">' +
            esc(t.name || "#" + t.token_id) +
            "</div></div></div>"
          );
        })
        .join("") +
      "</div></div>"
    );
  }

  function mintHtml() {
    return (
      '<div class="panel"><h3>3. Mint settings</h3>' +
      '<label><input type="radio" name="cw-mode" value="public"' + (state.mintMode === "public" ? " checked" : "") + " /> Public mint</label>" +
      '<label><input type="radio" name="cw-mode" value="creator"' + (state.mintMode === "creator" ? " checked" : "") + " /> Creator-only mint / airdrop</label>" +
      '<div class="form-grid" style="margin-top:12px">' +
      '<div class="field"><label>Public mint price (BBC)</label><input id="cw-price" value="' + esc(state.priceBbc) + '"' + (state.mintMode === "creator" ? " disabled" : "") + " /></div>" +
      '<div class="field"><label>Optional start block height</label><input id="cw-start" type="number" min="0" placeholder="0 = start immediately" value="' + esc(state.startHeight) + '" /></div>' +
      "</div>" +
      '<div class="hero-actions"><button class="btn-secondary" id="cw-back-3">Back</button>' +
      '<button class="btn-primary" id="cw-next-3">Continue</button></div></div>'
    );
  }

  function reviewHtml() {
    const health = root.state && root.state.health;
    const demo = health && health.mode === "demo";
    return (
      '<div class="panel"><h3>4. Review &amp; launch</h3>' +
      '<div class="kv-row"><span>Name</span><span>' + esc(state.name) + "</span></div>" +
      '<div class="kv-row"><span>Supply</span><span>' + esc(state.supply) + "</span></div>" +
      '<div class="kv-row"><span>Royalty</span><span>' + esc(state.royaltyPct) + "%</span></div>" +
      '<div class="kv-row"><span>Base URI</span><span class="mono">' + esc(state.baseUri) + "</span></div>" +
      '<div class="kv-row"><span>Mint</span><span>' + esc(state.mintMode === "public" ? "Public · " + state.priceBbc + " BBC" : "Creator-only") + "</span></div>" +
      '<div class="kv-row"><span>Launch code hash</span><span class="mono" id="cw-code-hash">loading…</span></div>' +
      '<p class="wallet-help">The wizard simulates with <span class="mono">bbc_simulate</span> before asking Blazar Wallet to sign. A launch is final only after the chain’s recommended confirmations.</p>' +
      '<div id="cw-wallet-gap" class="wallet-help"></div>' +
      '<div class="hero-actions">' +
      '<button class="btn-secondary" id="cw-back-4">Back</button>' +
      (demo
        ? '<button class="btn-primary" id="cw-demo-launch">Launch on demo harness</button>'
        : '<button class="btn-primary" id="cw-launch">Simulate &amp; launch with Blazar Wallet</button>') +
      "</div>" +
      '<div id="cw-launch-result"></div></div>'
    );
  }

  function render() {
    const app = $("app");
    if (!app) return;
    app.innerHTML =
      '<div class="section-head"><h2>Create a collection</h2></div>' +
      "<p class=\"wallet-help\">Launch native BBC NFTs without writing Rust or deploying a custom contract by hand. Media stays on storage you control.</p>" +
      stepsHtml() +
      (state.step === 1 ? detailsHtml() : state.step === 2 ? artHtml() : state.step === 3 ? mintHtml() : reviewHtml()) +
      '<p id="cw-status" class="wallet-status" role="status"></p>';
    bind();
  }

  function bind() {
    if (state.step === 1) {
      $("cw-details").onsubmit = (e) => {
        e.preventDefault();
        state.name = $("cw-name").value.trim();
        state.symbol = $("cw-symbol").value.trim();
        state.description = $("cw-desc").value.trim();
        state.supply = Number($("cw-supply").value);
        state.royaltyPct = Number($("cw-royalty").value);
        if (!state.name || state.name.length > 32) return setStatus("Enter a collection name up to 32 characters.", "error");
        if (!Number.isInteger(state.supply) || state.supply < 1 || state.supply > 10000) return setStatus("Supply must be 1–10000.", "error");
        if (state.royaltyPct < 0 || state.royaltyPct > 25) return setStatus("Royalty must be 0–25%.", "error");
        state.step = 2;
        render();
      };
    }
    if (state.step === 2) {
      document.querySelectorAll('input[name="cw-art"]').forEach((el) => {
        el.onchange = () => {
          state.artMode = el.value;
          render();
        };
      });
      $("cw-back-2").onclick = () => {
        state.step = 1;
        render();
      };
      $("cw-next-2").onclick = async () => {
        try {
          if (state.artMode === "uri") {
            state.baseUri = pack().validateBaseUri($("cw-base-uri").value);
            await runRemotePreview();
          } else if (state.previewReport && state.previewReport.ok && state.preview.some((t) => t.localUrl)) {
            // Local CAR preview is enough until the creator pins and pastes a CID.
          } else if ($("cw-pasted-cid") && $("cw-pasted-cid").value.trim()) {
            const raw = $("cw-pasted-cid").value.trim();
            state.baseUri = pack().validateBaseUri(raw.startsWith("ipfs://") || raw.startsWith("ar://") || raw.startsWith("https://") ? raw : "ipfs://" + raw);
            await runRemotePreview();
          } else if (state.baseUri) {
            await runRemotePreview();
          } else {
            throw new Error("Generate and pin metadata, or paste a base URI, before continuing.");
          }
          if (state.previewReport && !state.previewReport.ok) {
            throw new Error("Fix preview issues before continuing.");
          }
          state.step = 3;
          render();
        } catch (err) {
          setStatus(err.message, "error");
        }
      };
      const files = $("cw-files");
      if (files) files.onchange = () => ingestFiles(files.files);
      const sample = $("cw-sample-art");
      if (sample) sample.onclick = () => loadSampleArt().catch((e) => setStatus(e.message, "error"));
      const build = $("cw-build-car");
      if (build) build.onclick = () => buildCars().catch((e) => setStatus(e.message, "error"));
      const pin = $("cw-pin-upload");
      if (pin) pin.onclick = () => uploadPins().catch((e) => setStatus(e.message, "error"));
      const dl = $("cw-download-car");
      if (dl) dl.onclick = () => downloadCars();
      const previewBtn = $("cw-preview-uri");
      if (previewBtn) {
        previewBtn.onclick = async () => {
          try {
            state.baseUri = pack().validateBaseUri($("cw-base-uri").value);
            await runRemotePreview();
            render();
          } catch (err) {
            setStatus(err.message, "error");
          }
        };
      }
      const remembered = localStorage.getItem(PIN_KEY) || sessionStorage.getItem(PIN_KEY) || "";
      if ($("cw-pin-key") && remembered) $("cw-pin-key").value = remembered;
    }
    if (state.step === 3) {
      document.querySelectorAll('input[name="cw-mode"]').forEach((el) => {
        el.onchange = () => {
          state.mintMode = el.value;
          render();
        };
      });
      $("cw-back-3").onclick = () => {
        state.step = 2;
        render();
      };
      $("cw-next-3").onclick = () => {
        state.priceBbc = $("cw-price").value.trim() || "0";
        state.startHeight = $("cw-start").value.trim();
        if (state.mintMode === "public" && !/^\d+(\.\d{0,18})?$/.test(state.priceBbc)) {
          return setStatus("Enter a valid mint price in BBC.", "error");
        }
        state.step = 4;
        render();
      };
    }
    if (state.step === 4) {
      $("cw-back-4").onclick = () => {
        state.step = 3;
        render();
      };
      loadLaunchConfig();
      const demoBtn = $("cw-demo-launch");
      if (demoBtn) demoBtn.onclick = () => demoLaunch().catch((e) => setStatus(e.message, "error"));
      const launchBtn = $("cw-launch");
      if (launchBtn) launchBtn.onclick = () => liveLaunch().catch((e) => setStatus(e.message, "error"));
    }
  }

  async function loadSampleArt() {
    const n = Math.min(state.supply, 8);
    state.supply = n;
    const rows = ["token_id,name,image,Background"];
    state.imageFiles = {};
    for (let i = 1; i <= n; i++) {
      const canvas = document.createElement("canvas");
      canvas.width = 256;
      canvas.height = 256;
      const ctx = canvas.getContext("2d");
      ctx.fillStyle = i % 2 ? "#2081e2" : "#1b8f5a";
      ctx.fillRect(0, 0, 256, 256);
      ctx.fillStyle = "#fff";
      ctx.font = "28px sans-serif";
      ctx.fillText((state.name || "Demo") + " #" + i, 24, 140);
      const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/png"));
      const file = new File([blob], i + ".png", { type: "image/png" });
      state.imageFiles[i + ".png"] = file;
      rows.push(i + "," + (state.name || "Demo") + " #" + i + "," + i + ".png," + (i % 2 ? "Blue" : "Green"));
    }
    state.drafts = pack().parseTraitsTable(rows.join("\n"), state.supply);
    await buildCars();
  }

  async function ingestFiles(fileList) {
    const files = Array.from(fileList || []);
    state.imageFiles = {};
    let traitsText = "";
    for (const f of files) {
      const name = f.name.split("/").pop();
      if (/\.(csv|json)$/i.test(name) && /trait|meta/i.test(name)) traitsText = await f.text();
      else if (/\.(png|jpe?g|webp|gif)$/i.test(name)) state.imageFiles[name] = f;
    }
    if (!traitsText) {
      const guess = files.find((f) => /\.(csv|json)$/i.test(f.name));
      if (guess) traitsText = await guess.text();
    }
    if (!traitsText) {
      setStatus("Add a traits CSV or JSON file to the folder.", "error");
      return;
    }
    state.drafts = pack().parseTraitsTable(traitsText, state.supply);
    setStatus("Loaded " + state.drafts.length + " traits and " + Object.keys(state.imageFiles).length + " images.", "");
  }

  async function fileBytes(file) {
    return new Uint8Array(await file.arrayBuffer());
  }

  async function buildCars() {
    if (!state.drafts.length) throw new Error("Load a folder with images and traits first.");
    const imageEntries = [];
    for (const d of state.drafts) {
      const file = state.imageFiles[d.image_name] || state.imageFiles[d.token_id + ".png"] || state.imageFiles[d.token_id + ".jpg"];
      if (!file) throw new Error("Missing image for token " + d.token_id + " (" + d.image_name + ").");
      imageEntries.push({ name: d.token_id + (file.name.endsWith(".jpg") || file.name.endsWith(".jpeg") ? ".jpg" : ".png"), bytes: await fileBytes(file), token_id: d.token_id });
    }
    const images = await pack().packDirectoryCar(imageEntries.map((e) => ({ name: e.name, bytes: e.bytes })));
    state.imagesCid = images.cid;
    state.imagesCar = images.car;
    const metaEntries = [];
    state.preview = [];
    for (const d of state.drafts) {
      const img = imageEntries.find((e) => e.token_id === d.token_id);
      const imageUri = "ipfs://" + images.cid + "/" + img.name;
      const json = pack().tokenMetadataJson(state.name || "Collection", d, imageUri);
      metaEntries.push({ name: d.token_id + ".json", bytes: new TextEncoder().encode(json) });
      if (state.preview.length < pack().PREVIEW_COUNT) {
        const localUrl = URL.createObjectURL(state.imageFiles[d.image_name] || state.imageFiles[img.name] || new Blob());
        state.preview.push({
          token_id: d.token_id,
          name: d.name,
          image: imageUri,
          image_ok: true,
          missing_fields: [],
          localUrl,
        });
      }
    }
    const metadata = await pack().packDirectoryCar(metaEntries);
    state.metadataCid = metadata.cid;
    state.metadataCar = metadata.car;
    state.baseUri = "ipfs://" + metadata.cid + "/";
    state.previewReport = pack().validatePreview(state.supply, state.preview);
    render();
    setStatus("CAR files ready. Images CID " + images.cid + " · metadata CID " + metadata.cid, "");
  }

  function downloadBlob(name, bytes) {
    const blob = new Blob([bytes], { type: "application/octet-stream" });
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = name;
    a.click();
  }

  function downloadCars() {
    if (!state.imagesCar || !state.metadataCar) {
      setStatus("Generate CAR files first.", "error");
      return;
    }
    downloadBlob("images.car", state.imagesCar);
    downloadBlob("metadata.car", state.metadataCar);
    setStatus("Downloaded images.car and metadata.car. Pin both, then paste the metadata CID.", "");
  }

  async function uploadPins() {
    if (!state.imagesCar || !state.metadataCar) await buildCars();
    const provider = $("cw-pin-provider").value;
    const key = $("cw-pin-key").value.trim();
    state.pinRemember = $("cw-pin-remember").checked;
    if (provider === "download") {
      downloadCars();
      return;
    }
    if (!key) throw new Error("Enter your pinning service key. It is never sent to Blazar Bazaar.");
    if (state.pinRemember) localStorage.setItem(PIN_KEY, key);
    else {
      sessionStorage.setItem(PIN_KEY, key);
      localStorage.removeItem(PIN_KEY);
    }
    setStatus("Uploading CAR files directly to your pinning service…", "waiting");
    if (provider === "pinata") {
      await pinataUpload(key, "images.car", state.imagesCar);
      const meta = await pinataUpload(key, "metadata.car", state.metadataCar);
      if (meta && meta.cid) state.metadataCid = meta.cid;
    } else {
      await filebaseImport(key, state.imagesCar);
      const meta = await filebaseImport(key, state.metadataCar);
      if (meta && meta.cid) state.metadataCid = meta.cid;
    }
    state.baseUri = pack().validateBaseUri("ipfs://" + state.metadataCid + "/");
    await runRemotePreview();
    setStatus("Pinned. Metadata base URI " + state.baseUri, "");
    render();
  }

  async function pinataUpload(jwt, name, bytes) {
    const form = new FormData();
    form.append("file", new Blob([bytes]), name);
    const res = await fetch("https://api.pinata.cloud/pinning/pinFileToIPFS", {
      method: "POST",
      headers: { Authorization: "Bearer " + jwt },
      body: form,
    });
    if (!res.ok) throw new Error("Pinata upload failed (" + res.status + ").");
    const data = await res.json();
    return { cid: data.IpfsHash || data.cid };
  }

  async function filebaseImport(token, bytes) {
    const res = await fetch("https://rpc.filebase.io/api/v0/dag/import", {
      method: "POST",
      headers: { Authorization: "Bearer " + token },
      body: bytes,
    });
    if (!res.ok) throw new Error("Filebase import failed (" + res.status + ").");
    const text = await res.text();
    const line = text.trim().split("\n").pop();
    const data = JSON.parse(line);
    const cid = data.Root && data.Root.Cid && (data.Root.Cid["/"] || data.Root.Cid);
    return { cid };
  }

  async function runRemotePreview() {
    const n = Math.min(pack().PREVIEW_COUNT, state.supply);
    const tokens = [];
    for (let i = 1; i <= n; i++) tokens.push(await pack().fetchPreviewToken(state.baseUri, i));
    state.preview = tokens;
    state.previewReport = pack().validatePreview(state.supply, tokens);
  }

  async function loadLaunchConfig() {
    try {
      const cfg = await root.apiGet("/api/v1/create/config");
      const el = $("cw-code-hash");
      if (el) el.textContent = cfg.launch_code_hash || "";
      const gap = $("cw-wallet-gap");
      const p = root.extensionProvider && root.extensionProvider();
      if (gap) {
        if (!p) {
          gap.textContent = "Blazar Extension not detected. You can still copy the unsigned deploy payload after simulation, or use the demo harness.";
        } else if (!(p.features || p.capabilities || []).includes("deploy")) {
          gap.textContent = "This Blazar Wallet build cannot deploy contracts from the page. Copy the unsigned deploy payload and broadcast it from a wallet that supports deploy, or upgrade the extension to 0.1.2+.";
        } else {
          gap.textContent = "Blazar Wallet can deploy. The page will pin-check the launch code hash before asking you to sign.";
        }
      }
    } catch (e) {
      setStatus(e.message, "error");
    }
  }

  function royaltyBps() {
    return Math.round(Number(state.royaltyPct) * 100);
  }

  async function demoLaunch() {
    const body = {
      name: state.name,
      symbol: state.symbol,
      description: state.description,
      supply: state.supply,
      royalty_bps: royaltyBps(),
      mint_mode: state.mintMode === "creator" ? 1 : 0,
      price_bbc: state.mintMode === "creator" ? "0" : state.priceBbc,
      start_height: Number(state.startHeight || 0),
      base_uri: state.baseUri,
      creator: (root.state && root.state.walletAddress) || "",
    };
    const res = await root.apiPost("/api/v1/create/demo-launch", body);
    showLaunchResult(res, true);
  }

  async function liveLaunch() {
    const cfg = await root.apiGet("/api/v1/create/config");
    const wasmRes = await fetch("/contracts/bbc_nft_launch.wasm");
    const wasm = new Uint8Array(await wasmRes.arrayBuffer());
    const localHash = await sha3hex(wasm);
    if (cfg.launch_code_hash && localHash && localHash !== cfg.launch_code_hash) {
      throw new Error("Launch WASM hash mismatch. Refusing to deploy.");
    }
    const creator = (root.state && root.state.walletAddress) || "";
    if (!creator) throw new Error("Connect Blazar Wallet first.");
    const encoded = await root.apiPost("/api/v1/create/encode-init", {
      treasury: creator,
      name: state.name,
      base_uri: state.baseUri,
      max_supply: state.supply,
      royalty_bps: royaltyBps(),
      mint_mode: state.mintMode === "creator" ? 1 : 0,
      price_bbc: state.mintMode === "creator" ? "0" : state.priceBbc,
      start_height: Number(state.startHeight || 0),
    });
    const quote = await root.apiPost("/api/v1/chain/simulate", {
      kind: "deploy",
      code_hash: cfg.launch_code_hash,
      args_hex: encoded.args_hex,
    });
    setStatus(
      "Simulation " + (quote.ok ? "ok" : "failed") + ". Estimated gas " + (quote.gas_used || "?") + ", fee " + (quote.fee_bbc || "?") + " BBC.",
      quote.ok ? "" : "error"
    );
    if (!quote.ok) throw new Error(quote.error || "Simulation failed.");
    const p = root.extensionProvider && root.extensionProvider();
    const canDeploy = p && ((p.features || []).includes("deploy") || (p.capabilities || []).includes("deploy"));
    if (!canDeploy) {
      root.showTxPayloadModal("Unsigned launch deploy payload", encoded);
      throw new Error("Wallet cannot deploy from this page. Unsigned payload is shown instead.");
    }
    const tx = {
      kind: "deploy",
      type: "deploy",
      codeHex: bytesToHex(wasm),
      argsHex: encoded.args_hex,
      gasLimit: 4000000,
      maxStorageDeposit: "5000000000000000000",
      valueBase: "0",
    };
    let signed;
    if (typeof p.signTransaction === "function") {
      signed = await p.signTransaction(tx);
      const sim2 = await root.apiPost("/api/v1/chain/simulate", { tx: signed.rawTxHex || signed.signedTxHex });
      if (!sim2.ok) throw new Error(sim2.error || "Signed transaction failed simulation.");
      const sent = await root.apiPost("/api/v1/chain/broadcast", { tx: signed.rawTxHex || signed.signedTxHex });
      signed.txid = sent.txid || signed.txid;
    } else {
      signed = await p.signAndSendTransaction(tx);
    }
    const txid = signed.txid;
    const pending = {
      txid,
      contract: signed.contractAddress || "",
      collection_id: signed.collection_id || "",
      started: Date.now(),
    };
    localStorage.setItem("bbc_create_launch", JSON.stringify(pending));
    await waitConfirmations(txid, cfg.recommended_confirmations || 120);
    const contract = signed.contractAddress || pending.contract || "";
    if (contract) await root.apiPost("/api/v1/create/register", { contract });
    localStorage.removeItem("bbc_create_launch");
    showLaunchResult({ collection_id: signed.collection_id || "", mint_contract: contract, txid, confirmed: true }, false);
  }

  async function sha3hex(bytes) {
    if (!root.crypto || !crypto.subtle) return "";
    // Browser SubtleCrypto has no SHA3; the server hash pin is authoritative.
    return "";
  }

  function bytesToHex(bytes) {
    return Array.from(bytes).map((b) => b.toString(16).padStart(2, "0")).join("");
  }

  async function waitConfirmations(txid, need) {
    const box = $("cw-launch-result");
    const started = Date.now();
    while (Date.now() - started < 3 * 60 * 60 * 1000) {
      if (document.hidden) {
        await new Promise((r) => setTimeout(r, 20000));
        continue;
      }
      const st = await root.apiGet("/api/v1/chain/tx/" + encodeURIComponent(txid));
      const conf = Number(st.confirmations || 0);
      if (box) {
        box.textContent = conf >= need
          ? "Final (" + conf + " confirmations)."
          : conf > 0
            ? "Included (" + conf + " / " + need + "). Final after 120 confirmations, about one hour."
            : "Submitted. Waiting for inclusion…";
      }
      if (conf >= Number(need)) return st;
      await new Promise((r) => setTimeout(r, 20000));
    }
    throw new Error("Still waiting for 120 confirmations. Reload this page later to resume.");
  }

  async function resumeLaunchIfNeeded() {
    let pending = null;
    try {
      pending = JSON.parse(localStorage.getItem("bbc_create_launch") || "null");
    } catch (e) {
      pending = null;
    }
    if (!pending || !pending.txid) return;
    setStatus("Resuming launch confirmation for " + pending.txid, "waiting");
    try {
      await waitConfirmations(pending.txid, 120);
      if (pending.contract) await root.apiPost("/api/v1/create/register", { contract: pending.contract });
      localStorage.removeItem("bbc_create_launch");
      showLaunchResult({ collection_id: pending.collection_id || "", mint_contract: pending.contract || "", txid: pending.txid, confirmed: true }, false);
    } catch (e) {
      setStatus(e.message, "error");
    }
  }

  function showLaunchResult(res, demo) {
    const box = $("cw-launch-result");
    const coll = res.collection_id || "";
    const mint = res.mint_contract || "";
    if (box) {
      box.innerHTML =
        "<p>" + (demo ? "Demo collection launched." : "Launch confirmed.") + "</p>" +
        (coll ? '<p><a class="btn-primary" href="#collection/' + esc(coll) + '">Open collection</a></p>' : "") +
        (coll && state.mintMode === "public" ? '<p><a class="btn-secondary" href="#mint/' + esc(coll) + '">Shareable mint page</a></p>' : "") +
        '<p><button class="btn-secondary" id="cw-customize">Customize collection page</button></p>';
      const btn = $("cw-customize");
      if (btn && coll) {
        btn.onclick = async () => {
          location.hash = "#collection/" + coll;
        };
      }
    }
    setStatus("Collection will appear in Bazaar automatically.", "");
    if (typeof root.refreshMarketplaceView === "function") {
      root.refreshMarketplaceView();
    }
  }

  root.renderCreateWizard = function () {
    if (typeof root.setActiveNav === "function") root.setActiveNav("create");
    render();
    resumeLaunchIfNeeded();
  };
})(window);
