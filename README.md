# Capixaba Emu — GB/GBC/GBA em Rust pro R36S, PC, Windows e Android

Emulador standalone, sem RetroArch, pensado pro R36S: menu grande em
PT-BR, controles no padrão do Arch-R, save, savestate e fast-forward
do nosso jeito. GB/GBC roda uma CPU SM83 a 4–8 MHz e o GBA um
ARM7TDMI a 16,78 MHz: um interpretador Rust bem feito roda isso com
folga num Cortex-A35, sem precisar de JIT. Sem crates externas —
FFI direto pra SDL2 do sistema.

![ROM de teste livre cgb-acid2 rodando com filtro LCD (grade) e scanlines](docs/imagens/jogo-filtro-lcd.png)

*ROM de teste livre [cgb-acid2](https://github.com/mattcurrie/cgb-acid2)
(de Matt Currie) com filtro LCD grid 35% e scanlines 25%.*

## Telas

Menu de pausa em abas, grande e em PT-BR (L/R troca de aba, ◀ ▶ ajusta),
com ajustes salvos por jogo ou no global:

| Vídeo | Áudio | Jogo e cheats |
| --- | --- | --- |
| ![Aba Vídeo do menu: escala, suavização, filtro LCD, scanlines, correção de cor, saturação, brilho, contraste, gamma e paleta GB](docs/imagens/menu-video.png) | ![Aba Áudio do menu: som ligado, volume, canais mono/estéreo e latência alvo da fila](docs/imagens/menu-audio.png) | ![Aba Jogo do menu: continuar, savestate em 4 slots, velocidade, frameskip, cheats do banco ou manuais, foto, reiniciar e restaurar backup](docs/imagens/menu-jogo-cheats.png) |
| Escala, filtro LCD/scanlines, correção de cor e gamma | Volume, mono/estéreo e latência alvo | Savestate, velocidade, frameskip e cheats com nome legível |

Abrir sem ROM cai no **navegador de ROMs** (pastas, recentes,
favoritos, busca por nome e capa local ao lado do jogo); pelo menu
(aba Jogo → Trocar de jogo) dá pra trocar sem sair do emulador —
exceto no R36S/Arch-R, onde quem escolhe o jogo é o
EmulationStation e essa opção nem aparece no menu:

![Navegador de ROMs: abas Pastas, Recentes e Favoritos, lista com sistema de cada jogo e painel de capa](docs/imagens/navegador-roms.png)

## Estado atual — GB, GBC e GBA
- **Frontend SDL2** (`capixaba-emu play <rom> [--fullscreen] [--fit]`):
  menu grande PT-BR em 640x480 (L3, Guide/FN, Select+X, Select+Start
  ou Esc) em abas **Vídeo/Áudio/Controles/Jogo/Sistema** (L/R troca de
  aba, ◀ ▶ ajusta), com fonte bitmap proporcional nova (minúsculas e
  acentos). Vídeo: escala inteira/preencher/original/esticar, posição
  vertical, suavização nearest/bilinear, filtro LCD (grade) e
  scanlines com intensidade via textura na GPU, correção de cor
  GBA/GBC, saturação, brilho, contraste e gamma por LUT, paleta GB
  verde/cinza. Jogo: continuar, savestate em 4 slots (ao abrir o
  jogo, carrega o estado mais recente guardado — opção "Carregar
  estado ao iniciar" na aba Jogo, ligada por padrão, nunca no
  hardcore e sem tocar no save de bateria; no jogo, Select+R1
  salva e Select+L1 carrega o slot atual), velocidade do menu
  (0,5x câmera lenta; 2x/4x é o alvo do R2: segurar R2 acelera,
  soltar volta ao normal, Select+R2 fixa/desfixa), frameskip,
  cheats, foto (PPM), reiniciar, modo
  hardcore e backup. **Rewind**: segurar R3 (ou Backspace) volta no
  tempo por um anel de estados em memória (intervalo ajustável na
  aba Controles, teto de 24 MiB, sem tocar no .sav). **Modo
  hardcore** (aba Jogo, desligado por padrão, salvo por jogo):
  bloqueia carregar savestate, cheats, rewind e câmera lenta;
  entrar/sair só reiniciando o jogo, com confirmação — base pras
  travas do RetroAchievements quando houver integração.
  **Ajustes persistem** por jogo (`Jogo.gba.cfg` ao lado da ROM) ou no
  global (`capixaba-emu.cfg` ao lado do executável), conforme a aba
  Sistema; os arquivos são texto `chave=valor` editável à mão.
  Save de bateria (.sav) automático. FFI direto pra libSDL2
  (sem crate, sem SDL_ttf), gamepad SDL + teclado.
- **GB/GBC**: CPU SM83 completa (incl. CB) com timing por acesso de
  memória, MBC1/MBC3(+RTC)/MBC5 + save RAM, PPU com BG/janela/sprites,
  paletas DMG e CGB, bancos VRAM/WRAM, timer, joypad, DMA OAM, HDMA,
  double-speed, **APU completa** (2 quadrados c/ sweep/envelope, onda,
  ruído, frame sequencer, mix estéreo 44,1 kHz) ligada no SDL2 com
  item Som na aba Áudio (volume, mono/estéreo e latência alvo da
  fila, persistentes). Falta: link cable, quirks finos de APU/PPU.
- **Test ROMs** (`capixaba-emu test <rom>`): Blargg cpu_instrs ✅,
  instr_timing ✅, mem_timing ✅, mem_timing-2 ✅, dmg-acid2 ✅,
  cgb-acid2 ✅. Conhecidos falhando (quirks): halt_bug, dmg_sound
  (subtestes de registrador/trigger/sweep), oam_bug (corrupção de OAM,
  não emulada de propósito), interrupt_time (CGB).
- **GBA (porte do core Kotlin do Marcelo, v0.4.0)**: ARM7TDMI completo
  (ARM+Thumb, banking FIQ/IRQ/SVC, exceções, quirks de PC+12, lista
  vazia, base na lista), HLE de BIOS (SWI: Div, CpuSet/FastSet,
  LZ77/Huffman/RLE, BitUnPack, Bg/ObjAffineSet, IntrWait via trampolim,
  proteção de leitura da BIOS), DMA incl. FIFO, timers com cascade,
  IRQ/HALT, PPU modos 0–5 com BG texto/afim, sprites afim, **windows,
  blending e mosaic** (gap do Kotlin fechado), áudio PSG +
  **DirectSound FIFO** com refill por DMA de timer (gap fechado),
  saves SRAM/Flash64/128/EEPROM detectados pela string da ROM, cheats
  GameShark/CodeBreaker com **WRITE_32** (bug dos probes corrigido),
  savestate próprio. Test ROMs do jsmolka/gba-tests: **arm ✅, thumb ✅,
  memory ✅, bios ✅, save sram/flash64/flash128 ✅, ppu hello ✅**
  (todas "All tests passed"). WAITCNT com waitstates por região e buffer de prefetch de ROM; ciclos internos de multiplicação e transferência em bloco ainda aproximados.
- CLI: `play|info|run|bench|diag|test`; play aceita `--menu[=video|audio|controles|jogo|sistema] --frames N
  --screenshot arq.ppm --perf-log arq.csv --frameskip auto|0|1|2`
  (frameskip desligado por padrão; auto pula só a renderização
  quando atrasado, mantendo timing e áudio; também no menu).
- ROM dentro de `.zip`/`.7z` abre direto: a primeira
  `.gb/.gbc/.gba` é descompactada **só em memória**, sem arquivo
  temporário. Saves, estados e cheats ficam ao lado do compactado
  com o nome dele (`Jogo.gba.zip` -> `Jogo.gba.sav`). ZIP é lido sem
  dependência; 7z precisa do comando `7z` instalado.
- Testes automatizados com `cargo test --release`. Para medir a capacidade
  de cada core use `cargo build --release && scripts/diagnostico.sh`.
  O teste sintético não mede o desempenho de jogos no R36S.

## Saves e estados

**Vindo do RetroArch?** Se ao lado da ROM houver um `.srm` (ex.:
`Sword of Mana.gba.7z` + `Sword of Mana.gba.srm`) e ainda não houver
`.sav`, o capixaba-emu importa o progresso na primeira abertura, com
proteção: nunca sobrescreve um `.sav` existente, nunca altera nem
apaga o `.srm` original, valida o tamanho contra o tipo de save do
cartucho (SRAM/Flash/EEPROM; rodapé RTC de 48 bytes do mGBA/VBA é
descartado), copia de forma atômica deixando `.sav.bak` e confere a
cópia byte a byte — se algo não bater, não importa e avisa na tela.
O `.sav` resultante é o formato bruto padrão, compatível de volta
com RetroArch/mGBA/VBA copiando com o nome esperado por eles.

O menu e F8 preservam a RAM atual do cartucho ao retomar um slot.
O jogo pode gravar novamente ao progredir. A cada alteração gravada no
arquivo `Jogo.sav`, a versão anterior fica em `Jogo.sav.bak`. Para recuperá-la,
abra o menu, selecione **Restaurar backup** e confirme duas vezes. Isso
reinicia o jogo e troca o save atual pelo anterior. A recuperação automática
na abertura verifica o tamanho, não o conteúdo interno do save. Um arquivo
incompatível substituído durante a recuperação fica em `Jogo.sav.invalid`.

Estados novos CAPGB004 e CAPGBA03 verificam a integridade e a ROM exata.
Os leitores continuam aceitando CAPGB001–003 e CAPGBA01–02 com validação
estrutural. Esses formatos antigos não incluem a identificação da ROM nem
a verificação de integridade. Versões antigas não abrem os novos estados.

## Cheats por jogo

**Banco de cheats** (pasta `cheats/` ao lado do executável): índice
leve + um arquivo por jogo, casado por código do cartucho GBA,
título+checksum GB/GBC, CRC32 da ROM ou nome do arquivo — só o
arquivo do jogo aberto é carregado. O banco já vem gerado dos
`.cht` do libretro-database (CC BY-SA 4.0, atribuição em
`cheats/LICENCA.txt`): 1853 jogos e 18072 cheats de escrita
direta; pra regenerar, ver `cheats/README.md`. Nomes legíveis
aparecem no menu.

**Manual**: para `Jogo.gba`, `Jogo.gb` ou `Jogo.gbc`, coloque
`Jogo.cheats` na mesma pasta, uma linha por código; o texto após
# vira o nome exibido. Manual sobrescreve o banco em nome igual.
No menu, aba Jogo, aperte A em Cheats pra abrir a lista com todos
os nomes e a marca nos ligados: cima/baixo escolhe (esquerda/direita
pula uma página), A ou Enter liga/desliga e B volta. Os ligados persistem por
jogo em `Jogo.cheats-on`; antes de ligar o primeiro cheat da
sessão, o save é copiado pra `Jogo.sav.antes-cheat`. Desativar
interrompe a escrita e não desfaz valores já alterados.

- GB/GBC aceita GameShark `01VVLLHH` em RAM de trabalho C000–DFFF.
- GBA aceita escritas diretas `02AAAAAA VVVVVVVV` ou `03AAAAAA VVVVVVVV`
  e CodeBreaker simples `3AAAAAAA 00VV` e `8AAAAAAA VVVV` nas regiões
  físicas de EWRAM e IWRAM. Use endereços alinhados ao tamanho da escrita.
- Não há decodificação de códigos criptografados, condicionais ou sequências
  de várias linhas. Linhas rejeitadas são indicadas no terminal.

## Versões

Consulte [novidades.md](novidades.md). Para cada atualização execute
`scripts/nova-versao.py "Primeira novidade" "Outra novidade"` uma vez.
O script incrementa o patch (por exemplo, 0.18.0 → 0.18.1), sincroniza os dois arquivos Cargo
e acrescenta as notas no topo. Compilar não altera a versão.

## Roadmap

1. **Quirks GB/GBC**: dmg_sound/halt_bug, Mooneye, link cable.
2. **GBA**: link/serial, SWIs de som, GPIO de sensor solar/giroscópio/
   vibração, rasterização no meio da linha.
3. **Frontend**: remapeamento de controles (task 67). Navegador de
   ROMs, filtros LCD, rewind, Windows, AppImage e o port Android
   via SDL2/SAF (task 89, rumo à 0.20) já entraram.

## Build
```sh
cargo test --release
cargo build --release
# pro R36S: scripts/build-r36s.sh (alvo aarch64-unknown-linux-gnu,
# linker aarch64-linux-gnu-gcc; veja a seção do R36S abaixo)
# pro Windows (cross mingw, SDL2 oficial baixada pelo script):
#   sh scripts/build-windows.sh
# AppImage Linux x86_64 com SDL2 embutida:
#   sh scripts/build-appimage.sh <versao> target/release/capixaba-emu dist
# Android (APK debug arm64; precisa JDK 17 + SDK/NDK):
#   sh scripts/build-android.sh          # APK debug instalável
#   sh scripts/build-android.sh --bundle # AAB (release, sem assinar)
```

## Windows e AppImage

- **Windows**: zip portátil da release com `capixaba-emu.exe` +
  `SDL2.dll` — extrair e abrir (sem ROM abre o navegador; discos e
  pastas navegáveis, saves ao lado da ROM). Instalado em
  `Program Files`, ajustes/biblioteca vão pro `%APPDATA%`.
- **Linux**: o `.AppImage` da release é um arquivo único com SDL2
  e banco de cheats embutidos — `chmod +x` e abrir. Ajustes e
  biblioteca ficam em `~/.config/capixaba-emu/`.
- **Navegador de ROMs**: A/Enter abre, B/Esc volta, X/F2 favorita,
  L/R (ou Tab) troca Pastas/Recentes/Favoritos, digitar filtra por
  nome (sem acento). Recentes, favoritos e pastas fixadas ficam em
  `capixaba-biblioteca.txt` ao lado do config global (linha
  `pasta=<caminho>` fixa uma pasta na tela inicial). Capa local:
  imagem `.bmp`/`.ppm`/`.png` com o mesmo nome da ROM.

## Android (task 89, rumo à 0.20)

APK arm64 com a SDLActivity oficial + o mesmo core/menu/navegador
do desktop (canvas lógico 640x480 letterboxado pela GPU).
Controles touch na tela (D-pad, A/B, L/R, Select/Start, MENU;
no menu viram navegação; no navegador, tocar seleciona e tocar
de novo abre) e gamepad SDL continuam valendo. Na primeira
abertura o app pede a pasta de ROMs pelo seletor oficial (SAF):
ROMs/saves são copiados pra pasta do app
(`Android/data/com.capixabaapps.capixabaemu/files/roms`, também
acessível por USB) e os saves voltam pra pasta concedida ao
pausar — save portável e importação `.srm` igual ao desktop.
Sair/minimizar grava o save e suspende o loop. O banco de
cheats vai embutido no APK. Build local e no CI:
`scripts/build-android.sh` (APK debug) / `--bundle` (AAB).

**Skins touch (task 92)** — na aba Controles: tema por sistema
(GB/GBC/GBA separados), opacidade e tamanho por sistema,
**Editar posições touch** (arraste cada botão com snap de 4px;
segundo dedo no botão muda o tamanho dele; toque duplo no MENU
ou B/Esc sai gravando; paisagem e retrato guardam layouts
separados) e **Restaurar layout touch**. Temas prontos:
Capixaba, Clássico, Escuro, Colorido (sotaque por sistema) e
**Meus PNGs** — imagens próprias com transparência, uma por
botão (`cima.png`, `baixo.png`, `esquerda.png`, `direita.png`,
`a.png`, `b.png`, `l.png`, `r.png`, `select.png`, `start.png`,
`menu.png`; opcional `a_pressionado.png` etc.), numa pasta
`skins/` — no Android, `Android/data/com.capixabaapps.capixabaemu/files/skins`
(visível por USB) ou subpasta `skins/` da pasta de ROMs concedida
via SAF (com `skins/gb|gbc|gba/` pra variar por sistema). Botão
sem PNG válido cai no desenho padrão, sem erro. A hitbox é maior
que o desenho: botão pequeno continua fácil de acertar.

### Teste opcional com ROM local

Para repetir o teste de SRAM e de retomada com Ária da Tristeza BR-USA T2.4,
use `CAPIXABA_ARIA_ROM="/caminho/jogo.gba" cargo test --release aria_real_sram_and_slot_restart -- --ignored`.
O teste lê somente a ROM e cria os saves em um diretório temporário isolado.

## R36S com Arch-R

Compile com `scripts/build-r36s.sh`. O perfil herda as otimizações de release e o script seleciona Cortex-A35. Em PC Linux, instale o alvo Rust `aarch64-unknown-linux-gnu` e o linker `aarch64-linux-gnu-gcc`. O script gera sozinho a stub `libSDL2-2.0.so.0` aarch64 só para linkar (task 18); se você tiver uma SDL2 ARM64 de verdade, defina `SDL2_STUB_DIR` para o diretório dela. Em runtime vale a SDL2 real do aparelho. O executável fica em `target/aarch64-unknown-linux-gnu/r36s/capixaba-emu`.

No portátil, use uma cópia da ROM em uma pasta separada para manter saves, configurações e estados de teste isolados. Compare a mesma fase em 1x, com som ligado.

```sh
SDL_VIDEODRIVER=kmsdrm ./capixaba-emu play "teste.gba" --fullscreen --frames 3600 --perf-log desempenho.csv
```

O CSV agrupa 60 iterações por linha. A primeira coluna se chama `bloco` (antes `segundo`). Use `tempo_s` para localizar a cena e `fps_real` para a cadência observada. Filtre `quadros_jogo=60` para excluir blocos com menu. Uma fração final de bloco fica fora do CSV. A meta de 59,73 fps exige cerca de 16,74 ms por quadro, incluindo apresentação e espera.

- `frame_ms_medio` cobre trabalho antes da apresentação. `fps_capacidade` é seu inverso em quadros por segundo.
- `core_ms` inclui entrada e emulação. No GBA, `cpu_ms`, `bus_ms`, `irq_ms`, `ppu_ms`, `timers_ms`, `dma_ms` e `som_rtc_ms` repartem o custo por subsistema (estimativa por contadores, não cronômetro por acesso). Em GB e GBC todo o núcleo aparece no restante. `frameskip_pulados` conta os quadros sem renderização no bloco.
- `audio_sdl_ms`, `overlay_ms` e `apresentacao_ms` são médias por iteração. A apresentação inclui eventual bloqueio do driver. `audio_underruns` conta observações de fila vazia por bloco após o aquecimento.

No GBA, as colunas adicionais de cada bloco são totais. As dez colunas de `bus_bios` a `bus_outros` agrupam acessos cobrados por região do endereço, incluindo buscas e cópias em bloco. `bus_gamepak` cobre 08–0D, inclusive GPIO e EEPROM. `fetch_arm` e `fetch_thumb` contam buscas, inclusive de instruções condicionais. `icache_hits` e `icache_misses` contam apenas consultas cacheáveis, sem contar a leitura antecipada. `irq_entradas` conta entradas de interrupção. Esses contadores não medem tempo no processador do aparelho.

Para jogar sem o custo de instrumentação, omita `--perf-log`.

### PGO experimental

Use o mesmo código, alvo e compilador nas três etapas. Instale o llvm-profdata da mesma versão principal do LLVM mostrado por `rustc -vV`. Defina `LLVM_PROFDATA` para escolher outro caminho. A compilação usa os pré-requisitos do alvo, inclusive SDL2 e linker. Na raiz do projeto:

```sh
sh scripts/pgo.sh r36s normal
sh scripts/pgo.sh r36s treino
```

Copie `target/pgo/r36s/treino` para o portátil ao lado do executável normal, sem substituí-lo. No portátil, use uma pasta nova para cada coleta e uma cópia isolada do jogo. Saia normalmente para gravar os perfis.

```sh
mkdir -p /storage/teste-emu/perfis-0181
chmod +x ./treino
SDL_VIDEODRIVER=kmsdrm LLVM_PROFILE_FILE=/storage/teste-emu/perfis-0181/%m-%p.profraw ./treino play /storage/teste-emu/teste.gba --fullscreen --frameskip 0
```

Copie os arquivos .profraw para uma pasta exclusiva no PC e execute `sh scripts/pgo.sh r36s otimizado /caminho/dos/perfis`. Compare os binários normal e otimizado em `target/pgo/r36s/` usando o mesmo estado de teste, som, velocidade e percurso. A build de treino serve apenas para coleta. Para treino local, troque r36s por pc e use os binários em `target/pgo/pc/` com perfis gerados no PC.

## Instalação no R36S (Arch-R)

Baixe o pacote da release, copie a pasta para
`/storage/capixaba-emu-r36s` e rode `sh instalar-archr.sh` dentro
dela (no repositório, o script fica em `scripts/instalar-archr.sh`):
ele faz backup do `es_systems.cfg`, registra o capixaba-emu como
emulador extra em GB/GBC/GBA no EmulationStation — só a opção
`capixaba-emu` (execução normal; frameskip é configurável no
menu interno) — e garante
`.zip`/`.7z` nas extensões, sem remover o RetroArch. Ao atualizar de
versão, copie o pacote novo por cima e rode o instalador de novo:
ele substitui o registro antigo sem duplicar. Depois reinicie o
EmulationStation e escolha o capixaba-emu nas opções do jogo.

O Arch-R usa runemu.sh e requer permissão de escrita em `/usr/bin`. Na release pública o instalador cria só `start_capixaba.sh` e remove registros/inicializadores antigos de diagnóstico (auto/PGO/LOG) com a marca do projeto; nunca substitui um inicializador sem a marca. Se uma atualização do sistema remover os scripts, rode o instalador de novo.

### Pacote de desenvolvimento (Normal/PGO/LOG)

A release pública é limpa: execução normal, frameskip pelo menu
interno, sem diagnóstico/treinamento expostos (a build pública nem
compila `diag`/`bench`/`test`/`--perf-log`, que ficam atrás da
feature `dev-tools`). Quem desenvolve gera no PC o pacote dev,
com três binários separados da mesma versão:

```sh
sh scripts/build-dev.sh r36s   # ou pc
```

- `capixaba-emu` — normal, idêntico ao da release pública.
- `treino` — instrumentado pra PGO, gera `.profraw` em
  `/storage/teste-emu/perfis-<versao>/` em sessão isolada.
- `log` — sem instrumentação, com `dev-tools`: gera `.csv` de
  desempenho em `/storage/teste-emu/logs/`. Separado do treino
  porque a instrumentação interferiria nas medições.

Copie a pasta dev pro aparelho, `chmod +x capixaba-emu treino log`
e rode `sh instalar-archr.sh`: o instalador detecta `treino`/`log`
(mesma versão do normal, senão aborta) e registra
**capixaba_pgo-emu** e **capixaba_log-emu** além do normal. Sem
esses binários, só o normal — voltar pra release pública remove
as opções dev. Teste simulado do instalador:
`sh scripts/teste-archr.sh`.

Caminho pra distribuir binário otimizado por PGO no futuro:
colete os `.profraw` com o treino, rode
`sh scripts/pgo.sh r36s otimizado <perfis>` no PC, compare na
mesma cena/estado contra o normal e, aprovado, empacote o
otimizado como o `capixaba-emu` da release pública
(`scripts/empacotar-release.sh` aceita qualquer binário) — sem
treino, log ou ferramentas no pacote.

## Publicar uma release

O GitHub Actions monta os pacotes R36S, PC Linux, AppImage e
Windows (zip portátil com SDL2.dll) e cria a release
sozinho a partir de uma tag que bata com a versão do `Cargo.toml`
(use `scripts/nova-versao.py` antes, com as novidades do lote):

```sh
git tag v0.18.4
git push origin v0.18.4
```

As notas saem da seção da versão em `novidades.md`, com SHA-256 dos
zips. Empacotamento local equivalente:
`sh scripts/empacotar-release.sh 0.18.4 <bin-r36s> <bin-pc> dist`.

## Licença

MIT © Marcelo Santos — veja [LICENSE](LICENSE).
