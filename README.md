# Capixaba Emu — GB/GBC/GBA em Rust pro R36S (Arch-R)

Emulador standalone, sem RetroArch, pensado pro R36S: menu grande em
PT-BR, controles no padrão do Arch-R, save/savestate/rewind/fast-forward
do nosso jeito.

> Use apenas ROMs de jogos que você possui. Este projeto não inclui
> ROMs, BIOS nem arquivos de jogos comerciais.

## Por que é viável (diferente do DS)
GB/GBC: CPU SM83 a 4–8 MHz. GBA: um ARM7TDMI a 16,78 MHz. Um
interpretador Rust bem feito roda isso com folga enorme num Cortex-A35
— **não precisa de JIT**. O DS é que exigia recompilador.

## Estado atual — GB, GBC e GBA
- **Frontend SDL2** (`capixaba-emu play <rom> [--fullscreen] [--fit]`):
  menu grande PT-BR em 640x480 (L3, Guide/FN, Select+X, Select+Start
  ou Esc), continuar, savestate em 4 slots, velocidade 1x/2x/4x,
  tela inteira/preencher, paleta GB verde/cinza, foto (PPM), reiniciar,
  sair. Save de bateria (.sav) automático. FFI direto pra libSDL2
  (sem crate, sem SDL_ttf — fonte bitmap embutida), gamepad SDL +
  teclado. Testado com driver dummy + screenshot do menu.
- **GB/GBC**: CPU SM83 completa (incl. CB) com timing por acesso de
  memória, MBC1/MBC3(+RTC)/MBC5 + save RAM, PPU com BG/janela/sprites,
  paletas DMG e CGB, bancos VRAM/WRAM, timer, joypad, DMA OAM, HDMA,
  double-speed, **APU completa** (2 quadrados c/ sweep/envelope, onda,
  ruído, frame sequencer, mix estéreo 44,1 kHz) ligada no SDL2 com
  item SOM no menu. Falta: link cable, quirks finos de APU/PPU.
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
  (todas "All tests passed"). Timing de waitstate ainda aproximado.
- CLI: `play|info|run|bench|diag`; play aceita `--menu --frames N
  --screenshot arq.ppm --perf-log arq.csv --frameskip auto|0|1|2`
  (frameskip desligado por padrão; auto pula só a renderização
  quando atrasado, mantendo timing e áudio; também no menu).
- ROM dentro de `.zip`/`.7z` abre direto: extrai a primeira
  `.gb/.gbc/.gba` pra pasta temporária e apaga ao sair. Saves,
  estados e cheats ficam ao lado do compactado com o nome dele
  (`Jogo.gba.zip` -> `Jogo.gba.sav`). ZIP é lido sem dependência;
  7z precisa do comando `7z` instalado.
- Testes automatizados com `cargo test --release`. Para medir a capacidade
  de cada core use `cargo build --release && scripts/diagnostico.sh`.
  O teste sintético não mede o desempenho de jogos no R36S.

## Saves e estados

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

Para `Jogo.gba`, `Jogo.gb` ou `Jogo.gbc`, coloque `Jogo.cheats` na mesma
pasta. Use uma linha por código hexadecimal. O texto após # é comentário.
No menu, selecione CHEAT, navegue com esquerda/direita e use A ou Enter
para ativar ou desativar o código exibido. Começam desligados a cada nova
sessão. Desativar interrompe a escrita e não desfaz valores já alterados.
Use apenas códigos da sua versão da ROM, de preferência com um backup.

- GB/GBC aceita GameShark `01VVLLHH` em RAM de trabalho C000–DFFF.
- GBA aceita escritas diretas `02AAAAAA VVVVVVVV` ou `03AAAAAA VVVVVVVV`
  e CodeBreaker simples `3AAAAAAA 00VV` e `8AAAAAAA VVVV` nas regiões
  físicas de EWRAM e IWRAM. Use endereços alinhados ao tamanho da escrita.
- Não há decodificação de códigos criptografados, condicionais ou sequências
  de várias linhas. Linhas rejeitadas são indicadas no terminal.

## Versões

