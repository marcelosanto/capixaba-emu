# Capixaba Emu — instalação no R36S (Arch-R)

Emulador de GB, GBC e GBA em Rust, sem RetroArch, com menu grande em
PT-BR, savestates, cheats, frameskip opcional e ROM .zip/.7z.

## Instalar

1. Copie a pasta `capixaba-emu-r36s` para `/storage/` no aparelho.
2. Rode uma vez: `cd /storage/capixaba-emu-r36s && sh instalar-archr.sh`
   (faz backup do `es_systems.cfg` e registra o capixaba-emu como
   emulador extra em GB/GBC/GBA, sem remover o RetroArch; rodar de
   novo atualiza o registro pra pasta atual, sem duplicar).
3. Reinicie o EmulationStation e escolha o capixaba-emu nas opções de
   lançamento do jogo. É a versão pública limpa: só execução
   normal, sem diagnóstico/treinamento; frameskip é configurável
   no menu interno (aba Vídeo).

## Uso direto (SSH)

```
SDL_VIDEODRIVER=kmsdrm ./capixaba-emu play "/caminho/jogo.gba" --fullscreen
# Sem ROM (ou com uma pasta) abre o navegador de ROMs:
SDL_VIDEODRIVER=kmsdrm ./capixaba-emu play /roms --fullscreen
```

Saves, estados e cheats ficam ao lado da ROM (ou do .zip/.7z).
Banco de cheats: pasta `cheats/` nesta pasta, já gerado do
libretro-database (1853 jogos, CC BY-SA 4.0); cheats ligados
persistem por jogo
e o save ganha backup `.sav.antes-cheat` antes do primeiro cheat.
Rewind: segure R3 pra voltar no tempo (intervalo na aba
Controles). Modo hardcore na aba Jogo bloqueia load de savestate,
cheats, rewind e câmera lenta; entra/sai só reiniciando.
Navegador de ROMs: A abre, B volta, X favorita, L/R troca
Pastas/Recentes/Favoritos; pelo menu (aba Jogo → Trocar de jogo)
dá pra trocar de jogo sem sair. Menu de pausa: L3, Guide/FN,
Select+X, Select+Start ou Esc. Abas
Vídeo/Áudio/Controles/Jogo/Sistema com L/R; ajustes de vídeo (escala,
filtro LCD, scanlines, cor), áudio (volume, mono/estéreo, latência
alvo) e demais persistem por jogo em
`Jogo.gba.cfg` ao lado da ROM, ou no global `capixaba-emu.cfg` nesta
pasta (aba Sistema escolhe onde salvar).

## Desinstalar

Apague a pasta e restaure o backup do `es_systems.cfg` criado pelo
instalador, ou apenas volte a selecionar o RetroArch no jogo.

Licença MIT — veja LICENSE. Novidades por versão em novidades.md.
