use super::*;

fn rom_with(program: &[u8]) -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x104..0x10C].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B]);
    rom[0x100..0x100 + program.len()].copy_from_slice(program);
    rom
}

#[test]
fn cpu_alu_and_serial() {
    // LD A,40; ADD A,2; LD (FF01),A via LDH; LD A,0x81; LDH (02),A; JR $
    let prog = [0x3E, 40, 0xC6, 2, 0xE0, 0x01, 0x3E, 0x81, 0xE0, 0x02, 0x18, 0xFE];
    let mut gb = Gb::new(rom_with(&prog));
    gb.run_frame();
    assert_eq!(gb.serial_out, vec![42]);
}

#[test]
fn mbc1_bank_switch_and_save_ram() {
    let mut rom = vec![0u8; 0x1_0000]; // 4 bancos
    rom[0x104..0x10C].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B]);
    rom[0x147] = 0x03; // MBC1+RAM+BATT
    rom[0x149] = 0x02; // 8 KB
    rom[0x4000] = 0x11; // banco 1
    rom[0x8000] = 0x22; // banco 2
    // LD A,2; LD (2000),A; LD A,(4000); serial; RAM enable; LD A,0x5A; LD (A000),A; JR $
    let prog = [
        0x3E, 0x02, 0xEA, 0x00, 0x20, 0xFA, 0x00, 0x40, 0xE0, 0x01,
        0x3E, 0x81, 0xE0, 0x02, 0x3E, 0x0A, 0xEA, 0x00, 0x00,
        0x3E, 0x5A, 0xEA, 0x00, 0xA0, 0x18, 0xFE,
    ];
    rom[0x100..0x100 + prog.len()].copy_from_slice(&prog);
    let mut gb = Gb::new(rom);
    gb.run_frame();
    assert_eq!(gb.serial_out, vec![0x22]);
    assert_eq!(gb.save_ram()[0], 0x5A);
}

#[test]
fn dmg_sprite_menor_x_fica_na_frente() {
    // DMG: prioridade por menor X, não pela ordem da OAM.
    // Sprite 0 (OAM primeiro) em x=12 paleta 0; sprite 1 em
    // x=8 paleta 1. Na sobreposição (x=12..16) vence o de x=8.
    let mut gb = Gb::new(rom_with(&[0x18, 0xFE]));
    assert!(!gb.cgb);
    gb.io[0x40] = 0x93; // LCD + BG + sprites, tiles 8000
    gb.io[0x47] = 0xE4; // BGP identidade
    gb.io[0x48] = 0xE4; // OBP0: idx1 -> tom 1
    gb.io[0x49] = 0x1B; // OBP1: idx1 -> tom 2 (invertida)
    // Tile 1 sólido idx=1 (lo=FF, hi=00)
    for row in 0..8 {
        gb.vram[0][16 + row * 2] = 0xFF;
    }
    // OAM: y=16 (linha 0), x, tile 1, attr (bit4 = paleta)
    gb.oam[0..4].copy_from_slice(&[16, 20, 1, 0x00]); // tela x=12
    gb.oam[4..8].copy_from_slice(&[16, 16, 1, 0x10]); // tela x=8
    gb.render_scanline(0);
    // x=13 está nos dois: menor X (paleta 1, tom 2) na frente.
    assert_eq!(gb.fb[13], DMG_SHADES[2]);
    // x=18 só no sprite 0 (paleta 0, tom 1).
    assert_eq!(gb.fb[18], DMG_SHADES[1]);
}

#[test]
fn savestate_roundtrip() {
    let prog = [0x3E, 0x2A, 0xEA, 0x00, 0xC0, 0x18, 0xFE]; // LD A,42; LD (C000),A; JR $
    let mut gb = Gb::new(rom_with(&prog));
    gb.run_frame();
    let state = gb.save_state();
    let mut gb2 = Gb::new(rom_with(&[0x18, 0xFE]));
    assert!(!gb2.load_state(&state)); // outra ROM
    let mut gb2 = Gb::new(rom_with(&prog));
    assert!(gb2.load_state(&state));
    assert_eq!(gb2.read(0xC000), 42);
    assert_eq!(gb2.a, 42);
    assert!(!gb2.load_state(b"lixo"));
}

