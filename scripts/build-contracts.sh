#!/usr/bin/env bash
# Reproducible build of the BBC NFT contracts (bbc-nft-market, bbc-nft-mint,
# bbc-nft-launch, and bbc-nft-collection-offers).
#
#   scripts/build-contracts.sh            build all WASMs and print hashes
#   scripts/build-contracts.sh --check    two clean builds in fresh target dirs; both must be
#                                         byte-identical, match scripts/expected/*.txt,
#                                         and declare a memory maximum <= 64 pages.
set -euo pipefail
cd "$(dirname "$0")/.."
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_TARGET_WASM32V1_NONE_RUSTFLAGS CARGO_BUILD_RUSTFLAGS
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
CHECK=0
while [ $# -gt 0 ]; do
  case "$1" in
    --check) CHECK=1 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

build_pkg() {
  local pkg="$1"
  local wasm="$2"
  local dir="$3"
  nice cargo build -q --release --locked --offline --target wasm32v1-none -p "$pkg" --target-dir "$dir"
  echo "$dir/wasm32v1-none/release/$wasm"
}

verify_one() {
  local wasm_path="$1"
  local expected="$2"
  local out sha ch want_sha want_ch
  out=$(python3 scripts/check_wasm.py "$wasm_path") || { echo "$out"; echo "FAIL: memory check $wasm_path" >&2; exit 1; }
  echo "$out"
  sha=$(echo "$out" | awk '/^sha256/ {print $2}')
  ch=$(echo "$out" | awk '/^code_hash/ {print $2}')
  want_sha=$(awk '/^sha256/ {print $2}' "$expected")
  want_ch=$(awk '/^code_hash/ {print $2}' "$expected")
  [ "$sha" = "$want_sha" ] || { echo "FAIL: sha256 $sha != expected $want_sha ($expected)" >&2; exit 1; }
  [ "$ch" = "$want_ch" ] || { echo "FAIL: code hash $ch != expected $want_ch ($expected)" >&2; exit 1; }
  echo "OK: reproducible, matches $expected"
}

if [ "$CHECK" = 0 ]; then
  W_MARKET=$(build_pkg bbc-nft-market bbc_nft_market.wasm "${CARGO_TARGET_DIR:-target}")
  python3 scripts/check_wasm.py "$W_MARKET"
  W_MINT=$(build_pkg bbc-nft-mint bbc_nft_mint.wasm "${CARGO_TARGET_DIR:-target}")
  python3 scripts/check_wasm.py "$W_MINT"
  W_LAUNCH=$(build_pkg bbc-nft-launch bbc_nft_launch.wasm "${CARGO_TARGET_DIR:-target}")
  python3 scripts/check_wasm.py "$W_LAUNCH"
  W_OFFERS=$(build_pkg bbc-nft-collection-offers bbc_nft_collection_offers.wasm "${CARGO_TARGET_DIR:-target}")
  python3 scripts/check_wasm.py "$W_OFFERS"
  exit 0
fi

T1=$(mktemp -d "${TMPDIR:-/tmp}/bbc-nft-check1.XXXXXX")
T2=$(mktemp -d "${TMPDIR:-/tmp}/bbc-nft-check2.XXXXXX")
trap 'rm -rf "$T1" "$T2"' EXIT

M1=$(build_pkg bbc-nft-market bbc_nft_market.wasm "$T1")
M2=$(build_pkg bbc-nft-market bbc_nft_market.wasm "$T2")
cmp "$M1" "$M2" || { echo "FAIL: two clean market builds differ" >&2; exit 1; }
verify_one "$M1" scripts/expected/nft_market.txt

N1=$(build_pkg bbc-nft-mint bbc_nft_mint.wasm "$T1")
N2=$(build_pkg bbc-nft-mint bbc_nft_mint.wasm "$T2")
cmp "$N1" "$N2" || { echo "FAIL: two clean mint builds differ" >&2; exit 1; }
verify_one "$N1" scripts/expected/nft_mint.txt

L1=$(build_pkg bbc-nft-launch bbc_nft_launch.wasm "$T1")
L2=$(build_pkg bbc-nft-launch bbc_nft_launch.wasm "$T2")
cmp "$L1" "$L2" || { echo "FAIL: two clean launch builds differ" >&2; exit 1; }
verify_one "$L1" scripts/expected/nft_launch.txt

O1=$(build_pkg bbc-nft-collection-offers bbc_nft_collection_offers.wasm "$T1")
O2=$(build_pkg bbc-nft-collection-offers bbc_nft_collection_offers.wasm "$T2")
cmp "$O1" "$O2" || { echo "FAIL: two clean collection-offers builds differ" >&2; exit 1; }
verify_one "$O1" scripts/expected/nft_collection_offers.txt
