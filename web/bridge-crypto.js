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

  function signatureHex(item) {
    if (typeof item === "string") return item;
    if (!item || typeof item !== "object") return "";
    return String(item.signature || item.sig || "");
  }

  function parseClaimSignatures(payload) {
    const out = [];
    const walk = (value) => {
      if (!value) return;
      if (Array.isArray(value)) {
        value.forEach(walk);
        return;
      }
      if (typeof value !== "object") return;
      const sig = signatureHex(value);
      if (sig) out.push({ signer: value.signer || "", signature: sig });
      ["signatures", "items", "data", "claims", "claim"].forEach((key) => {
        if (value[key]) walk(value[key]);
      });
    };
    walk(payload);
    return out;
  }

  function verifyAndSortClaimSigs(digest, signatures, operators) {
    const ops = (operators || []).map((a) => String(a).toLowerCase());
    const recovered = [];
    for (const item of signatures || []) {
      const signature = signatureHex(item);
      if (!signature) continue;
      let signer = "";
      try {
        signer = recoverSigner(digest, signature).toLowerCase();
      } catch (e) {
        continue;
      }
      if (ops.length && !ops.includes(signer)) continue;
      if (recovered.some((r) => r.signer === signer)) continue;
      recovered.push({ signer, signature: signature.startsWith("0x") ? signature : "0x" + signature });
    }
    recovered.sort((a, b) => (BigInt(a.signer) < BigInt(b.signer) ? -1 : 1));
    if (recovered.length < 2) {
      throw new Error("need at least 2 valid operator signatures");
    }
    const chosen = recovered.slice(0, 2);
    if (!(BigInt(chosen[0].signer) < BigInt(chosen[1].signer))) {
      throw new Error("signers are not strictly ascending");
    }
    return chosen;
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
    verifyAndSortClaimSigs,
    parseClaimSignatures,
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
