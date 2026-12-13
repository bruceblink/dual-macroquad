#!/usr/bin/env python3
"""Independent reference encoder for the frozen V1 digest vectors.

Synthetic fixtures are defined here from the documented field order.
No Rust output or host memory layout participates in encoding.
"""
import struct


def be(fmt, *values):
    return struct.pack(">" + fmt, *values)


def player(side, y, rich=False):
    if rich and side == 0:
        return be("BfffffBBHHHHHHBH", 0, 640, y, -2, 3.5, -0.0, 1, 2,
                  12, 3, 4, 5, 6, 7, 1, 8)
    return be("BfffffBBHHHHHHBH", side, 640, y, 0, 0, 0, 4 if rich else 0, 3,
              0, 0, 0, 0, 0, 0, 0, 0)


def fixture(rich):
    out = b"DUAL-STATE-V1\0" + be(
        "BBffffQQ", 1 if rich else 0, 2 if rich else 3,
        640, 620, 640, 100, 0x0102030405060708, 37 if rich else 0,
    )
    out += player(0, 620, rich) + player(1, 100, rich)
    out += be("Q", 3 if rich else 0)
    if rich:
        for kind in range(3):
            out += be("BBffffffffffB", 1, kind, 1, 2, 3, 4, 5, 6, 7, 8, 9, -1,
                      kind == 0)
        out += be("BBBBBBBBB", 2, 2, 1, 1, 3, 0, 2, 1, 1)
        out += be("BBBffffffB", 1, 0, 1, 10, 11, 12, 13, 14, 15, 0)
        out += be("BBHH", 1, 0, 6, 2)
        out += be("BQBBQB", 1, 17, 1, 1, 19, 0)
        out += be("12I", 37, 5, *range(1, 11))
        out += be("Q", 9)
        out += bytes([0, 0, 1, 1, 2, 0, 3, 1, 0, 4, 0, 1])
        out += be("BBBBQ", 5, 1, 0, 1, 18)
        out += be("BBBQ", 5, 0, 4, 21)
        out += be("BffBffff", 6, 16, 17, 7, 18, 19, -1, 0)
    else:
        out += (be("BBB", 3, 0, 0) + b"\0" + b"\0" * 2
                + be("BBHH", 0, 0, 0, 0) + b"\0" * 2
                + be("12I", *([0] * 12)) + be("Q", 0))
    return out


def hash64(data):
    value = 0xcbf29ce484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001b3) & 0xffffffffffffffff
    return value


def main():
    vectors = [
        ("initial", False, 202, 0x8b2d4507e95a4988),
        ("populated", True, 441, 0x03e79fa3478ce083),
    ]
    for name, rich, size, expected in vectors:
        data = fixture(rich)
        actual = hash64(data)
        if len(data) != size or actual != expected:
            raise SystemExit(f"{name}: mismatch {len(data)} bytes {actual:016x}")
        print(f"{name}: {len(data)} bytes, digest {actual:016x}")


if __name__ == "__main__":
    main()
