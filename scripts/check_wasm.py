#!/usr/bin/env python3
"""Check a BBC contract wasm (AS-104 / P-8): print its sha256, its BBC code hash and its
linear-memory limits, and fail unless the memory declares a maximum within the limit.

BBC code hash = SHA3-256(len(tag) as u8 || tag || code), tag "BBC/v1/contract-code"
(bbc-crypto tagged_hash, bbc-vm validate.rs CODE_HASH_TAG). The chain refuses a module
whose memory has no maximum or a maximum above 256 pages; this repo pins 64 pages (4 MiB).

Usage: check_wasm.py <file.wasm> [max_pages]   (exit 0 ok, 1 bad memory, 2 bad file)
"""
import hashlib
import sys

TAG = b"BBC/v1/contract-code"


def leb(b, i):
    r = s = 0
    while True:
        x = b[i]
        i += 1
        r |= (x & 0x7F) << s
        if x & 0x80 == 0:
            return r, i
        s += 7


def memory_limits(b):
    if b[:8] != b"\0asm\1\0\0\0":
        raise ValueError("not a wasm v1 module")
    i, mems = 8, []
    while i < len(b):
        sid = b[i]
        n, i = leb(b, i + 1)
        if sid == 5:
            j = i
            cnt, j = leb(b, j)
            for _ in range(cnt):
                flag = b[j]
                lo, j = leb(b, j + 1)
                hi = None
                if flag & 1:
                    hi, j = leb(b, j)
                mems.append((lo, hi))
        i += n
    return mems


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    code = open(sys.argv[1], "rb").read()
    limit = int(sys.argv[2]) if len(sys.argv) > 2 else 64
    print("sha256    " + hashlib.sha256(code).hexdigest())
    print("code_hash " + hashlib.sha3_256(bytes([len(TAG)]) + TAG + code).hexdigest())
    print("bytes     " + str(len(code)))
    try:
        mems = memory_limits(code)
    except (ValueError, IndexError) as e:
        print("error: " + str(e))
        return 2
    if len(mems) != 1:
        print("error: expected exactly one memory, found " + str(len(mems)))
        return 1
    lo, hi = mems[0]
    print("memory    initial " + str(lo) + " pages, max " + str(hi) + " pages")
    if hi is None or hi > limit or hi > 256 or lo > hi:
        print("error: memory must declare a maximum <= " + str(limit) + " pages")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
