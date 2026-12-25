//! Áudio: PSG (4 canais) + DirectSound FIFO.

use super::*;
use std::collections::VecDeque;

pub(super) const PSG_DUTY: [[u8; 8]; 4] = [
    [0, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 1, 1, 1],
    [0, 1, 1, 1, 1, 1, 1, 0],
];

pub(super) struct Sound {
    // Canal 1 (quadrada + sweep) e 2 (quadrada). Os campos ch*_vol são o
    // volume corrente do envelope; ch*_phase é o timer de duty em ciclos.
    pub(super) ch1_freq: u32,
    pub(super) ch1_phase: u32,
    pub(super) ch1_vol: i32,
    pub(super) ch1_duty: u32,
    pub(super) ch1_len: u32,
    pub(super) ch1_enabled: bool,
    pub(super) ch2_freq: u32,
    pub(super) ch2_phase: u32,
    pub(super) ch2_vol: i32,
    pub(super) ch2_duty: u32,
    pub(super) ch2_len: u32,
    pub(super) ch2_enabled: bool,
    // Canal 3 (wave). ch3_phase é o timer de amostra em ciclos.
    pub(super) ch3_freq: u32,
    pub(super) ch3_phase: u32,
    pub(super) ch3_len: u32,
    pub(super) ch3_enabled: bool,
    pub(super) ch3_pos: u32,
    // Canal 4 (ruído). ch4_phase é o timer do LFSR em ciclos.
    pub(super) ch4_lfsr: u16,
    pub(super) ch4_phase: u32,
    pub(super) ch4_vol: i32,
    pub(super) ch4_len: u32,
    pub(super) ch4_enabled: bool,
    pub(super) wave_ram: [u8; 16],
    pub(super) wave_ram_b: [u8; 16],
    pub(super) ds_current: [i8; 2],
    /// Passa-baixa de saída (1 polo, ~7 kHz a 44,1 kHz): o
    /// DirectSound é amostrado pelo jogo a 13-32 kHz e segurado
    /// (zero-order hold) até a próxima amostra; sem filtro, as
    /// imagens acima da taxa do jogo viram chiado/aliasing
    /// (Metroid Fusion, também no Linux a 59,7 fps — não é
    /// underrun). O hardware tem o filtro analógico do PWM/
    /// alto-falante; isto é o equivalente. Estado transitório:
    /// fora do savestate, reconverge em <1 ms.
    pub(super) lp: [i32; 2],
    pub(super) sample_acc: u32,
    // Estado interno do PSG (extensão do savestate, ver state.rs)
    pub(super) dac_on: [bool; 4],
    pub(super) len_enable: [bool; 4],
    pub(super) env_timer: [u32; 4],
    pub(super) duty_pos: [u32; 2],
    pub(super) sweep_timer: u32,
    pub(super) sweep_shadow: u32,
    pub(super) sweep_enabled: bool,
    pub(super) sweep_negate_used: bool,
    pub(super) frame_seq_timer: u32,
    pub(super) frame_seq_step: u32,
    pub(super) master_on: bool,
    // Registradores relidos no trigger/clock sem acesso a io:
    // envelope H dos canais 1/2/4, sweep, SOUND3CNT_L e SOUND4CNT_H.
    pub(super) pending_env: [u16; 4],
    pub(super) pending_sweep: u16,
    pub(super) pending_wave: u16,
    pub(super) pending_noise: u16,
    // Cache do mix sem PSG ativo: nesse caminho sample() só depende
    // de SOUNDCNT_L/H e ds_current, e o tick chega a cada ~512
    // ciclos com os três parados na maior parte dos passos.
    // Transitório como `lp`: fora do savestate, a chave valida.
    mix_cache: Option<(u32, [i8; 2], i16, i16)>,
}

impl Sound {
    #[inline]
    pub(super) fn samples_due(&mut self, cycles: u32) -> u32 {
        let phase = self.sample_acc as u64 + cycles as u64 * SAMPLE_RATE;
        self.sample_acc = (phase % CPU_HZ) as u32;
        (phase / CPU_HZ) as u32
    }

