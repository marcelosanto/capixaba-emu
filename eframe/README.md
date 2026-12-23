# capixaba-emu em eframe/egui (Android + desktop)

Frontend eframe/egui integrado à fonte em `eframe/`, reusando
o core Rust da raiz por path (`..`). Android, Linux e Windows usam eframe e acompanham a versão do core. SDL2 é exclusivo do R36S.

## O que funciona
- **0.9.0 — funcionalidades completas + desktop**: moldura/skin
  (Capixaba/lavanda/menta/escura/colorida/sem), shader CRT
  desenhado (máscara RGB, scanlines, vinheta, brilho e cantos
  curvados, com prévia), vibração tátil nos botões Android
  (permissão VIBRATE), latência de áudio 20/50/100/150 ms,
  exportar backup .zip (ajustes/estados/listas), remapear
  teclas no desktop e controle físico USB/Bluetooth (gilrs).
  RetroAchievements e nuvem seguem "em breve": exigem conta/
  serviço externo. Desktop Linux/Windows em eframe: janela
  1280×800, tela grande sem botões touch, áudio cpal, teclado
  remapeável + gamepad, ROMs em `roms/` ao lado do executável
  ou `~/roms`/`$CAPIXABA_ROMS`, dados em `~/.cache/capixaba-eframe`
  (Linux) ou `%APPDATA%\capixaba-emu` (Windows).
- **Direcional analógico + skins (0.8.2)**: em Ajustes ›
  Controles, o direcional vira analógico redondo tipo
  thumbstick (arrasta e inclina, com diagonal e zona morta)
  no lugar da cruz de setinhas, e a skin pinta todos os
  botões touch (Capixaba, preto, branco, verde, vermelho ou
  azul). Persistido em `configuracoes.txt` (global ou por
  jogo, como o resto).
- **Atalhos Select+... (0.8.1)**: Select+R salva e Select+L
  carrega o savestate do slot atual, Select+Start abre o
  menu, Select+B pausa, Select+↑/↓ troca o slot e
  Select+←/→ a velocidade (touch e teclado; Shift=Select,
  F5/F8 salva/carrega). Combo consumido, segurar não repete.
- **Prévia de vídeo fixa (0.8.1)**: nos Ajustes a prévia fica
  presa no topo enquanto as seções rolam embaixo — mexe nos
  filtros/escala e vê o resultado sem subir a tela.
- **Voltar do Android protegido (0.8.1)**: a MainActivity
  intercepta o botão/gesto voltar (onBackPressed +
  OnBackInvokedCallback em API 33+, com
  `enableOnBackInvokedCallback`) e avisa o Rust via
  `voltar.txt`, sem fechar a Activity. Jogando abre o
  diálogo "Sair do jogo?"; painel/editor/busca/seletor
  fecham; aba volta pra Início; só na home o voltar fecha
  o app.
- **Home concepção 2** (lavanda e menta claro, premium):
  estado vazio com cartucho retrô ilustrado, "Sua biblioteca
  está vazia" e botão grande "Escolher pasta de jogos" (SAF);
  biblioteca cheia com "Continuar jogando" (último jogo,
  persistido em `recentes.txt`), grade de capas com estrela
  de favorito (persistido em `favoritos.txt`), chips
  Todos/Favoritos/Recentes, lupa de busca no topo (ao lado
  da engrenagem; abre campinho com limpar/fechar, sem caixa
  grande na home), selo GB/GBC/GBA e
  navegação Início/Biblioteca/Ajustes. A UI mostra só o nome
  da pasta, nunca path cru.
