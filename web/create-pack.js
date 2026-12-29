/* Client-side metadata, CID, and CAR packing. Media never leaves the browser
   except to the creator's own pinning service. */
(function (root) {
  "use strict";

  const MAX_URI = 192;
  const PREVIEW_COUNT = 6;
  const BASE32 = "abcdefghijklmnopqrstuvwxyz234567";

  function validateBaseUri(raw) {
    const uri = String(raw || "").trim();
    if (!uri || uri.length > MAX_URI) throw new Error("Base URI must be 1–192 characters.");
    if (![...uri].every((c) => c.charCodeAt(0) >= 0x20 && c.charCodeAt(0) <= 0x7e)) {
      throw new Error("Base URI must be printable ASCII.");
    }
    if (uri.includes("..") || uri.includes("\\") || uri.includes(" ")) {
      throw new Error("Base URI contains unsupported characters.");
    }
    let rest = "";
    if (uri.startsWith("ipfs://")) rest = uri.slice(7);
    else if (uri.startsWith("ar://")) rest = uri.slice(5);
    else if (uri.startsWith("https://")) {
      rest = uri.slice(8);
      const host = rest.split("/")[0] || "";
      if (!host || host.includes("@") || !/^[A-Za-z0-9.:-]+$/.test(host)) {
        throw new Error("https host is invalid.");
      }
    } else {
      throw new Error("Base URI must start with ipfs://, ar://, or https://.");
    }
    if (!rest) throw new Error("Base URI is missing a path.");
    let out = uri.endsWith("/") ? uri : uri + "/";
    if (out.length > MAX_URI) throw new Error("Base URI must be 1–192 characters.");
    return out;
  }

  function publicMediaUrl(uri) {
    const s = String(uri || "").trim();
    if (s.startsWith("ipfs://")) {
      const path = s.slice(7);
      if (!path || path.includes("..")) return "";
      return "https://ipfs.io/ipfs/" + path;
    }
    if (s.startsWith("ar://")) {
      const path = s.slice(5);
      if (!path || path.includes("..")) return "";
      return "https://arweave.net/" + path;
    }
    if (s.startsWith("https://") && !s.includes("..") && s.length <= 512) return s;
    if (s.startsWith("blob:") || s.startsWith("data:")) return s;
    return "";
  }

  function tokenMetadataUri(base, id) {
    return String(base) + String(id) + ".json";
  }

  function splitCsv(line) {
    const out = [];
    let cur = "";
    let quoted = false;
    for (const ch of line) {
      if (ch === '"') quoted = !quoted;
      else if (ch === "," && !quoted) {
        out.push(cur.trim());
        cur = "";
      } else cur += ch;
    }
    out.push(cur.trim());
    return out;
  }

  function parseTraitsTable(raw, supply) {
    const trimmed = String(raw || "").trim();
    if (!trimmed) throw new Error("Traits file is empty.");
    const drafts = trimmed.startsWith("[") || trimmed.startsWith("{")
      ? parseTraitsJson(trimmed)
      : parseTraitsCsv(trimmed);
    checkDrafts(drafts, supply);
    return drafts;
  }

  function parseTraitsJson(raw) {
    const v = JSON.parse(raw);
    const arr = Array.isArray(v) ? v : Array.isArray(v.tokens) ? v.tokens : null;
    if (!arr) throw new Error("Traits JSON must be an array or {tokens:[...]}.");
    return arr.map((item) => {
      const traits = [];
      (item.attributes || []).forEach((a) => {
        if (a && a.trait_type) traits.push({ trait_type: String(a.trait_type), value: String(a.value ?? "") });
      });
      return {
        token_id: Number(item.token_id || item.id),
        name: String(item.name || ""),
        image_name: String(item.image || item.file || ""),
        traits,
      };
    });
  }

  function parseTraitsCsv(raw) {
    const lines = raw.split(/\r?\n/).filter((l) => l.trim());
    if (!lines.length) throw new Error("CSV missing header.");
    const cols = splitCsv(lines[0]).map((c) => c.toLowerCase());
    const idI = cols.findIndex((c) => c === "token_id" || c === "id" || c === "token");
    if (idI < 0) throw new Error("CSV missing column token_id.");
    const nameI = cols.findIndex((c) => c === "name");
    const imageI = cols.findIndex((c) => c === "image" || c === "file" || c === "filename");
    return lines.slice(1).map((line) => {
      const cells = splitCsv(line);
      const token_id = Number(cells[idI]);
      const traits = [];
      cols.forEach((col, i) => {
        if (i === idI || i === nameI || i === imageI) return;
        const value = cells[i] || "";
        if (!col || !value) return;
        traits.push({ trait_type: col.replace(/^trait:/, ""), value });
      });
      return {
        token_id,
        name: nameI >= 0 ? cells[nameI] || "#" + token_id : "#" + token_id,
        image_name: imageI >= 0 ? cells[imageI] || "" : "",
        traits,
      };
    });
  }

  function checkDrafts(drafts, supply) {
    const n = Number(supply);
    if (!Number.isInteger(n) || n < 1 || n > 10000) throw new Error("Supply must be 1–10000.");
    if (drafts.length !== n) throw new Error("Traits count " + drafts.length + " does not match supply " + n + ".");
    const seen = new Set();
    drafts.forEach((d) => {
      if (!Number.isInteger(d.token_id) || d.token_id < 1 || d.token_id > n) {
        throw new Error("token_id " + d.token_id + " is outside 1–" + n + ".");
      }
      if (seen.has(d.token_id)) throw new Error("Duplicate token_id " + d.token_id + ".");
      seen.add(d.token_id);
      if (!String(d.image_name || "").trim()) throw new Error("Token " + d.token_id + " is missing an image filename.");
    });
  }

  function tokenMetadataJson(collectionName, draft, imageUri) {
    return JSON.stringify({
      name: draft.name,
      description: collectionName + " #" + draft.token_id,
      image: imageUri,
      attributes: (draft.traits || []).map((t) => ({ trait_type: t.trait_type, value: t.value })),
    });
  }

  async function sha256(bytes) {
    const buf = await crypto.subtle.digest("SHA-256", bytes);
    return new Uint8Array(buf);
  }

  function uvarint(n) {
    const out = [];
    let v = n >>> 0;
    while (v >= 0x80) {
      out.push((v & 0x7f) | 0x80);
      v >>>= 7;
    }
    out.push(v);
    return out;
  }

  function cidV1Bytes(codec, digest) {
    return Uint8Array.from([].concat(uvarint(1), uvarint(codec), uvarint(0x12), uvarint(32), Array.from(digest)));
  }

  function cidToString(cid) {
    let bits = 0;
    let nbits = 0;
    let out = "b";
    for (const b of cid) {
      bits = (bits << 8) | b;
      nbits += 8;
      while (nbits >= 5) {
        nbits -= 5;
        out += BASE32[(bits >>> nbits) & 31];
      }
    }
    if (nbits > 0) out += BASE32[(bits << (5 - nbits)) & 31];
    return out;
  }

  async function cidRaw(bytes) {
    return cidToString(cidV1Bytes(0x55, await sha256(bytes)));
  }

  function pbBytes(field, bytes, out) {
    out.push((field << 3) | 2);
    uvarint(bytes.length).forEach((b) => out.push(b));
    for (const b of bytes) out.push(b);
  }
  function pbVarint(field, n, out) {
    out.push(field << 3);
    uvarint(n).forEach((b) => out.push(b));
  }
  function dagPbDir(links) {
    const node = [];
    const data = [];
    pbVarint(1, 1, data);
    pbBytes(1, data, node);
    links.slice().sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0)).forEach((lnk) => {
      const link = [];
      pbBytes(1, lnk.cid, link);
      pbBytes(2, new TextEncoder().encode(lnk.name), link);
      pbVarint(3, lnk.tsize, link);
      pbBytes(2, link, node);
    });
    return Uint8Array.from(node);
  }

  function encodeCar(root, blocks) {
    const cidPrefixed = new Uint8Array(root.length + 1);
    cidPrefixed[0] = 0;
    cidPrefixed.set(root, 1);
    const header = [];
    header.push(0xa2);
    header.push(0x65);
    "roots".split("").forEach((c) => header.push(c.charCodeAt(0)));
    header.push(0x81);
    header.push(0xd8);
    header.push(0x2a);
    if (cidPrefixed.length < 24) header.push(0x40 | cidPrefixed.length);
    else {
      header.push(0x58);
      header.push(cidPrefixed.length);
    }
    cidPrefixed.forEach((b) => header.push(b));
    header.push(0x67);
    "version".split("").forEach((c) => header.push(c.charCodeAt(0)));
    header.push(0x01);
    const car = [];
    uvarint(header.length).forEach((b) => car.push(b));
    header.forEach((b) => car.push(b));
    blocks.forEach((blk) => {
      const block = [];
      blk.cid.forEach((b) => block.push(b));
      blk.data.forEach((b) => block.push(b));
      uvarint(block.length).forEach((b) => car.push(b));
      block.forEach((b) => car.push(b));
    });
    return Uint8Array.from(car);
  }

  async function packDirectoryCar(files) {
    if (!files.length) throw new Error("CAR needs at least one file.");
    const blocks = [];
    const links = [];
    for (const f of files) {
      if (!f.name || f.name.includes("/") || f.name.includes("\\") || f.name.includes("..")) {
        throw new Error("Invalid file name in CAR.");
      }
      const data = f.bytes instanceof Uint8Array ? f.bytes : new Uint8Array(f.bytes);
      const cid = cidV1Bytes(0x55, await sha256(data));
      links.push({ name: f.name, cid, tsize: data.length });
      blocks.push({ cid, data });
    }
    const dirBytes = dagPbDir(links);
    const dirCid = cidV1Bytes(0x70, await sha256(dirBytes));
    blocks.push({ cid: dirCid, data: dirBytes });
    return { cid: cidToString(dirCid), car: encodeCar(dirCid, blocks) };
  }

  function validatePreview(expectedSupply, tokens) {
    const issues = [];
    if (!tokens.length) issues.push("Preview returned no tokens.");
    const need = Math.min(PREVIEW_COUNT, Number(expectedSupply) || 0);
    if (need && tokens.length < need) {
      issues.push("Count mismatch: previewed " + tokens.length + " of first " + need + ".");
    }
    tokens.forEach((t) => {
      if (!String(t.name || "").trim()) issues.push("Token " + t.token_id + " is missing name.");
      if (!String(t.image || "").trim()) issues.push("Token " + t.token_id + " is missing image.");
      else if (!publicMediaUrl(t.image) && !String(t.image).startsWith("blob:")) {
        issues.push("Token " + t.token_id + " image URI is not allowed.");
      }
      if (!t.image_ok) issues.push("Token " + t.token_id + " image failed to load.");
      (t.missing_fields || []).forEach((f) => issues.push("Token " + t.token_id + " missing field " + f + "."));
    });
    return { ok: issues.length === 0, issues };
  }

  async function fetchPreviewToken(baseUri, tokenId) {
    const metaUri = tokenMetadataUri(baseUri, tokenId);
    const url = publicMediaUrl(metaUri);
    const missing = [];
    let name = "";
    let image = "";
    let image_ok = false;
    try {
      const res = await fetch(url, { mode: "cors" });
      if (!res.ok) throw new Error("metadata HTTP " + res.status);
      const meta = await res.json();
      name = String(meta.name || "");
      image = String(meta.image || "");
      if (!name) missing.push("name");
      if (!image) missing.push("image");
      const imgUrl = publicMediaUrl(image);
      if (imgUrl) {
        image_ok = await new Promise((resolve) => {
          const img = new Image();
          img.onload = () => resolve(true);
          img.onerror = () => resolve(false);
          img.src = imgUrl;
        });
      }
    } catch (e) {
      missing.push("metadata");
    }
    return { token_id: tokenId, name, image, image_ok, missing_fields: missing, metadata_uri: metaUri };
  }

  root.BbcCreatePack = {
    MAX_URI,
    PREVIEW_COUNT,
    validateBaseUri,
    publicMediaUrl,
    tokenMetadataUri,
    parseTraitsTable,
    tokenMetadataJson,
    cidRaw,
    packDirectoryCar,
    validatePreview,
    fetchPreviewToken,
  };
})(window);
