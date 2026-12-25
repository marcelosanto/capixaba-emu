"""Compara dois executáveis dev-tools sem abrir a bateria do usuário."""
import argparse
import csv
import io
import platform
import re
import shutil
import statistics
import subprocess
import tempfile
from pathlib import Path


def scenes(folder, tmp):
    for idx, path in enumerate(sorted(folder.iterdir())):
        ext = path.suffix.lower()
        if not path.is_file() or ext not in (".gb", ".gbc", ".gba", ".zip", ".7z"):
            continue
        local = tmp / f"{idx}{ext}"
        shutil.copyfile(path, local)
        variants = [(path.name, local)]
        if ext in (".zip", ".7z"):
            listing = subprocess.check_output(["7z", "l", "-slt", "-ba", local], text=True)
            members = [s[7:] for s in listing.splitlines() if s.startswith("Path = ")
                       and Path(s[7:]).suffix.lower() in (".gb", ".gbc", ".gba")]
            variants = []
            for j, member in enumerate(members):
                target = tmp / f"{idx}-{j}{Path(member).suffix.lower()}"
                with target.open("wb") as stream:
                    subprocess.run(["7z", "x", "-so", "-spd", "--", local, member],
                                   stdout=stream, check=True)
                variants.append((member, target))
            if not variants:
                print(f"Sem ROM compatível em {path.name}", flush=True)
        for name, rom in variants:
            if not rom.stat().st_size:
                raise ValueError(f"ROM vazia em {name}")
            yield name, rom, "-"
            # Não adivinhar a variante a que pertence um estado sem selo.
            if len(variants) == 1:
                for state in sorted(path.parent.iterdir()):
                    if state.stem == path.stem and re.fullmatch(r"[.]state[0-9]+", state.suffix):
                        snapshot = tmp / f"{idx}{state.suffix}"
                        shutil.copyfile(state, snapshot)
                        yield name + state.suffix, rom, snapshot


def measure(binary, rom, state, args):
    cmd = [binary, "bench-state", rom, state, str(args.quadros), "leve", args.entrada]
    row, = csv.DictReader(io.StringIO(subprocess.check_output(cmd, text=True)))
    if int(row["quadros"]) != args.quadros or row["entrada"] != args.entrada:
        raise ValueError("Parâmetros diferentes dos solicitados")
    if row["modo"] != "leve":
        raise ValueError("Modo diferente do solicitado")
    return row


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for key in ("anterior", "atual", "pasta", "saida"):
        p.add_argument(key, type=Path)
    p.add_argument("--rodadas", type=int, default=3)
    p.add_argument("--quadros", type=int, default=3600)
    p.add_argument("--entrada", default="auto")
    p.add_argument("--filtro", default=".")
    args = p.parse_args()
    if args.rodadas < 1 or not 1 <= args.quadros <= 360000:
        p.error("Número de rodadas ou quadros inválido")
    binaries = [args.anterior.resolve(), args.atual.resolve()]
    matched = 0
    with tempfile.TemporaryDirectory() as tmp, args.saida.open("x", newline="") as out:
        writer = csv.writer(out)
        writer.writerow(["cena", "anterior", "atual", "quadros", "entrada", "rodadas",
                         "antes_ms", "antes_min", "antes_max", "depois_ms", "depois_min",
                         "depois_max", "variacao_pct", "hash",
                         # Metadados no fim: CSV antigo continua válido
                         # pra quem lê por posição nas colunas originais.
                         "modo", "layout", "sistema", "host", "arquitetura",
                         "binario_anterior", "binario_atual"])
        for name, rom, state in scenes(args.pasta, Path(tmp)):
            if not re.search(args.filtro, name, re.I):
                continue
            times = [[], []]
            versions = [None, None]
            layouts = [None, None]
            systems = [None, None]
            reference = None
            for r in range(args.rodadas):
                for i in ((0, 1) if (matched + r) % 2 == 0 else (1, 0)):
                    row = measure(binaries[i], rom, state, args)
                    if reference is not None and row["hash"] != reference:
                        raise SystemExit(f"Divergência em {name}, rodada {r+1}")
                    reference = row["hash"]
                    versions[i] = row["versao"]
                    layouts[i] = row["layout"]
                    systems[i] = row["sistema"]
                    times[i].append(float(row["tempo_ms"]) / args.quadros)
            if systems[0] != systems[1]:
                raise SystemExit(f"Sistema divergente em {name}: {systems}")
            values = [metric(t) for t in times for metric in (statistics.median, min, max)]
            delta = 100 * (values[3] / values[0] - 1)
            writer.writerow([name, *versions, args.quadros, args.entrada, args.rodadas,
                             *values, delta, reference,
                             "leve", "/".join(layouts), systems[0],
                             platform.node(), platform.machine(),
                             str(binaries[0]), str(binaries[1])])
            out.flush()
            print(f"{name} {delta:+.2f}%", flush=True)
            matched += 1
    if not matched:
        raise SystemExit("Nenhuma cena encontrada")


if __name__ == "__main__":
    main()
