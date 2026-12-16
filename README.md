# Capixaba Emu — GB/GBC/GBA em Rust pro R36S (Arch-R)

Emulador standalone, sem RetroArch, pensado pro R36S: menu grande em
PT-BR, controles no padrão do Arch-R, save/savestate/rewind/fast-forward
do nosso jeito. Nome provisório — troca fácil.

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
- CLI: `play|info|run|bench`; play aceita `--menu --frames N --screenshot arq.ppm` (teste)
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
1. **Testar no R36S**: compilar aarch64 (cross ou no aparelho via SSH),
   conferir mapeamento do controle no Arch-R e o Wayland/SDL2.
2. **Quirks GB/GBC**: dmg_sound/halt_bug, Mooneye, link cable.
3. **GBA completo**: porte do core Kotlin + DirectSound + DMA/timers/IRQ.
4. **Empacotamento Arch-R**: binário aarch64 em `/storage`, entrada no
   `systems.cfg` do usuário como emulador alternativo de gb/gbc/gba
   (sem apagar o RetroArch — rollback é só trocar a seleção).
5. Extras: rewind, fast-forward, shaders simples (LCD grid), capas,
   netplay/link por rede (o multiplayer do app Android pode inspirar).

## Build
```sh
cargo test --release
cargo build --release
# pro R36S (depois): rustup target add aarch64-unknown-linux-gnu
# + linker cruzado, ou compilar no próprio aparelho via SSH
```

### Teste opcional com ROM local

Para repetir o teste de SRAM e de retomada com Ária da Tristeza BR-USA T2.4,
use `CAPIXABA_ARIA_ROM="/caminho/jogo.gba" cargo test --release aria_real_sram_and_slot_restart -- --ignored`.
O teste lê somente a ROM e cria os saves em um diretório temporário isolado.
