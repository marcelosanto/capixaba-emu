use super::*;


fn rom_with(code: &[u32]) -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    // header mínimo: entry branch + logo zerado (não validamos)
    for (i, w) in code.iter().enumerate() {
        rom[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    rom
}

#[test]
fn cheat_write32_fix() {
    // o bug dos probes: 02000018 0000270F compilava WRITE_16
    match compile_cheat("02000018 0000270F") {
        Some(CheatWrite::Write32(addr, val)) => {
            assert_eq!(addr, 0x0200_0018);
            assert_eq!(val, 0x270F);
        }
        other => panic!("esperava Write32, veio {other:?}"),
    }
}

#[test]
fn arm_mov_add_store() {
    // MOV R0,#0x04000000; MOV R1,#0x55; STR R1,[R0,#0x200] (IE) ; B .
    let rom = rom_with(&[0xE3A0_0301, 0xE3A0_1055, 0xE580_1200, 0xEAFF_FFFE]);
    let mut gba = Gba::new(rom);
    gba.run_frame();
    assert_eq!(gba.bus.io16(0x200), 0x55);
}

#[test]
fn directsound_fifo_consumed_by_timer() {
    // Programa: liga som, FIFO A nos dois lados, timer0 overflow rápido,
    // DMA1 FIFO da ROM... aqui simplifica: enche FIFO via registrador e
    // confere que o timer consome.
    let mut gba = Gba::new(rom_with(&[0xEAFF_FFFE]));
    gba.bus.write16(0x0400_0084, 0x0080); // SOUNDCNT_X on
    gba.bus.write16(0x0400_0082, 0x0304); // FIFO A L+R, volume 100%
    gba.bus.write32(0x0400_00A0, 0x1122_3344);
    gba.bus.write32(0x0400_00A0, 0x5566_7788);
    assert_eq!(gba.bus.fifo[0].len(), 8);
    gba.bus.write16(0x0400_0100, 0xFF00); // reload timer0
    gba.bus.write16(0x0400_0102, 0x0080); // timer0 on, prescale 1
    gba.run_frame();
    assert!(
        gba.bus.fifo[0].len() < 8,
        "FIFO deveria ter sido consumida, restam {}",
        gba.bus.fifo[0].len()
    );
    assert!(gba.audio.iter().any(|&s| s != 0), "áudio deveria ter amostras");
}

#[test]
fn directsound_passo_longo_nao_esvazia_fifo_nem_repete_amostra() {
    // Regressão Senhor dos Anéis: som repetindo/agarrado + chiado.
    // Um passo longo (DMA/SWI) sincronizava os timers em bloco: as
    // amostras intermediárias eram descartadas e a FIFO esvaziava
    // sem refill intermediário, gerando a janela com uma amostra só
    // (ou silêncio). Agora a sincronização fatia nos overflows.
    let mut gba = Gba::new(rom_with(&[0xEAFF_FFFE]));
    // Buffer de amostras alternadas em EWRAM.
    for i in 0..4096 {
        gba.bus.ewram[i] = if i % 2 == 0 { 100 } else { (-100i8) as u8 };
    }
    gba.bus.write16(0x0400_0084, 0x0080); // SOUNDCNT_X on
    gba.bus.write16(0x0400_0082, 0x0304); // FIFO A L+R, vol 100%, timer0
    // DMA1: EWRAM -> FIFO A, timing especial, repeat, dst fixo.
    gba.bus.write16(0x0400_00BC, 0x0000); // src baixo
    gba.bus.write16(0x0400_00BE, 0x0200); // src alto
    gba.bus.write16(0x0400_00C0, 0x00A0); // dst baixo
    gba.bus.write16(0x0400_00C2, 0x0400); // dst alto
    gba.bus.write16(0x0400_00C6, 0xB240); // enable+timing3+repeat+dst fixo
    gba.bus.write16(0x0400_0100, 0xFE00); // reload: overflow a cada 512 ciclos
    gba.bus.write16(0x0400_0102, 0x0080); // timer0 on, prescale 1
    // Passo longo de uma vez: 40 overflows sem voltar ao laço.
    gba.bus.timer_pending = 512 * 40;
    gba.tick_audio_rtc(512 * 40);
    assert!(
        gba.audio.iter().any(|&s| s > 20000),
        "amostras positivas deveriam sair: {:?}",
        &gba.audio[..gba.audio.len().min(16)]
    );
    assert!(
        gba.audio.iter().any(|&s| s < -20000),
        "amostras negativas deveriam sair (não repetir uma só)"
    );
    let sign_changes = gba
        .audio
        .chunks(2)
        .map(|p| p[0].signum())
        .filter(|&s| s != 0)
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|w| w[0] != w[1])
        .count();
    assert!(sign_changes >= 10, "onda alternada, trocas de sinal: {sign_changes}");
    assert!(!gba.bus.fifo[0].is_empty(), "FIFO refeita durante o passo longo");
}

#[test]
fn passo_longo_renderiza_todas_as_linhas_sem_linha_velha() {
    // Regressão Senhor dos Anéis: linha roxa horizontal no fim da
    // tela. SWI CpuSet grande atravessa o quadro inteiro num passo
    // só; antes só uma fronteira de linha era processada por volta
    // e as linhas restantes ficavam com o quadro anterior (magenta
    // pré-preenchido aqui). Backdrop preto, nenhum BG ligado.
    let rom = rom_with(&[
        0xE3A0_0402, // MOV R0, #0x02000000
        0xE280_1802, // ADD R1, R0, #0x20000
        0xE3A0_2301, // MOV R2, #1<<26 (word)
        0xE282_2902, // ADD R2, R2, #32768 (count)
        0xEF0B_0000, // SWI CpuSet
        0xEAFF_FFFE, // B .
    ]);
    let mut gba = Gba::new(rom);
    gba.fb.fill(0xFF00FF);
    gba.run_frame();
    assert!(
        gba.fb.iter().all(|&px| px == 0),
        "nenhuma linha velha: última linha = {:#08x}",
        gba.fb[(HEIGHT - 1) * WIDTH]
    );
}

#[test]
fn msr_flags_and_beq() {
    // MSR cpsr_f, #0x40000000 (Z); BEQ +2; MOV R0,#1; B .; MOV R0,#2; B .
    let rom = rom_with(&[0xE328_F101, 0x0A00_0001, 0xE3A0_0001, 0xEAFF_FFFE, 0xE3A0_0002, 0xEAFF_FFFE]);
    let mut gba = Gba::new(rom);
    gba.run_frame();
    assert_eq!(gba.cpu.regs[0], 2, "cpsr={:08X}", gba.cpu.cpsr);
}

#[test]
fn flash64_write_and_read() {
    let mut rom = rom_with(&[0xEAFF_FFFE]);
    rom[0x1000..0x1000 + 9].copy_from_slice(b"FLASH_V12");
    let mut gba = Gba::new(rom);
    assert_eq!(gba.bus.save_kind, SaveKind::Flash64);
    gba.bus.write8(0x0E00_5555, 0xAA);
    gba.bus.write8(0x0E00_2AAA, 0x55);
    gba.bus.write8(0x0E00_5555, 0xA0);
    gba.bus.write8(0x0E00_0010, 0x42);
    assert_eq!(gba.bus.read8(0x0E00_0010), 0x42);
}

#[test]
fn flash_chip_id_casa_com_o_tamanho() {
    // Regressão Sword of Mana (FLASH512_V131): ID de chip de 1Mbit
    // (Sanyo 0x62/0x13) num Flash64 fazia a biblioteca do jogo rejeitar
    // o save importado e mostrar só "novo jogo".
    for (marker, expected) in [
        (&b"FLASH512_V131"[..], (0x32, 0x1B)), // Panasonic 512Kbit
        (&b"FLASH1M_V103"[..], (0x62, 0x13)),  // Sanyo 1Mbit
    ] {
        let mut rom = rom_with(&[0xEAFF_FFFE]);
        rom[0x1000..0x1000 + marker.len()].copy_from_slice(marker);
        let mut gba = Gba::new(rom);
        gba.bus.write8(0x0E00_5555, 0xAA);
        gba.bus.write8(0x0E00_2AAA, 0x55);
        gba.bus.write8(0x0E00_5555, 0x90); // modo identificação
        assert_eq!(gba.bus.read8(0x0E00_0000), expected.0);
        assert_eq!(gba.bus.read8(0x0E00_0001), expected.1);
        gba.bus.write8(0x0E00_0000, 0xF0); // sai do modo ID
    }
}

#[test]
fn savestate_roundtrip() {
    let rom = rom_with(&[0xE3A0_002A, 0xEAFF_FFFE]); // MOV R0,#42; B .
    let mut gba = Gba::new(rom);
    gba.run_frame();
    let state = gba.save_state();
    let mut gba2 = Gba::new(rom_with(&[0xEAFF_FFFE]));
    assert!(!gba2.load_state(&state)); // outra ROM
    let mut gba2 = Gba::new_arc(gba.bus.rom.clone());
    assert!(gba2.load_state(&state));
    assert_eq!(gba2.cpu.regs[0], 42);
}

#[test]
fn intrwait_volta_na_hora_se_flag_ja_setada() {
    // MOV R0,#0; MOV R1,#1; SWI 4 (IntrWait); MOV R2,#42; B .
    let rom = rom_with(&[
        0xE3A0_0000, 0xE3A0_1001, 0xEF04_0000, 0xE3A0_202A, 0xEAFF_FFFE,
    ]);
    let mut gba = Gba::new(rom);
    gba.bus.iwram[0x7FF8] = 1; // flag VBlank já setada
    gba.bus.set_io16(0x208, 0); // IME desligado: a BIOS tem que religar
    for _ in 0..10 {
        gba.cpu.step(&mut gba.bus);
    }
    assert_eq!(gba.cpu.regs[2], 42, "IntrWait deveria voltar na hora");
    assert_eq!(gba.bus.io16(0x208) & 1, 1, "IME religado pela BIOS");
    assert_eq!(gba.bus.iwram[0x7FF8], 0, "flag consumida");
}

#[test]
fn vblank_intrwait_limpa_flag_e_espera() {
    // SWI 5 (VBlankIntrWait); MOV R2,#42; B .
    let rom = rom_with(&[0xEF05_0000, 0xE3A0_202A, 0xEAFF_FFFE]);
    let mut gba = Gba::new(rom);
    gba.bus.iwram[0x7FF8] = 1; // flag velha: não pode satisfazer a espera
    gba.cpu.step(&mut gba.bus);
    assert_eq!(gba.cpu.regs[15], 0x140, "entrou no trampolim");
    assert_eq!(gba.bus.iwram[0x7FF8], 0, "flag limpa antes de esperar");
    assert_eq!(gba.cpu.regs[13], 0x0300_7FE0, "SP do modo SVC");
    assert_eq!(gba.cpu.regs[2], 0, "ainda não voltou");
}

#[test]
fn ldm_pc_com_s_restaura_thumb_sem_perder_bit1() {
    // Em modo IRQ com SPSR Thumb: LDMFD SP!,{PC}^ pra 0x08000002
    let mut gba = Gba::new(rom_with(&[0xEAFF_FFFE]));
    gba.bus.write32(0x0300_7F00, 0x0800_0003);
    gba.cpu.switch_mode(MODE_IRQ);
    gba.cpu.spsr[mode_index(MODE_IRQ)] = MODE_SYS | 0x20; // SYS + Thumb
    gba.cpu.regs[13] = 0x0300_7F00;
    gba.cpu.regs[15] = 0x0800_0100;
    // LDMFD SP!, {PC}^  (E8FD8000) direto no vetor da ROM
    let off = 0x100usize;
    let mut rom = gba.bus.rom.to_vec();
    rom[off..off + 4].copy_from_slice(&0xE8FD_8000u32.to_le_bytes());
    gba.bus.rom = rom.into();
    gba.bus.refresh_read_pages();
    gba.cpu.step(&mut gba.bus);
    assert!(gba.cpu.thumb(), "voltou pra Thumb");
    assert_eq!(gba.cpu.regs[15], 0x0800_0002, "bit 1 do PC preservado");
}



fn psg_on(g: &mut Gba) {
    g.bus.write16(0x0400_0084, 0x0080); // SOUNDCNT_X master
    g.bus.write16(0x0400_0080, 0xFF77); // SOUNDCNT_L: tudo L+R, vol máx
    g.bus.write16(0x0400_0082, 0x0002); // SOUNDCNT_H: PSG 100%
}

#[test]
fn psg_envelope_decai_e_sobe() {
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    psg_on(&mut g);
    // CH2: duty 50%, envelope vol 15 descendo período 1
    g.bus.write16(0x0400_0068, 0xF180);
    g.bus.write16(0x0400_006C, 0x8400); // trigger, freq 1024
    assert_eq!(g.bus.sound.ch2_vol, 15);
    // envelope clocka no passo 7 do frame sequencer (512 Hz):
    // 8 passos = 262144 ciclos pra primeira queda
    let mut out = Vec::new();
    g.bus.sound.tick(262_144, &g.bus.io, &mut out);
    assert_eq!(g.bus.sound.ch2_vol, 14, "envelope desceu 1");
    g.bus.sound.tick(262_144 * 14, &g.bus.io, &mut out);
    assert_eq!(g.bus.sound.ch2_vol, 0, "envelope chegou a zero");
    // envelope subindo: vol inicial 0 + direção up (DAC ligado)
    g.bus.write16(0x0400_0068, 0x0980);
    g.bus.write16(0x0400_006C, 0x8400);
    assert_eq!(g.bus.sound.ch2_vol, 0);
    g.bus.sound.tick(262_144, &g.bus.io, &mut out);
    assert_eq!(g.bus.sound.ch2_vol, 1, "envelope subiu 1");
}

