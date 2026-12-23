"""Valida um pacote dev -pgo nativo com uma ROM ARM sintética."""
import csv
import os
import platform
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile


def main(package):
    env = dict(os.environ, SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        # MOV r0,#0x03000000 / LDR r1,[r0] / B para LDR.
        rom = root / "loop.gba"
        rom.write_bytes(struct.pack("<III", 0xe3a00403, 0xe5901000, 0xeafffffd).ljust(32768, b"\0"))
        for name, pgo in (("log-base", "0"), ("log", "1")):
            exe = root / name
            shutil.copy(package / name, exe)
            if platform.machine() != "aarch64":
                # No PC a validação usa bench-state, sem abrir uma janela.
                continue
            output = root / (name + ".csv")
            subprocess.run([exe, "play", rom, "--frames", "120", "--perf-log", output],
                           cwd=root, env=env, check=True)
            with output.open(newline="") as fp:
                rows = list(csv.DictReader(fp))
            if len(rows) != 2 or any(None in r or r["pgo"] != pgo or int(r["poll_ram"]) <= 0
                                     or r["pc_ram"] != "08000004" or r["endereco_ram"] != "03000000"
                                     for r in rows):
                raise SystemExit(f"LOG inválido em {name}: {rows}")
        script = shutil.copy(package / "medir-ab.py", root)
        subprocess.run([sys.executable, script, "dev", "--rom", rom, "--inicio",
                        "--quadros", "60"], check=True, cwd=root, env=env)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
