# capixaba-emu 0.20.0d — pacote de desenvolvimento (r36s)

Não é a release pública. Três binários separados, mesma versão:

- `capixaba-emu` — execução normal, igual à release pública
  (frameskip configurável no menu interno).
- `treino` — instrumentado pra PGO: gera `.profraw` em
  /storage/teste-emu/perfis-<versao>/, sessão isolada.
- `log` — sem instrumentação, com ferramentas de dev: gera
  `.csv` de desempenho em /storage/teste-emu/logs/.
  Separado do treino porque a instrumentação interferiria
  nas medições.

No R36S: copie a pasta, `chmod +x capixaba-emu treino log` e
`sh instalar-archr.sh`. O instalador detecta `treino`/`log` e
registra **capixaba_pgo-emu** e **capixaba_log-emu** além do
normal. Sem esses binários (release pública), só o normal.

Otimizado por PGO pra distribuir depois: colete os .profraw,
no PC rode `sh scripts/pgo.sh r36s otimizado <perfis>` e
empacote o binário otimizado como o `capixaba-emu` da release
pública, sem ferramentas.
