# Banco de cheats

Pasta do banco (task 70), já gerado e embutido nos pacotes:
**1853 jogos, 18072 cheats** (GBA 484/5329, GB 864/7393,
GBC 505/5350), convertidos dos `.cht` do libretro-database
(CC BY-SA 4.0, atribuição em `LICENCA.txt`). O emulador lê
`indice.txt` e carrega só o arquivo do jogo aberto — casamento
por código do cartucho GBA (`gba:BPEE`), título+checksum GB/GBC,
CRC32 da ROM ou nome do arquivo, nesta ordem.

Pra regenerar/atualizar a partir do libretro-database:

```sh
sh scripts/gerar-banco-cheats.sh
```

O script clona raso/esparso (ou reaproveita um clone em
`./libretro-database`) e roda o conversor com os `.dat` de
`metadat/no-intro/`. Na release, o GitHub Actions roda esse
script antes de empacotar — o banco gerado não precisa estar
commitado (as pastas `gb/`, `gba/` e `gbc/` estão no
`.gitignore`; versionados ficam este README, `indice.txt` e
`LICENCA.txt`).

Isso preenche esta pasta (`indice.txt`, `gba/`, `gb/`, `gbc/`,
`LICENCA.txt`). Só entram códigos que o motor executa (escrita
direta/CodeBreaker simples no GBA, GameShark em WRAM no GB/GBC);
criptografados, condicionais e master/enable ficam de fora
(task 71). Os cheats manuais do arquivo `.cheats` ao lado da ROM
sempre sobrescrevem o banco em nome igual. Cheats ligados
persistem por jogo em `<rom>.cheats-on`; antes de ligar o
primeiro cheat da sessão, o save é copiado pra
`<rom>.sav.antes-cheat`.
