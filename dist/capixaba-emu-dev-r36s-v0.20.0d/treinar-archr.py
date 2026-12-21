"""Executa uma sessão de PGO em primeiro plano, sem alterar a biblioteca."""
import fcntl
import hashlib
import os
from pathlib import Path
import shutil
import sys
import tempfile
import uuid


def main():
    if len(sys.argv) != 2:
        sys.exit("Selecione apenas uma ROM.")
    rom = Path(sys.argv[1]).absolute()
    if not rom.is_file() or rom.suffix.lower() not in {".gb", ".gbc", ".gba", ".zip", ".7z"}:
        sys.exit("ROM ausente ou extensão incompatível.")
    base = Path(__file__).resolve().parent
    treino = base / "treino"
    root = Path(os.environ.get("CAPIXABA_TREINO_DIR", "/storage/teste-emu"))
    version = (base / "versao-pgo.txt").read_text().strip()
    profiles = root / ("perfis-" + version.replace(".", ""))
    profiles.mkdir(parents=True, exist_ok=True)
    with (root / "pgo.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            sys.exit("Já existe um treinamento em execução.")
        # Preservar o bloqueio durante o exec. O kernel libera ao sair.
        os.set_inheritable(lock.fileno(), True)
        key = hashlib.sha256(os.fsencode(rom)).hexdigest()[:24]
        folder = root / "jogos-pgo" / key
        folder.mkdir(parents=True, exist_ok=True)
        copy = folder / rom.name
        with tempfile.NamedTemporaryFile(dir=folder, delete=False) as tmp:
            temp = Path(tmp.name)
        try:
            shutil.copyfile(rom, temp)
            os.replace(temp, copy)
        finally:
            if temp.exists():
                temp.unlink()
        token = uuid.uuid4().hex[:12]
        os.environ["LLVM_PROFILE_FILE"] = str(profiles / (token + "-%m-%p.profraw"))
        os.environ["SDL_VIDEODRIVER"] = "kmsdrm"
        os.environ["CAPIXABA_PLATFORM"] = "r36s"
        with (root / "pgo.log").open("a", encoding="utf-8") as log:
            print(version, token, rom.name, file=log, flush=True)
            os.dup2(log.fileno(), 1)
            os.dup2(log.fileno(), 2)
        os.execv(str(treino), [str(treino), "play", str(copy), "--fullscreen", "--frameskip", "0"])


if __name__ == "__main__":
    main()
