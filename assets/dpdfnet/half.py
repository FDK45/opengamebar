"""Stores the numbers of an ONNX model as 16 instead of 32 bit: half the size.
Usage: python half.py model.onnx out.model"""
import struct, sys


def varint(b, i):
    r = s = 0
    while True:
        c = b[i]; i += 1; r |= (c & 127) << s; s += 7
        if c < 128:
            return r, i


def put(n):
    out = b""
    while n > 127:
        out += bytes([n & 127 | 128]); n >>= 7
    return out + bytes([n])


def fields(b):
    i = 0
    while i < len(b):
        k, i = varint(b, i)
        if k & 7 == 0:
            v, i = varint(b, i)
        elif k & 7 == 2:
            n, i = varint(b, i); v = b[i:i + n]; i += n
        else:
            n = 4 if k & 7 == 5 else 8
            v = b[i:i + n]; i += n
        yield k, v


def pack(parts):
    out = []
    for k, v in parts:
        out.append(put(k) + (put(v) if k & 7 == 0 else put(len(v)) + v if k & 7 == 2 else v))
    return b"".join(out)


def tensor(b):
    parts = list(fields(b))
    raw = dict(parts).get(9 << 3 | 2, b"")
    if dict(parts).get(2 << 3) != 1 or len(raw) < 64:
        return b
    n = len(raw) // 4
    half = struct.pack(f"<{n}e", *struct.unpack(f"<{n}f", raw))
    return pack([(k, 10 if k == 2 << 3 else half if k == 9 << 3 | 2 else v) for k, v in parts])


def graph(b):
    return pack([(k, tensor(v) if k == 5 << 3 | 2 else v) for k, v in fields(b)])


model = open(sys.argv[1], "rb").read()
small = pack([(k, graph(v) if k == 7 << 3 | 2 else v) for k, v in fields(model)])
open(sys.argv[2], "wb").write(small)
print(len(model), "->", len(small))