- **Pasta de jogos pelo seletor do Android (SAF)**: botão
  "Selecionar pasta de jogos"/"Trocar pasta" abre o Arquivos do
  sistema (`ACTION_OPEN_DOCUMENT_TREE` via MainActivity Java,
  subclasse de NativeActivity, chamada do Rust por JNI — ver
  `src/saf.rs`). A pessoa concede a pasta, a permissão fica
  persistida (`takePersistableUriPermission`) e a biblioteca
  lista ROMs recursivo via ContentResolver/DocumentsContract.
  ROM abre por stream (`.zip`/`.7z` descompacta dos bytes) e o
  `.sav` nasce ao lado da ROM na pasta concedida.
- Fallbacks: pasta externa do app
  (`Android/data/com.capixabaapps.eframeteste/files/roms/`) e,
  como alternativa, navegador interno de pastas locais (PC ou
  falha do SAF). Se a permissão da pasta concedida for
  revogada, o app avisa e mostra a pasta do app.
- Capas igual ao GBA Forge, sem capa local: download
  automático ao abrir a biblioteca (opção "Baixar capas"
  desliga); jogo sem capa ganha botão "Buscar capa" — digita
  o nome, vê resultados com miniatura e escolhe; a escolhida
  fica no cache associada à ROM e nunca é apagada nem
  sobrescrita. Catálogo No-Intro por CRC32/título/header,
  espelho GitHub/libretro, só o título sai na busca. (ROM do
  SAF não tem arquivo local: capa automática vai pelo título,
  sem CRC32.)
- Jogo GB/GBC/GBA de verdade (core compartilhado, .zip/.7z em
  memória), framebuffer como textura, ~59,73 Hz.
- Touch multitouch concepção 1 em retrato (corpo Game Boy) e
  paisagem (tela central, controles laterais). Teclado no PC:
  setas, Z/X, Q/W, Enter, Espaço, Esc volta.
- Áudio Android via AAudio (FFI puro).
- Editor de botões (botão "Editar botões" no jogo): arrastar
  pra reposicionar, pinch/slider de tamanho, perfis separados
  por orientação (retrato/paisagem) e sistema (GB/GBC/GBA),
  persistidos em `layout-controles.txt` no cache do app,
  "Restaurar padrão" por perfil. Jogo congelado e sem input
  enquanto edita.
- **Configurações completas (0.8.1)** no tema concepção 2,
  na aba Ajustes e no menu do jogo (☰ → Ajustes do
  emulador), com escopo **Global** ou **Este jogo**
  (`configuracoes.txt` e `config-por-jogo/<hash>.txt` no
  cache/dados do app). Ligado de verdade: filtro
  nearest/bilinear, escala ajustar/inteira/preencher/
  esticar, grade LCD, scanlines, ghosting, correção de cor
  GBA/GBC + saturação/brilho/contraste/gamma, upscale
  xBR/hq2x e paleta cinza (tudo reusando o `color.rs` do
  core, agora módulo público igual ao `covers`), volume/
  mudo/mono nas amostras antes do AAudio, velocidade
  0,5×/1×/2×/4× (passos intermediários sem render e sem
  áudio excedente), frameskip desligado/auto/1/2, mostrar
  FPS, carregar estado ao abrir, opacidade dos botões.
  Desenhado com selo **"em breve"**: só conquistas
  (RetroAchievements) e sincronizar estados na nuvem, que
  exigem conta/serviço externo. No topo dos
  ajustes, **prévia de vídeo ao vivo**: frame do jogo atual
  (ou imagem de exemplo fora do jogo) com filtro, escala,
  grade/scanlines, ghosting, cor, upscale e paleta cinza
  aplicados na hora que mexe.
- **Savestates**: 8 slots com miniatura PNG, data/hora e
  tamanho, salvar/carregar/apagar com confirmação de
  sobrescrita e de carga. ROM local: ao lado do jogo
  (`jogo.state1`…`jogo.state8` + `.png`, mesmo nome do
  frontend SDL). ROM do SAF: no cache do app
  (`estados/<hash>/slotN.state`), pra não poluir a pasta
  concedida. Carregar preserva a bateria atual — o `.sav`
  nunca reverte — e estado de outra ROM/corrompido é
  recusado pelo core com aviso claro.