#[test]
fn psg_length_expira_e_desliga() {
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    psg_on(&mut g);
    // CH1: length load 62 => contador 2, envelope fixo vol 15
    g.bus.write16(0x0400_0062, 0xF0BE);
    g.bus.write16(0x0400_0064, 0xC400); // trigger + length enable
    assert!(g.bus.sound.ch1_enabled);
    assert_eq!(g.bus.sound.ch1_len, 2);
    let mut out = Vec::new();
    // length clocka a 256 Hz: 2 ticks = 131072 ciclos
    g.bus.sound.tick(131_072, &g.bus.io, &mut out);
    assert!(!g.bus.sound.ch1_enabled, "length expirou e desligou");
    // status em SOUNDCNT_X reflete canais ligados
    assert_eq!(g.bus.read8(0x0400_0084) & 0x0F, 0);
}

#[test]
fn psg_sweep_sobe_e_overflow_desliga() {
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    psg_on(&mut g);
    // sweep período 1, shift 1, subindo; freq 1024
    g.bus.write16(0x0400_0060, 0x0011);
    g.bus.write16(0x0400_0062, 0xF080);
    g.bus.write16(0x0400_0064, 0x8400);
    let mut out = Vec::new();
    // sweep clocka a 128 Hz nos passos 2/6: primeiro em 3 passos
    g.bus.sound.tick(32768 * 3, &g.bus.io, &mut out);
    assert_eq!(g.bus.sound.ch1_freq, 1024 + 512, "sweep somou freq>>1");
    // próximo clock estoura (>2047) e desliga
    g.bus.sound.tick(32768 * 4, &g.bus.io, &mut out);
    assert!(!g.bus.sound.ch1_enabled, "overflow do sweep desligou");
}

#[test]
fn psg_wave_volume_banco_e_dac() {
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    psg_on(&mut g);
    // wave RAM banco 0: amostras alternando F/0
    for i in 0..8 {
        g.bus.write16(0x0400_0090 + i * 2, 0xF0F0);
    }
    // DAC on, um banco (banco 0); volume 100%, length cheio
    g.bus.write16(0x0400_0070, 0x0080);
    g.bus.write16(0x0400_0072, 0x2000);
    g.bus.write16(0x0400_0074, 0x8700); // trigger freq 1792
    assert!(g.bus.sound.ch3_enabled);
    let mut out = Vec::new();
    g.bus.sound.tick(280_896, &g.bus.io, &mut out);
    assert!(out.iter().any(|&s| s > 1000), "wave audível: {:?}", &out[..8]);
    assert!(out.iter().any(|&s| s < -1000), "wave oscila");
    // volume 0 = mudo
    g.bus.write16(0x0400_0072, 0x0000);
    out.clear();
    g.bus.sound.tick(280_896, &g.bus.io, &mut out);
    // volume 0 silencia (após a cauda de <1 ms do passa-baixa)
    assert!(out[32..].iter().all(|&s| s == 0), "volume 0 silencia a wave");
    // DAC off desliga o canal
    g.bus.write16(0x0400_0070, 0x0000);
    assert!(!g.bus.sound.ch3_enabled);
}

#[test]
fn lowpass_saida_reduz_aliasing_sem_matar_dc() {
    // Metroid chiando também no Linux a 59,7 fps: DirectSound
    // segurado sem filtro gera imagens de aliasing. Sintético:
    // DC converge pro nível cheio; alternância na taxa de saída
    // (pior imagem) sai bem atenuada; degrau não oscila.
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    let mut last = 0;
    for _ in 0..200 { last = g.bus.sound.lowpass(16384, -16384).0; }
    assert!((last - 16384).abs() < 64, "DC intacto: {last}");
    g.bus.sound.lp = [0; 2];
    let mut peak = 0i32;
    for i in 0..2000 {
        let x = if i % 2 == 0 { 16384 } else { -16384 };
        let y = g.bus.sound.lowpass(x, x).0 as i32;
        if i > 100 { peak = peak.max(y.abs()); }
    }
    assert!(peak < 8192, "imagem atenuada >50%: pico {peak}");
}

#[test]
fn mix_directsound_psg_nao_estoura_nas_amplitudes_maximas() {
    // Regressão Metroid Fusion ("som estourando"): FIFO em 100%
    // sozinho já ocupava ~99% do i16 e qualquer soma (outro FIFO
    // ou PSG) achatava num clamp duro. Mix agora é no domínio de
    // 10 bits do hardware com limitador suave.
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    psg_on(&mut g);
    // Nível normal intacto (linear): FIFO A 100% L+R, amostra 64
    // = 256/512 da faixa.
    g.bus.write16(0x0400_0082, 0x0306);
    g.bus.sound.ds_current = [64, 0];
    assert_eq!(g.bus.sound.sample(&g.bus.io), (16384, 16384));
    // Um FIFO no máximo comprime macio, sem encostar no teto.
    g.bus.sound.ds_current = [127, 0];
    let um_fifo = g.bus.sound.sample(&g.bus.io).0;
    assert_eq!(um_fifo, 28544);
    // A+B no máximo dos dois lados: mais alto que um só, mas sem
    // achatar em 32767 (antes: clamp duro).
    g.bus.write16(0x0400_0082, 0x330E);
    g.bus.sound.ds_current = [127, 127];
    let dois_fifos = g.bus.sound.sample(&g.bus.io).0;
    assert_eq!(dois_fifos, 31360);
    assert!(dois_fifos > um_fifo && dois_fifos < 32767);
    g.bus.sound.ds_current = [-128, -128];
    assert_eq!(g.bus.sound.sample(&g.bus.io).0, -31360);
    // PSG no nível do hardware: um canal vol 15, master 7, razão
    // 100% = 120/512 da faixa (antes ~5x mais baixo que o FIFO).
    g.bus.write16(0x0400_0082, 0x0002);
    g.bus.sound.ds_current = [0, 0];
    g.bus.sound.ch1_enabled = true;
    g.bus.sound.dac_on[0] = true;
    g.bus.sound.ch1_vol = 15;
    assert_eq!(g.bus.sound.sample(&g.bus.io), (7680, 7680));
    // Razão proibida 3 não pode panicar; vale como 100%.
    g.bus.write16(0x0400_0082, 0x0003);
    assert_eq!(g.bus.sound.sample(&g.bus.io), (7680, 7680));
    // Tudo no máximo ao mesmo tempo (4 PSG + A + B, ~3x a faixa
    // como no hardware): satura macio abaixo do teto, monotônico.
    g.bus.write16(0x0400_0082, 0x330E);
    g.bus.write16(0x0400_0072, 0x2000); // wave volume 100%
    g.bus.sound.ch2_enabled = true;
    g.bus.sound.dac_on[1] = true;
    g.bus.sound.ch2_vol = 15;
    g.bus.sound.ch3_enabled = true;
    g.bus.sound.dac_on[2] = true;
    g.bus.sound.wave_ram[0] = 0xF0;
    g.bus.sound.ch4_enabled = true;
    g.bus.sound.dac_on[3] = true;
    g.bus.sound.ch4_vol = 15;
    g.bus.sound.ch4_lfsr = 0x7FFE; // saída alta
    g.bus.sound.ds_current = [127, 127];
    let tudo = g.bus.sound.sample(&g.bus.io).0;
    assert_eq!(tudo, 31872);
    assert!(tudo > dois_fifos && tudo < 32767);
    // Varredura monotônica e sempre dentro do i16.
    let mut anterior = i16::MIN;
    for v in -128..=127i8 {
        g.bus.sound.ds_current = [v, v];
        let s = g.bus.sound.sample(&g.bus.io).0;
        assert!(s >= anterior, "mix não monotônico em {v}");
        anterior = s;
    }
}

#[test]
fn psg_noise_lfsr_clock_e_largura() {
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    psg_on(&mut g);
    g.bus.write16(0x0400_0078, 0xF000); // envelope vol 15 fixo
    // divisor 8, shift 0 => período 32 ciclos; trigger
    g.bus.write16(0x0400_007C, 0x8000);
    assert!(g.bus.sound.ch4_enabled);
    assert_eq!(g.bus.sound.ch4_lfsr, 0x7FFF);
    let mut out = Vec::new();
    g.bus.sound.tick(32, &g.bus.io, &mut out);
    // bit = 1^1 = 0; lfsr = 0x3FFF
    assert_eq!(g.bus.sound.ch4_lfsr, 0x3FFF);
    g.bus.sound.tick(32 * 14, &g.bus.io, &mut out);
    assert_ne!(g.bus.sound.ch4_lfsr, 0x7FFF, "LFSR evoluiu");
    // largura 7 bits: bit6 espelha o bit calculado
    g.bus.write16(0x0400_007C, 0x8008);
    g.bus.sound.tick(32, &g.bus.io, &mut out);
    assert_eq!(g.bus.sound.ch4_lfsr & 0x40, 0, "7-bit: bit6 = xor(1,1)=0");
    // DAC off (envelope zerado) desliga
    g.bus.write16(0x0400_0078, 0x0000);
    assert!(!g.bus.sound.ch4_enabled);
}

#[test]
fn fractional_sample_rate() {
    let mut s = Sound::new();
    let mut produced = 0;
    for _ in 0..15 {
        produced += s.samples_due(1_000_001);
    }
    produced += s.samples_due(16_777_216 - 15_000_015);
    assert_eq!(produced, 44_100);
    assert_eq!(s.sample_acc, 0);
}

#[test]
fn state_resumes_devices_and_audio() {
    let rom = rom_with(&[0xEAFF_FFFE]);
    let mut g = Gba::new(rom.clone());
    g.bus.write16(0x0400_0084, 0x80);
    g.bus.write16(0x0400_0082, 0x0304);
    g.bus.write32(0x0400_00A0, 0x1234_5678);
    g.bus.write16(0x0400_0100, 0xff00);
    g.bus.write16(0x0400_0102, 0x81);
    g.bus.step_timers(93);
    g.bus.sound.samples_due(319);
    g.bus.sound.wave_ram[4] = 53;
    g.bus.sound.ds_current[0] = -8;
    g.bus.dma[1].internal_src = 0x0200_0020;
    g.bus.dma[1].internal_count = 28;
    g.bus.eeprom_bits = vec![1, 0, 1];
    g.bus.eeprom_read.push_back(1);
    g.bus.halted = true;
    g.bus.bg_ref[0][1] = -56;
    let state = g.save_state();
    let mut restored = Gba::new(rom);
    assert!(restored.load_state(&state));
    assert!(restored.save_state() == state);
    g.run_frame();
    restored.run_frame();
    assert!(g.audio.iter().any(|&v| v != 0));
    assert_eq!(g.audio, restored.audio);
    assert!(g.save_state() == restored.save_state());
    assert!(g.framebuffer() == restored.framebuffer());
}

fn rtc_bus() -> Bus {
    let mut rom = rom_with(&[0xEAFF_FFFE]);
    rom[0x100..0x108].copy_from_slice(b"SIIRTC_V");
    let mut b = Bus::new(rom.into());
    b.write16(0x0800_00C8, 1); // habilita leitura GPIO
    b.write16(0x0800_00C6, 0x7); // SCK/SIO/CS como saída
    b
}

fn rtc_send_byte(b: &mut Bus, byte: u8) {
    for i in 0..8 {
        let sio = (((byte >> i) & 1) << 1) as u16;
        b.write16(0x0800_00C4, 0x4 | sio); // CS=1, SCK=0
        b.write16(0x0800_00C4, 0x5 | sio); // SCK sobe: bit entra
    }
}

fn rtc_recv_byte(b: &mut Bus) -> u8 {
    let mut v = 0u8;
    for i in 0..8 {
        b.write16(0x0800_00C4, 0x4);
        b.write16(0x0800_00C4, 0x5);
        if b.read16(0x0800_00C4) & 2 != 0 {
            v |= 1 << i;
        }
    }
    v
}

fn rtc_cmd(b: &mut Bus, cmd: u8) {
    b.write16(0x0800_00C4, 0); // CS baixo: reset da transferência
    rtc_send_byte(b, cmd);
}

