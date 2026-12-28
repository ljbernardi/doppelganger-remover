#!/usr/bin/env python3
"""Checks the address relocations of a 64-bit .exe built on Linux.

Usage: python3 tools/check-exe.py doppel-remover.exe

Windows loads the program at a random address and fixes the places listed in the
file itself. In 64 bits all of them must be of type 10. Those of type 3 come from a
linker defect and corrupt the code, making the program crash on startup. Wine does
not randomize the address, so testing on it does not reveal this problem.
"""
import collections
import struct
import sys

data = open(sys.argv[1], "rb").read()
pe = struct.unpack_from("<I", data, 60)[0]
sections, optional_size = struct.unpack_from("<H12xH", data, pe + 6)
optional = pe + 24
start, size = struct.unpack_from("<II", data, optional + 112 + 5 * 8)
for i in range(sections):
    s = optional + optional_size + 40 * i
    _, address, raw_size, raw_offset = struct.unpack_from("<IIII", data, s + 8)
    if address <= start < address + raw_size:
        cursor = raw_offset + start - address
        break
else:
    sys.exit("ERROR: the file has no relocation table.")

types, end = collections.Counter(), cursor + size
while cursor < end:
    _, block = struct.unpack_from("<II", data, cursor)
    if block < 8:
        break
    for (entry,) in struct.iter_unpack("<H", data[cursor + 8 : cursor + block]):
        types[entry >> 12] += 1
    cursor += block
bad = sum(n for kind, n in types.items() if kind not in (0, 10))
print(f"{types[10]} good relocations, {bad} bad")
sys.exit("ERROR: this .exe will crash on startup on Windows." if bad else 0)
