# Banco de cheats

Pasta do banco (task 70). O emulador lê `indice.txt` e carrega só
o arquivo do jogo aberto — casamento por código do cartucho GBA
(`gba:AXVE`), título+checksum GB/GBC, CRC32 da ROM ou nome do
arquivo, nesta ordem.

Pra gerar o banco a partir do libretro-database (CC BY-SA 4.0):

```sh
git clone --depth 1 https://github.com/libretro/libretro-database
python3 scripts/converter-cheats.py \
    "libretro-database/cht/Nintendo - Game Boy Advance" \
    "libretro-database/cht/Nintendo - Game Boy" \
    "libretro-database/cht/Nintendo - Game Boy Color" \
    --dat "libretro-database/dat/Nintendo - Game Boy Advance.dat"
```

Isso preenche esta pasta (`indice.txt`, `gba/`, `gb/`, `gbc/`,
`LICENCA.txt` com a atribuição). Sem o banco gerado, valem os
cheats manuais do arquivo `.cheats` ao lado da ROM — que sempre
sobrescrevem o banco em nome igual. Cheats ligados persistem por
jogo em `<rom>.cheats-on`; antes de ligar o primeiro cheat da
sessão, o save é copiado pra `<rom>.sav.antes-cheat`.