- **Cheats**: banco (`cheats/indice.txt` no cache do app ou
  na pasta da ROM local), arquivo `.cht` e `.cheats` manual
  ao lado do jogo (inclusive na pasta do SAF), validados
  pelo core (`configure_cheats`), ligar/desligar persistindo
  por jogo (`.cheats-on` ao lado da ROM local; cache no
  SAF), adicionar código manual pela tela, backup
  `.sav.antes-cheat` antes do primeiro cheat ligado. O
  banco de cheats não vem embutido no APK ainda.
- **Rewind**: anel de savestates em memória (captura a cada
  15/30/60 quadros, teto 24 MB/240 estados igual ao SDL),
  segurar o botão no menu ou Backspace no PC; preserva a
  bateria. **Hardcore** por jogo: sem carregar estado,
  cheats, rewind ou câmera lenta, liga/desliga reiniciando.
- **Tema claro/escuro/sistema** (Ajustes > Aparência,
  persistido em `configuracoes.txt`, vale pro app inteiro)
  e nomes medidos na fonte com elipse — nada estoura card,
  menu ou folha em tela estreita (grade por largura real).
- **Proteção ao sair**: voltar (botão, Esc ou gesto/botão
  voltar do Android) e Menu > Sair abrem "Sair do jogo?"
  com salvar estado e sair (slot atual), sair sem salvar ou
  continuar jogando; o `.sav` é gravado protegido nos dois
  caminhos de saída.
- Save `.sav` ao lado da ROM: backup `.sav.bak` antes de
  sobrescrever, tamanho estranho nunca é carregado nem
  sobrescrito, backup que falha adia a gravação. Local:
  escrita atômica (temporário + rename). SAF: o Android não
  garante rename atômico em documento, então grava num
  temporário ao lado, relê e confere, e só então copia por
  cima do `.sav` (backup já feito) e apaga o temporário.

## Permissões (Android)
- `INTERNET` + `ACCESS_NETWORK_STATE`: download automático e
  busca de capas. (A 0.3.0 não declarava nenhuma; corrigido
  na 0.3.1 e mantido aqui — conferido com
  `aapt2 dump permissions` no APK final.)
- `READ_EXTERNAL_STORAGE` (até SDK 32) +
  `WRITE_EXTERNAL_STORAGE` (até SDK 29) +
  `requestLegacyExternalStorage`: só pro navegador interno
  de pastas locais em Android antigo. A pasta concedida pelo
  SAF não precisa de permissão de armazenamento.

## Build
- AAB arm64 sem assinatura com Gradle 9.3.1 e SDK 36: `sh build-apk.sh --bundle`.
- APK debug arm64: `sh build-apk.sh` (cargo + javac/d8 da
  MainActivity + aapt2 + apksigner, toolchain em
  `~/workspace/.android-toolchain`).
- Linux: `sh build-linux.sh` gera zip com binário + roms/.
- Windows: `sh build-windows.sh` (cross x86_64-pc-windows-gnu)
  gera zip com .exe + roms/. Áudio cpal e gamepad gilrs nos dois.

## Não testado
APK não testado em aparelho: SAF (seletor, permissão
persistida, listar/abrir/gravar save na pasta concedida),
savestates/cheats do SAF, volume no AAudio, velocidade/
frameskip/rewind em jogo real e os filtros em tela de
verdade precisam de confirmação no One Macro. Na VM:
testes do core (209) e do app (7, incluindo sair com
confirmação salvando estado, savestate
salvar/carregar/recusar, cheat persistindo, hardcore
bloqueando e rewind), renders em software e 4× a ~238 fps
na ROM de teste. Download de capa não
validado nesta VM (proxy com certificado próprio; no
aparelho a validação TLS é pelas raízes webpki). Desktop: áudio/gamepad não testados em hardware real nesta VM.
