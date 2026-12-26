# capixaba-emu — core GB, GBC e GBA em Rust

Núcleo de emulação de Game Boy, Game Boy Color e Game Boy
Advance em Rust puro, sem RetroArch — é o coração do
**RetroNox** em todas as plataformas.

Este repositório guarda o core enxuto (só emulação), a lógica
compartilhada de frontend e o RetroNox do R36S (Arch-R,
frontend SDL com menu grande em português). O aplicativo
Android e desktop (Linux/Windows) vive no repositório
[retronox](https://github.com/marcelosanto/retronox), que
importa este core como biblioteca.

![ROM de teste livre cgb-acid2 rodando com filtro LCD e scanlines](docs/imagens/jogo-filtro-lcd.png)

*ROM de teste livre [cgb-acid2](https://github.com/mattcurrie/cgb-acid2),
de Matt Currie, com filtro LCD e scanlines.*

## Telas

No R36S, menu de pausa em abas (Vídeo, Áudio, Controles, Jogo e
Sistema), com ajustes salvos por jogo ou no global:

| Vídeo | Áudio | Jogo e cheats |
| --- | --- | --- |
| ![Aba Vídeo do menu](docs/imagens/menu-video.png) | ![Aba Áudio do menu](docs/imagens/menu-audio.png) | ![Aba Jogo do menu](docs/imagens/menu-jogo-cheats.png) |
| Escala, filtro LCD/scanlines, correção de cor e gamma | Volume, mono/estéreo e latência | Savestate, velocidade, frameskip e cheats |

Abrir sem ROM cai no navegador de ROMs, com pastas, recentes,
favoritos, busca por nome e capa do jogo — local ao lado da ROM
ou baixada automaticamente (só o título é consultado). No R36S
quem escolhe o jogo é o EmulationStation.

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
- **Savestates** em 4 slots no R36S (8 no Android/PC), com carregamento automático do estado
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

### Android, Windows e Linux

O aplicativo fica em [retronox](https://github.com/marcelosanto/retronox).
As tags deste repositório publicam apenas o ZIP do R36S para Arch-R.

## Compilação e testes

A raiz contém a biblioteca Rust. A lógica compartilhada fica em
`crates/capixaba-frontend` e a CLI com o frontend SDL do R36S fica em
`crates/retronox-r36s`. Para testar no PC e compilar para o portátil, use

```sh
cargo test --workspace --release --locked
cargo build --release --locked -p retronox-r36s --features dev-tools
sh scripts/diagnostico.sh
sh scripts/teste-archr.sh
sh scripts/build-r36s.sh
```

Consulte o [guia de diagnóstico](docs/compilacao-e-diagnostico.md)
para preparar a compilação cruzada, treinar PGO e verificar o pacote.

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
