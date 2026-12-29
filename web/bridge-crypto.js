"use strict";

(function (root) {
  const CLAIM_TYPES = [
    { name: "bbcChainId", type: "uint32" },
    { name: "bbcVault", type: "bytes32" },
    { name: "bbcTxId", type: "bytes32" },
    { name: "bbcEventIndex", type: "uint32" },
    { name: "lockNonce", type: "uint64" },
    { name: "to", type: "address" },
    { name: "amount", type: "uint256" },
  ];

  function noble() {
    if (!root.NobleBridge || !root.NobleBridge.keccak_256 || !root.NobleBridge.secp256k1) {
      throw new Error("Bridge crypto library failed to load.");
    }
    return root.NobleBridge;
  }

  function bytesToHex(bytes) {
    return Array.from(bytes)
      .map((b) => b.toString(16).padStart(2, "0"))
      .join("");
  }

  function hexToBytes(hex) {
    const h = String(hex || "").replace(/^0x/i, "");
    if (h.length % 2 !== 0 || !/^[0-9a-fA-F]*$/.test(h)) throw new Error("invalid hex");
    const out = new Uint8Array(h.length / 2);
    for (let i = 0; i < out.length; i++) out[i] = parseInt(h.slice(i * 2, i * 2 + 2), 16);
    return out;
  }

  function keccak256(data) {
    const input = typeof data === "string" ? new TextEncoder().encode(data) : data;
    return noble().keccak_256(input);
  }

  function keccakHex(data) {
    return "0x" + bytesToHex(keccak256(data));
  }

  function pad32(bytes) {
    const out = new Uint8Array(32);
    out.set(bytes, 32 - bytes.length);
    return out;
  }

  function u256(value) {
    let v = BigInt(value);
    if (v < 0n) throw new Error("negative integer");
    const out = new Uint8Array(32);
    for (let i = 31; i >= 0; i--) {
      out[i] = Number(v & 0xffn);
      v >>= 8n;
    }
    return out;
  }

  function concat(parts) {
    const len = parts.reduce((n, p) => n + p.length, 0);
    const out = new Uint8Array(len);
    let o = 0;
    for (const p of parts) {
      out.set(p, o);
      o += p.length;
    }
    return out;
  }

  function addressBytes(addr) {
    const b = hexToBytes(addr);
    if (b.length !== 20) throw new Error("invalid EVM address");
    return b;
  }

  function bytes32(hex) {
    const b = hexToBytes(hex);
    if (b.length !== 32) throw new Error("invalid bytes32");
    return b;
  }

  function domainSeparator(chainId, verifyingContract) {
    const typehash = keccak256(
      "EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)"
    );
    return keccak256(
      concat([
        typehash,
        keccak256("WrappedBBC"),
        keccak256("1"),
        u256(chainId),
        pad32(addressBytes(verifyingContract)),
      ])
    );
  }

  function claimStructHash(msg) {
    const typehash = keccak256(
      "Claim(uint32 bbcChainId,bytes32 bbcVault,bytes32 bbcTxId,uint32 bbcEventIndex,uint64 lockNonce,address to,uint256 amount)"
    );
    return keccak256(
      concat([
        typehash,
        u256(msg.bbcChainId),
        bytes32(msg.bbcVault),
        bytes32(msg.bbcTxId),
        u256(msg.bbcEventIndex),
        u256(msg.lockNonce),
        pad32(addressBytes(msg.to)),
        u256(msg.amount),
      ])
    );
  }

  function claimDigest(domain, msg) {
    const sep = domainSeparator(domain.chainId, domain.verifyingContract);
    const strukt = claimStructHash(msg);
    return keccak256(concat([Uint8Array.from([0x19, 0x01]), sep, strukt]));
  }

  function claimId(bbcTxId, bbcEventIndex) {
    return keccakHex(concat([bytes32(bbcTxId), u256(bbcEventIndex)]));
  }

  const HALF_N = hexToBytes("0x7fffffffffffffffffffffffffffffff5d576e7357a4501ddfe92f46681b20a0");

  function isHighS(sig65) {
    const s = sig65.slice(32, 64);
    for (let i = 0; i < 32; i++) {
      if (s[i] > HALF_N[i]) return true;
      if (s[i] < HALF_N[i]) return false;
    }
    return false;
  }

  function ethAddressFromPublicKey(pub) {
    const raw = pub.length === 65 ? pub.slice(1) : pub;
    const hash = keccak256(raw);
    return "0x" + bytesToHex(hash.slice(12));
  }

  function recoverSigner(digest, signature) {
    const sig = hexToBytes(signature);
    if (sig.length !== 65) throw new Error("signature must be 65 bytes");
    if (isHighS(sig)) throw new Error("signature has high-s");
    let v = sig[64];
    if (v >= 27) v -= 27;
    if (v !== 0 && v !== 1) throw new Error("invalid recovery id");
    const secp = noble().secp256k1;
    const parsed = secp.Signature.fromCompact(sig.slice(0, 64)).addRecoveryBit(v);
    const point = parsed.recoverPublicKey(digest);
    const uncompressed = point.toRawBytes(false);
    return ethAddressFromPublicKey(uncompressed);
  }

  function requireString(obj, key) {
    if (!obj || typeof obj[key] !== "string" || !obj[key]) {
      throw new Error("claim is missing " + key);
    }
    return obj[key];
  }

  function parseBoardClaim(payload) {
    if (!payload || typeof payload !== "object" || Array.isArray(payload)) {
      throw new Error("claim response is not an object");
    }
    if (payload.format !== "eip712-claim-v1") {
      throw new Error("claim format is not eip712-claim-v1");
    }
    const domain = payload.domain;
    if (!domain || typeof domain !== "object") throw new Error("claim is missing domain");
    if (!Array.isArray(payload.signatures)) throw new Error("claim is missing signatures");
    const signatures = payload.signatures.map((item) => {
      if (!item || typeof item.signer !== "string" || typeof item.signature !== "string") {
        throw new Error("signature entry is missing signer or signature");
      }
      return { signer: item.signer, signature: item.signature };
    });
    const conf = payload.confirmations;
    if (!conf || typeof conf !== "object") throw new Error("claim is missing confirmations");
    if (!(conf.current === null || Number.isInteger(conf.current))) {
      throw new Error("confirmations.current must be an integer or null");
    }
    if (!Number.isInteger(conf.required)) throw new Error("claim is missing confirmations.required");
    if (!(payload.claimedTx === null || typeof payload.claimedTx === "string")) {
      throw new Error("claimedTx must be a string or null");
    }
    if (!["pending", "ready", "claimed"].includes(payload.status)) {
      throw new Error("claim status is not pending, ready, or claimed");
    }
    if (!Number.isInteger(payload.threshold)) throw new Error("claim is missing threshold");
    return {
      format: payload.format,
      claimId: requireString(payload, "claimId"),
      bbcChainId: payload.bbcChainId,
      bbcVault: requireString(payload, "bbcVault"),
      bbcTxId: requireString(payload, "bbcTxId"),
      bbcEventIndex: payload.bbcEventIndex,
      lockNonce: requireString(payload, "lockNonce"),
      to: requireString(payload, "to"),
      amount: requireString(payload, "amount"),
      domain: {
        name: requireString(domain, "name"),
        version: requireString(domain, "version"),
        chainId: domain.chainId,
        verifyingContract: requireString(domain, "verifyingContract"),
      },
      signatures,
      threshold: payload.threshold,
      status: payload.status,
      confirmations: { current: conf.current, required: conf.required },
      claimedTx: payload.claimedTx,
    };
  }

  function parseBoardClaimsPage(payload) {
    if (!payload || typeof payload !== "object") throw new Error("claims response is not an object");
    if (!Array.isArray(payload.items)) throw new Error("claims response is missing items");
    if (!Number.isInteger(payload.limit)) throw new Error("claims response is missing limit");
    if (!(payload.nextCursor === null || typeof payload.nextCursor === "string")) {
      throw new Error("nextCursor must be a string or null");
    }
    return {
      address: requireString(payload, "address"),
      items: payload.items.map(parseBoardClaim),
      limit: payload.limit,
      nextCursor: payload.nextCursor,
    };
  }

  function validateBoardClaim(claim, pinned) {
    if (claim.format !== "eip712-claim-v1") throw new Error("claim format is not eip712-claim-v1");
    if (claim.domain.name !== "WrappedBBC" || claim.domain.version !== "1") {
      throw new Error("claim domain does not match WrappedBBC version 1");
    }
    if (Number(claim.domain.chainId) !== Number(pinned.chainId)) {
      throw new Error("claim domain chain id does not match the pinned Base network");
    }
    if (String(claim.domain.verifyingContract).toLowerCase() !== String(pinned.verifyingContract).toLowerCase()) {
      throw new Error("claim verifying contract does not match the pinned token");
    }
    if (Number(claim.bbcChainId) !== Number(pinned.bbcChainId)) {
      throw new Error("claim BBC chain id does not match the pinned chain");
    }
    if (String(claim.bbcVault).toLowerCase() !== String(pinned.bbcVault).toLowerCase()) {
      throw new Error("claim vault does not match the pinned vault");
    }
  }

  function submitBoardSignatures(claim, operators) {
    if (claim.status !== "ready") throw new Error("claim is not ready");
    const threshold = Number(claim.threshold);
    if (!Number.isInteger(threshold) || threshold < 1 || claim.signatures.length < threshold) {
      throw new Error("claim does not have threshold signatures");
    }
    const digest = claimDigest(
      { chainId: claim.domain.chainId, verifyingContract: claim.domain.verifyingContract },
      {
        bbcChainId: claim.bbcChainId,
        bbcVault: claim.bbcVault,
        bbcTxId: claim.bbcTxId,
        bbcEventIndex: claim.bbcEventIndex,
        lockNonce: claim.lockNonce,
        to: claim.to,
        amount: claim.amount,
      }
    );
    const ops = (operators || []).map((a) => String(a).toLowerCase());
    let prev = null;
    const recovered = [];
    for (const item of claim.signatures) {
      const signer = recoverSigner(digest, item.signature).toLowerCase();
      if (signer !== String(item.signer).toLowerCase()) {
        throw new Error("signature signer does not match the recovered address");
      }
      if (ops.length && !ops.includes(signer)) {
        throw new Error("signature is not from a known operator");
      }
      if (prev !== null && !(BigInt(prev) < BigInt(signer))) {
        throw new Error("board signatures are not strictly ascending by signer");
      }
      prev = signer;
      recovered.push({ signer, signature: item.signature });
    }
    return recovered.slice(0, threshold);
  }

  function selector(sig) {
    return keccak256(sig).slice(0, 4);
  }

  function encodeBurnToBBC(bbcTo, amount) {
    return concat([selector("burnToBBC(bytes32,uint256)"), bytes32(bbcTo), u256(amount)]);
  }

  function encodeClaim(bbcTxId, bbcEventIndex, lockNonce, to, amount, sigs) {
    if (!sigs || sigs.length !== 2) throw new Error("claim requires exactly 2 signatures");
    const head = concat([
      selector("claim(bytes32,uint32,uint64,address,uint256,bytes[])"),
      bytes32(bbcTxId),
      u256(bbcEventIndex),
      u256(lockNonce),
      pad32(addressBytes(to)),
      u256(amount),
      u256(192),
    ]);
    const bodies = sigs.map((s) => {
      const b = hexToBytes(s);
      const pad = (32 - (b.length % 32)) % 32;
      return concat([u256(b.length), b, new Uint8Array(pad)]);
    });
    let running = 32 + 32 * sigs.length;
    const offsets = [];
    for (const body of bodies) {
      offsets.push(u256(running));
      running += body.length;
    }
    return concat([head, u256(sigs.length), ...offsets, ...bodies]);
  }

  function encodeCall(sig, words) {
    return concat([selector(sig), ...words.map((w) => (w instanceof Uint8Array ? w : u256(w)))]);
  }

  root.BridgeCrypto = {
    CLAIM_TYPES,
    bytesToHex,
    hexToBytes,
    keccak256,
    keccakHex,
    domainSeparator,
    claimStructHash,
    claimDigest,
    claimId,
    recoverSigner,
    parseBoardClaim,
    parseBoardClaimsPage,
    validateBoardClaim,
    submitBoardSignatures,
    encodeBurnToBBC,
    encodeClaim,
    encodeCall,
    selector,
    u256,
    pad32,
    addressBytes,
    bytes32,
  };
})(typeof window !== "undefined" ? window : globalThis);
