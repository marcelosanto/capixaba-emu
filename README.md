# Capixaba Emu — GB, GBC e GBA em Rust

Emulador standalone de Game Boy, Game Boy Color e Game Boy Advance,
sem RetroArch, feito para o R36S (Arch-R), PC Linux, Windows e Android.
Menu grande em português, saves, savestates, cheats, rewind e filtros
de vídeo — o mesmo núcleo em todas as plataformas.

![ROM de teste livre cgb-acid2 rodando com filtro LCD e scanlines](docs/imagens/jogo-filtro-lcd.png)

*ROM de teste livre [cgb-acid2](https://github.com/mattcurrie/cgb-acid2),
de Matt Currie, com filtro LCD e scanlines.*

## Telas

No Android, biblioteca com capas automáticas, continuar jogando,
favoritos e busca; no jogo, direcional em cruz ou analógico redondo,
skins coloridas dos botões e molduras. Os ajustes têm prévia de vídeo
fixa no topo enquanto você rola as opções:

| Biblioteca | Jogando | Ajustes |
| --- | --- | --- |
| ![Biblioteca no Android](docs/imagens/android-biblioteca.png) | ![Jogo no Android com direcional analógico](docs/imagens/android-jogo.png) | ![Ajustes com prévia de vídeo](docs/imagens/android-ajustes.png) |

No PC (Linux e Windows), a mesma interface em janela grande, com
teclado remapeável e controle físico:

![Jogo no PC](docs/imagens/pc-jogo.png)

No R36S, menu de pausa em abas (Vídeo, Áudio, Controles, Jogo e
Sistema), com ajustes salvos por jogo ou no global:

| Vídeo | Áudio | Jogo e cheats |
| --- | --- | --- |
| ![Aba Vídeo do menu](docs/imagens/menu-video.png) | ![Aba Áudio do menu](docs/imagens/menu-audio.png) | ![Aba Jogo do menu](docs/imagens/menu-jogo-cheats.png) |
| Escala, filtro LCD/scanlines, correção de cor e gamma | Volume, mono/estéreo e latência | Savestate, velocidade, frameskip e cheats |

Abrir sem ROM cai no navegador de ROMs, com pastas, recentes,
favoritos, busca por nome e capa do jogo — local ao lado da ROM
ou baixada automaticamente (só o título é consultado). No PC,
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
- **Savestates** em 8 slots no Android/PC (4 no R36S), com carregamento automático do estado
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
- **Android**: paisagem e retrato, controles touch com direcional em
  cruz ou analógico, skins e molduras coloridas, posições e tamanhos
  editáveis, vibração nos botões e suporte a gamepad.
- **PC (Linux e Windows)**: mesma interface do Android em janela
  redimensionável, teclado remapeável e controle físico.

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

Se você usava o aplicativo Android antigo, mantenha-o instalado até
conferir os dados no novo app e selecionar a pasta dos jogos. Os saves
`.sav` ao lado das ROMs são compartilháveis; estados e ajustes internos
do outro aplicativo precisam de migração separada.

## Compilação

- Linux e Windows (Git Bash) usam `sh scripts/build-desktop.sh`. O executável gráfico fica em `eframe/target/release/capixaba-emu` (com extensão .exe no Windows).
- Android usa `sh scripts/build-android.sh` para APK de teste ou `sh scripts/build-android.sh --bundle` para AAB sem assinatura. Use SDK 36, NDK r28 ou superior, JDK 17 e Gradle 9.3.1 no PATH ou em `GRADLE` para o AAB. Confira o identificador `com.capixabaapps.eframeteste` na Play antes de assinar com a chave de upload.
- R36S usa `sh scripts/build-r36s.sh`. Somente esse alvo ARM64 com a feature `r36s` habilita SDL2.
- O Cargo da raiz compila o core e a CLI sem janela. Use `cargo test --release --locked` para o core e `cargo test --manifest-path eframe/Cargo.toml --release --locked --lib` para o app.

## Uso básico

- Abra o menu de pausa com L3, Guide/FN, Select+X, Select+Start ou Esc.
- No menu, L/R troca de aba e ◀ ▶ ajusta a opção selecionada.
- No navegador de ROMs, A/Enter abre, B/Esc volta e X favorita.
- Os ajustes podem ser salvos só para o jogo atual ou para todos,
  na aba Sistema.

### Pacotes 7z com mais de uma ROM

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

### Medir PGO no R36S

1. Gere o pacote inicial com `sh scripts/build-dev.sh r36s`. Se usar Zig 0.13, defina `ZIG` com o caminho do executável para usar o adaptador do projeto.
2. Instale o pacote e abra os jogos em **capixaba_pgo-emu**. Jogue cenas representativas e saia normalmente. O treino é instrumentado e roda com uma cópia da ROM. Copie os arquivos de `/storage/teste-emu/perfis-0201/` para uma pasta exclusiva no PC (o sufixo corresponde à versão sem pontos).
3. Na mesma revisão, com o mesmo Rust, alvo e opções, use `PERFIS=/caminho/dos/perfis sh scripts/build-dev.sh r36s`. O script procura o llvm-profdata da mesma versão principal do LLVM. Para escolher explicitamente, defina `LLVM_PROFDATA`. Use apenas perfis desse treino. O pacote otimizado fica em outra pasta, com sufixo `-pgo`.
4. Na pasta extraída do pacote otimizado no portátil, rode `chmod +x log log-base` e `python3 medir-ab.py dev --rom "copia.gba" --estado "copia.state1"`. Use um estado CAPGBA03 da mesma ROM ou `--inicio` no lugar de `--estado`. Por padrão são três rodadas de 3600 quadros por variante com entrada fixa, seguidas de uma rodada com contadores. O teste interrompe se os hashes divergirem. Compare os tempos em `resultados/dev-*/medidas.csv`. Confira também o áudio e o ritmo em jogo com o LOG do menu.
5. No CSV de jogo, `pgo=1` indica compilação com perfil. `poll_ram` soma ciclos entre leituras consecutivas do mesmo endereço de RAM pelo mesmo PC, separadas por até 16 instruções sem escrita observada. `pc_ram` e `endereco_ram` mostram a última ocorrência do bloco. Uma repetição pode ser trabalho útil. O diagnóstico não pula instruções.

No PC, o pacote PGO de diagnóstico usa a CLI sem janela. Use `python3 scripts/teste-pgo.py /pasta/do/pacote-pc-pgo` para comparar as variantes com uma ROM sintética.

Para reproduzir a investigação do menu de Harry Potter Collection no PC, use uma cópia extraída. A sonda envia Start durante quatro quadros a cada 127 e A durante três a cada 53. O CSV cobre 3600 quadros a partir do boot e a sonda não abre arquivos de save.

```sh
cargo build --release --locked --features dev-tools
rustc --edition 2021 -C panic=abort -O scripts/sondar-ram.rs --extern capixaba_emu=target/release/libcapixaba_emu.rlib -o target/sondar-ram
target/sondar-ram "copia.gba" > target/ram.csv
```
