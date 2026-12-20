#!/usr/bin/env python3
"""Abra uma versão por lote de mudanças, com uma nota por argumento."""
import argparse
from datetime import date
from pathlib import Path
import re

root = Path(__file__).resolve().parent.parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("notas", nargs="+", help="novidade em português para o usuário")
args = parser.parse_args()
if any(not n.strip() or "\n" in n for n in args.notas):
    parser.error("cada nota precisa ocupar uma linha não vazia")
manifest, lock, log = (root / name for name in ("Cargo.toml", "Cargo.lock", "novidades.md"))
source, locked, notes = (p.read_text(encoding="utf8") for p in (manifest, lock, log))
pattern = r'(?m)^name = "capixaba-emu"\nversion = "(\d+)\.(\d+)\.(\d+)(?:-([a-z]))?"$'
match = re.search(pattern, source)
if not match or match[0] not in locked:
    parser.error("confira as versões do Cargo.toml e Cargo.lock")
major, minor, patch = map(int, match.groups()[:3])
current = match[0].split('"')[-2]
version = f"{major}.{minor}.{patch + 1}"
title, sep, history = notes.partition("\n## ")
if not sep or not history.startswith(current.replace("-", "") + " ") or f"## {version} " in notes:
    parser.error("a nota mais recente deve corresponder à versão atual")
entry = f"## {version} — {date.today().isoformat()}\n\n" + "".join(
    f"- {n.strip()}\n" for n in args.notas
)
replacement = match[0].replace(current, version)
for path, before, after in (
    (manifest, source, source.replace(match[0], replacement, 1)),
    (lock, locked, locked.replace(match[0], replacement, 1)),
    (log, notes, title + "\n" + entry + sep + history),
):
    temp = path.with_suffix(path.suffix + ".tmp")
    with temp.open("x", encoding="utf8") as out:
        out.write(after)
    temp.replace(path)
print(f"{current} → {version}")
