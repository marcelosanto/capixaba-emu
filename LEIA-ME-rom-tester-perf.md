# Alterados do core — rom-tester performance/áudio (sobre a 0.19.8c)

Extrair por cima da pasta `capixaba-emu/` (já com o overlay
completo 0.19.8b + alterados 0.19.8c aplicados), substituindo:

- `src/gba/pc_hist.rs` — hasher rápido, um mapa por instrução,
  baldes reciclados, top parcial
- `src/gba/cpu.rs` — trace em anel fixo
- `src/gba/mod.rs` — `debug_snapshot_light()`, relatório sem clonar
- `MEMORIA.md` — registro da correção e medições

Sem bump de versão e sem binário do emulador: é correção da
ferramenta de diagnóstico (feature `pc-hist`), release não muda.
O rom-tester novo vai em `capixaba-rom-tester.zip`, ao lado.
