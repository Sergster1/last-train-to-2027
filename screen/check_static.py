"""Checks that an ELF file is a static x86-64 executable: no interpreter, no shared libraries."""
import struct
import sys

b = open(sys.argv[1], "rb").read()
assert b[:5] == b"\x7fELF\x02" and struct.unpack_from("<H", b, 18)[0] == 62, "not a 64-bit x86 ELF"
off, size, count = struct.unpack_from("<Q", b, 32)[0], *struct.unpack_from("<HH", b, 54)
needed, interp = 0, False
for i in range(count):
    kind, _, at, _, _, length = struct.unpack_from("<IIQQQQ", b, off + i * size)
    interp |= kind == 3
    if kind == 2:
        needed += sum(struct.unpack_from("<q", b, p)[0] == 1 for p in range(at, at + length, 16))
print(f"{sys.argv[1]}: {len(b)} bytes, interpreter: {interp}, shared libraries: {needed}")
sys.exit(interp or needed > 0)