#[test]
fn apu_square_generates_audio() {
    // Liga APU, volume máx, pan tudo, canal 2 quadrado ~440 Hz
    let prog = [
        0x3E, 0x80, 0xE0, 0x26, // NR52 on
        0x3E, 0x77, 0xE0, 0x24, // NR50
        0x3E, 0xFF, 0xE0, 0x25, // NR51
        0x3E, 0x80, 0xE0, 0x16, // NR21 duty 50%
        0x3E, 0xF0, 0xE0, 0x17, // NR22 volume 15
        0x3E, 0x83, 0xE0, 0x18, // NR23 freq baixa
        0x3E, 0x87, 0xE0, 0x19, // NR24 trigger + freq alta
        0x18, 0xFE,             // JR $
    ];
    let mut gb = Gb::new(rom_with(&prog));
    for _ in 0..10 { gb.run_frame(); }
    let audio = gb.take_audio();
    assert!(audio.len() > 7000, "amostras: {}", audio.len());
    let peak = audio.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    assert!(peak > 1000, "pico baixo demais: {peak}");
    assert_eq!(gb.read(0xFF26) & 0x02, 0x02, "canal 2 deveria estar ativo");
}

#[test]
fn apu_length_counter_disables_channel() {
    // Canal 2 com length curto (1) e length enable: desliga sozinho
    let prog = [
        0x3E, 0x80, 0xE0, 0x26,
        0x3E, 0x77, 0xE0, 0x24,
        0x3E, 0xFF, 0xE0, 0x25,
        0x3E, 0x80, 0xE0, 0x16, // duty 50%, length = 64 (~250 ms)
        0x3E, 0xF0, 0xE0, 0x17,
        0x3E, 0x83, 0xE0, 0x18,
        0x3E, 0xC7, 0xE0, 0x19, // trigger + length enable
        0x18, 0xFE,
    ];
    let mut gb = Gb::new(rom_with(&prog));
    gb.run_frame();
    assert_eq!(gb.read(0xFF26) & 0x02, 0x02);
    for _ in 0..30 { gb.run_frame(); }
    assert_eq!(gb.read(0xFF26) & 0x02, 0x00, "length deveria ter desligado");
}

#[test]
fn mbc3_rtc_latch_and_tick() {
    let mut rom = vec![0u8; 0x8000];
    rom[0x104..0x10C].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B]);
    rom[0x147] = 0x10; // MBC3+TIMER+RAM+BATT
    rom[0x149] = 0x03;
    // RAM on; banco RTC segundos (08); zera segundos; latch 0->1; lê p/ serial; JR $
    let prog = [
        0x3E, 0x0A, 0xEA, 0x00, 0x00,
        0x3E, 0x08, 0xEA, 0x00, 0x40,
        0x3E, 0x00, 0xEA, 0x00, 0xA0,
        0x3E, 0x00, 0xEA, 0x00, 0x60,
        0x3E, 0x01, 0xEA, 0x00, 0x60,
        0xFA, 0x00, 0xA0, 0xE0, 0x01,
        0x3E, 0x81, 0xE0, 0x02,
        0x18, 0xFE,
    ];
    rom[0x100..0x100 + prog.len()].copy_from_slice(&prog);
    let mut gb = Gb::new(rom);
    gb.run_frame();
    assert_eq!(gb.serial_out, vec![0]);
    for _ in 0..70 { gb.run_frame(); } // > 1 segundo emulado
    assert!(gb.rtc[0] >= 1, "RTC deveria avançar: {}", gb.rtc[0]);
}

#[test]
fn ppu_draws_tile() {
    // Tile 1 todo preto (idx 3), mapa todo tile 1, LCD ligado
    let prog = [0x18, 0xFE]; // JR $
    let mut gb = Gb::new(rom_with(&prog));
    for i in 0..16 {
        gb.vram[0][16 + i] = 0xFF;
    }
    for i in 0..0x400 {
        gb.vram[0][0x1800 + i] = 1;
    }
    gb.run_frame();
    assert_eq!(gb.framebuffer()[0], DMG_SHADES[3]);
    assert_eq!(gb.framebuffer()[WIDTH * HEIGHT - 1], DMG_SHADES[3]);
}


fn cgb(program: &[u8]) -> Gb {
    let mut rom = rom_with(program);
    rom[0x143] = 0x80;
    Gb::new(rom)
}

#[test]
fn double_speed_clocks() {
    let mut gb = cgb(&[]);
    gb.double_speed = true;
    gb.write_io(4, 0);
    gb.write_io(5, 0);
    gb.write_io(7, 5);
    gb.tick_peripherals(256);
    assert_eq!(gb.io[4], 1);
    assert_eq!(gb.io[5], 16);
    assert_eq!(gb.ppu_dot, 128);
    assert_eq!(gb.apu.sample_phase(), 128 * 44100 % 4194304);
}

#[test]
fn stop_switch_keeps_frame_duration() {
    for initial in [false, true] {
        let mut gb = cgb(&[0x10, 0, 0x18, 0xfe]);
        gb.double_speed = initial;
        gb.write_io(0x4d, 1);
        gb.run_frame();
        assert_eq!(gb.double_speed, !initial);
        assert!(!gb.key1_prepare);
        assert_eq!(gb.io[0x44], 0);
        assert_eq!(gb.ppu_dot, gb.frame_dots);
        assert!(gb.frame_dots < 12);
        assert_eq!(gb.audio_buf.len(), 1476);
    }
}

