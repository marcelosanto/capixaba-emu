#!/usr/bin/env python3
"""Abra uma versão por lote de mudanças, com uma nota por argumento."""
import argparse
from datetime import date
from pathlib import Path
import re

root = Path(__file__).resolve().parent.parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("notas", nargs="+", help="novidade em português para o usuário")
parser.add_argument("--patch", action="store_true", help="abre o próximo patch sem letra")
parser.add_argument("--minor", action="store_true", help="abre a próxima minor zerando o patch")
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
# Lotes de correção avançam a letra. Reservamos um dígito no Android.
letter = match[4]
if not (args.patch or args.minor) and letter == "i":
    parser.error("limite de letras do versionCode atingido, abra o próximo patch")
suffix = chr(ord(letter) + 1) if letter else "a"
version = f"{major}.{minor}.{patch}-{suffix}"
if args.patch:
    patch += 1
    version = f"{major}.{minor}.{patch}"
if args.minor:
    minor += 1
    patch = 0
    version = f"{major}.{minor}.{patch}"
display = version.replace("-", "")
gradle = root / "android/app/build.gradle"
android = gradle.read_text(encoding="utf8")
code = major * 100000 + minor * 1000 + patch * 10 + (0 if (args.patch or args.minor) else ord(suffix) - ord("a") + 1)
updated = re.sub(r'(?m)^( +versionCode )\d+$', lambda m: m[1] + str(code), android)
old_name = current.replace("-", "")
if updated == android or f'versionName "{old_name}"' not in android:
    parser.error("confira a versão Android")
updated = updated.replace(f'versionName "{old_name}"', f'versionName "{display}"')
title, sep, history = notes.partition("\n## ")
if not sep or not history.startswith(current.replace("-", "") + " ") or f"## {display} " in notes:
    parser.error("a nota mais recente deve corresponder à versão atual")
entry = f"## {display} — {date.today().isoformat()}\n\n" + "".join(
    f"- {n.strip()}\n" for n in args.notas
)
replacement = match[0].replace(current, version)
eframe_lock = root / "eframe/Cargo.lock"
eframe_text = eframe_lock.read_text(encoding="utf8")
eframe_manifest = root / "eframe/Cargo.toml"
eframe_source = eframe_manifest.read_text(encoding="utf8")
frontend = match[0].replace("capixaba-emu", "capixaba-eframe-teste")
new_frontend = frontend.replace(current, version)
if match[0] not in eframe_text or frontend not in eframe_text or frontend not in eframe_source:
    parser.error("confira a versão do core em eframe/Cargo.lock")
for path, before, after in (
    (eframe_manifest, eframe_source, eframe_source.replace(frontend, new_frontend, 1)),
    (eframe_lock, eframe_text, eframe_text.replace(match[0], replacement, 1).replace(frontend, new_frontend, 1)),
    (gradle, android, updated),
    (manifest, source, source.replace(match[0], replacement, 1)),
    (lock, locked, locked.replace(match[0], replacement, 1)),
    (log, notes, title + "\n" + entry + sep + history),
):
    temp = path.with_suffix(path.suffix + ".tmp")
    with temp.open("x", encoding="utf8") as out:
        out.write(after)
    temp.replace(path)
print(f"{current} → {version}")
