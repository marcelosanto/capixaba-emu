#!/usr/bin/env python3
"""Converte .cht do libretro-database pro banco do capixaba-emu.

Uso:
  python3 scripts/converter-cheats.py <pasta-cht-gba> [pasta-cht-gb] \\
      [pasta-cht-gbc] [--dat arquivo.dat ...] [--saida cheats]

Exemplo (clone do libretro-database, licença CC BY-SA 4.0):
  git clone --depth 1 https://github.com/libretro/libretro-database
  python3 scripts/converter-cheats.py \\
      "libretro-database/cht/Nintendo - Game Boy Advance" \\
      "libretro-database/cht/Nintendo - Game Boy" \\
      "libretro-database/cht/Nintendo - Game Boy Color" \\
      --dat "libretro-database/dat/Nintendo - Game Boy Advance.dat"

Gera <saida>/indice.txt + um arquivo leve por jogo
(`nome<TAB>cod1+cod2`). Só entram códigos que o motor executa:
escrita direta/CodeBreaker simples (GBA) e GameShark em WRAM
(GB/GBC); criptografados/condicionais ficam de fora (task 71).
Casamento: com --dat, índice ganha código do cartucho (serial
AGB-XXXX) e CRC32; sem dat, casa pelo nome do arquivo da ROM.
A atribuição CC BY-SA vai em <saida>/LICENCA.txt.
"""
import argparse
import re
import sys
from pathlib import Path


def normalize(raw: str, system: str):
    hexs = re.sub(r"\s+", "", raw).upper()
    if not re.fullmatch(r"[0-9A-F]+", hexs):
        return None
    if system == "gba":
        if len(hexs) in (16, 12):
            return f"{hexs[:8]} {hexs[8:]}"
        return None
    return hexs if len(hexs) == 8 else None


def parse_cht(text: str, system: str):
    descs, codes = {}, {}
    for line in text.splitlines():
        m = re.match(r'\s*cheat(\d+)_(desc|code)\s*=\s*"(.*)"\s*$', line)
        if m:
            (descs if m.group(2) == "desc" else codes)[int(m.group(1))] = m.group(3)
    out = []
    for n, code_text in sorted(codes.items()):
        parts = [normalize(c, system) for c in re.split(r"[+;]", code_text)]
        if not parts or any(p is None for p in parts):
            continue
        name = descs.get(n, f"Cheat {n + 1}").replace("\t", " ").strip()
        out.append((name, "+".join(parts)))
    return out


def parse_dat(text: str):
    """nome do jogo -> (serial, crc) de um .dat clrmamepro."""
    games = {}
    for block in re.finditer(r"\bgame\s*\((.*?)\n\)", text, re.S):
        body = block.group(1)
        name = re.search(r'\bname\s+"([^"]+)"', body)
        if not name:
            continue
        serial = re.search(r'\bserial\s+"([^"]+)"', body)
        crc = re.search(r"\bcrc\s+([0-9A-Fa-f]{8})\b", body)
        games[name.group(1).lower()] = (
            serial.group(1) if serial else None,
            crc.group(1).lower() if crc else None,
        )
    return games


def slug(name: str) -> str:
    return re.sub(r"[^A-Za-z0-9._-]+", "_", name).strip("_")[:80] or "jogo"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("pastas", nargs="+", help="pastas .cht (gba, gb, gbc nesta ordem)")
    ap.add_argument("--dat", action="append", default=[])
    ap.add_argument("--saida", default="cheats")
    args = ap.parse_args()
    systems = ["gba", "gb", "gbc"]
    dat = {}
    for path in args.dat:
        dat.update(parse_dat(Path(path).read_text(encoding="utf-8", errors="replace")))
    out = Path(args.saida)
    index = []
    total_games = total_cheats = 0
    for system, folder in zip(systems, args.pastas):
        folder = Path(folder)
        if not folder.is_dir():
            print(f"pasta não encontrada: {folder}", file=sys.stderr)
            return 1
        (out / system).mkdir(parents=True, exist_ok=True)
        for cht in sorted(folder.glob("*.cht")):
            entries = parse_cht(
                cht.read_text(encoding="utf-8", errors="replace"), system
            )
            if not entries:
                continue
            game = cht.stem
            # Sufixo de formato do libretro: "Jogo (USA) (Gameshark)"
            base = re.sub(r"\s*\((Gameshark|GameShark|CodeBreaker|Action Replay)\)\s*$", "", game)
            rel = f"{system}/{slug(game)}.txt"
            (out / rel).write_text(
                "".join(f"{name}\t{codes}\n" for name, codes in entries),
                encoding="utf-8",
            )
            serial, crc = dat.get(base.lower(), (None, None))
            if serial:
                code = serial.split("-")[-2] if serial.count("-") >= 2 else serial
                if system == "gba" and len(code) == 4:
                    index.append((f"gba:{code.upper()}", rel))
            if crc:
                index.append((f"crc:{crc}", rel))
            index.append((f"nome:{base.lower()}", rel))
            total_games += 1
            total_cheats += len(entries)
    out.mkdir(parents=True, exist_ok=True)
    (out / "indice.txt").write_text(
        "".join(f"{k}\t{v}\n" for k, v in index), encoding="utf-8"
    )
    (out / "LICENCA.txt").write_text(
        "Banco de cheats convertido dos arquivos .cht do "
        "libretro-database (https://github.com/libretro/libretro-database),\n"
        "licença Creative Commons Attribution-ShareAlike 4.0 "
        "International (CC BY-SA 4.0).\n"
        "Conversão: scripts/converter-cheats.py do capixaba-emu "
        "(só códigos de escrita direta).\n",
        encoding="utf-8",
    )
    print(f"{total_games} jogos, {total_cheats} cheats -> {out}/indice.txt")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