    pub(super) fn new() -> Self {
        Self {
            ch1_freq: 0, ch1_phase: 0, ch1_vol: 0, ch1_duty: 2, ch1_len: 0, ch1_enabled: false,
            ch2_freq: 0, ch2_phase: 0, ch2_vol: 0, ch2_duty: 2, ch2_len: 0, ch2_enabled: false,
            ch3_freq: 0, ch3_phase: 0, ch3_len: 0, ch3_enabled: false, ch3_pos: 0,
            ch4_lfsr: 0x7FFF, ch4_phase: 0, ch4_vol: 0, ch4_len: 0, ch4_enabled: false,
            wave_ram: [0; 16],
            wave_ram_b: [0; 16],
            ds_current: [0; 2],
            lp: [0; 2],
            sample_acc: 0,
            dac_on: [false; 4],
            len_enable: [false; 4],
            env_timer: [0; 4],
            duty_pos: [0; 2],
            sweep_timer: 0,
            sweep_shadow: 0,
            sweep_enabled: false,
            sweep_negate_used: false,
            frame_seq_timer: 0,
            frame_seq_step: 0,
            master_on: false,
            pending_env: [0; 4],
            pending_sweep: 0,
            pending_wave: 0,
            pending_noise: 0,
            mix_cache: None,
        }
    }

    pub(super) fn read(&self, off: usize, io: &[u8; 0x400]) -> u8 {
        // Máscaras de leitura GBATEK: a maioria dos registradores PSG é
        // write-only; SOUNDCNT_X devolve master + status dos canais.
        let v = u16::from_le_bytes([io[off & !1], io[(off & !1) + 1]]);
        let masked: u16 = match off & !1 {
            0x060 => v & 0x007F,                    // sweep
            0x062 | 0x068 => v & 0x00C0,            // só duty
            0x064 | 0x06C | 0x074 => v & 0x4000,    // só length enable
            0x070 => v & 0x00E0,                    // banco/modo/DAC wave
            0x072 => v & 0xE000,                    // volume wave
            0x078 => 0,
            0x07C => v & 0x00FF,                    // divisor/shift/largura ruído
            0x084 => {
                (v & 0x0080)
                    | self.ch1_enabled as u16
                    | (self.ch2_enabled as u16) << 1
                    | (self.ch3_enabled as u16) << 2
                    | (self.ch4_enabled as u16) << 3
            }
            0x090..=0x09E => {
                let i = (off - 0x090) & 0xF;
                return self.cpu_wave_bank(io)[i];
            }
            _ => v,
        };
        if off & 1 == 0 {
            masked as u8
        } else {
            (masked >> 8) as u8
        }
    }

