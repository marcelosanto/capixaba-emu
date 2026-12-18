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
      --dat "libretro-database/metadat/no-intro/Nintendo - Game Boy Advance.dat" \\
      --dat "libretro-database/metadat/no-intro/Nintendo - Game Boy.dat" \\
      --dat "libretro-database/metadat/no-intro/Nintendo - Game Boy Color.dat"

Os --dat seguem a mesma ordem das pastas (gba, gb, gbc); um único
--dat vale só pro GBA. Gera <saida>/indice.txt + um arquivo leve
por jogo (`nome<TAB>cod1+cod2`). Só entram códigos que o motor
executa: escrita direta/CodeBreaker simples (GBA, formato
`endereço+valor` do .cht) e GameShark 01VVLLHH em WRAM (GB/GBC);
criptografados/condicionais/master ficam de fora (task 71).
Casamento: com --dat, índice ganha código do cartucho (serial) e
CRC32 — nome exato do .dat ou, no GBA, mesmo título com região
compatível ((World)/(USA, Europe) -> seriais E/P etc.); sem dat,
casa pelo nome do arquivo da ROM. A atribuição CC BY-SA vai em
<saida>/LICENCA.txt.
"""
import argparse
import re
import sys
from pathlib import Path


def gba_pair(addr: str, value: str):
    """Valida como o compile_cheat do core; devolve 'ADDR VALOR'."""
    if len(value) == 4:
        # CodeBreaker: 3=WRITE_8 (valor <= FF), 8=WRITE_16.
        if addr[0] == "3" and int(value, 16) <= 0xFF:
            return f"{addr} {value}"
        if addr[0] == "8":
            return f"{addr} {value}"
        return None
    # Valor de 8 dígitos fica de fora: no banco do libretro ele é
    # quase sempre Action Replay criptografado disfarçado
    # (00000000+18xxxxxx), não escrita direta confiável.
    return None


def normalize_gba(code_text: str):
    """Um cheat GBA do .cht -> lista de 'ADDR VALOR' ou None.

    Formatos vistos no libretro-database: `8201A454+07B7`
    (endereço+valor, vários pares ligados por +), `8201A45407B7`
    (12 hex colados) e `02000018 0000270F` (com espaço). Master/
    enable (`0000XXXX+000A+1XXXXXXX+0007`) e condicionais caem na
    validação do gba_pair e descartam o cheat inteiro.
    """
    tokens = [re.sub(r"\s+", "", t).upper()
              for t in re.split(r"[+;]", code_text) if t.strip()]
    if not tokens or any(not re.fullmatch(r"[0-9A-F]+", t) for t in tokens):
        return None
    pairs = []
    i = 0
    while i < len(tokens):
        tok = tokens[i]
        if len(tok) in (12, 16):
            pair = gba_pair(tok[:8], tok[8:])
            i += 1
        elif len(tok) == 8 and i + 1 < len(tokens) and len(tokens[i + 1]) in (4, 8):
            pair = gba_pair(tok, tokens[i + 1])
            i += 2
        else:
            return None
        if pair is None:
            return None
        pairs.append(pair)
    return pairs or None


def normalize_gb(code_text: str):
    """GameShark GB/GBC: só 01VVLLHH com endereço em WRAM."""
    tokens = [re.sub(r"\s+", "", t).upper()
              for t in re.split(r"[+;]", code_text) if t.strip()]
    if not tokens:
        return None
    for tok in tokens:
        if len(tok) != 8 or not tok.startswith("01"):
            return None
        if not re.fullmatch(r"[0-9A-F]+", tok):
            return None
        addr = int(tok[6:8] + tok[4:6], 16)  # LLHH little-endian
        if not 0xC000 <= addr <= 0xDFFF:
            return None
    return tokens


def parse_cht(text: str, system: str):
    descs, codes = {}, {}
    for line in text.splitlines():
        m = re.match(r'\s*cheat(\d+)_(desc|code)\s*=\s*"(.*)"\s*$', line)
        if m:
            (descs if m.group(2) == "desc" else codes)[int(m.group(1))] = m.group(3)
    out = []
    for n, code_text in sorted(codes.items()):
        parts = (normalize_gba(code_text) if system == "gba"
                 else normalize_gb(code_text))
        if not parts:
            continue
        name = descs.get(n, f"Cheat {n + 1}").replace("\t", " ").strip()
        if name.lower().startswith(("enable code", "master code", "(m)")):
            continue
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


# Região do nome do .cht -> letras finais do código do cartucho GBA.
REGION_LETTERS = [
    ("japan", "J"), ("usa", "E"), ("europe", "P"),
    ("australia", "U"), ("world", "EP"), ("korea", "K"),
    ("china", "C"), ("brazil", "B"),
]


def dat_matches(dat: dict, base: str, system: str):
    """(serial, crc) do nome exato; no GBA, também mesmo título com
    região compatível — o .cht diz (World)/(USA, Europe) e o .dat
    lista (USA)/(Europe) separados, com seriais E/P."""
    exact = dat.get(base.lower())
    if exact:
        return [exact]
    if system != "gba":
        return []
    title = re.sub(r"\s*\(.*$", "", base.lower()).strip()
    letters = set()
    for word, ls in REGION_LETTERS:
        if word in base.lower():
            letters.update(ls)
    out = []
    for name, (serial, crc) in dat.items():
        if re.sub(r"\s*\(.*$", "", name).strip() != title:
            continue
        if serial and len(serial) == 4 and letters and serial[-1] not in letters:
            continue
        out.append((serial, crc))
    return out


def slug(name: str) -> str:
    return re.sub(r"[^A-Za-z0-9._-]+", "_", name).strip("_")[:80] or "jogo"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("pastas", nargs="+", help="pastas .cht (gba, gb, gbc nesta ordem)")
    ap.add_argument("--dat", action="append", default=[],
                    help=".dat na mesma ordem das pastas (gba, gb, gbc)")
    ap.add_argument("--saida", default="cheats")
    args = ap.parse_args()
    systems = ["gba", "gb", "gbc"]
    dats = {}
    for system, path in zip(systems, args.dat):
        dats[system] = parse_dat(
            Path(path).read_text(encoding="utf-8", errors="replace"))
    out = Path(args.saida)
    index = []
    seen_keys = set()
    per_system = {}
    for system, folder in zip(systems, args.pastas):
        folder = Path(folder)
        if not folder.is_dir():
            print(f"pasta não encontrada: {folder}", file=sys.stderr)
            return 1
        (out / system).mkdir(parents=True, exist_ok=True)
        games = cheats = 0
        for cht in sorted(folder.glob("*.cht")):
            entries = parse_cht(
                cht.read_text(encoding="utf-8", errors="replace"), system
            )
            if not entries:
                continue
            game = cht.stem
            # Sufixo de formato: "Jogo (USA) (Code Breaker)"
            base = re.sub(
                r"\s*\((Gameshark|GameShark|CodeBreaker|Code Breaker|"
                r"Codebreaker|Action Replay)\)\s*$", "", game)
            rel = f"{system}/{slug(game)}.txt"
            (out / rel).write_text(
                "".join(f"{name}\t{codes}\n" for name, codes in entries),
                encoding="utf-8",
            )
            keys = []
            for serial, crc in dat_matches(dats.get(system, {}), base, system):
                if serial and system == "gba":
                    code = (serial.split("-")[-2]
                            if serial.count("-") >= 2 else serial)
                    if len(code) == 4:
                        keys.append(f"gba:{code.upper()}")
                if crc:
                    keys.append(f"crc:{crc}")
            keys.append(f"nome:{base.lower()}")
            for key in keys:
                if key not in seen_keys:
                    seen_keys.add(key)
                    index.append((key, rel))
            games += 1
            cheats += len(entries)
        per_system[system] = (games, cheats)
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
    total_games = sum(g for g, _ in per_system.values())
    total_cheats = sum(c for _, c in per_system.values())
    detail = ", ".join(f"{s}: {g} jogos/{c} cheats"
                       for s, (g, c) in per_system.items())
    print(f"{total_games} jogos, {total_cheats} cheats ({detail}) "
          f"-> {out}/indice.txt")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
