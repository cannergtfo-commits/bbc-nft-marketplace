#!/usr/bin/env bash
# Reproducible build of the BBC NFT Marketplace contract (bbc-nft-market).
#
#   scripts/build-contracts.sh            build bbc_nft_market.wasm and print hashes
#   scripts/build-contracts.sh --check    two clean builds in fresh target dirs; both must be
#                                         byte-identical, match scripts/expected/nft_market.txt,
#                                         and declare a memory maximum <= 64 pages.
set -euo pipefail
cd "$(dirname "$0")/.."
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_TARGET_WASM32V1_NONE_RUSTFLAGS CARGO_BUILD_RUSTFLAGS
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
EXPECTED=scripts/expected/nft_market.txt
CHECK=0
while [ $# -gt 0 ]; do
  case "$1" in
    --check) CHECK=1 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

build() {
  nice cargo build -q --release --locked --offline --target wasm32v1-none -p bbc-nft-market --target-dir "$1"
  echo "$1/wasm32v1-none/release/bbc_nft_market.wasm"
}

if [ "$CHECK" = 0 ]; then
  W=$(build "${CARGO_TARGET_DIR:-target}")
  python3 scripts/check_wasm.py "$W"
  exit $?
fi

T1=$(mktemp -d "${TMPDIR:-/tmp}/bbc-nft-check1.XXXXXX")
T2=$(mktemp -d "${TMPDIR:-/tmp}/bbc-nft-check2.XXXXXX")
trap 'rm -rf "$T1" "$T2"' EXIT
W1=$(build "$T1")
W2=$(build "$T2")
cmp "$W1" "$W2" || { echo "FAIL: two clean builds differ" >&2; exit 1; }
OUT=$(python3 scripts/check_wasm.py "$W1") || { echo "$OUT"; echo "FAIL: memory check" >&2; exit 1; }
echo "$OUT"
SHA=$(echo "$OUT" | awk '/^sha256/ {print $2}')
CH=$(echo "$OUT" | awk '/^code_hash/ {print $2}')
WANT_SHA=$(awk '/^sha256/ {print $2}' "$EXPECTED")
WANT_CH=$(awk '/^code_hash/ {print $2}' "$EXPECTED")
[ "$SHA" = "$WANT_SHA" ] || { echo "FAIL: sha256 $SHA != expected $WANT_SHA" >&2; exit 1; }
[ "$CH" = "$WANT_CH" ] || { echo "FAIL: code hash $CH != expected $WANT_CH" >&2; exit 1; }
echo "OK: reproducible, matches $EXPECTED"