    /// Banco da wave RAM acessível pela CPU: em modo dois bancos é o
    /// banco que NÃO está tocando; em modo um banco, o selecionado.
    pub(super) fn cpu_wave_bank<'a>(&'a self, io: &[u8; 0x400]) -> &'a [u8; 16] {
        let cnt_l = io[0x070];
        let bank = (cnt_l >> 5) & 1;
        let two_banks = cnt_l & 0x40 != 0;
        let cpu_bank = if two_banks { bank ^ 1 } else { bank };
        if cpu_bank == 0 {
            &self.wave_ram
        } else {
            &self.wave_ram_b
        }
    }

    pub(super) fn cpu_wave_bank_mut(&mut self, bank: u8, two_banks: bool) -> &mut [u8; 16] {
        let cpu_bank = if two_banks { bank ^ 1 } else { bank };
        if cpu_bank == 0 {
            &mut self.wave_ram
        } else {
            &mut self.wave_ram_b
        }
    }

    /// Ligar o length num passo ímpar do frame sequencer (o próximo
    /// passo não clocka length) clocka o length na hora — quirk do
    /// hardware, igual ao APU GB (task 21).
    pub(super) fn set_len_enable(&mut self, ch: usize, enable: bool, trigger: bool) {
        if enable && !self.len_enable[ch] && self.frame_seq_step % 2 == 1 {
            let (len, enabled) = match ch {
                0 => (&mut self.ch1_len, &mut self.ch1_enabled),
                1 => (&mut self.ch2_len, &mut self.ch2_enabled),
                2 => (&mut self.ch3_len, &mut self.ch3_enabled),
                _ => (&mut self.ch4_len, &mut self.ch4_enabled),
            };
            if *len > 0 {
                *len -= 1;
                if *len == 0 && !trigger {
                    *enabled = false;
                }
            }
        }
        self.len_enable[ch] = enable;
    }

    pub(super) fn trigger_square(&mut self, ch: usize, env: u16) {
        let (enabled, len, vol, phase, freq) = if ch == 0 {
            (
                &mut self.ch1_enabled, &mut self.ch1_len, &mut self.ch1_vol,
                &mut self.ch1_phase, self.ch1_freq,
            )
        } else {
            (
                &mut self.ch2_enabled, &mut self.ch2_len, &mut self.ch2_vol,
                &mut self.ch2_phase, self.ch2_freq,
            )
        };
        *enabled = self.dac_on[ch];
        if *len == 0 {
            *len = if self.len_enable[ch] && self.frame_seq_step % 2 == 1 {
                63
            } else {
                64
            };
        }
        *phase = (2048 - freq) * 16;
        *vol = (env >> 12) as i32 & 0xF;
        self.env_timer[ch] = ((env >> 8) & 7).max(1) as u32;
        if ch == 0 {
            // Sweep: shadow = freq, timer = período, cálculo imediato se
            // shift != 0 (pode desligar por overflow já no trigger).
            // O registrador de sweep é lido de novo no clock; aqui só
            // preparamos o estado com o valor guardado em sweep_shadow.
            self.sweep_shadow = self.ch1_freq;
            self.sweep_negate_used = false;
        }
    }

    pub(super) fn sweep_calc(&mut self, sweep: u16) -> u32 {
        let shift = sweep & 7;
        let delta = self.sweep_shadow >> shift;
        let new_freq = if sweep & 0x0008 != 0 {
            self.sweep_negate_used = true;
            self.sweep_shadow.wrapping_sub(delta)
        } else {
            self.sweep_shadow.wrapping_add(delta)
        };
        if new_freq > 2047 {
            self.ch1_enabled = false;
        }
        new_freq
    }

    pub(super) fn write(&mut self, off: usize, val: u16, fifo: &mut [VecDeque<i8>; 2]) {
        match off {
            0x060 => {
                // SOUND1CNT_L: sweep. Limpar o negate depois de ele ter
                // sido usado desliga o canal 1 (quirk do hardware).
                if val & 0x0008 == 0 && self.sweep_negate_used {
                    self.ch1_enabled = false;
                }
            }
            0x062 => {
                // SOUND1CNT_H: duty/length/envelope. DAC liga se volume
                // inicial ou direção do envelope estiverem setados.
                self.ch1_duty = (val >> 6) as u32 & 3;
                self.ch1_len = 64 - (val & 0x3F) as u32;
                self.dac_on[0] = val & 0xF800 != 0;
                if !self.dac_on[0] {
                    self.ch1_enabled = false;
                }
            }
            0x064 => {
                // SOUND1CNT_X: frequência/trigger/length enable
                self.ch1_freq = val as u32 & 0x7FF;
                let trigger = val & 0x8000 != 0;
                self.set_len_enable(0, val & 0x4000 != 0, trigger);
                if trigger {
                    // envelope vem do registrador H, guardado pelo chamador
                    // em io; aqui usamos o volume inicial via env_timer —
                    // ver write_env abaixo.
                    self.trigger_square(0, self.pending_env[0]);
                    let sweep = self.pending_sweep;
                    self.sweep_timer = ((sweep >> 4) & 7).max(1) as u32;
                    self.sweep_enabled = (sweep >> 4) & 7 != 0 || sweep & 7 != 0;
                    if sweep & 7 != 0 {
                        self.sweep_calc(sweep);
                    }
                }
            }
            0x068 => {
                self.ch2_duty = (val >> 6) as u32 & 3;
                self.ch2_len = 64 - (val & 0x3F) as u32;
                self.dac_on[1] = val & 0xF800 != 0;
                if !self.dac_on[1] {
                    self.ch2_enabled = false;
                }
            }
            0x06C => {
                self.ch2_freq = val as u32 & 0x7FF;
                let trigger = val & 0x8000 != 0;
                self.set_len_enable(1, val & 0x4000 != 0, trigger);
                if trigger {
                    self.trigger_square(1, self.pending_env[1]);
                }
            }
            0x070 => {
                // SOUND3CNT_L: DAC wave (bit7), modo dois bancos (bit6),
                // banco (bit5) — banco/modo lidos de io na hora do uso.
                self.dac_on[2] = val & 0x0080 != 0;
                if !self.dac_on[2] {
                    self.ch3_enabled = false;
                }
            }
            0x072 => {
                // SOUND3CNT_H: length (byte baixo) + volume (bits 13-15)
                self.ch3_len = 256 - (val & 0xFF) as u32;
            }
            0x074 => {
                self.ch3_freq = val as u32 & 0x7FF;
                let trigger = val & 0x8000 != 0;
                self.set_len_enable(2, val & 0x4000 != 0, trigger);
                if trigger {
                    self.ch3_enabled = self.dac_on[2];
                    if self.ch3_len == 0 {
                        self.ch3_len = if self.len_enable[2]
                            && self.frame_seq_step % 2 == 1
                        {
                            255
                        } else {
                            256
                        };
                    }
                    self.ch3_phase = (2048 - self.ch3_freq) * 8;
                    self.ch3_pos = 0;
                }
            }
            0x078 => {
                // SOUND4CNT_L: length/envelope do ruído
                self.ch4_len = 64 - (val & 0x3F) as u32;
                self.dac_on[3] = val & 0xF800 != 0;
                if !self.dac_on[3] {
                    self.ch4_enabled = false;
                }
            }
            0x07C => {
                // SOUND4CNT_H: divisor/shift/largura + trigger/length
                let trigger = val & 0x8000 != 0;
                self.set_len_enable(3, val & 0x4000 != 0, trigger);
                if trigger {
                    self.ch4_enabled = self.dac_on[3];
                    if self.ch4_len == 0 {
                        self.ch4_len = if self.len_enable[3]
                            && self.frame_seq_step % 2 == 1
                        {
                            63
                        } else {
                            64
                        };
                    }
                    self.ch4_phase = Self::noise_period(val);
                    self.ch4_lfsr = 0x7FFF;
                    self.ch4_vol = (self.pending_env[3] >> 12) as i32 & 0xF;
                    self.env_timer[3] = ((self.pending_env[3] >> 8) & 7).max(1) as u32;
                }
            }
            0x082 => {
                // SOUNDCNT_H: reset de FIFO
                if val & 0x0800 != 0 {
                    fifo[0].clear();
                }
                if val & 0x8000 != 0 {
                    fifo[1].clear();
                }
            }
            0x084 => {
                // SOUNDCNT_X: master on/off. Desligar apaga os canais PSG
                // e reseta o frame sequencer (DirectSound também para,
                // pois sample() devolve silêncio sem master).
                let on = val & 0x0080 != 0;
                if on && !self.master_on {
                    self.frame_seq_step = 0;
                    self.frame_seq_timer = 0;
                }
                if !on {
                    self.ch1_enabled = false;
                    self.ch2_enabled = false;
                    self.ch3_enabled = false;
                    self.ch4_enabled = false;
                }
                self.master_on = on;
            }
            0x090..=0x09E => {
                // Wave RAM: banco acessível pela CPU depende de
                // SOUND3CNT_L, que o chamador já gravou em io — mas aqui
                // não temos io; o banco corrente vem de pending_wave.
                let i = (off - 0x090) & 0xF;
                let bank = self.pending_wave;
                let ram = self.cpu_wave_bank_mut(
                    (bank >> 5) as u8 & 1,
                    bank & 0x40 != 0,
                );
                ram[i] = val as u8;
                if i + 1 < 16 {
                    ram[i + 1] = (val >> 8) as u8;
                }
            }
            0x0A0 | 0x0A2 => {
                // FIFO de hardware tem 32 bytes: escrita além disso
                // é descartada, nunca cresce sem teto (timer parado
                // + escrita direta/DMA repetido vazava memória e
                // atrasava o som cada vez mais).
                if fifo[0].capacity() < 32 { fifo[0].reserve(32 - fifo[0].len()); }
                for b in val.to_le_bytes() {
                    if fifo[0].len() < 32 { fifo[0].push_back(b as i8); }
                }
            }
            0x0A4 | 0x0A6 => {
                if fifo[1].capacity() < 32 { fifo[1].reserve(32 - fifo[1].len()); }
                for b in val.to_le_bytes() {
                    if fifo[1].len() < 32 { fifo[1].push_back(b as i8); }
                }
            }
            _ => {}
        }
        // Guarda registradores que o trigger/clock precisam reler sem io.
        match off {
            0x060 => self.pending_sweep = val,
            0x062 => self.pending_env[0] = val,
            0x068 => self.pending_env[1] = val,
            0x070 => self.pending_wave = val,
            0x078 => self.pending_env[3] = val,
            0x07C => self.pending_noise = val,
            _ => {}
        }
    }

    pub(super) fn noise_period(cnt: u16) -> u32 {
        let divisor = [8u32, 16, 32, 48, 64, 80, 96, 112][(cnt & 7) as usize];
        // GB: divisor << shift T-cycles; GBA roda a 4x esse clock.
        (divisor << ((cnt >> 4) & 0xF)) * 4
    }

    pub(super) fn clock_length(&mut self) {
        macro_rules! len {
            ($ch:expr, $len:ident, $enabled:ident) => {
                if self.len_enable[$ch] && self.$len > 0 {
                    self.$len -= 1;
                    if self.$len == 0 {
                        self.$enabled = false;
                    }
                }
            };
        }
        len!(0, ch1_len, ch1_enabled);
        len!(1, ch2_len, ch2_enabled);
        len!(2, ch3_len, ch3_enabled);
        len!(3, ch4_len, ch4_enabled);
    }

    pub(super) fn clock_sweep(&mut self) {
        if !self.sweep_enabled {
            return;
        }
        if self.sweep_timer > 0 {
            self.sweep_timer -= 1;
        }
        if self.sweep_timer == 0 {
            let sweep = self.pending_sweep;
            let period = (sweep >> 4) & 7;
            self.sweep_timer = period.max(1) as u32;
            if period != 0 && sweep & 7 != 0 {
                let new_freq = self.sweep_calc(sweep);
                if new_freq <= 2047 {
                    self.sweep_shadow = new_freq;
                    self.ch1_freq = new_freq;
                    self.sweep_calc(sweep); // 2º cálculo só checa overflow
                }
            }
        }
    }

    pub(super) fn clock_envelope(&mut self) {
        fn env(volume: &mut i32, timer: &mut u32, reg: u16) {
            let period = (reg >> 8) & 7;
            if period == 0 {
                return;
            }
            if *timer > 0 {
                *timer -= 1;
            }
            if *timer == 0 {
                *timer = period as u32;
                if reg & 0x0800 != 0 {
                    if *volume < 15 {
                        *volume += 1;
                    }
                } else if *volume > 0 {
                    *volume -= 1;
                }
            }
        }
        let (e1, e2, e4) = (self.pending_env[0], self.pending_env[1], self.pending_env[3]);
        env(&mut self.ch1_vol, &mut self.env_timer[0], e1);
        env(&mut self.ch2_vol, &mut self.env_timer[1], e2);
        env(&mut self.ch4_vol, &mut self.env_timer[3], e4);
    }

    /// Avança `cycles` ciclos de CPU gerando amostras estéreo em `out`.
    /// Orientado a eventos: pula pro próximo vencimento (frame
    /// sequencer, timer de canal ou próxima amostra), igual ao APU GB.
    /// Um passo do passa-baixa por amostra de saída (44,1 kHz):
    /// alfa 160/256 ≈ 0,625 -> fc ≈ 6,9 kHz. DC passa intacto,
    /// imagem de aliasing a 12+ kHz cai pela metade ou mais.
    #[inline]
    pub(super) fn lowpass(&mut self, l: i16, r: i16) -> (i16, i16) {
        for (state, x) in self.lp.iter_mut().zip([l, r]) {
            // Arredonda d/256 com metade pra longe de zero, sem
            // branch no sinal (o delta troca de sinal o tempo todo).
            let d = (x as i32 - *state) * 160;
            let sign = d >> 31;
            let rounded = ((d ^ sign) - sign + 128) >> 8;
            *state += (rounded ^ sign) - sign;
        }
        (self.lp[0] as i16, self.lp[1] as i16)
    }

    #[inline]
    pub(super) fn tick(&mut self, cycles: u32, io: &[u8; 0x400], out: &mut Vec<i16>) {
        // Caminho rápido: sem master, só silêncio (contagem fracionária
        // continua exata via samples_due).
        if !self.master_on {
            for _ in 0..self.samples_due(cycles) {
                let (l, r) = self.lowpass(0, 0);
                out.extend_from_slice(&[l, r]);
            }
            return;
        }
        // Master ligado mas nenhum canal PSG ativo: avança o frame
        // sequencer em bloco e repete a amostra (DirectSound constante).
        if !self.ch1_enabled && !self.ch2_enabled && !self.ch3_enabled && !self.ch4_enabled {
            let total = self.frame_seq_timer + cycles;
            let steps = total / 32768;
            self.frame_seq_timer = total % 32768;
            self.frame_seq_step = (self.frame_seq_step + steps) % 8;
            let key = u32::from_le_bytes([io[0x080], io[0x081], io[0x082], io[0x083]]);
            let (l, r) = match self.mix_cache {
                Some((k, ds, l, r)) if k == key && ds == self.ds_current => (l, r),
                _ => {
                    let (l, r) = self.sample(io);
                    self.mix_cache = Some((key, self.ds_current, l, r));
                    (l, r)
                }
            };
            for _ in 0..self.samples_due(cycles) {
                let (l, r) = self.lowpass(l, r);
                out.extend_from_slice(&[l, r]);
            }
            return;
        }
        let mut remaining = cycles;
        while remaining > 0 {
            let mut chunk = remaining;
            if self.master_on {
                chunk = chunk.min(32768 - self.frame_seq_timer);
                for timer in [
                    self.ch1_phase, self.ch2_phase,
                    self.ch3_phase, self.ch4_phase,
                ] {
                    if timer > 0 {
                        chunk = chunk.min(timer);
                    }
                }
            }
            let to_sample =
                ((CPU_HZ as u32 - self.sample_acc) as u64).div_ceil(SAMPLE_RATE) as u32;
            chunk = chunk.min(to_sample.max(1));
            remaining -= chunk;

            if self.master_on {
                self.frame_seq_timer += chunk;
                if self.frame_seq_timer >= 32768 {
                    self.frame_seq_timer = 0;
                    match self.frame_seq_step {
                        0 | 4 => self.clock_length(),
                        2 | 6 => {
                            self.clock_length();
                            self.clock_sweep();
                        }
                        7 => self.clock_envelope(),
                        _ => {}
                    }
                    self.frame_seq_step = (self.frame_seq_step + 1) % 8;
                }
                // Quadradas: passo de duty a cada (2048-freq)*16 ciclos
                // (freq = 131072/(2048-freq) Hz).
                if self.ch1_phase > 0 {
                    self.ch1_phase -= chunk.min(self.ch1_phase);
                    if self.ch1_phase == 0 {
                        self.ch1_phase = (2048 - self.ch1_freq) * 16;
                        self.duty_pos[0] = (self.duty_pos[0] + 1) % 8;
                    }
                }
                if self.ch2_phase > 0 {
                    self.ch2_phase -= chunk.min(self.ch2_phase);
                    if self.ch2_phase == 0 {
                        self.ch2_phase = (2048 - self.ch2_freq) * 16;
                        self.duty_pos[1] = (self.duty_pos[1] + 1) % 8;
                    }
                }
                // Wave: amostra a cada (2048-freq)*8 ciclos.
                if self.ch3_phase > 0 {
                    self.ch3_phase -= chunk.min(self.ch3_phase);
                    if self.ch3_phase == 0 {
                        self.ch3_phase = (2048 - self.ch3_freq) * 8;
                        let two_banks = self.pending_wave & 0x40 != 0;
                        let total = if two_banks { 64 } else { 32 };
                        self.ch3_pos = (self.ch3_pos + 1) % total;
                    }
                }
                // Ruído: LFSR no clock do divisor/shift.
                if self.ch4_phase > 0 {
                    self.ch4_phase -= chunk.min(self.ch4_phase);
                    if self.ch4_phase == 0 {
                        self.ch4_phase = Self::noise_period(self.pending_noise);
                        let bit = (self.ch4_lfsr & 1) ^ ((self.ch4_lfsr >> 1) & 1);
                        self.ch4_lfsr = (self.ch4_lfsr >> 1) | (bit << 14);
                        if self.pending_noise & 0x0008 != 0 {
                            self.ch4_lfsr = (self.ch4_lfsr & !0x40) | (bit << 6);
                        }
                    }
                }
            }
            self.sample_acc += chunk * SAMPLE_RATE as u32;
            if self.sample_acc >= CPU_HZ as u32 {
                self.sample_acc -= CPU_HZ as u32;
                let (l, r) = self.sample(io);
                let (l, r) = self.lowpass(l, r);
                out.extend_from_slice(&[l, r]);
            }
        }
    }

    pub(super) fn sample(&mut self, io: &[u8; 0x400]) -> (i16, i16) {
        let sndcnt_l = u16::from_le_bytes([io[0x080], io[0x081]]);
        let sndcnt_h = u16::from_le_bytes([io[0x082], io[0x083]]);
        if !self.master_on {
            return (0, 0);
        }
        let master_l = ((sndcnt_l >> 4) & 7) as i32 + 1;
        let master_r = (sndcnt_l & 7) as i32 + 1;
        // SOUNDCNT_L: bits 8-11 = canais direita, 12-15 = esquerda.
        let mut psg = [0i32; 2]; // L, R
        let mut add_ch = |ch: usize, v: i32| {
            if sndcnt_l & (0x0100 << ch) != 0 {
                psg[1] += v;
            }
            if sndcnt_l & (0x1000 << ch) != 0 {
                psg[0] += v;
            }
        };
        if self.ch1_enabled && self.dac_on[0] {
            let on = PSG_DUTY[self.ch1_duty as usize][self.duty_pos[0] as usize] != 0;
            add_ch(0, if on { self.ch1_vol } else { -self.ch1_vol });
        }
        if self.ch2_enabled && self.dac_on[1] {
            let on = PSG_DUTY[self.ch2_duty as usize][self.duty_pos[1] as usize] != 0;
            add_ch(1, if on { self.ch2_vol } else { -self.ch2_vol });
        }
        if self.ch3_enabled && self.dac_on[2] {
            let cnt_h = u16::from_le_bytes([io[0x072], io[0x073]]);
            let vol_code = (cnt_h >> 13) & 3;
            let force_75 = cnt_h & 0x8000 != 0;
            // escala em quartos: 0, 4 (100%), 2 (50%), 1 (25%), 3 (75%)
            let scale = if force_75 {
                3
            } else {
                [0, 4, 2, 1][vol_code as usize]
            };
            if scale != 0 {
                let two_banks = self.pending_wave & 0x40 != 0;
                let bank = (self.pending_wave >> 5) & 1;
                let idx = self.ch3_pos as usize;
                let ram = if two_banks {
                    // 64 amostras: começa no banco selecionado e segue
                    // pro outro.
                    let first = if bank == 0 { &self.wave_ram } else { &self.wave_ram_b };
                    let second = if bank == 0 { &self.wave_ram_b } else { &self.wave_ram };
                    if idx < 32 { first } else { second }
                } else if bank == 0 {
                    &self.wave_ram
                } else {
                    &self.wave_ram_b
                };
                let byte = ram[(idx % 32) / 2];
                let nib = if idx % 2 == 0 { byte >> 4 } else { byte & 0xF } as i32;
                add_ch(2, (nib - 8) * scale / 2);
            }
        }
        if self.ch4_enabled && self.dac_on[3] {
            let on = self.ch4_lfsr & 1 == 0;
            add_ch(3, if on { self.ch4_vol } else { -self.ch4_vol });
        }
        // Mix no domínio de 10 bits do hardware (GBATEK): cada FIFO
        // em 100% cobre a faixa inteira (+/-512), cada PSG no máximo
        // um quarto (+/-128 com master 7 e razão 100%); somados, os
        // seis canais chegam a 3x a faixa. Antes o PSG entrava ~5x
        // mais baixo que o DirectSound e a soma estourava num clamp
        // duro em i16 (Metroid Fusion: "som estourando").
        // Razão 3 é proibida no GBATEK; trata como 100% (antes era
        // índice fora do vetor).
        let psg_vol = [25, 50, 100, 100][(sndcnt_h & 3) as usize];
        let mut left = psg[0] * master_l * psg_vol / 100;
        let mut right = psg[1] * master_r * psg_vol / 100;
        // DirectSound
        for fifo_idx in 0..2 {
            let (enable_r, enable_l, vol_full) = if fifo_idx == 0 {
                (sndcnt_h & 0x0100 != 0, sndcnt_h & 0x0200 != 0, sndcnt_h & 0x0004 != 0)
            } else {
                (sndcnt_h & 0x1000 != 0, sndcnt_h & 0x2000 != 0, sndcnt_h & 0x0008 != 0)
            };
            let v = self.ds_current[fifo_idx] as i32 * if vol_full { 4 } else { 2 };
            if enable_l {
                left += v;
            }
            if enable_r {
                right += v;
            }
        }
        // SOUNDBIAS (default 0x200) só desloca o centro do PWM e o
        // hardware corta em 0..1023; aplicar esse corte aqui
        // reintroduziria o achatamento duro e o bias como DC. O
        // limitador suave abaixo faz o papel audível dele.
        (soft_clip(left), soft_clip(right))
    }
}

/// Limitador suave da saída de 10 bits pra i16: linear até 384
/// (75% da faixa, nível normal intacto), acima comprime com joelho
/// racional de inclinação contínua até a assíntota 512 — pico de
/// FIFO+PSG satura macio em vez de achatar no clamp duro, que era
/// o estouro audível. Sem estado: savestate não muda.
fn soft_clip(x: i32) -> i16 {
    const LIMIAR: i32 = 384;
    let a = x.abs();
    let y = if a <= LIMIAR {
        a
    } else {
        let d = a - LIMIAR;
        LIMIAR + (512 - LIMIAR) * d / (d + (512 - LIMIAR))
    };
    (x.signum() * y * 64).clamp(-32768, 32767) as i16
}
