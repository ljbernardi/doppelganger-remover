#!/usr/bin/env python3
"""Collects the license notices of the libraries that go inside the program.

Usage: python3 tools/third-party-licenses.py > THIRD-PARTY-LICENSES.txt

Run it again when Cargo.lock changes. The texts come from the source of each
library, which cargo has already downloaded to compile.
"""
import collections
import json
import pathlib
import subprocess
import sys

TARGETS = ["x86_64-pc-windows-gnu", "x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]
NAMES = ("licen", "copying", "copyright", "notice", "unlicense", "ofl", "ufl")


def cargo(*args):
    return subprocess.run(["cargo", *args], check=True, capture_output=True, text=True).stdout


# Only what goes into the program: build tools and tests are left out.
used = set()
for target in TARGETS:
    listing = cargo("tree", "--locked", "--target", target, "-e", "normal,no-proc-macro", "--prefix", "none",
                  "-f", "{p}")
    used |= {tuple(line.split()[:2]) for line in listing.splitlines() if line.strip()}

packages = [
    p for p in json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"]
    if (p["name"], "v" + p["version"]) in used and p["source"]
]
packages.sort(key=lambda p: (p["name"], p["version"]))

texts = collections.defaultdict(list)  # license text -> libraries
without_text = []
for p in packages:
    root = pathlib.Path(p["manifest_path"]).parent
    # In the subfolders too, where the licenses of the fonts are.
    found = sorted(
        a for a in root.rglob("*")
        if a.is_file() and a.name.lower().startswith(NAMES) and a.suffix.lower() not in (".rs", ".toml", ".py")
        and "tests" not in a.relative_to(root).parts
    )
    for a in found:
        text = a.read_text("utf-8", "replace").replace("\r\n", "\n").strip()
        label = f'{p["name"]} {p["version"]}'
        if label not in texts[text]:
            texts[text].append(label)
    if not found:
        without_text.append(p["name"])

print("Third-party software included in Doppelganger Remover\n")
print("The program also contains the Rust standard library, licensed under MIT OR Apache-2.0")
print("(https://github.com/rust-lang/rust).\n")
if without_text:
    # All of them offer Apache-2.0 as an option, and its text is in the file.
    missing = [p["name"] for p in packages if p["name"] in without_text and "Apache-2.0" not in (p["license"] or "")]
    if missing:
        sys.exit("ERROR: no license text: " + ", ".join(missing))
    print("These libraries do not ship a license text and are used under Apache-2.0, whose full")
    print("text is below: " + ", ".join(without_text) + ".\n")
for p in packages:
    authors = ", ".join(a.split(" <")[0] for a in p["authors"])
    print(f'- {p["name"]} {p["version"]}: {p["license"] or "see below"}'
          + (f' - {authors}' if authors else "") + (f' - {p["repository"]}' if p["repository"] else ""))
for text, libraries in sorted(texts.items(), key=lambda t: t[1][0]):
    print("\n" + "=" * 80 + "\n" + ", ".join(libraries) + "\n" + "-" * 80 + "\n" + text)