#[test]
fn rtc_status_datetime_roundtrip() {
    let mut b = rtc_bus();
    assert!(b.rtc.present);
    // escreve datetime: 2026-12-15 ter(2) 20:40:30 em BCD
    rtc_cmd(&mut b, 0x64);
    for byte in [0x26, 0x12, 0x15, 0x02, 0x20, 0x40, 0x30] {
        rtc_send_byte(&mut b, byte);
    }
    b.write16(0x0800_00C4, 0);
    // lê de volta
    rtc_cmd(&mut b, 0x65);
    let got: Vec<u8> = (0..7).map(|_| rtc_recv_byte(&mut b)).collect();
    assert_eq!(got, vec![0x26, 0x12, 0x15, 0x02, 0x20, 0x40, 0x30]);
    b.write16(0x0800_00C4, 0);
    // time: 3 bytes
    rtc_cmd(&mut b, 0x67);
    let t: Vec<u8> = (0..3).map(|_| rtc_recv_byte(&mut b)).collect();
    assert_eq!(t, vec![0x20, 0x40, 0x30]);
    b.write16(0x0800_00C4, 0);
    // status: 24h ligado
    rtc_cmd(&mut b, 0x63);
    assert_eq!(rtc_recv_byte(&mut b) & 0x02, 0x02);
    b.write16(0x0800_00C4, 0);
    // avança 90 segundos: 20:42:00
    b.rtc.tick(CPU_HZ as u32 * 90);
    rtc_cmd(&mut b, 0x67);
    let t: Vec<u8> = (0..3).map(|_| rtc_recv_byte(&mut b)).collect();
    assert_eq!(t, vec![0x20, 0x42, 0x00]);
}

#[test]
fn rtc_reset_and_absent() {
    let mut b = rtc_bus();
    // liga IRQ no status e seta alarme, depois reset limpa
    rtc_cmd(&mut b, 0x62);
    rtc_send_byte(&mut b, 0x06);
    b.write16(0x0800_00C4, 0);
    rtc_cmd(&mut b, 0x60);
    b.write16(0x0800_00C4, 0);
    rtc_cmd(&mut b, 0x63);
    assert_eq!(rtc_recv_byte(&mut b), 0x02);
    // sem SIIRTC_V: GPIO lê como ROM e escrita não quebra
    let mut plain = Bus::new(rom_with(&[0xEAFF_FFFE]).into());
    assert!(!plain.rtc.present);
    plain.write16(0x0800_00C8, 1);
    plain.write16(0x0800_00C4, 0x7);
    assert_eq!(plain.read16(0x0800_00C4), 0); // byte da ROM zerada
}

fn solar_bus(code: &[u8; 4]) -> Bus {
    let mut rom = rom_with(&[0xEAFF_FFFE]);
    rom[0xAC..0xB0].copy_from_slice(code);
    rom[0x100..0x108].copy_from_slice(b"SIIRTC_V");
    let mut b = Bus::new(rom.into());
    b.write16(0x0800_00C8, 1); // habilita leitura GPIO
    b.write16(0x0800_00C6, 0x7); // CLK/RST/CS saída, FLG entrada
    b
}

/// Mede como o jogo: RST alto, depois pulsa CLK até FLG subir.
fn solar_measure(b: &mut Bus) -> u32 {
    b.write16(0x0800_00C4, 0x2); // RST=1, CLK=0, CS=0
    b.write16(0x0800_00C4, 0x0);
    assert_eq!(b.read16(0x0800_00C4) & 0x8, 0, "FLG baixo após reset");
    for n in 1..=300u32 {
        b.write16(0x0800_00C4, 0x1); // CLK sobe
        b.write16(0x0800_00C4, 0x0);
        if b.read16(0x0800_00C4) & 0x8 != 0 {
            return n;
        }
    }
    panic!("FLG nunca subiu");
}

#[test]
fn solar_sensor_boktai_levels_and_rtc() {
    let mut b = solar_bus(b"U3IE");
    assert!(b.rtc.solar_present && b.rtc.present);
    // Padrão nível 5; escuro demora, sol forte dispara cedo.
    assert_eq!(solar_measure(&mut b), 0xFF - (0x16 + 42));
    b.rtc.set_solar_level(0);
    assert_eq!(solar_measure(&mut b), 0xE9);
    b.rtc.set_solar_level(10);
    assert_eq!(solar_measure(&mut b), 0xFF - (0x16 + 183));
    b.rtc.set_solar_level(99); // clamp
    assert_eq!(b.rtc.solar_level, 10);
    // RTC continua funcionando no mesmo cartucho (CS alto).
    rtc_cmd(&mut b, 0x63);
    assert_eq!(rtc_recv_byte(&mut b) & 0x02, 0x02);
    b.write16(0x0800_00C4, 0);
    // E o sensor mede de novo depois da conversa com o RTC.
    assert_eq!(solar_measure(&mut b), 0xFF - (0x16 + 183));
    // Código fora da família: sem sensor.
    let plain = solar_bus(b"AXVE");
    assert!(!plain.rtc.solar_present);
}

#[test]
fn solar_state_roundtrip_preserves_level() {
    let mut rom = rom_with(&[0xEAFF_FFFE]);
    rom[0xAC..0xB0].copy_from_slice(b"U32E");
    let mut g = Gba::new(rom.clone());
    assert!(g.has_solar_sensor());
    g.set_solar_level(8);
    g.bus.write16(0x0800_00C8, 1);
    g.bus.write16(0x0800_00C6, 0x7);
    solar_measure(&mut g.bus);
    let state = g.save_state();
    assert!(state.windows(4).any(|w| w == b"SOL1"));
    let mut restored = Gba::new(rom.clone());
    restored.set_solar_level(1); // menu manda, não o estado
    assert!(restored.load_state(&state));
    assert_eq!(restored.bus.rtc.solar_level, 1);
    assert_eq!(restored.bus.read16(0x0800_00C4) & 0x8, 0x8);
    // Estado truncado na extensão é recusado sem tocar a sessão.
    assert!(!restored.load_state(&state[..state.len() - 1]));
    // SOL1 legado da 0.20.7 pública (1 byte de pulsos) também abre.
    let pos = state.windows(4).position(|w| w == b"SOL1").unwrap();
    let mut legado = state[..pos + 4].to_vec();
    legado.push(0x42);
    crate::seal_state(&mut legado, g.bus.rom_fingerprint);
    let mut restored = Gba::new(rom);
    assert!(restored.load_state(&legado));
    assert_eq!(restored.bus.rtc.solar_counter, 0x42);
}

#[test]
fn legacy_state_and_truncated_extension() {
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    let mut state = g.save_state();
    g.cpu.regs[2] = 42;
    assert!(!g.load_state(&state[..state.len() - 1]));
    assert_eq!(g.cpu.regs[2], 42);
    let mut devices = Vec::new();
    g.bus.write_devices(&mut devices);
    state.truncate(state.len() - 16);
    state[..8].copy_from_slice(b"CAPGBA02");
    assert!(!g.load_state(&state[..state.len() - 1]));
    assert_eq!(g.cpu.regs[2], 42);
    assert!(g.load_state(&state));
    state.truncate(state.len() - devices.len());
    state[..8].copy_from_slice(b"CAPGBA01");
    assert!(!g.load_state(&state[..state.len() - 1]));
    assert!(g.load_state(&state));
    assert_eq!(g.cpu.regs[2], 0);
}

#[test]
fn irq_resumes_pending_instruction_in_thumb_and_arm() {
    for thumb in [true, false] {
        let mut g = Gba::new(rom_with(&[0xE12F_FF1E])); // handler: BX LR
        let pc = if thumb { 0x0300_7d1e } else { 0x0300_7d20 };
        g.cpu.regs[15] = pc;
        g.cpu.set_flag(5, thumb);
        let cpsr = g.cpu.cpsr;
        g.bus.write32(0x0300_7ffc, 0x0800_0000);
        g.bus.set_io16(0x200, 1);
        g.bus.set_io16(0x208, 1);
        g.bus.request_irq(1);
        g.cpu.step(&mut g.bus);
        assert_eq!(g.cpu.mode(), MODE_IRQ);
        g.bus.set_io16(0x202, 0);
        for _ in 0..12 {
            g.cpu.step(&mut g.bus);
            if g.cpu.mode() == MODE_SYS { break; }
        }
        assert_eq!(g.cpu.cpsr, cpsr);
        assert_eq!(g.cpu.regs[15], pc);
    }
}

#[test]
fn obj_wins_bg_ties_but_respects_foreground_and_transparency() {
    let mut b = Bus::new(Arc::from(&[][..]));
    b.set_io16(0, 0x1400); // BG2 e OBJ
    b.set_io16(0x0c, 0x0102); // mapa em 0x800, prioridade 2
    b.vram[0] = 0x11;
    b.vram[0x10000] = 0x01; // OBJ opaco no primeiro pixel
    b.palette[2] = 31;
    b.palette[515] = 0x7c;
    for attr in b.oam.chunks_exact_mut(8) { attr[1] = 2; }
    b.oam[1] = 0;
    b.oam[5] = 8; // prioridade 2
    let mut row = [0; WIDTH];
    render_scanline(&mut b, 0, &mut row);
    assert_eq!(row[0], palette_color(&b, 257));
    assert_eq!(row[1], palette_color(&b, 1));
    b.set_io16(0x0c, 0x0101); // BG2 em primeiro plano
    render_scanline(&mut b, 0, &mut row);
    assert_eq!(row[0], palette_color(&b, 1));
}

fn eeprom_transfer(b: &mut Bus, bits: &[u8]) {
    for (i, &bit) in bits.iter().enumerate() {
        b.write16(0x02000000 + 2 * i as u32, bit as u16);
    }
    b.write32(0x040000d4, 0x02000000);
    b.write32(0x040000d8, 0x0d000000);
    b.write16(0x040000dc, bits.len() as u16);
    b.write16(0x040000de, 0x8040);
}

#[test]
fn dma3_eeprom_roundtrip_both_sizes() {
    for (width, block, size) in [(6, 63, 512), (14, 789, 8192)] {
        let mut g = Gba::new(b"EEPROM_V122".to_vec());
        let address: Vec<_> = (0..width).rev().map(|i| ((block >> i) & 1) as u8).collect();
        let mut bits = vec![1, 0];
        bits.extend(&address);
        let payload = 0x123456789abcdef0u64;
        bits.extend((0..64).rev().map(|i| ((payload >> i) & 1) as u8));
        bits.push(0);
        eeprom_transfer(&mut g.bus, &bits);
        assert_eq!(g.save_ram().len(), size);
        assert_eq!(
            &g.save_ram()[block * 8..block * 8 + 8],
            &payload.to_be_bytes()
        );
        let mut other = Gba::new(b"EEPROM_V122".to_vec());
        other.load_save_ram(g.save_ram());
        let mut read = vec![1, 1];
        read.extend(&address);
        read.push(0);
        eeprom_transfer(&mut other.bus, &read);
        for _ in 0..4 {
            assert_eq!(other.bus.read16(0x0d000000), 0);
        }
        let value = (0..64).fold(0u64, |v, _| v << 1 | other.bus.read16(0x0d000000) as u64);
        assert_eq!(value, payload);
        assert_eq!(other.bus.read16(0x0d000000), 1);
        assert!(g.load_state(&other.save_state()));
    }
}

