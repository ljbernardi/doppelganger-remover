#!/usr/bin/env python3
"""Confere os ajustes de endereço de um .exe de 64 bits gerado no Linux.

Uso: python3 tools/check-exe.py doppel-remover.exe

O Windows carrega o programa em um endereço sorteado e corrige os pontos listados
no próprio arquivo. Em 64 bits todos devem ser do tipo 10. Os do tipo 3 vêm de um
defeito do montador e corrompem o código, fazendo o programa cair ao abrir. O
Wine não sorteia o endereço, então testar nele não revela esse problema.
"""
import collections
import struct
import sys

dados = open(sys.argv[1], "rb").read()
pe = struct.unpack_from("<I", dados, 60)[0]
secoes, tamanho_opcional = struct.unpack_from("<H12xH", dados, pe + 6)
opcional = pe + 24
inicio, tamanho = struct.unpack_from("<II", dados, opcional + 112 + 5 * 8)
for i in range(secoes):
    s = opcional + tamanho_opcional + 40 * i
    _, endereco, no_arquivo, posicao = struct.unpack_from("<IIII", dados, s + 8)
    if endereco <= inicio < endereco + no_arquivo:
        cursor = posicao + inicio - endereco
        break
else:
    sys.exit("ERROR: the file has no relocation table.")

tipos, fim = collections.Counter(), cursor + tamanho
while cursor < fim:
    _, bloco = struct.unpack_from("<II", dados, cursor)
    if bloco < 8:
        break
    for (item,) in struct.iter_unpack("<H", dados[cursor + 8 : cursor + bloco]):
        tipos[item >> 12] += 1
    cursor += bloco
errados = sum(n for tipo, n in tipos.items() if tipo not in (0, 10))
print(f"{tipos[10]} good relocations, {errados} bad")
sys.exit("ERROR: this .exe will crash on startup on Windows." if errados else 0)
