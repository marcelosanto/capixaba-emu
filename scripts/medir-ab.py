"""Medições GBA locais sem abrir o frontend nem gravar saves."""
import argparse
import csv
import io
import os
from pathlib import Path
import statistics
import shutil
import subprocess
import tempfile

BASE = Path(__file__).resolve().parent
GAMES = {
    "avatar": ("avatar", "last", "airbender"),
    "ff6": ("ff6",),
    "hobbit": ("hobbit",),
    "harry": ("harry", "potter", "collection"),
}


def scenes(args):
    if args.rom:
        games = [("manual", args.rom)]
    else:
        files = [p for p in args.pasta.iterdir()
                 if p.is_file() and p.suffix.lower() in {".gba", ".7z", ".zip"}]
        games = []
        for name, parts in GAMES.items():
            found = [p for p in files if all(s in p.name.lower() for s in parts)]
            if len(found) != 1:
                raise SystemExit(f"{name}: encontrei {len(found)} ROMs em {args.pasta}. Use uma pasta com uma cópia de cada jogo.")
            games.append((name, found[0]))
    for name, rom in games:
        state = args.estado or rom.with_suffix(f".state{args.slot}")
        if not args.inicio and not state.is_file():
            raise SystemExit(f"Falta o estado {state}. Crie o slot da cena pesada antes de rodar.")
        yield name, rom.resolve(), "-" if args.inicio else str(state.resolve())


def thermal():
    def value(path, scale):
        try:
            return int(Path(path).read_text().strip()) / scale
        except (OSError, ValueError):
            return ""
    return (value("/sys/class/thermal/thermal_zone0/temp", 1000),
            value("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq", 1000))


def execute(folder, game, binary, mode, args):
    name, rom, state = game
    env = os.environ.copy()
    if binary == "treino":
        env["LLVM_PROFILE_FILE"] = str(folder / (name + ".profraw"))
    cmd = [str(BASE / binary), "bench-state", str(rom), state,
           str(args.quadros), mode, str(args.entrada)]
    if args.perf and mode == "leve":
        cmd = ["perf", "stat", "-x", ";", "-e", "cycles,instructions,cache-misses",
               "-o", str(folder / f"{name}-{binary}.perf"), "--append", "--"] + cmd
    temp, mhz = thermal()
    result = subprocess.run(cmd, check=True, cwd=folder, env=env,
                            stdout=subprocess.PIPE, text=True)
    row, = csv.DictReader(io.StringIO(result.stdout))
    end_temp, end_mhz = thermal()
    if binary == "treino" and not (folder / (name + ".profraw")).stat().st_size:
        raise SystemExit(f"Perfil vazio: {name}")
    return dict(jogo=name, binario=binary, temp_inicio=temp, temp_fim=end_temp,
                mhz_inicio=mhz, mhz_fim=end_mhz, **row)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("acao", choices=["ab", "treino", "pgo", "dev"])
    ap.add_argument("--pasta", type=Path, default=Path("/storage/roms/gba"))
    ap.add_argument("--rom", type=Path)
    ap.add_argument("--estado", type=Path)
    ap.add_argument("--slot", type=int, default=1, choices=range(1, 5))
    ap.add_argument("--inicio", action="store_true", help="Somente teste de partida, sem estado")
    ap.add_argument("--quadros", type=int, default=3600)
    ap.add_argument("--entrada", default="0", help="Máscara de 0 a 1023 ou auto (pulsos de Start e A)")
    ap.add_argument("--rodadas", type=int, default=3)
    ap.add_argument("--saida", type=Path, default=BASE / "resultados")
    ap.add_argument("--perf", action="store_true", help="Usar perf stat nas rodadas leves")
    args = ap.parse_args()
    if args.entrada != "auto" and not (args.entrada.isdecimal() and 0 <= int(args.entrada) <= 1023):
        ap.error("--entrada exige uma máscara de 0 a 1023 ou auto")
    if args.perf and (not shutil.which("perf") or args.acao == "treino"):
        ap.error("--perf exige perf disponível e ação ab ou pgo.")
    if args.rodadas < 1 or args.estado and (not args.rom or args.inicio):
        ap.error("Confira --rodadas ou use --estado apenas com --rom e sem --inicio.")
    if args.acao == "treino" and (args.rom or args.inicio):
        ap.error("O treino exige os quatro jogos com estado.")
    games = list(scenes(args))
    if args.acao != "dev" and not (BASE / "fonte.txt").is_file():
        ap.error("Execute a cópia do pacote gerado por scripts/build-ab.sh.")
    args.saida.mkdir(parents=True, exist_ok=True)
    folder = Path(tempfile.mkdtemp(prefix=args.acao + "-", dir=args.saida)).resolve()
    print(folder, flush=True)
    pair = ("A", "B") if args.acao == "ab" else ("B", "PGO")
    if args.acao == "dev":
        pair = ("log-base", "log")
    with tempfile.TemporaryDirectory() as scratch, (folder / "medidas.csv").open("x", newline="") as fp:
        writer = None
        for game in games:
            rows = []
            # Copiar o estado uma vez: até uma gravação concorrente entre
            # rodadas não troca a cena. Remover ao terminar para o relatório
            # nunca transportar estados do jogador.
            name, rom, state = game
            if state != "-":
                data = Path(state).read_bytes()
                snapshot = Path(scratch) / "cena.tmp"
                snapshot.write_bytes(data)
                game = (name, rom, str(snapshot))
            order = [(b, "leve") for i in range(args.rodadas)
                     for b in (pair if i % 2 == 0 else pair[::-1])]
            order += [(b, "perfil") for b in pair]
            if args.acao == "treino":
                order = [("treino", "leve")]
            for binary, mode in order:
                print(game[0], binary, mode, flush=True)
                row = execute(folder, game, binary, mode, args)
                if writer is None:
                    writer = csv.DictWriter(fp, fieldnames=list(row))
                    writer.writeheader()
                writer.writerow(row)
                fp.flush()
                if rows and row["hash"] != rows[0]["hash"]:
                    raise SystemExit(f"{game[0]}: divergência de imagem, áudio ou estado. Comparação interrompida.")
                rows.append(row)
                if mode == "perfil":
                    print("Medianas em ms", {k: row[k] for k in ("cpu_ms", "bus_ms", "ppu_ms")})
            if state != "-":
                snapshot.unlink()
            if args.acao != "treino":
                times = [statistics.median(float(r["tempo_ms"]) for r in rows
                         if r["modo"] == "leve" and r["binario"] == b) for b in pair]
                print(f"{game[0]} {pair[0]} {times[0]:.2f} ms / {pair[1]} {times[1]:.2f} ms, variação {100*(times[1]/times[0]-1):+.2f}%", flush=True)
    # O marcador só aparece após completar as quatro sessões com sucesso.
    if args.acao != "dev":
        (folder / "fonte.txt").write_bytes((BASE / "fonte.txt").read_bytes())


if __name__ == "__main__":
    main()
