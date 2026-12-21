# Capixaba Emu — GB, GBC e GBA em Rust

Emulador standalone de Game Boy, Game Boy Color e Game Boy Advance,
sem RetroArch, feito para o R36S (Arch-R), PC Linux, Windows e Android.
Menu grande em português, saves, savestates, cheats, rewind e filtros
de vídeo — o mesmo núcleo em todas as plataformas.

![ROM de teste livre cgb-acid2 rodando com filtro LCD e scanlines](docs/imagens/jogo-filtro-lcd.png)

*ROM de teste livre [cgb-acid2](https://github.com/mattcurrie/cgb-acid2),
de Matt Currie, com filtro LCD e scanlines.*

## Telas

Menu de pausa em abas (Vídeo, Áudio, Controles, Jogo e Sistema),
com ajustes salvos por jogo ou no global:

| Vídeo | Áudio | Jogo e cheats |
| --- | --- | --- |
| ![Aba Vídeo do menu](docs/imagens/menu-video.png) | ![Aba Áudio do menu](docs/imagens/menu-audio.png) | ![Aba Jogo do menu](docs/imagens/menu-jogo-cheats.png) |
| Escala, filtro LCD/scanlines, correção de cor e gamma | Volume, mono/estéreo e latência | Savestate, velocidade, frameskip e cheats |

Abrir sem ROM cai no navegador de ROMs, com pastas, recentes,
favoritos, busca por nome e capa do jogo — local ao lado da ROM
ou baixada automaticamente (só o título é consultado; dá para
desligar na aba Sistema do menu ou com F3 no navegador). No PC,
Windows e Android também dá para trocar de jogo pelo menu, sem sair
do emulador; no R36S quem escolhe o jogo é o EmulationStation.

![Navegador de ROMs](docs/imagens/navegador-roms.png)

## Recursos

- **GB/GBC**: CPU, MBC1, MBC3 com RTC, MBC5, vídeo com paletas DMG e
  CGB, som completo e double-speed do GBC.
- **GBA**: ARM7TDMI (ARM e Thumb), BIOS emulada (HLE), vídeo nos
  modos 0–5 com janelas, transparência e mosaic, som PSG e
  DirectSound, saves SRAM, Flash e EEPROM detectados automaticamente.
- **ROMs** `.gb`, `.gbc` e `.gba`, inclusive dentro de `.zip` e `.7z`.
- **Save de bateria** automático ao lado da ROM, com backup da versão
  anterior. Save `.srm` do RetroArch ao lado da ROM é importado com
  proteção na primeira abertura, sem alterar o arquivo original.
- **Savestates** em 4 slots, com carregamento automático do estado
  mais recente ao abrir o jogo (opcional) e atalhos Select+R1 para
  salvar e Select+L1 para carregar.
- **Cheats** com nomes legíveis no menu, a partir do banco incluído
  ou de arquivo manual por jogo.
- **Vídeo**: escala inteira, preencher, original ou esticar;
  suavização; filtro LCD, scanlines e ghosting; xBR/hqx 2x opcional; correção de cor, saturação,
  brilho, contraste e gamma; paletas do GB.
- **Áudio**: volume, mono/estéreo e latência ajustáveis.
- **Velocidade**: câmera lenta, segurar R2 para acelerar e
  Select+R2 para fixar a velocidade escolhida no menu.
- **Rewind**: segurar R3 volta no tempo.
- **Modo hardcore**: bloqueia carregar savestate, cheats, rewind e
  câmera lenta.
- **Android**: paisagem e retrato (uma/duas mãos), controles touch com temas, imagens próprias e
  posições editáveis, além de suporte a gamepad.

## Instalação

### R36S (Arch-R)

Baixe o pacote da release, copie a pasta para o aparelho e rode o
instalador dentro dela:

```sh
sh instalar-archr.sh
```

Ele registra o Capixaba Emu como emulador extra de GB, GBC e GBA no
EmulationStation, sem remover o RetroArch. Para atualizar, copie o
pacote novo por cima e rode o instalador de novo. Depois reinicie o
EmulationStation e escolha o Capixaba Emu nas opções do jogo.

### Windows

Baixe o zip portátil da release, extraia e abra o executável. Sem
ROM, ele abre o navegador de ROMs.

### Linux

Baixe o AppImage da release, dê permissão de execução e abra:

```sh
chmod +x capixaba-emu-*.AppImage
./capixaba-emu-*.AppImage
```

### Android

Instale o APK e, na primeira abertura, escolha a pasta de ROMs pelo
seletor do sistema. Os saves ficam junto dos jogos e continuam
portáveis entre plataformas.

## Compilação e diagnóstico

Linux e Windows usam eframe. No Linux instale o desenvolvimento de ALSA e
libudev. Execute `sh scripts/build-desktop.sh` no Linux ou no Git Bash
do Windows. O executável fica em `eframe/target/release/capixaba-emu`
(com extensão `.exe` no Windows). Use `--version` para conferir a versão.

No Android ARM64, `sh scripts/build-android.sh` cria
`eframe/target/capixaba-emu-debug.apk`. Ele mantém o identificador
`com.capixabaapps.eframeteste`. Se você usava o aplicativo SDL antigo,
mantenha-o instalado até conferir os dados. Selecione a pasta dos jogos
no novo app. Os saves .sav ao lado das ROMs são compartilháveis. Estados
e ajustes internos de outro aplicativo precisam de migração separada.

O R36S usa SDL2. Gere o pacote de diagnóstico com
`sh scripts/build-dev.sh r36s`. Em `capixaba_log-emu`, o CSV registra
a frequência observada e a política do cluster da CPU 0 a cada 60 quadros.
Compare `cpu_mhz` com `cpu_max_mhz` e `cpu_hw_max_mhz`. Se o limite
configurado cair para 600 enquanto o máximo físico continua maior,
investigue a política de energia. Se apenas a frequência observada cair,
confira a carga no mesmo intervalo. Campos vazios indicam dados indisponíveis.

## Uso básico no R36S

- Abra o menu de pausa com L3, Guide/FN, Select+X, Select+Start ou Esc.
- No menu, L/R troca de aba e ◀ ▶ ajusta a opção selecionada.
- No navegador de ROMs, A/Enter abre, B/Esc volta e X favorita.
- Os ajustes podem ser salvos só para o jogo atual ou para todos,
  na aba Sistema.

### Pacotes 7z com mais de uma ROM (CLI do core)

Ao abrir o pacote diretamente, o emulador usa a primeira ROM compatível.
Para jogar outra versão com saves independentes, liste as entradas e extraia
a escolhida com um nome próprio. Os números começam em 1.

```sh
./capixaba-emu roms-7z "pacote.7z"
./capixaba-emu roms-7z "pacote.7z" 2 "versao-2.gba"
./capixaba-emu play "versao-2.gba"
```

O destino deve ter a extensão da entrada. A extração recusa arquivos existentes.

## Cheats

Na aba Jogo, aperte A em **Cheats** para abrir a lista com os nomes
disponíveis para o jogo e ligar ou desligar cada um. Antes de ligar
o primeiro cheat da sessão, o save é copiado para um backup.

Também é possível usar um arquivo manual: para `Jogo.gba`, coloque
`Jogo.cheats` na mesma pasta, uma linha por código, com o nome do
cheat após `#`.

## Novidades

Veja o histórico de versões em [novidades.md](novidades.md).

## Licença e créditos

MIT © Marcelo Santos — veja [LICENSE](LICENSE).

O banco de cheats incluído é derivado do
[libretro-database](https://github.com/libretro/libretro-database),
sob CC BY-SA 4.0, com atribuição no pacote.
