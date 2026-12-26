#!/usr/bin/env python3
"""Abra uma versão por lote de mudanças, com uma nota por argumento.

Atualiza juntos: Cargo.toml/Cargo.lock deste repo (core +
crates capixaba-frontend e retronox-r36s, mesma versão),
novidades.md e — se o repo irmão ../retronox existir lado a
lado — o Cargo.toml/Cargo.lock e o versionCode/versionName
Android dele. Sem o irmão, avisa e segue só neste repo.
"""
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

title, sep, history = notes.partition("\n## ")
if not sep or not history.startswith(current.replace("-", "") + " ") or f"## {display} " in notes:
    parser.error("a nota mais recente deve corresponder à versão atual")
entry = f"## {display} — {date.today().isoformat()}\n\n" + "".join(
    f"- {n.strip()}\n" for n in args.notas
)

def bump_pkg(text, name):
    """Troca a versão do pacote `name` (name = "..." + version)."""
    pat = re.compile(r'(?m)^(name = "' + re.escape(name) + r'"\nversion = ")' + re.escape(current) + r'(")$')
    new, n = pat.subn(r"\g<1>" + version + r"\g<2>", text)
    return new, n

# Arquivos deste repo: core, crates internas e lock do workspace.
edits = []
for path in (manifest, lock,
             root / "crates/capixaba-frontend/Cargo.toml",
             root / "crates/retronox-r36s/Cargo.toml"):
    text = path.read_text(encoding="utf8")
    new = text
    for name in ("capixaba-emu", "capixaba-frontend", "retronox-r36s"):
        new, _ = bump_pkg(new, name)
    if new == text:
        parser.error(f"versão atual não encontrada em {path}")
    edits.append((path, new))
edits.append((log, title + "\n" + entry + sep + history))

# Repo irmão retronox (Android/desktop), se estiver lado a lado.
sibling = root.parent / "retronox"
if (sibling / "Cargo.toml").exists():
    for path in (sibling / "Cargo.toml", sibling / "Cargo.lock"):
        text = path.read_text(encoding="utf8")
        new = text
        for name in ("capixaba-emu", "capixaba-frontend", "retronox"):
            new, _ = bump_pkg(new, name)
        if new == text:
            parser.error(f"versão atual não encontrada em {path}")
        edits.append((path, new))
    gradle = sibling / "android/app/build.gradle"
    android = gradle.read_text(encoding="utf8")
    code = major * 100000 + minor * 1000 + patch * 10 + (0 if (args.patch or args.minor) else ord(suffix) - ord("a") + 1)
    updated = re.sub(r"(?m)^( +versionCode )\d+$", lambda m: m[1] + str(code), android)
    old_name = current.replace("-", "")
    if updated == android or f'versionName "{old_name}"' not in android:
        parser.error("confira a versão Android")
    edits.append((gradle, updated.replace(f'versionName "{old_name}"', f'versionName "{display}"')))
else:
    print("Aviso: ../retronox não encontrado; versão dele não foi atualizada.")

for path, after in edits:
    temp = path.with_suffix(path.suffix + ".tmp")
    with temp.open("x", encoding="utf8") as out:
        out.write(after)
    temp.replace(path)
print(f"{current} → {version}")
