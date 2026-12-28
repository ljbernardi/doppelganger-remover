#!/usr/bin/env python3
"""Junta os avisos de licença das bibliotecas que vão dentro do programa.

Uso: python3 tools/third-party-licenses.py > THIRD-PARTY-LICENSES.txt

Rode de novo quando o Cargo.lock mudar. Os textos vêm do código de cada
biblioteca, que o cargo já baixou para compilar.
"""
import collections
import json
import pathlib
import subprocess
import sys

ALVOS = ["x86_64-pc-windows-gnu", "x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]
NOMES = ("licen", "copying", "copyright", "notice", "unlicense", "ofl", "ufl")


def cargo(*argumentos):
    return subprocess.run(["cargo", *argumentos], check=True, capture_output=True, text=True).stdout


# Só o que entra no programa: ficam de fora ferramentas de compilação e testes.
usadas = set()
for alvo in ALVOS:
    lista = cargo("tree", "--locked", "--target", alvo, "-e", "normal,no-proc-macro", "--prefix", "none",
                  "-f", "{p}")
    usadas |= {tuple(linha.split()[:2]) for linha in lista.splitlines() if linha.strip()}

pacotes = [
    p for p in json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"]
    if (p["name"], "v" + p["version"]) in usadas and p["source"]
]
pacotes.sort(key=lambda p: (p["name"], p["version"]))

textos = collections.defaultdict(list)  # texto da licença -> bibliotecas
sem_texto = []
for p in pacotes:
    raiz = pathlib.Path(p["manifest_path"]).parent
    # Também nas subpastas, onde ficam as licenças das fontes de letra.
    achados = sorted(
        a for a in raiz.rglob("*")
        if a.is_file() and a.name.lower().startswith(NOMES) and a.suffix.lower() not in (".rs", ".toml", ".py")
        and "tests" not in a.relative_to(raiz).parts
    )
    for a in achados:
        texto = a.read_text("utf-8", "replace").replace("\r\n", "\n").strip()
        rotulo = f'{p["name"]} {p["version"]}'
        if rotulo not in textos[texto]:
            textos[texto].append(rotulo)
    if not achados:
        sem_texto.append(p["name"])

print("Third-party software included in Doppelganger Remover\n")
print("The program also contains the Rust standard library, licensed under MIT OR Apache-2.0")
print("(https://github.com/rust-lang/rust).\n")
if sem_texto:
    # Todas oferecem a Apache-2.0 como opção, e o texto dela está no arquivo.
    ruins = [p["name"] for p in pacotes if p["name"] in sem_texto and "Apache-2.0" not in (p["license"] or "")]
    if ruins:
        sys.exit("ERRO: sem texto de licença: " + ", ".join(ruins))
    print("These libraries do not ship a license text and are used under Apache-2.0, whose full")
    print("text is below: " + ", ".join(sem_texto) + ".\n")
for p in pacotes:
    autores = ", ".join(a.split(" <")[0] for a in p["authors"])
    print(f'- {p["name"]} {p["version"]}: {p["license"] or "see below"}'
          + (f' - {autores}' if autores else "") + (f' - {p["repository"]}' if p["repository"] else ""))
for texto, bibliotecas in sorted(textos.items(), key=lambda t: t[1][0]):
    print("\n" + "=" * 80 + "\n" + ", ".join(bibliotecas) + "\n" + "-" * 80 + "\n" + texto)
