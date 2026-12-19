"""Localiza o pior intervalo de cada janela sem somar componentes aninhados."""
import argparse
import csv
from pathlib import Path

ap = argparse.ArgumentParser(description=__doc__)
ap.add_argument("logs", type=Path, nargs="+")
ap.add_argument("--ms", type=float, default=50)
args = ap.parse_args()
for path in args.logs:
    with path.open(encoding="utf-8-sig", newline="") as f:
        for row in csv.DictReader(f):
            ms = float(row["frame_real_ms_max"])
            if ms < args.ms:
                continue
            print(f'{path.name} bloco {row["bloco"]}: {ms:.2f} ms', end=" ")
            if not row.get("pico_quadro"):
                print("LOG antigo, sem tempos do mesmo quadro")
                continue
            # Core e rewind estão contidos em trabalho. Separar o restante.
            parts = {k: float(row["pico_" + k + "_ms"])
                     for k in ("eventos", "core", "rewind", "apresentacao", "log", "save", "espera")}
            parts["outro_trabalho"] = max(0, float(row["pico_trabalho_ms"]) - parts["core"] - parts["rewind"])
            parts["fora_das_etapas"] = max(0, ms - sum(parts.values()))
            top = sorted(parts, key=parts.get, reverse=True)[:3]
            print(f'quadro {row["pico_quadro"]} em {row["pico_tempo_s"]} s, menu={row["pico_menu"]}, save_pendente={row["pico_save_pendente"]},',
                  ", ".join(f"{k}={parts[k]:.2f} ms" for k in top))
