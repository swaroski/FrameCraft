import struct, sys, zlib
out, n = sys.argv[1], int(sys.argv[2])
for f in range(n):
    row = b"\0" + b"".join(bytes((x * 4 % 256, f * 10 % 256, 120)) for x in range(64))
    c = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    open(f"{out}/{f:05}.png", "wb").write(b"\x89PNG\r\n\x1a\n" + c(b"IHDR", struct.pack(">2I5B", 64, 36, 8, 2, 0, 0, 0)) + c(b"IDAT", zlib.compress(row * 36)) + c(b"IEND", b""))