#[test]
fn hdma_continues_after_restore() {
    let mut gb = cgb(&[]);
    gb.write(0xc000, 0x42);
    gb.write(0xc010, 0x77);
    for (reg, val) in [(0x51, 0xc0), (0x52, 0), (0x53, 0), (0x54, 0), (0x55, 0x81)] {
        gb.write_io(reg, val);
    }
    gb.hdma_hblank();
    let mut state = gb.save_state();
    let mut restored = cgb(&[]);
    assert!(restored.load_state(&state));
    assert_eq!(restored.hdma_remaining, Some(0));
    restored.hdma_hblank();
    assert_eq!(restored.vram[0][0], 0x42);
    assert_eq!(restored.vram[0][16], 0x77);
    assert_eq!(restored.hdma_remaining, None);
    state.truncate(state.len() - 16);
    state[..8].copy_from_slice(b"CAPGB003");
    assert!(restored.load_state(&state));
    state.truncate(state.len() - 29); // 18 da v3 + 11 do TIM1
    for magic in [b"CAPGB002", b"CAPGB001"] {
        state[..8].copy_from_slice(magic);
        assert!(restored.load_state(&state));
        assert_eq!(restored.hdma_remaining, None);
    }
}

#[test]
fn headless_reuses_audio_buffer() {
    let mut gb = cgb(&[0x18, 0xfe]);
    let capacity = gb.audio_buf.capacity();
    for _ in 0..8 {
        gb.run_frame();
        assert!(!gb.audio_buf.is_empty());
        gb.discard_audio();
        assert_eq!(gb.audio_buf.capacity(), capacity);
        assert!(gb.audio_buf.is_empty());
    }
}

#[test]
fn gameshark_work_ram() {
    for mut g in [Gb::new(rom_with(&[0x18, 0xfe])), cgb(&[0x18, 0xfe])] {
        assert!(!g.configure_cheats(&["012A00A0"]));
        assert!(g.configure_cheats(&["012A00C0"]));
        g.run_frame();
        assert_eq!(g.peek(0xc000), 42);
    }
}

#[test]
fn halt_bug_repete_proximo_byte() {
    // IME=0 com interrupção pendente: HALT não para e o byte
    // seguinte é lido duas vezes (bug do hardware).
    // Programa: HALT; LD A,0x42; JR $
    let prog = [0x76, 0x3E, 0x42, 0x18, 0xFE];
    let mut gb = Gb::new(rom_with(&prog));
    gb.ie = 0x01;
    gb.io[0x0F] = 0x01;
    gb.ime = false;
    gb.step_cpu(); // HALT com bug
    assert!(!gb.halted);
    gb.step_cpu(); // LD A,0x3E (opcode repetido como imediato)
    assert_eq!(gb.a, 0x3E, "byte após HALT repetido");
}

#[test]
fn estado_tim1_gb_roundtrip_e_antigo() {
    let mut gb = Gb::new(rom_with(&[0x00]));
    gb.ime_delay = 1;
    gb.halt_bug = true;
    gb.stat_int_line = true;
    let state = gb.save_state();
    let mut gb2 = Gb::new(rom_with(&[0x00]));
    assert!(gb2.load_state(&state));
    assert_eq!(gb2.ime_delay, 1);
    assert!(gb2.halt_bug && gb2.stat_int_line);
}
#[test]
fn timer_borda_de_descida_e_glitches() {
    let mut gb = Gb::new(rom_with(&[0x18, 0xFE]));
    gb.io[0x05] = 0; // TIMA
    gb.io[0x06] = 0; // TMA
    gb.write_io(0x07, 0x05); // TAC: ligado, bit 3 do DIV (16 ciclos)
    gb.tick_timer(16);
    assert_eq!(gb.io[0x05], 1, "uma borda de descida em 16 ciclos");
    gb.tick_timer(16);
    assert_eq!(gb.io[0x05], 2);
    // Glitch DIV: sinal em 1 (div=40, bit3=1), zerar incrementa
    gb.div_counter = 40;
    gb.write_io(0x04, 0);
    assert_eq!(gb.io[0x05], 3, "escrita em DIV com sinal alto");
    // Glitch TAC: sinal em 1, desligar o timer incrementa
    gb.div_counter = 40;
    gb.write_io(0x07, 0x01);
    assert_eq!(gb.io[0x05], 4, "escrita em TAC derrubando o sinal");
    // Overflow recarrega TMA e pede interrupção
    gb.io[0x05] = 0xFF;
    gb.io[0x06] = 0x42;
    gb.io[0x0F] = 0;
    gb.increment_tima();
    assert_eq!(gb.io[0x05], 0x42);
    assert_eq!(gb.io[0x0F] & 0x04, 0x04);
}