Consulte [novidades.md](novidades.md). Para cada atualização execute
`scripts/nova-versao.py "Primeira novidade" "Outra novidade"` uma vez.
O script incrementa a versão minor, sincroniza os dois arquivos Cargo
e acrescenta as notas no topo. Compilar não altera a versão.

## Roadmap
1. **Desempenho no R36S**: fechar os 59,73 fps sustentados nas cenas
   pesadas de GBA (hoje 44–58 fps no aparelho; frameskip adaptativo
   opcional cobre o restante).
2. **Quirks GB/GBC**: dmg_sound/halt_bug, Mooneye, link cable.
3. Extras: rewind, shaders simples (LCD grid), capas, netplay/link
   por rede.

## Instalar no R36S (Arch-R)
Com o pacote de release (`capixaba-emu-r36s.zip`) copiado para
`/storage/capixaba-emu-r36s` no aparelho:

```sh
cd /storage/capixaba-emu-r36s
sh instalar-archr.sh
```

O instalador faz backup do `es_systems.cfg`, registra o capixaba-emu
(e a variante com frameskip automático) como emulador alternativo de
GB/GBC/GBA sem remover o RetroArch e garante `.zip`/`.7z` nas
extensões. Depois é só escolher o jogo no EmulationStation e selecionar
o capixaba-emu nas opções de lançamento. Rodar o instalador de novo
atualiza o registro para a pasta atual.

## Licença
MIT — veja [LICENSE](LICENSE).

## Build
```sh
cargo test --release
cargo build --release
# pro R36S (depois): rustup target add aarch64-unknown-linux-gnu
# + linker cruzado, ou compilar no próprio aparelho via SSH
```

### Teste opcional com ROM local

Para repetir o teste de SRAM e de retomada com uma ROM local sua,
use `CAPIXABA_ARIA_ROM="/caminho/jogo.gba" cargo test --release aria_real_sram_and_slot_restart -- --ignored`.
O teste lê somente a ROM e cria os saves em um diretório temporário isolado.

## Build para o R36S (Arch-R)

Compile com `scripts/build-r36s.sh`. O perfil herda as otimizações de release e o script seleciona Cortex-A35. Em PC Linux, instale o alvo Rust `aarch64-unknown-linux-gnu` e o linker `aarch64-linux-gnu-gcc`. Se a SDL2 ARM64 estiver fora do caminho do linker, defina `SDL2_STUB_DIR` como o diretório absoluto com `libSDL2-2.0.so.0` ARM64. O aparelho precisa da SDL2 real. O executável fica em `target/aarch64-unknown-linux-gnu/r36s/capixaba-emu`.

No portátil, use uma cópia da ROM em uma pasta separada para manter saves, configurações e estados de teste isolados. Compare a mesma fase em 1x, com som ligado.

```sh
SDL_VIDEODRIVER=kmsdrm ./capixaba-emu play "teste.gba" --fullscreen --frames 3600 --perf-log desempenho-013.csv
```

O CSV agrupa 60 iterações por linha. A primeira coluna se chama `bloco` (antes `segundo`). Use `tempo_s` para localizar a cena e `fps_real` para a cadência observada. Filtre `quadros_jogo=60` para excluir blocos com menu. Uma fração final de bloco fica fora do CSV. A meta de 59,73 fps exige cerca de 16,74 ms por quadro, incluindo apresentação e espera.

- `frame_ms_medio` cobre trabalho antes da apresentação. `fps_capacidade` é seu inverso em quadros por segundo.
- `core_ms` inclui entrada e emulação. No GBA, `ppu_ms`, `timers_ms`, `dma_ms` e `som_rtc_ms` medem regiões instrumentadas. `cpu_bus_outros_ms` é o restante, incluindo o custo do próprio diagnóstico. Em GB e GBC todo o núcleo aparece nesse restante.
- `audio_sdl_ms`, `overlay_ms` e `apresentacao_ms` são médias por iteração. A apresentação inclui eventual bloqueio do driver. `audio_underruns` conta observações de fila vazia por bloco após o aquecimento.

Para jogar sem o custo de instrumentação, omita `--perf-log`.
