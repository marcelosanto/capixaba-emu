"""Sessão de medição (LOG) da instalação de desenvolvimento.

Roda o binário `log` (build normal + dev-tools, SEM instrumentação
PGO — a instrumentação do treino interferiria nas medições) na ROM
real, gravando o CSV de desempenho em /storage/teste-emu/logs/.
Só existe no pacote de desenvolvimento; a release pública não
expõe diagnóstico nem treinamento.
"""
import os
from pathlib import Path
import re
import sys
import time


def main():
    if len(sys.argv) != 2:
        sys.exit("Selecione apenas uma ROM.")
    rom = Path(sys.argv[1]).absolute()
    if not rom.is_file() or rom.suffix.lower() not in {".gb", ".gbc", ".gba", ".zip", ".7z"}:
        sys.exit("ROM ausente ou extensão incompatível.")
    base = Path(__file__).resolve().parent
    log_bin = base / "log"
    root = Path(os.environ.get("CAPIXABA_LOG_DIR", "/storage/teste-emu/logs"))
    root.mkdir(parents=True, exist_ok=True)
    nome = re.sub(r"[^A-Za-z0-9._-]+", "-", rom.stem).strip("-") or "jogo"
    csv = root / f"{nome}-{time.strftime('%Y%m%d-%H%M%S')}-{os.getpid()}.csv"
    os.environ["SDL_VIDEODRIVER"] = "kmsdrm"
    os.environ["CAPIXABA_PLATFORM"] = "r36s"
    # Sem --frameskip forçado: vale o configurado no menu interno.
    os.execv(
        str(log_bin),
        [str(log_bin), "play", str(rom), "--fullscreen", "--perf-log", str(csv)],
    )


if __name__ == "__main__":
    main()
