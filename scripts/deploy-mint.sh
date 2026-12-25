#!/usr/bin/env bash
# Document and encode Imperial Tesserae mint deployment. Does NOT broadcast.
#
# Usage:
#   scripts/deploy-mint.sh --treasury <64-hex> [--seed <64-hex>] [--salt <64-hex>] [--network regtest|mainnet]
#
# Steps (operator):
#   1. Build: ./scripts/build-contracts.sh --check
#   2. Encode init args with this script (or POST /api/v1/tx/encode/mint-init).
#   3. BBC runs init inside the deploy transaction itself. Put the encoded init
#      args directly on the deploy transaction (value = 0). There is no separate
#      follow-up init call.
#   4. Start the indexer with --contract <market bech32m> --mint-contract <mint bech32m>.
#   5. Never paste private keys into this repository. Never broadcast from this script.
set -euo pipefail
cd "$(dirname "$0")/.."

TREASURY=""
SEED=""
SALT=""
NETWORK="regtest"
NAME="Imperial Tesserae"
URI="ipfs://bafybeibs45fwmdgw5kef626obsw7bmcyhtnxzbnrwqa55gcm2ushwqivay/"
PROVENANCE="cbbaaf4f4d962bc0cc087a027fe428b0d1520da36479ac759d5b78a7ad6dcf61"
PRICE_HEX="000000000000008a5d78456301" # overwritten below with LE u128
MAX_SUPPLY=333
ROYALTY_BPS=500

while [ $# -gt 0 ]; do
  case "$1" in
    --treasury) TREASURY="${2:-}"; shift 2 ;;
    --seed) SEED="${2:-}"; shift 2 ;;
    --salt) SALT="${2:-}"; shift 2 ;;
    --network) NETWORK="${2:-}"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

if [ -z "$TREASURY" ]; then
  echo "usage: $0 --treasury <64-hex bbc address> [--seed <64-hex>] [--salt <64-hex>] [--network regtest|mainnet]" >&2
  exit 2
fi

python3 - "$TREASURY" "$SEED" "$SALT" "$NETWORK" "$NAME" "$URI" "$PROVENANCE" "$MAX_SUPPLY" "$ROYALTY_BPS" <<'PY'
import os, sys, binascii

treasury, seed, salt, network, name, uri, provenance, max_supply, royalty = sys.argv[1:]

def hex32(label, value, default=None):
    if not value:
        if default is None:
            value = binascii.hexlify(os.urandom(32)).decode()
            print(f"# generated {label}: {value}", file=sys.stderr)
        else:
            value = default
    value = value.lower().removeprefix("0x")
    if len(value) != 64:
        raise SystemExit(f"{label} must be 32-byte hex")
    return bytes.fromhex(value)

t = hex32("treasury", treasury)
s = hex32("shuffle_seed", seed)
salt_b = hex32("salt", salt)
prov = hex32("provenance", provenance)
price = (10**18).to_bytes(16, "little")
supply = int(max_supply).to_bytes(8, "little")
roy = int(royalty).to_bytes(2, "little")
nb = name.encode("ascii")
ub = uri.encode("ascii")
if not (1 <= len(nb) <= 32):
    raise SystemExit("name must be 1..=32 bytes")
args = t + s + prov + price + supply + roy + salt_b + bytes([len(nb)]) + nb + len(ub).to_bytes(2, "little") + ub
print(f"network          {network}")
print("wasm             bbc_nft_mint.wasm")
print("entry            init")
print("value_base       0")
print(f"args_hex         {args.hex()}")
print("mint_entry       mint")
print("mint_value_base  1000000000000000000")
print("mint_args_hex    ")
print()
print("Regtest:")
print("  1. Start a local BBC node and fund the deployer.")
print("  2. Deploy contracts/nft-mint wasm with args_hex on the deploy transaction itself (value = 0).")
print("     BBC runs init inside that deploy tx; do not send a separate follow-up init call.")
print("     Record the bech32m contract address (rbbc1...) and confirm CollectionCreated / MintConfigured logs.")
print("  3. cargo run -p bbc-nft-indexer -- --contract <market rbbc1...> --mint-contract <mint rbbc1...> --rpc http://127.0.0.1:8645/rpc")
print("Mainnet:")
print("  Repeat the same steps with bbc1... addresses after an independent review.")
print("  This script never broadcasts and never loads private keys.")
PY