#[test]
fn eeprom_does_not_shadow_rom_or_truncate_legacy_data() {
    let mut b = Bus::new(b"EEPROM_V122".to_vec().into());
    assert!(!b.is_eeprom_addr(0x09000000));
    assert!(!b.is_eeprom_addr(0x0c000000));
    assert_eq!(b.read8(0x0c000000), b'E');
    b.save[777] = 33;
    eeprom_transfer(&mut b, &[1, 1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(b.save[777], 33);
    // ROM >16 MiB com dado real além (tradução expandida): janela
    // em todo 0x0D mesmo assim (0.19.6) — a biblioteca do jogo usa
    // 0x0D000000 e o topo 0x0DFFFF00 continua valendo.
    let mut big = vec![0xFFu8; 0x100_0001];
    big[..11].copy_from_slice(b"EEPROM_V122");
    big[0x100_0000] = 0x42;
    let b = Bus::new(big.into());
    assert!(b.is_eeprom_addr(0x0d000000));
    assert!(b.is_eeprom_addr(0x0dffff00));
}

#[test]
fn cheats_apply_to_work_ram_only() {
    let mut g = Gba::new(rom_with(&[0xeafffffe]));
    assert!(!g.configure_cheats(&["3E000000 0001"]));
    assert!(g.configure_cheats(&["02000018 0000270F", "82000020 1234", "32000025 0033"]));
    g.run_frame();
    assert_eq!(g.bus.read32(0x02000018), 9999);
    assert_eq!(g.bus.read16(0x02000020), 0x1234);
    assert_eq!(g.bus.read8(0x02000025), 0x33);
    assert!(g.configure_cheats(&[]));
    g.bus.write32(0x02000018, 0);
    g.run_frame();
    assert_eq!(g.bus.read32(0x02000018), 0);
}

#[test]
fn prefetch_waitcnt_reduz_sequencial_e_branch_invalida() {
    let mut b = Bus::new(vec![0; 0x1000].into());
    // Sem prefetch: fetch sequencial paga S+S = 4 (WAITCNT zerado)
    b.access_cycles = 0;
    b.fetch32_decoded(0x0800_0000);
    b.fetch32_decoded(0x0800_0004);
    assert_eq!(b.access_cycles, 6 + 4);
    // Com prefetch (bit 14): primeiro paga cheio, sequencial custa 1
    b.write_io16(0x204, 1 << 14);
    b.clear_prefetch();
    b.access_cycles = 0;
    b.fetch32_decoded(0x0800_0000);
    b.fetch32_decoded(0x0800_0004);
    b.fetch32_decoded(0x0800_0008);
    assert_eq!(b.access_cycles, 6 + 1 + 1);
    // Branch pra fora da sequência perde o buffer
    b.access_cycles = 0;
    b.fetch32_decoded(0x0800_0100);
    assert_eq!(b.access_cycles, 6);
    // Dado em ROM invalida o buffer
    b.fetch32_decoded(0x0800_0104);
    b.read32(0x0800_0200);
    b.access_cycles = 0;
    b.fetch32_decoded(0x0800_0108);
    assert_eq!(b.access_cycles, 6, "dado em ROM invalida prefetch");
    // Thumb sequencial também
    b.clear_prefetch();
    b.access_cycles = 0;
    b.fetch16_decoded(0x0800_0000);
    b.fetch16_decoded(0x0800_0002);
    assert_eq!(b.access_cycles, 4 + 1);
}

#[test]
fn prefetch_buffer_encha_e_dma_invalida() {
    // Task 38: buffer de até 8 halfwords enche em ciclos livres.
    let mut b = Bus::new(vec![0; 0x1000].into());
    b.write_io16(0x204, 1 << 14);
    b.fetch32_decoded(0x0800_0000);
    assert_eq!(b.prefetch_halfwords, 1);
    for _ in 0..20 { b.read32(0x0200_0000); } // EWRAM: ciclos livres
    assert_eq!(b.prefetch_halfwords, 8, "teto de 8 halfwords");
    // Salto dentro do buffer ainda custa 1
    b.access_cycles = 0;
    b.fetch32_decoded(0x0800_0008);
    assert_eq!(b.access_cycles, 1);
    b.clear_prefetch();
    assert_eq!(b.prefetch_halfwords, 0);
}

#[test]
fn estado_tim1_preserva_temporizacao_e_antigo_le() {
    // Task 36: TIM1 guarda last_access/prefetch/ciclos; sem ele lê.
    let mut g = Gba::new(vec![0; 0x1000]);
    g.bus.last_access = 0x0800_0040;
    g.bus.prefetch_start = 0x0800_0044;
    g.bus.prefetch_halfwords = 5;
    let state = g.save_state();
    let mut g2 = Gba::new(vec![0; 0x1000]);
    assert!(g2.load_state(&state));
    assert_eq!(g2.bus.prefetch_halfwords, 5);
    assert_eq!(g2.bus.last_access, 0x0800_0040);
}

#[test]
fn fuso_local_dentro_do_intervalo() {
    let off = crate::local_offset_secs();
    assert!((-12 * 3600..=14 * 3600).contains(&off));
    assert_eq!(off % 900, 0, "fuso é múltiplo de 15min");
}

#[test]
fn waitcnt_e_custo_por_regiao() {
    let mut b = Bus::new(vec![0; 0x1000].into());
    // EWRAM 32 bits = 6, IWRAM = 1, VRAM 32 bits = 2
    assert_eq!(b.access_cost(0x0200_0000, 4), 6);
    assert_eq!(b.access_cost(0x0300_0000, 4), 1);
    assert_eq!(b.access_cost(0x0600_0000, 4), 2);
    // WAITCNT zerado: WS0 first=4, second=2; 32 bits = 4+2
    b.last_access = 0;
    assert_eq!(b.access_cost(0x0800_0000, 4), 6);
    b.last_access = 0x0800_0000;
    assert_eq!(b.access_cost(0x0800_0004, 4), 4, "sequencial paga S+S");
    // WAITCNT WS0 first=2 (bits 2-3 = 2), second=1 (bit 4)
    b.write_io16(0x204, 0b1_10_00);
    b.last_access = 0;
    assert_eq!(b.access_cost(0x0800_0000, 2), 2);
    b.last_access = 0x0800_0000;
    assert_eq!(b.access_cost(0x0800_0002, 2), 1);
    // SRAM bits 0-1 = 3 -> 8
    b.write_io16(0x204, 3);
    assert_eq!(b.access_cost(0x0E00_0000, 1), 8);
}

#[test]
fn dma_ocupa_o_barramento_e_atrasa_a_cpu() {
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    // DMA3 imediato: 16 halfwords IWRAM -> IWRAM
    g.bus.write32(0x0400_00D4, 0x0300_0000);
    g.bus.write32(0x0400_00D8, 0x0300_0100);
    g.bus.write16(0x0400_00DC, 16);
    g.bus.write16(0x0400_00DE, 0x8000);
    assert!(g.bus.dma_cycles >= 16 * 2 + 2, "dma_cycles={}", g.bus.dma_cycles);
    let cycles = g.cpu.step(&mut g.bus);
    assert!(cycles > 30, "passo da CPU inclui a espera do DMA: {cycles}");
    assert_eq!(g.bus.dma_cycles, 0);
}

#[test]
fn limite_de_obj_por_scanline() {
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    g.bus.set_io16(0x000, 0x1000); // OBJ ligado, modo 0
    g.bus.write16(0x0500_0202, 0x001F); // paleta OBJ 1 = vermelho
    g.bus.write16(0x0500_0222, 0x03E0); // paleta OBJ 2 = verde
    // 128 sprites 64x64 na linha 0, prioridade 3 (atrás). O 19º
    // (índice 18) tem prioridade 0 e paleta verde: com orçamento de
    // 1210 ciclos e 64 por sprite cabem 18, então ele NÃO desenha.
    for i in 0..128usize {
        let off = i * 8;
        g.bus.oam[off..off + 2].copy_from_slice(&0x0000u16.to_le_bytes()); // quadrado, y=0
        g.bus.oam[off + 2..off + 4].copy_from_slice(&0xC000u16.to_le_bytes());
        let attr2: u16 = if i == 18 { 0x2000 } else { 0x0C00 };
        g.bus.oam[off + 4..off + 6].copy_from_slice(&attr2.to_le_bytes());
    }
    for i in 0..0x8000 {
        g.bus.vram[0x1_0000 + i] = 0x11;
    }
    let mut fb = vec![0u32; WIDTH * HEIGHT];
    render_scanline(&mut g.bus, 0, &mut fb);
    assert_eq!(fb[0], 0xFF_0000, "vermelho dos primeiros; verde estourou o orçamento");
    assert_eq!(fb[63], 0xFF_0000);
}

#[test]
fn janela_escondendo_topo_preserva_segundo_pro_blending() {
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    // Modo 0, BG0 + BG1 + WIN0; BG0 prioridade 0 (topo), BG1 prioridade 1
    g.bus.set_io16(0x000, 0x2300);
    g.bus.set_io16(0x008, 0x0200); // BG0 prio 0, char 0, screen 2
    g.bus.set_io16(0x00A, 0x0301); // BG1 prio 1, screen base 3 (0x1800)
    // WIN0 cobre tudo; dentro dela só BG1 + blending
    g.bus.set_io16(0x040, 0x00F0);
    g.bus.set_io16(0x044, 0x00A0);
    g.bus.set_io16(0x048, 0x0022); // WIN0: BG1 + efeito
    g.bus.set_io16(0x04A, 0x003F);
    // Blending alpha: BG1 alvo1, backdrop alvo2
    g.bus.set_io16(0x050, 0x2042);
    g.bus.set_io16(0x052, 0x0808);
    // Paletas: backdrop preto, BG0 vermelho, BG1 verde (índice 1)
    g.bus.write16(0x0500_0000, 0x0000);
    g.bus.write16(0x0500_0002, 0x001F);
    // BG1 usa paleta 0 também; diferencia pelo tile: BG1 tile índice 2
    g.bus.write16(0x0500_0004, 0x03E0);
    // Tiles: tile0 todo índice1, tile1 todo índice2
    for i in 0..32 {
        g.bus.vram[i] = 0x11;
        g.bus.vram[32 + i] = 0x22;
    }
    // Screen BG0 (0x1000): tile0; BG1 (0x1800): tile1
    for i in 0..32 {
        g.bus.vram[0x1000 + i * 2] = 0;
        g.bus.vram[0x1000 + i * 2 + 1] = 0;
        g.bus.vram[0x1800 + i * 2] = 1;
        g.bus.vram[0x1800 + i * 2 + 1] = 0;
    }
    let mut fb = vec![0u32; WIDTH * HEIGHT];
    render_scanline(&mut g.bus, 0, &mut fb);
    // BG0 escondido pela janela; BG1 verde misturado 8/16 com backdrop
    // preto = verde médio, não preto puro nem verde puro.
    let px = fb[0];
    assert_eq!(px >> 16, 0, "sem vermelho do BG0 escondido: {px:06x}");
    let green = (px >> 8) & 0xFF;
    assert!(green > 60 && green < 200, "blending com backdrop: {px:06x}");
}


#[test]
fn blend_sem_janela_usa_caminho_rapido_sem_mudar_imagem() {
    // Logs R36S 19/12: blending sem janela caía no compositor de 6
    // vagas. Alpha precisa topo+segundo (N=2), brilho só o topo
    // (N=1) e janela com ctrl 0x3F equivale a sem janela.
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    g.bus.set_io16(0x000, 0x0300); // BG0+BG1, modo 0, sem janela
    g.bus.set_io16(0x008, 0x0200); // BG0 prio 0, screen 2
    g.bus.set_io16(0x00A, 0x0301); // BG1 prio 1, screen 3
    for i in 0..32 { g.bus.vram[i] = 0x11; g.bus.vram[32 + i] = 0x22; }
    for i in 0..32 {
        g.bus.vram[0x1000 + i * 2] = 0;
        g.bus.vram[0x1800 + i * 2] = 1;
    }
    g.bus.write16(0x0500_0000, 0x0000);
    g.bus.write16(0x0500_0002, 0x001F); // BG0 vermelho
    g.bus.write16(0x0500_0004, 0x03E0); // BG1 verde
    // Alpha 8/8: BG0 alvo1, BG1 alvo2 -> amarelo médio.
    g.bus.set_io16(0x050, 0x0241);
    g.bus.set_io16(0x052, 0x0808);
    let mut fb = vec![0u32; WIDTH * HEIGHT];
    render_scanline(&mut g.bus, 0, &mut fb);
    let (r, gr) = (fb[0] >> 16, (fb[0] >> 8) & 0xFF);
    assert!(r > 100 && r < 160 && gr > 100 && gr < 160, "alpha: {:06x}", fb[0]);
    // Janela ligada mas ctrl 0x3F dentro/fora: mesma imagem.
    g.bus.set_io16(0x000, 0x2300);
    g.bus.set_io16(0x040, 0x00F0);
    g.bus.set_io16(0x044, 0x00A0);
    g.bus.set_io16(0x048, 0x003F);
    g.bus.set_io16(0x04A, 0x003F);
    let mut fb2 = vec![0u32; WIDTH * HEIGHT];
    render_scanline(&mut g.bus, 0, &mut fb2);
    assert_eq!(fb[0], fb2[0]);
    // Brilho modo 2, evy 16, BG0 alvo1: vermelho -> branco.
    g.bus.set_io16(0x000, 0x0300);
    g.bus.set_io16(0x050, 0x0081);
    g.bus.set_io16(0x054, 16);
    render_scanline(&mut g.bus, 0, &mut fb);
    assert_eq!(fb[0], 0xFF_FFFF, "brilho: {:06x}", fb[0]);
}

#[test]
fn janela_dialogo_atras_de_obj_e_dois_bgs_nao_some() {
    // Cenário tipo Harry Potter: personagens (OBJ prio 0) e dois BGs
    // de cena (prio 1 e 2) na frente da caixa de diálogo (BG0 prio 3);
    // a WIN0 cobre a caixa e dentro dela só o BG0 é visível. Guardar
    // só 3 camadas descartava o diálogo antes do filtro da janela e
    // sobrava o backdrop atrás dos personagens.
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    g.bus.set_io16(0x000, 0x3700); // BG0+BG1+BG2+OBJ+WIN0, modo 0
    g.bus.set_io16(0x008, 0x0203); // BG0 diálogo: screen 2, prio 3
    g.bus.set_io16(0x00A, 0x0301); // BG1 cena: screen 3, prio 1
    g.bus.set_io16(0x00C, 0x0402); // BG2 cena: screen 4, prio 2
    g.bus.set_io16(0x040, 0x00F0); // WIN0 x 0..240
    g.bus.set_io16(0x044, 0x00A0); // WIN0 y 0..160
    g.bus.set_io16(0x048, 0x0001); // dentro da WIN0 só BG0
    g.bus.set_io16(0x04A, 0x003F); // fora, tudo
    // Tile 0 todo índice 1; cada BG usa uma paleta/cor própria.
    for i in 0..32 { g.bus.vram[i] = 0x11; }
    for (screen, palette) in [(0x1000usize, 1u16), (0x1800, 2), (0x2000, 3)] {
        for i in 0..32 {
            let entry = palette << 12;
            g.bus.vram[screen + i * 2..screen + i * 2 + 2]
                .copy_from_slice(&entry.to_le_bytes());
        }
    }
    g.bus.write16(0x0500_0000, 0x0000); // backdrop preto
    g.bus.write16(0x0500_0022, 0x001F); // paleta 1 idx 1: vermelho (diálogo)
    g.bus.write16(0x0500_0042, 0x03E0); // paleta 2 idx 1: verde
    g.bus.write16(0x0500_0062, 0x7C00); // paleta 3 idx 1: azul
    // Dois OBJ sobrepostos prio 0 (personagem composto): OBJ é uma
    // camada só, não pode ocupar duas vagas do compositor.
    for attr in g.bus.oam.chunks_exact_mut(8) { attr[1] = 2; } // desativados
    for i in 0..2 {
        g.bus.oam[i * 8 + 1] = 0; // y=0, quadrado 8x8
        g.bus.oam[i * 8 + 5] = 0; // prio 0, paleta 0, tile 0
    }
    for i in 0..32 { g.bus.vram[0x1_0000 + i] = 0x11; }
    g.bus.write16(0x0500_0202, 0x7FFF); // OBJ branco
    let mut fb = vec![0u32; WIDTH * HEIGHT];
    render_scanline(&mut g.bus, 0, &mut fb);
    assert_eq!(fb[0], 0xFF_0000, "diálogo visível dentro da janela: {:06x}", fb[0]);
    // 0.19.5: com WINOBJ + OBJ de janela (mode 2) vale o caminho
    // completo N=6; sem ele, o filtrado N=2 acima. Mesmo resultado:
    // dentro da janela do OBJ só BG0 (diálogo) é visível.
    g.bus.set_io16(0x000, 0xB700); // + WINOBJ
    g.bus.set_io16(0x04A, 0x013F); // WINOUT tudo; WINOBJ só BG0
    g.bus.oam[1] = 0x08; // OBJ0 mode 2 (janela), y=0
    g.bus.obj_list_dirty = true;
    render_scanline(&mut g.bus, 0, &mut fb);
    assert_eq!(fb[0], 0xFF_0000, "diálogo via WINOBJ/N=6: {:06x}", fb[0]);
}

#[test]
fn obj_bucket_por_linha_e_mosaico_renderizam() {
    // Item 6: OBJ agrupado por scanline; mosaico fica em lista à
    // parte mesclada por OAM. Último OBJ da OAM na linha 0 e um
    // com mosaico têm que aparecer igual à varredura completa.
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    g.bus.set_io16(0x000, 0x1000); // só OBJ
    g.bus.set_io16(0x04C, 0x3300); // mosaico OBJ 4x4
    for attr in g.bus.oam.chunks_exact_mut(8) { attr[1] = 2; }
    for i in 0..32 { g.bus.vram[0x1_0000 + i] = 0x11; }
    g.bus.write16(0x0500_0202, 0x001F); // OBJ vermelho
    // OBJ 127 comum em (16,0); OBJ 0 com mosaico em (0,0)
    g.bus.oam[127 * 8 + 1] = 0;
    g.bus.oam[127 * 8 + 2] = 16;
    g.bus.oam[127 * 8 + 5] = 0;
    g.bus.oam[0] = 0;
    g.bus.oam[1] = 0x10; // mosaico
    g.bus.oam[2] = 0;
    g.bus.oam[5] = 0;
    g.bus.obj_list_dirty = true;
    let mut fb = vec![0u32; WIDTH * HEIGHT];
    render_scanline(&mut g.bus, 0, &mut fb);
    assert_eq!(fb[0], 0xFF_0000, "OBJ mosaico: {:06x}", fb[0]);
    assert_eq!(fb[16], 0xFF_0000, "OBJ bucket linha 0: {:06x}", fb[16]);
    assert_eq!(fb[8], g.bus.palette_cache[0], "sem OBJ no meio");
}

#[test]
fn icache_invalida_quando_ram_muda() {
    // Tasks 44/48: código em IWRAM cacheado não pode executar a
    // versão velha depois de escrita na mesma sub-região; escrita
    // em outra sub-região (pilha) não derruba o cache.
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    // MOV R0,#1 ; B .  em IWRAM 0x03000000
    g.bus.write32(0x0300_0000, 0xE3A0_0001);
    g.bus.write32(0x0300_0004, 0xEAFF_FFFE);
    g.cpu.regs[15] = 0x0300_0000;
    g.cpu.step(&mut g.bus);
    assert_eq!(g.cpu.regs[0], 1);
    // Pilha no topo da IWRAM: não invalida a sub-região do código.
    g.bus.write32(0x0300_7F00, 0xDEAD_BEEF);
    assert_eq!(g.bus.fetch32_decoded(0x0300_0000).0, 0xE3A0_0001);
    // Reescreve a instrução: MOV R0,#2 — tem que valer na hora.
    g.bus.write32(0x0300_0000, 0xE3A0_0002);
    g.cpu.regs[15] = 0x0300_0000;
    g.cpu.step(&mut g.bus);
    assert_eq!(g.cpu.regs[0], 2);
}

#[test]
fn idle_loop_pula_ciclos_e_acorda_com_timer() {
    // Task 45: B . consome o bloco de espera de uma vez, mas o
    // overflow de timer continua disparando IRQ no prazo.
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    let cycles = g.cpu.step(&mut g.bus);
    assert!(cycles >= 100, "idle skip curto demais: {cycles}");
    assert_eq!(g.cpu.regs[15], 0x0800_0000);
    // Timer 0 com overflow em 16 ciclos + IRQ habilitada.
    g.bus.write_io16(0x100, 0xFFF0);
    g.bus.write_io16(0x102, 0x00C0);
    g.bus.write_io16(0x200, 0x0008);
    g.bus.write_io16(0x208, 1);
    let mut steps = 0;
    while g.cpu.regs[15] == 0x0800_0000 && steps < 10 {
        g.cpu.step(&mut g.bus);
        steps += 1;
    }
    assert!(steps < 10, "IRQ de timer não acordou o idle loop");
    assert_eq!(g.cpu.mode(), MODE_IRQ);
}

#[test]
fn waitcnt_cache_atualiza_na_escrita() {
    // Task 46: custo muda imediatamente após escrever WAITCNT.
    let mut b = Bus::new(vec![0u8; 0x8000].into());
    b.last_access = 0;
    let slow = b.access_cost(0x0800_0000, 2);
    b.write_io16(0x204, 0b1_10_00); // WS0 first=2, seq=1
    b.last_access = 0;
    assert!(b.access_cost(0x0800_0000, 2) < slow);
    assert!(!b.prefetch_on);
    b.write_io16(0x204, 1 << 14);
    assert!(b.prefetch_on);
}

#[test]
fn copy_block_equivale_ao_laco() {
    // Task 49: bloco ROM->VRAM e fill fixo produzem o mesmo que
    // read/write elemento a elemento, inclusive cobrança.
    let mut rom = vec![0u8; 0x8000];
    for i in 0..256 {
        rom[0x100 + i] = i as u8;
    }
    let mut fast = Bus::new(rom.clone().into());
    let mut slow = Bus::new(rom.into());
    assert!(fast.copy_block(0x0800_0100, 0x0600_0000, 64, 4, false));
    for i in 0..64u32 {
        let v = slow.read32(0x0800_0100 + i * 4);
        slow.write32(0x0600_0000 + i * 4, v);
    }
    assert_eq!(&fast.vram[..256], &slow.vram[..256]);
    assert_eq!(fast.access_cycles, slow.access_cycles);
    assert_eq!(fast.last_access, slow.last_access);
    // Fill fixo em IWRAM.
    fast.write32(0x0300_0000, 0xAABB_CCDD);
    assert!(fast.copy_block(0x0300_0000, 0x0300_1000, 16, 4, true));
    assert!(fast.iwram[0x1000..0x1040].chunks_exact(4)
        .all(|c| c == [0xDD, 0xCC, 0xBB, 0xAA]));
    // Overlap e destino IO caem pro laço clássico.
    assert!(!fast.copy_block(0x0300_1000, 0x0300_1004, 16, 4, false));
    assert!(!fast.copy_block(0x0800_0100, 0x0400_0000, 4, 4, false));
}

#[test]
fn obj_list_reparseia_so_quando_oam_muda() {
    // Task 50: lista cacheada, dirty só com escrita em OAM.
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    g.bus.set_io16(0x000, 0x1000); // OBJ ligado, modo 0
    let mut fb = vec![0u32; WIDTH * HEIGHT];
    render_scanline(&mut g.bus, 0, &mut fb);
    assert!(!g.bus.obj_list_dirty);
    let n = g.bus.obj_list.len();
    render_scanline(&mut g.bus, 1, &mut fb);
    assert_eq!(g.bus.obj_list.len(), n);
    g.bus.write16(0x0700_0000, 0x0000);
    assert!(g.bus.obj_list_dirty);
}

#[test]
fn profiler_contadores_cpu_bus_irq() {
    // Tasks 51/52: desligado não conta; ligado separa ciclos de
    // barramento e entradas de IRQ.
    let mut g = Gba::new(rom_with(&[0xE280_0001, 0xEAFF_FFFD]));
    g.run_frame();
    assert_eq!(g.bus.profile.total_cycles, 0);
    g.bus.profile.enabled = true;
    g.bus.profile.reset();
    g.run_frame();
    assert!(g.bus.profile.total_cycles > 0);
    assert!(g.bus.profile.bus_cycles > 0);
    assert!(g.bus.profile.bus_accesses > 0);
    assert!(g.bus.profile.instructions > 0);
}

#[test]
fn trace_does_not_change_execution() {
    for thumb in [false, true] {
        let rom = if thumb {
            rom_with(&[0xe7fd_3001]) // ADD R0,1; B início
        } else {
            rom_with(&[0xe280_0001, 0xeaff_fffd])
        };
        for wait in [0, 0x4000] {
            let mut normal = Gba::new(rom.clone());
            let mut traced = Gba::new(rom.clone());
            traced.set_trace(true);
            for g in [&mut normal, &mut traced] {
                g.cpu.set_flag(5, thumb);
                g.bus.write_io16(0x204, wait);
                g.run_frame();
            }
            assert_eq!(traced.cpu.trace.len(), 256);
            assert!(normal.save_state() == traced.save_state());
            assert!(normal.framebuffer() == traced.framebuffer());
            assert!(normal.take_audio() == traced.take_audio());
        }
    }
}

#[test]
fn minish_cap_rom_expandida_eeprom_8k_na_janela_original() {
    // Zelda Minish Cap BR: BZMP, EEPROM_V124 8 KiB, ROM traduzida
    // expandida pra 32 MiB com dado real além de 16 MiB. A biblioteca
    // do jogo usa 0x0D000000 (cartucho original de 16 MiB); se a
    // janela EEPROM sumir dali, o jogo lê lixo ("arquivo 2
    // corrompido") e não salva. Override por código fixa tipo,
    // tamanho e janela.
    let mut rom = vec![0xFFu8; 0x200_0000];
    rom[0xAC..0xB0].copy_from_slice(b"BZMP");
    rom[0x1000..0x1000 + 11].copy_from_slice(b"EEPROM_V124");
    rom[0x100_0000] = 0x42; // dado real além de 16 MiB
    let mut g = Gba::new(rom);
    assert_eq!(g.bus.save_kind, SaveKind::Eeprom);
    assert!(g.bus.is_eeprom_addr(0x0D00_0000));
    assert_eq!(g.save_ram().len(), 8192);
    // .sav antigo de 512 B é aproveitado como prefixo, sem encolher.
    let mut old = vec![0xFFu8; 512];
    old[..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    g.load_save_ram(&old);
    assert_eq!(g.save_ram().len(), 8192);
    assert_eq!(&g.save_ram()[..8], &[1, 2, 3, 4, 5, 6, 7, 8]);
    // Escrita+leitura DMA 81/17 num bloco alto, como o jogo faz.
    let block = 900usize;
    let address: Vec<_> = (0..14).rev().map(|i| ((block >> i) & 1) as u8).collect();
    let payload = 0x5A4C_4441_4D49_4E49u64; // "ZLDA MINI"
    let mut bits = vec![1, 0];
    bits.extend(&address);
    bits.extend((0..64).rev().map(|i| ((payload >> i) & 1) as u8));
    bits.push(0);
    eeprom_transfer(&mut g.bus, &bits);
    assert_eq!(g.save_ram().len(), 8192);
    assert_eq!(&g.save_ram()[block * 8..block * 8 + 8], &payload.to_be_bytes());
    let mut read = vec![1, 1];
    read.extend(&address);
    read.push(0);
    eeprom_transfer(&mut g.bus, &read);
    for _ in 0..4 {
        assert_eq!(g.bus.read16(0x0D00_0000), 0);
    }
    let value = (0..64).fold(0u64, |v, _| v << 1 | g.bus.read16(0x0D00_0000) as u64);
    assert_eq!(value, payload);
    // Sonda curta de 9 bits não encolhe o chip conhecido.
    eeprom_transfer(&mut g.bus, &[1, 1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(g.save_ram().len(), 8192);
    assert_eq!(&g.save_ram()[block * 8..block * 8 + 8], &payload.to_be_bytes());
}

#[test]
fn zelda_alttp_sem_string_eeprom_e_autodeteccao_dma() {
    // A Link to the Past BR: código AZL, EEPROM 8 KiB, tradução
    // sem a string EEPROM_V e ROM expandida — override por código.
    let mut rom = vec![0xFFu8; 0x200_0000];
    rom[0xAC..0xB0].copy_from_slice(b"AZLP");
    rom[0x100_0000] = 0x42;
    let g = Gba::new(rom);
    assert_eq!(g.bus.save_kind, SaveKind::Eeprom);
    assert_eq!(g.save_ram().len(), 8192);
    assert!(g.bus.is_eeprom_addr(0x0D00_0000));
    // Sem código conhecido nem string: DMA3 com assinatura EEPROM
    // promove SRAM->EEPROM e a escrita entra no save.
    let mut g = Gba::new(vec![0xFFu8; 0x8000]);
    assert_eq!(g.bus.save_kind, SaveKind::Sram);
    let block = 100usize;
    let mut bits = vec![1, 0];
    bits.extend((0..14).rev().map(|i| ((block >> i) & 1) as u8));
    bits.extend((0..64).rev().map(|i| ((0x5A4C_4441_414C_5450u64 >> i) & 1) as u8));
    bits.push(0);
    eeprom_transfer(&mut g.bus, &bits);
    assert_eq!(g.bus.save_kind, SaveKind::Eeprom);
    assert_eq!(g.save_ram().len(), 8192);
    assert_eq!(&g.save_ram()[block * 8..block * 8 + 8], b"ZLDAALTP".as_slice());
}

#[test]
fn eeprom_rom_preenchida_alem_de_16mib_mantem_janela() {
    // Dump preenchido com 0xFF além de 16 MiB não é ROM de 32 MiB:
    // a janela EEPROM continua em todo 0x0D.
    let mut rom = vec![0xFFu8; 0x200_0000];
    rom[0x1000..0x1000 + 11].copy_from_slice(b"EEPROM_V122");
    let b = Bus::new(rom.into());
    assert!(b.is_eeprom_addr(0x0D00_0000));
    // Com dado real além de 16 MiB (tradução expandida) idem.
    let mut rom = vec![0xFFu8; 0x200_0000];
    rom[0x1000..0x1000 + 11].copy_from_slice(b"EEPROM_V122");
    rom[0x100_0000] = 0x42;
    let b = Bus::new(rom.into());
    assert!(b.is_eeprom_addr(0x0D00_0000));
    assert!(b.is_eeprom_addr(0x0DFF_FF00));
}

#[test]
fn sombra_semitransparente_nao_pinta_sobre_personagem() {
    // Harry Potter (feedback 0.19.5): sombra sobrando embaixo de
    // cada personagem. Entre OBJs manda o índice de OAM, não o bit
    // de prioridade (OBJ x BG): personagem OBJ0 prio 1 opaco,
    // sombra OBJ1 semitransparente prio 0 — a sombra NÃO pode
    // substituir o personagem nem misturar por cima dele.
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    g.bus.set_io16(0x000, 0x1100); // BG0 + OBJ
    g.bus.set_io16(0x008, 0x0202); // BG0 chão prio 2, screen 2
    g.bus.set_io16(0x050, 0x0100); // 2o alvo: BG0
    g.bus.set_io16(0x052, 0x0808); // EVA/EVB 8/8
    for i in 0..32 { g.bus.vram[i] = 0x11; } // BG tile0 idx1
    g.bus.write16(0x0500_0002, 0x03E0); // BG verde
    for i in 0..32 { g.bus.vram[0x1_0000 + i] = 0x11; } // OBJ tile0 idx1
    for i in 0..32 { g.bus.vram[0x1_0020 + i] = 0x22; } // OBJ tile1 idx2
    g.bus.write16(0x0500_0202, 0x001F); // OBJ idx1 vermelho
    g.bus.write16(0x0500_0204, 0x0000); // OBJ idx2 preto (sombra)
    for attr in g.bus.oam.chunks_exact_mut(8) { attr[1] = 2; }
    // OBJ0 personagem: y=0, tile0, prio 1
    g.bus.oam[1] = 0;
    g.bus.oam[5] = 0x04;
    // OBJ1 sombra: y=0, mode 1 (semitransparente), tile1, prio 0
    g.bus.oam[8 + 1] = 0x04;
    g.bus.oam[8 + 4] = 1;
    g.bus.oam[8 + 5] = 0;
    g.bus.obj_list_dirty = true;
    let mut fb = vec![0u32; WIDTH * HEIGHT];
    render_scanline(&mut g.bus, 0, &mut fb);
    assert_eq!(fb[0], 0xFF_0000, "personagem opaco vence a sombra: {:06x}", fb[0]);
    // Invertendo a ordem de OAM (sombra primeiro), ela é o top-most
    // OBJ e mistura com o chão: verde escuro, sem vermelho.
    g.bus.oam.swap(0, 8);
    g.bus.oam.swap(1, 9);
    g.bus.oam.swap(4, 12);
    g.bus.oam.swap(5, 13);
    g.bus.obj_list_dirty = true;
    render_scanline(&mut g.bus, 0, &mut fb);
    assert_eq!(fb[0] >> 16, 0, "sombra primeiro mistura: {:06x}", fb[0]);
    let green = (fb[0] >> 8) & 0xFF;
    assert!(green > 60 && green < 200, "sombra misturada: {:06x}", fb[0]);
}

#[test]
fn fifo_directsound_tem_teto_de_32_bytes() {
    // FIFO de hardware: 32 bytes. Escrita direta repetida com o
    // timer parado não pode crescer sem teto.
    let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
    for _ in 0..100 {
        g.bus.write16(0x0400_00A0, 0x1234);
        g.bus.write16(0x0400_00A4, 0x1234);
    }
    assert_eq!(g.bus.fifo[0].len(), 32);
    assert_eq!(g.bus.fifo[1].len(), 32);
}

#[test]
fn zelda_e_boktai_dma3_le_save_apos_reinicio_com_preenchimento_alto() {
    for code in [b"AZLE", b"BZME", b"BZMP", b"U3IE"] {
        let mut rom = vec![0xff; 512];
        rom[0xac..0xb0].copy_from_slice(code);
        let mut game = Gba::new(rom.clone());
        let payload = 0xdec0_1234_abcd_0001u64;
        let mut write = vec![1, 0];
        write.extend([0; 4]);
        write.extend([1; 10]); // último bloco de 8 bytes
        write.extend((0..64).rev().map(|i| ((payload >> i) & 1) as u8));
        write.push(0);
        eeprom_transfer(&mut game.bus, &write);
        let mut restart = Gba::new(rom);
        restart.load_save_ram(game.save_ram());
        let b = &mut restart.bus;
        let mut read = [1; 17];
        read[2..6].fill(0);
        eeprom_transfer(b, &read);
        b.write32(0x040000d4, 0x0d000000);
        b.write32(0x040000d8, 0x02001000);
        b.write32(0x040000dc, 0x80000044);
        let value = (4..68).fold(0u64, |v, i| v << 1 | b.read16(0x02001000 + i * 2) as u64);
        assert_eq!(value, payload);
        // A tolerância na leitura não autoriza gravar comandos malformados.
        write[16] ^= 1;
        write[80] = 1;
        eeprom_transfer(b, &write);
        assert_eq!(restart.save_ram(), game.save_ram());
    }
}

#[cfg(feature = "dev-tools")]
#[test]
fn polling_apenas_pc_repetido_sem_escrita_e_sem_saltar_ciclos() {
    let mut b = Bus::new(rom_with(&[0xeaff_fffe]).into());
    b.profile.enabled = true;
    for (i, addr) in [0x04000004, 0x04000006, 0x04000202, 0x03000010].into_iter().enumerate() {
        b.current_pc = 0x08000100;
        b.read16(addr);
        b.profile.instructions += 3;
        b.profile.total_cycles += 12;
        b.read16(addr);
        assert_eq!(b.profile.poll_cycles[i], 12);
        assert_eq!(b.profile.poll_pc[i], 0x08000100);
        b.write8(0x03000000, 1);
        b.profile.instructions += 4;
        b.profile.total_cycles += 20;
        b.read16(addr);
        b.current_pc += 2;
        b.profile.instructions += 1;
        b.profile.total_cycles += 1;
        b.read16(addr);
        assert_eq!(b.profile.poll_cycles[i], 12);
    }
    b.profile.reset();
    assert_eq!(b.profile.poll_cycles, [0; 4]);
}

#[cfg(feature = "bus-agrupado")]
#[test]
fn bus_prazos_e_waitcnt_na_primeira_linha() {
    assert_eq!(std::mem::align_of::<Bus>(), 64);
    assert!(std::mem::offset_of!(Bus, rom_half_cost) + 24 <= 64);
    assert_eq!(std::mem::offset_of!(Bus, profile), 64);
}

#[test]
fn estado_reconstroi_paginas_rom_waitcnt_e_irq() {
    let mut g = Gba::new(rom_with(&[0x12345678]));
    g.bus.write_io16(0x204, 0x4014);
    g.bus.set_io16(0x200, 1);
    g.bus.set_io16(0x202, 1);
    g.bus.set_io16(0x208, 1);
    let state = g.save_state();
    g.bus.write_io16(0x204, 0);
    for _ in 0..2 {
        assert!(g.load_state(&state));
        assert!(g.bus.irq_pending_cached && g.bus.prefetch_on);
        assert_eq!(g.bus.rom_half_cost[0], [3, 1]);
        for r in 8..=12 {
            assert_eq!(g.bus.read_pages[r].ptr, g.bus.rom.as_ptr() as usize);
        }
        assert_eq!(g.bus.read8(0x08000001), 0x56);
        assert_eq!(g.bus.read16(0x0a000002), 0x1234);
        assert_eq!(g.bus.read32(0x0c000000), 0x12345678);
    }
}

#[test]
fn rtc_excesso_de_pulsos_aguarda_novo_cs() {
    let mut b = rtc_bus();
    for (cmd, n) in [(0x63, 1), (0x65, 7), (0x67, 3), (0x69, 2)] {
        rtc_cmd(&mut b, cmd);
        for _ in 0..n { rtc_recv_byte(&mut b); }
        for _ in 0..40 { assert_eq!(rtc_recv_byte(&mut b), 0); }
        assert_eq!(b.rtc.bit_count, n * 8);
    }
    rtc_cmd(&mut b, 0x62);
    rtc_send_byte(&mut b, 6);
    for _ in 0..40 { rtc_send_byte(&mut b, 0xff); }
    assert_eq!(b.rtc.in_bytes, [6]);
    rtc_cmd(&mut b, 0x63);
    assert_eq!(rtc_recv_byte(&mut b), 6);
}

#[test]
fn rtc_retomada_em_cada_borda() {
    let mut g = Gba::new(rtc_bus().rom.to_vec());
    g.bus.write16(0x080000c8, 1);
    let date = [0x26, 0x12, 0x15, 0x02, 0x20, 0x40, 0x30];
    for cmd in [0x64u8, 0x65, 0x63] {
        g.bus.rtc.write_data(0);
        let mut out = [0u8; 7];
        let count = if cmd == 0x63 { 16 } else { 64 };
        for i in 0..count {
            let v = if i < 8 { cmd } else if cmd == 0x64 { date[i / 8 - 1] } else { 0 };
            let low = 4 | (((v >> (i % 8)) & 1) as u16) << 1;
            for level in [low, low | 1] {
                g.bus.rtc.write_data(level);
                let state = g.save_state();
                let bit = g.bus.rtc.sio_out;
                assert!(g.load_state(&state));
                assert_eq!(g.bus.rtc.sio_out, bit);
                // Repetir o mesmo nível não pode produzir outra borda.
                g.bus.rtc.write_data(level);
                assert!(state == g.save_state());
            }
            if i >= 8 && g.bus.rtc.sio_out {
                out[i / 8 - 1] |= 1 << (i % 8);
            }
            if cmd == 0x65 && i == 8 {
                // O retorno serial é a foto do início da leitura.
                g.bus.rtc.advance_second();
            }
        }
        match cmd {
            0x64 => assert_eq!(g.bus.rtc.datetime, [26, 12, 15, 2, 20, 40, 30]),
            0x65 => assert_eq!(out, date),
            _ => assert_eq!(out[0], 2),
        }
    }
}

#[test]
fn rtc_estado_antigo_e_extensao_invalida() {
    let mut g = Gba::new(rtc_bus().rom.to_vec());
    g.bus.write16(0x080000c8, 1);
    rtc_cmd(&mut g.bus, 0x63);
    let state = g.save_state();
    let offset = state.windows(4).rposition(|w| w == b"RTC2").unwrap();
    let seal = |mut body: Vec<u8>, id| {
        crate::seal_state(&mut body, id);
        body
    };
    let id = g.bus.rom_fingerprint;
    for index in [4, 6, 7, 8] {
        let mut body = state[..state.len() - 16].to_vec();
        body[offset + index] = 0xff;
        assert!(!g.load_state(&seal(body, id)));
        assert!(state == g.save_state());
    }
    assert!(!g.load_state(&seal(state[..state.len() - 17].to_vec(), id)));
    assert!(state == g.save_state());
    // RTC1 com e sem TIM1 não conhece os bits que já foram enviados.
    for end in [offset, offset - 24] {
        assert!(g.load_state(&seal(state[..end].to_vec(), id)));
        rtc_cmd(&mut g.bus, 0x63);
        assert_eq!(rtc_recv_byte(&mut g.bus), 2);
    }
}

#[cfg(feature = "dev-tools")]
#[test]
fn rtc_epoca_fixa_somente_no_boot_do_benchmark() {
    let mut g = Gba::benchmark_boot(rtc_bus().rom);
    assert_eq!(g.bus.rtc.datetime, [0, 1, 1, 6, 0, 0, 0]);
    g.bus.rtc.tick(CPU_HZ as u32);
    let state = g.save_state();
    let mut other = Gba::new_arc(g.bus.rom.clone());
    assert!(other.load_state(&state));
    assert_eq!(other.bus.rtc.datetime, [0, 1, 1, 6, 0, 0, 1]);
}

#[test]
fn bios_copy_aligns_thumb_source_and_destination() {
    let mut rom = rom_with(&[]);
    for i in 0..64 {
        rom[0x100 + i] = (i + 1) as u8;
    }
    let mut g = Gba::new(rom);
    for (swi, width, count) in [(0x0b, 2usize, 5usize), (0x0b, 4, 5), (0x0c, 4, 8)] {
        for fixed in [false, true] {
            g.bus.iwram[..40].fill(0xcc);
            let ctrl = count as u32 | ((fixed as u32) << 24) | (((width == 4) as u32) << 26);
            g.cpu.regs[..3].copy_from_slice(&[0x0800_0101, 0x0300_0000 + width as u32 - 1, ctrl]);
            g.cpu.handle_swi(&mut g.bus, swi, 0x0800_0000);
            for i in 0..width * count {
                let offset = if fixed { i % width } else { i };
                assert_eq!(g.bus.iwram[i], (offset + 1) as u8);
            }
            assert_eq!(g.bus.iwram[width * count], 0xcc);
        }
    }
}

#[test]
fn halt_respects_hblank_and_preserves_dma_and_irq() {
    let mut g = Gba::new(rom_with(&[]));
    g.bus.halted = true;
    g.bus.profile.enabled = true;
    let pc = g.cpu.regs[15];
    assert_eq!(g.cpu.step_until(&mut g.bus, 43), 43);
    assert_eq!(g.cpu.regs[15], pc);
    assert_eq!(g.bus.profile.total_cycles, 43);
    // Sem timer armado, o HALT pula o orçamento inteiro (teto 512),
    // sem passar do overflow quando há timer.
    assert_eq!(g.cpu.step_until(&mut g.bus, 4096), 512);
    g.bus.timer_deadline = 100;
    g.bus.timer_pending = 0;
    assert_eq!(g.cpu.step_until(&mut g.bus, 4096), 100);
    g.bus.timer_deadline = u32::MAX;
    g.bus.timer_pending = 0;
    g.bus.dma_cycles = 9;
    assert_eq!(g.cpu.step_until(&mut g.bus, 1), 10);
    assert_eq!(g.bus.dma_cycles, 0);
    assert!(g.bus.halted);
    g.bus.write16(0x0400_0200, 2);
    g.bus.request_irq(2);
    g.cpu.step_until(&mut g.bus, 128);
    assert!(!g.bus.halted);
}

fn run_huffman(header: u32, tree: &[u8], words: &[u32]) -> Vec<u8> {
    let mut rom = rom_with(&[header]);
    rom[4..4 + tree.len()].copy_from_slice(tree);
    for (i, w) in words.iter().enumerate() {
        let start = 4 + tree.len() + 4 * i;
        rom[start..start + 4].copy_from_slice(&w.to_le_bytes());
    }
    let mut g = Gba::new(rom);
    g.bus.iwram[..24].fill(0xcc);
    g.cpu.regs[..2].copy_from_slice(&[0x0800_0000, 0x0300_0000]);
    g.cpu.handle_swi(&mut g.bus, 0x13, 0x0800_1000);
    g.bus.iwram[..24].to_vec()
}

#[test]
fn huffman_four_bit_low_first_across_word_boundary() {
    let data = run_huffman(0x1424, &[1, 0xc0, 1, 2], &[0x6666_6666, 0x9900_0000]);
    assert_eq!(&data[..16], &[0x21, 0x12].repeat(8));
    assert_eq!(&data[16..], &[0x12, 0x21, 0x12, 0x21, 0xcc, 0xcc, 0xcc, 0xcc]);
}

#[test]
fn huffman_eight_bit_nested_tree() {
    // 0, 10, 11, 0
    let data = run_huffman(0x428, &[3, 0x80, 7, 0xc0, 8, 9, 0, 0], &[0x5800_0000]);
    assert_eq!(&data[..5], &[7, 8, 9, 7, 0xcc]);
}

#[test]
fn huffman_invalid_child_discards_partial_output() {
    // Primeiro símbolo válido, depois um nó sem filhos dentro da tabela.
    let data = run_huffman(0x428, &[1, 0x80, 7, 0], &[0x4000_0000]);
    assert_eq!(data, [0xcc; 24]);
}

#[test]
fn midi_key_to_freq_reads_wave_frequency_and_applies_fine_pitch() {
    let mut g = Gba::new(rom_with(&[0, 1 << 20]));
    for (key, fine, expected) in [
        (180, 0, 1 << 20),
        (168, 0, 1 << 19),
        (60, 0, 1024),
        (60, 128, 1054),
        (72, 0, 2048),
    ] {
        g.cpu.regs[..3].copy_from_slice(&[0x0800_0000, key, fine]);
        g.cpu.handle_swi(&mut g.bus, 0x1f, 0x0800_1000);
        assert_eq!(g.cpu.regs[0], expected);
        assert_eq!(&g.cpu.regs[1..3], &[key, fine]);
    }
}

#[test]
fn arm_thumb_todas_condicoes_nzcv() {
    fn reference(f: u32, cond: u32) -> bool {
        let (n, z, c, v) = (f & 0x8000_0000 != 0, f & 0x4000_0000 != 0,
                            f & 0x2000_0000 != 0, f & 0x1000_0000 != 0);
        match cond {
            0x0 => z,
            0x1 => !z,
            0x2 => c,
            0x3 => !c,
            0x4 => n,
            0x5 => !n,
            0x6 => v,
            0x7 => !v,
            0x8 => c && !z,
            0x9 => !c || z,
            0xA => n == v,
            0xB => n != v,
            0xC => !z && n == v,
            0xD => z || n != v,
            0xE => true,
            _ => false,
        }
    }
    let mut cpu = Cpu::new();
    for flags in 0..16 {
        cpu.cpsr = flags << 28;
        for cond in 0..16 {
            assert_eq!(cpu.condition(cond), reference(cpu.cpsr, cond));
        }
    }
}

#[test]
#[cfg(not(feature = "pc-hist"))]
fn thumb_ram_wait_matches_single_steps() {
    for code in [
        &[0x7c08u16, 0x2800, 0xd0fc][..],
        &[0x8810, 0x4008, 0x2800, 0xd0fb],
        &[0x8b91, 0x1c18, 0x4008, 0x2800, 0xd0fa],
    ] {
        for wait in [0, 0x14, 0x4000, 0x401c] {
            for addr in [0x0200_0040, 0x0300_0040] {
                let mut rom = rom_with(&[]);
                for (i, op) in code.iter().enumerate() {
                    rom[0x100 + i * 2..0x102 + i * 2].copy_from_slice(&op.to_le_bytes());
                }
                let setup = || {
                    let mut g = Gba::new(rom.clone());
                    g.cpu.regs[15] = 0x0800_0100;
                    g.cpu.set_flag(5, true);
                    g.cpu.regs[1] = if code.len() == 3 { addr } else { 1 };
                    g.cpu.regs[2] = addr;
                    g.cpu.regs[3] = 1;
                    g.bus.set_io16(0x204, wait);
                    g.bus.refresh_waitcnt();
                    g
                };
                let mut fast = setup();
                let mut slow = setup();
                slow.cpu.trace_enabled = true;
                let mut grouped = false;
                for budget in [1, 13, 99, 512, 31, 258] {
                    for g in [&mut fast, &mut slow] {
                        let mut cycles = 0;
                        while cycles < budget {
                            let n = g.cpu.step_until(&mut g.bus, budget - cycles);
                            grouped |= n > 20;
                            cycles += n;
                        }
                        g.cpu.regs[10] += cycles;
                    }
                    assert_eq!(fast.cpu.regs, slow.cpu.regs);
                    assert_eq!(fast.cpu.cpsr, slow.cpu.cpsr);
                    assert_eq!(fast.bus.prefetch_halfwords, slow.bus.prefetch_halfwords);
                    assert_eq!(fast.bus.prefetch_start, slow.bus.prefetch_start);
                    assert_eq!(fast.bus.last_access, slow.bus.last_access);
                }
                assert!(grouped);
            }
        }
    }
}

// Emerald WaitForVBlank: com LOG (profile) o agrupamento continua
// e os ciclos agrupados entram no polling RAM.
#[cfg(all(feature = "dev-tools", not(feature = "pc-hist")))]
#[test]
fn thumb_ram_wait_agrupa_com_profile_e_conta_polling() {
    let mut rom = rom_with(&[]);
    for (i, op) in [0x8b91u16, 0x1c18, 0x4008, 0x2800, 0xd0fa].iter().enumerate() {
        rom[0x100 + i * 2..0x102 + i * 2].copy_from_slice(&op.to_le_bytes());
    }
    let setup = || {
        let mut g = Gba::new(rom.clone());
        g.cpu.regs[15] = 0x0800_0100;
        g.cpu.set_flag(5, true);
        g.cpu.regs[1] = 1;
        g.cpu.regs[2] = 0x0300_0040;
        g.cpu.regs[3] = 1;
        g
    };
    let mut fast = setup();
    fast.bus.profile.enabled = true;
    let mut slow = setup();
    slow.cpu.trace_enabled = true;
    let mut grouped = false;
    for g in [&mut fast, &mut slow] {
        let mut cycles = 0;
        while cycles < 512 {
            let n = g.cpu.step_until(&mut g.bus, 512 - cycles);
            grouped |= n > 20;
            cycles += n;
        }
    }
    assert!(grouped);
    assert_eq!(fast.cpu.regs, slow.cpu.regs);
    assert_eq!(fast.cpu.cpsr, slow.cpu.cpsr);
    assert!(fast.bus.profile.poll_cycles[3] > 0);
    assert_eq!(fast.bus.profile.ram_addr, 0x0300_0040 + 0x1c);
}

#[cfg(not(feature = "pc-hist"))]
#[test]
fn iwram_word_wait_matches_single_steps_arm_and_thumb() {
    for thumb in [false, true] {
        for addr in [0x0200_0040u32, 0x0300_0040] {
            let rom = rom_with(&[]);
            let setup = || {
                let mut g = Gba::new(rom.clone());
                if thumb {
                    for (i, op) in [0x6808u16, 0x2800, 0xd0fc].iter().enumerate() {
                        g.bus.write16(0x0300_0100 + i as u32 * 2, *op);
                    }
                    g.cpu.set_flag(5, true);
                } else {
                    for (i, op) in [0xe591_0000u32, 0xe350_0000, 0x0aff_fffc].iter().enumerate() {
                        g.bus.write32(0x0300_0100 + i as u32 * 4, *op);
                    }
                }
                g.cpu.regs[15] = 0x0300_0100;
                g.cpu.regs[1] = addr;
                g.bus.set_io16(0x204, 0x401c);
                g.bus.refresh_waitcnt();
                g
            };
            let mut fast = setup();
            let mut slow = setup();
            slow.cpu.trace_enabled = true;
            let mut grouped = false;
            for budget in [1, 13, 99, 512, 31, 258] {
                for g in [&mut fast, &mut slow] {
                    let mut cycles = 0;
                    while cycles < budget {
                        let n = g.cpu.step_until(&mut g.bus, budget - cycles);
                        grouped |= n > 20;
                        cycles += n;
                    }
                    g.cpu.regs[10] += cycles;
                }
                assert_eq!(fast.cpu.regs, slow.cpu.regs);
                assert_eq!(fast.cpu.cpsr, slow.cpu.cpsr);
                assert_eq!(fast.bus.prefetch_halfwords, slow.bus.prefetch_halfwords);
                assert_eq!(fast.bus.prefetch_start, slow.bus.prefetch_start);
                assert_eq!(fast.bus.last_access, slow.bus.last_access);
            }
            assert!(grouped);
        }
    }
    // Borda no fim da IWRAM não pode estourar leitura de 4/8 bytes.
    let mut g = Gba::new(rom_with(&[]));
    g.bus.write16(0x0300_7ffe, 0xd0fc);
    g.cpu.set_flag(5, true);
    g.cpu.regs[15] = 0x0300_7ffe;
    g.cpu.regs[0] = 0;
    g.cpu.cpsr = (g.cpu.cpsr & 0x0fff_ffff) | (6 << 28);
    let _ = g.cpu.step_until(&mut g.bus, 64);
}

#[test]
#[cfg(not(feature = "pc-hist"))]
fn thumb_wait_rechecks_ram_and_respects_timer() {
    let mut rom = rom_with(&[]);
    rom[0x100..0x106].copy_from_slice(&[8, 0x7c, 0, 0x28, 0xfc, 0xd0]);
    for (addr, changed, deadline) in [
        (0x0300_0000, true, u32::MAX),
        (0x0300_0000, false, 13),
        (0x0400_0000, false, u32::MAX),
    ] {
        let mut g = Gba::new(rom.clone());
        g.cpu.regs[15] = 0x0800_0104;
        g.cpu.set_flag(5, true);
        g.cpu.set_flag(30, true);
        g.cpu.set_flag(29, true);
        g.cpu.regs[1] = addr;
        g.bus.last_access = 0x0800_0102;
        g.bus.iwram[16] = changed as u8;
        g.bus.timer_deadline = deadline;
        g.bus.timer_pending = 0;
        assert_eq!(g.cpu.step_until(&mut g.bus, 512), 4);
        assert_eq!(g.cpu.regs[15], 0x0800_0100);
    }
}

#[test]
#[cfg(feature = "dev-tools")]
fn legacy_benchmark_clock_is_only_a_fallback() {
    let mut g = Gba::new(rom_with(&[0xeaff_fffe]));
    let date = [24, 12, 24, 2, 21, 30, 0];
    g.bus.rtc.datetime = date;
    let mut state = g.save_state();
    assert!(!g.load_legacy_benchmark_state(&state));
    state.truncate(state.len() - 16);
    state[..8].copy_from_slice(b"CAPGBA02");
    assert!(g.load_legacy_benchmark_state(&state));
    assert_eq!(g.bus.rtc.datetime, date);
    let rtc = state.windows(4).rposition(|w| w == b"RTC1").unwrap();
    assert!(g.load_legacy_benchmark_state(&state[..rtc]));
    assert_eq!(g.bus.rtc.datetime, Gba::BENCHMARK_DATE);
}

// Slice × passo a passo: mesmo estado observável (regs, CPSR, memória,
// prefetch, timers, FIFO/áudio, contadores de profile) em cenários com
// laço ARM/Thumb, SWI, HALT acordado por IRQ de timer e DMA de FIFO.
#[test]
fn slice_matches_step_by_step() {
    fn assert_same(a: &Gba, b: &Gba) {
        assert_eq!(a.cpu.regs, b.cpu.regs);
        assert_eq!(a.cpu.cpsr, b.cpu.cpsr);
        assert_eq!(a.cpu.banked, b.cpu.banked);
        assert_eq!(a.cpu.spsr, b.cpu.spsr);
        assert_eq!(&a.bus.ewram[..0x1000], &b.bus.ewram[..0x1000]);
        assert_eq!(&a.bus.iwram[..], &b.bus.iwram[..]);
        assert_eq!(&a.bus.io[..], &b.bus.io[..]);
        assert_eq!(a.bus.prefetch_start, b.bus.prefetch_start);
        assert_eq!(a.bus.prefetch_halfwords, b.bus.prefetch_halfwords);
        assert_eq!(a.bus.last_access, b.bus.last_access);
        assert_eq!(a.bus.timer_pending, b.bus.timer_pending);
        assert_eq!(a.bus.timer_deadline, b.bus.timer_deadline);
        assert_eq!(a.bus.halted, b.bus.halted);
        assert_eq!(a.bus.fifo, b.bus.fifo);
        assert_eq!(a.bus.sound.ds_current, b.bus.sound.ds_current);
        assert_eq!(a.bus.audio_window_cycles, b.bus.audio_window_cycles);
        assert_eq!(a.bus.ds_events, b.bus.ds_events);
        assert_eq!(a.bus.profile.total_cycles, b.bus.profile.total_cycles);
        assert_eq!(a.bus.profile.instructions, b.bus.profile.instructions);
        assert_eq!(a.bus.profile.irq_entries, b.bus.profile.irq_entries);
        assert_eq!(a.bus.profile.bus_cycles, b.bus.profile.bus_cycles);
        assert_eq!(a.bus.profile.bus_accesses, b.bus.profile.bus_accesses);
    }
    let scenarios: Vec<fn() -> Gba> = vec![
        // ARM: laço com store em EWRAM + SWI Div + B .
        || {
            let rom = rom_with(&[
                0xE3A0_0000, 0xE3A0_1002, 0xE280_0001, 0xE581_0000,
                0xE350_0032, 0x1AFF_FFFB, 0xE3A0_0064, 0xE3A0_1007,
                0xEF06_0000, 0xEAFF_FFFE,
            ]);
            Gba::new(rom)
        },
        // Thumb em ROM: laço + SWI Div + B .
        || {
            let mut rom = rom_with(&[]);
            for (i, op) in [0x2000u16, 0x3001, 0x2850, 0xD1FC, 0xDF06, 0xE7FE]
                .iter()
                .enumerate()
            {
                rom[0x100 + i * 2..0x102 + i * 2].copy_from_slice(&op.to_le_bytes());
            }
            let mut g = Gba::new(rom);
            g.cpu.regs[15] = 0x0800_0100;
            g.cpu.set_flag(5, true);
            g.cpu.regs[0] = 100;
            g.cpu.regs[1] = 7;
            g
        },
        // HALT (SWI 2) acordado por IRQ do timer0, handler em IWRAM.
        || {
            let rom = rom_with(&[0xEF02_0000, 0xE3A0_202A, 0xEAFF_FFFE]);
            let mut g = Gba::new(rom);
            for (i, op) in [0xE3A0_0301u32, 0xE3A0_1008, 0xE1C0_12B2, 0xE12F_FF1E]
                .iter()
                .enumerate()
            {
                g.bus.write32(0x0300_0100 + i as u32 * 4, *op);
            }
            g.bus.write32(0x0300_7FFC, 0x0300_0100);
            g.bus.write16(0x0400_0200, 0x0008); // IE: timer0
            g.bus.write16(0x0400_0208, 1); // IME
            g.bus.write16(0x0400_0100, 0xFF00); // reload
            g.bus.write16(0x0400_0102, 0x00C0); // timer0 on + IRQ
            g
        },
        // B . com DirectSound: timer0 consome FIFO A, DMA1 refaz.
        || {
            let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
            for i in 0..4096 {
                g.bus.ewram[i] = if i % 2 == 0 { 100 } else { (-100i8) as u8 };
            }
            g.bus.write16(0x0400_0084, 0x0080);
            g.bus.write16(0x0400_0082, 0x0304);
            g.bus.write16(0x0400_00BC, 0x0000);
            g.bus.write16(0x0400_00BE, 0x0200);
            g.bus.write16(0x0400_00C0, 0x00A0);
            g.bus.write16(0x0400_00C2, 0x0400);
            g.bus.write16(0x0400_00C6, 0xB240);
            g.bus.write16(0x0400_0100, 0xFE00);
            g.bus.write16(0x0400_0102, 0x0080);
            g
        },
    ];
    for setup in scenarios {
        let mut fast = setup();
        let mut slow = setup();
        fast.bus.profile.enabled = true;
        slow.bus.profile.enabled = true;
        for budget in [1u32, 13, 99, 512, 31, 258, 1232, 4096] {
            let mut cycles = 0;
            while cycles < budget {
                cycles += fast.cpu.run_slice(&mut fast.bus, budget - cycles);
            }
            let mut cycles = 0;
            while cycles < budget {
                cycles += slow
                    .cpu
                    .step_until(&mut slow.bus, budget - cycles)
                    .max(1);
            }
            assert_same(&fast, &slow);
        }
    }
}

// Idle genérico × passo a passo (trace desliga o agrupamento): formas
// novas de polling em ROM agrupam com período exato em qualquer
// WAITCNT; contagem, store e base mutável são rejeitados sem agrupar.
#[test]
#[cfg(not(feature = "pc-hist"))]
fn idle_generic_matches_single_steps() {
    // (código Thumb em 0x100, regs r1/r2, valor RAM, deve agrupar)
    let thumb_cases: &[(&[u16], [u32; 2], u32, bool)] = &[
        // LDRB r0,[r1,#4]; CMP r0,#0; BEQ
        (&[0x7908, 0x2800, 0xD0FC], [0, 0], 0, true),
        // LDRH r0,[r2]; TST r0,r1; BEQ (máscara não casa)
        (&[0x8810, 0x4208, 0xD0FC], [1, 0], 2, true),
        // LDR r0,[r1]; AND r0,r2; CMP r0,#0; BEQ
        (&[0x6808, 0x4010, 0x2800, 0xD0FB], [0, 1], 2, true),
        // Contagem disfarçada: SUBS fora da lista branca
        (&[0x7808, 0x3801, 0xD1FC], [0, 0], 50, false),
        // Store no laço
        (&[0x7808, 0x7108, 0x2800, 0xD0FB], [0, 0], 0, false),
        // Base mutável: MOV r1,r0 muda o endereço da próxima volta
        (&[0x7808, 0x4601, 0x2800, 0xD0FB], [0, 0], 0, false),
        // Delay sem load
        (&[0x3801, 0xD1FD], [0, 0], 0, false),
    ];
    for (code, regs, ram_value, should_group) in thumb_cases {
        for wait in [0u16, 0x14, 0x4000, 0x401c] {
            for addr in [0x0200_0040u32, 0x0300_0040] {
                let mut rom = rom_with(&[]);
                for (i, op) in code.iter().enumerate() {
                    rom[0x100 + i * 2..0x102 + i * 2].copy_from_slice(&op.to_le_bytes());
                }
                let setup = || {
                    let mut g = Gba::new(rom.clone());
                    g.cpu.regs[15] = 0x0800_0100;
                    g.cpu.set_flag(5, true);
                    g.cpu.regs[0] = 100;
                    g.cpu.regs[1] = if regs[0] == 0 { addr } else { regs[0] };
                    g.cpu.regs[2] = if regs[1] == 0 && code[0] == 0x8810 {
                        addr
                    } else {
                        regs[1]
                    };
                    g.bus.write32(addr, *ram_value);
                    g.bus.set_io16(0x204, wait);
                    g.bus.refresh_waitcnt();
                    g
                };
                let mut fast = setup();
                let mut slow = setup();
                slow.cpu.trace_enabled = true;
                let mut grouped = false;
                for budget in [1u32, 13, 99, 512, 31, 258] {
                    for g in [&mut fast, &mut slow] {
                        let mut cycles = 0;
                        while cycles < budget {
                            let n = g.cpu.step_until(&mut g.bus, budget - cycles);
                            grouped |= n > 20;
                            cycles += n;
                        }
                        g.cpu.regs[10] += cycles;
                    }
                    assert_eq!(fast.cpu.regs, slow.cpu.regs, "código {code:04x?} wait {wait:#x}");
                    assert_eq!(fast.cpu.cpsr, slow.cpu.cpsr);
                    assert_eq!(fast.bus.prefetch_halfwords, slow.bus.prefetch_halfwords);
                    assert_eq!(fast.bus.prefetch_start, slow.bus.prefetch_start);
                    assert_eq!(fast.bus.last_access, slow.bus.last_access);
                    assert_eq!(&fast.bus.ewram[..0x100], &slow.bus.ewram[..0x100]);
                    assert_eq!(&fast.bus.iwram[..0x100], &slow.bus.iwram[..0x100]);
                }
                assert_eq!(grouped, *should_group, "código {code:04x?} wait {wait:#x} addr {addr:#x}");
            }
        }
    }
    // ARM em ROM: LDR/ANDS/CMP/BEQ e LDR com offset.
    let arm_cases: &[(&[u32], u32)] = &[
        (&[0xE591_0008, 0xE350_0000, 0x0AFF_FFFC], 0),
        (&[0xE5D1_0000, 0xE210_0001, 0xE350_0000, 0x0AFF_FFFB], 2),
    ];
    for (code, ram_value) in arm_cases {
        for wait in [0u16, 0x14, 0x4000, 0x401c] {
            for addr in [0x0200_0040u32, 0x0300_0040] {
                let setup = || {
                    let mut g = Gba::new(rom_with(code));
                    g.cpu.regs[1] = addr;
                    g.bus.write32(addr, *ram_value);
                    g.bus.set_io16(0x204, wait);
                    g.bus.refresh_waitcnt();
                    g
                };
                let mut fast = setup();
                let mut slow = setup();
                slow.cpu.trace_enabled = true;
                let mut grouped = false;
                for budget in [1u32, 13, 99, 512, 31, 258] {
                    for g in [&mut fast, &mut slow] {
                        let mut cycles = 0;
                        while cycles < budget {
                            let n = g.cpu.step_until(&mut g.bus, budget - cycles);
                            grouped |= n > 20;
                            cycles += n;
                        }
                        g.cpu.regs[10] += cycles;
                    }
                    assert_eq!(fast.cpu.regs, slow.cpu.regs, "ARM {code:08x?} wait {wait:#x}");
                    assert_eq!(fast.cpu.cpsr, slow.cpu.cpsr);
                    assert_eq!(fast.bus.prefetch_halfwords, slow.bus.prefetch_halfwords);
                    assert_eq!(fast.bus.prefetch_start, slow.bus.prefetch_start);
                    assert_eq!(fast.bus.last_access, slow.bus.last_access);
                }
                assert!(grouped, "ARM {code:08x?} wait {wait:#x} addr {addr:#x} deveria agrupar");
            }
        }
    }
}
