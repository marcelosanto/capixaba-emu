//! APU do Game Boy: 4 canais (2 quadrados c/ sweep/envelope, onda, ruído),
//! frame sequencer de 512 Hz, mixagem estéreo 44,1 kHz (i16 intercalado).
//! Timing por ciclo de CPU; sem os quirks analógicos mais finos
//! (ex.: zombie mode do envelope), suficiente pra jogos.

pub const SAMPLE_RATE: u32 = 44_100;
const CPU_HZ: u32 = 4_194_304;
const DUTY: [[u8; 8]; 4] = [
    [0, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 1, 1, 1],
    [0, 1, 1, 1, 1, 1, 1, 0],
];
const READ_OR: [u8; 0x17] = [
    0x80, 0x3F, 0x00, 0xFF, 0xBF, // NR10-14
    0xFF, 0x3F, 0x00, 0xFF, 0xBF, // NR20-24 (FF15 não existe)
    0x7F, 0xFF, 0x9F, 0xFF, 0xBF, // NR30-34
    0xFF, 0xFF, 0x00, 0x00, 0xBF, // NR40-44 (FF1F/FF20 leitura)
    0x00, 0x00, 0x70,             // NR50-52
];

#[derive(Clone, Copy, Default)]
struct Square {
    enabled: bool,
    dac: bool,
    freq: u16,
    timer: u32,
    duty_pos: usize,
    length: u16,
    length_enabled: bool,
    volume: u8,
    env_timer: u8,
    // sweep (só canal 1)
    sweep_timer: u8,
    sweep_freq: u16,
    sweep_enabled: bool,
    sweep_negate_used: bool,
}

#[derive(Clone, Copy, Default)]
struct Wave {
    enabled: bool,
    dac: bool,
    freq: u16,
    timer: u32,
    pos: usize,
    length: u16,
    length_enabled: bool,
}

#[derive(Clone, Copy, Default)]
struct Noise {
    enabled: bool,
    dac: bool,
    timer: u32,
    lfsr: u16,
    length: u16,
    length_enabled: bool,
    volume: u8,
    env_timer: u8,
}

#[derive(Clone)]
pub struct Apu {
    regs: [u8; 0x17], // FF10..FF26
    wave_ram: [u8; 16],
    power: bool,
    ch1: Square,
    ch2: Square,
    ch3: Wave,
    ch4: Noise,
    frame_seq_timer: u32,
    frame_seq_step: u8,
    sample_acc: u32,
    hp_left: f32,
    hp_right: f32,
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}

impl Apu {
    pub fn new() -> Self {
        let mut regs = [0u8; 0x17];
        // Estado pós-boot DMG
        regs[0x00] = 0x80; // NR10
        regs[0x01] = 0xBF; // NR11
        regs[0x02] = 0xF3; // NR12
        regs[0x04] = 0xBF; // NR14
        regs[0x06] = 0x3F; // NR21
        regs[0x07] = 0x00; // NR22
        regs[0x09] = 0xBF; // NR24
        regs[0x0A] = 0x7F; // NR30
        regs[0x0B] = 0xFF; // NR31
        regs[0x0C] = 0x9F; // NR32
        regs[0x0E] = 0xBF; // NR34
        regs[0x10] = 0xFF; // NR41
        regs[0x11] = 0x00; // NR42
        regs[0x12] = 0x00; // NR43
        regs[0x13] = 0xBF; // NR44
        regs[0x14] = 0x77; // NR50
        regs[0x15] = 0xF3; // NR51
        regs[0x16] = 0xF1; // NR52
        Self {
            regs,
            wave_ram: [
                0x84, 0x40, 0x43, 0xAA, 0x2D, 0x78, 0x92, 0x3C,
                0x60, 0x59, 0x59, 0xB0, 0x34, 0xB8, 0x2E, 0xDA,
            ],
            power: true,
            ch1: Square::default(),
            ch2: Square::default(),
            ch3: Wave::default(),
            ch4: Noise::default(),
            frame_seq_timer: 0,
            frame_seq_step: 0,
            sample_acc: 0,
            hp_left: 0.0,
            hp_right: 0.0,
        }
    }

    pub fn read(&self, reg: u8) -> u8 {
        match reg {
            0x10..=0x26 => {
                let i = (reg - 0x10) as usize;
                if reg == 0x26 {
                    let status = (self.ch1.enabled as u8)
                        | ((self.ch2.enabled as u8) << 1)
                        | ((self.ch3.enabled as u8) << 2)
                        | ((self.ch4.enabled as u8) << 3);
                    READ_OR[i] | if self.power { 0x80 } else { 0 } | status
                } else {
                    self.regs[i] | READ_OR[i]
                }
            }
            0x30..=0x3F => self.wave_ram[(reg - 0x30) as usize],
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, reg: u8, val: u8, cgb: bool) {
        match reg {
            0x30..=0x3F => {
                self.wave_ram[(reg - 0x30) as usize] = val;
                return;
            }
            0x26 => {
                let on = val & 0x80 != 0;
                if on && !self.power {
                    self.power = true;
                    self.frame_seq_step = 0;
                    self.frame_seq_timer = 0;
                } else if !on && self.power {
                    self.power = false;
                    // Desligar limpa os registradores (wave RAM fica)
                    self.regs = [0; 0x17];
                    self.ch1.enabled = false;
                    self.ch2.enabled = false;
                    self.ch3.enabled = false;
                    self.ch4.enabled = false;
                }
                return;
            }
            0x10..=0x25 => {}
            _ => return,
        }
        if !self.power {
            // No DMG, registradores de length aceitam escrita com APU desligada
            if !cgb && matches!(reg, 0x11 | 0x16 | 0x1B | 0x20) {
                self.regs[(reg - 0x10) as usize] = val;
                self.load_length(reg, val);
            }
            return;
        }
        // Quirk: limpar o bit negate do sweep depois de ele ter sido
        // usado desliga o canal 1 (dmg_sound).
        if reg == 0x10
            && self.regs[0] & 0x08 != 0
            && val & 0x08 == 0
            && self.ch1.sweep_negate_used
        {
            self.ch1.enabled = false;
        }
        self.regs[(reg - 0x10) as usize] = val;
        match reg {
            0x11 | 0x16 | 0x1B | 0x20 => self.load_length(reg, val),
            0x12 => {
                self.ch1.dac = val & 0xF8 != 0;
                if !self.ch1.dac { self.ch1.enabled = false; }
            }
            0x17 => {
                self.ch2.dac = val & 0xF8 != 0;
                if !self.ch2.dac { self.ch2.enabled = false; }
            }
            0x1A => {
                self.ch3.dac = val & 0x80 != 0;
                if !self.ch3.dac { self.ch3.enabled = false; }
            }
            0x21 => {
                self.ch4.dac = val & 0xF8 != 0;
                if !self.ch4.dac { self.ch4.enabled = false; }
            }
            0x13 => self.ch1.freq = (self.ch1.freq & 0x700) | val as u16,
            0x18 => self.ch2.freq = (self.ch2.freq & 0x700) | val as u16,
            0x1D => self.ch3.freq = (self.ch3.freq & 0x700) | val as u16,
            0x14 => {
                self.ch1.freq = (self.ch1.freq & 0xFF) | (((val & 7) as u16) << 8);
                self.set_length_enabled(1, val);
                if val & 0x80 != 0 { self.trigger_square(true); }
            }
            0x19 => {
                self.ch2.freq = (self.ch2.freq & 0xFF) | (((val & 7) as u16) << 8);
                self.set_length_enabled(2, val);
                if val & 0x80 != 0 { self.trigger_square(false); }
            }
            0x1E => {
                self.ch3.freq = (self.ch3.freq & 0xFF) | (((val & 7) as u16) << 8);
                self.set_length_enabled(3, val);
                if val & 0x80 != 0 { self.trigger_wave(); }
            }
            0x23 => {
                self.set_length_enabled(4, val);
                if val & 0x80 != 0 { self.trigger_noise(); }
            }
            _ => {}
        }
    }

    /// Ligar o length num passo ímpar do frame sequencer (o próximo
    /// passo não clocka length) clocka o length na hora — quirk do
    /// hardware (dmg_sound 03). Sem trigger junto, pode desligar.
    fn set_length_enabled(&mut self, ch: u8, val: u8) {
        let enable = val & 0x40 != 0;
        let trigger = val & 0x80 != 0;
        macro_rules! apply {
            ($c:expr) => {{
                if enable && !$c.length_enabled && self.frame_seq_step % 2 == 1 {
                    if $c.length > 0 {
                        $c.length -= 1;
                        if $c.length == 0 && !trigger {
                            $c.enabled = false;
                        }
                    }
                }
                $c.length_enabled = enable;
            }};
        }
        match ch {
            1 => apply!(self.ch1),
            2 => apply!(self.ch2),
            3 => apply!(self.ch3),
            _ => apply!(self.ch4),
        }
    }

    fn load_length(&mut self, reg: u8, val: u8) {
        match reg {
            0x11 => self.ch1.length = 64 - (val & 0x3F) as u16,
            0x16 => self.ch2.length = 64 - (val & 0x3F) as u16,
            0x1B => self.ch3.length = 256 - val as u16,
            0x20 => self.ch4.length = 64 - (val & 0x3F) as u16,
            _ => {}
        }
    }

    fn trigger_square(&mut self, first: bool) {
        let (nr12, nr11) = if first { (0x02, 0x01) } else { (0x07, 0x06) };
        let env = self.regs[nr12];
        let duty = self.regs[nr11] >> 6;
        let ch = if first { &mut self.ch1 } else { &mut self.ch2 };
        ch.enabled = ch.dac;
        if ch.length == 0 { ch.length = if ch.length_enabled && self.frame_seq_step % 2 == 1 { 63 } else { 64 }; }
        ch.timer = (2048 - ch.freq as u32) * 4;
        ch.duty_pos = 0;
        let _ = duty;
        ch.volume = env >> 4;
        ch.env_timer = (env & 7).max(1);
        if first {
            let sweep = self.regs[0x00];
            self.ch1.sweep_freq = self.ch1.freq;
            self.ch1.sweep_timer = ((sweep >> 4) & 7).max(1);
            self.ch1.sweep_enabled = (sweep >> 4) & 7 != 0 || sweep & 7 != 0;
            self.ch1.sweep_negate_used = false;
            if sweep & 7 != 0 {
                self.sweep_calc(); // pode desligar por overflow já no trigger
            }
        }
    }

    fn trigger_wave(&mut self) {
        self.ch3.enabled = self.ch3.dac;
        if self.ch3.length == 0 { self.ch3.length = if self.ch3.length_enabled && self.frame_seq_step % 2 == 1 { 255 } else { 256 }; }
        self.ch3.timer = (2048 - self.ch3.freq as u32) * 2;
        self.ch3.pos = 0;
    }

    fn trigger_noise(&mut self) {
        let env = self.regs[0x11];
        self.ch4.enabled = self.ch4.dac;
        if self.ch4.length == 0 { self.ch4.length = if self.ch4.length_enabled && self.frame_seq_step % 2 == 1 { 63 } else { 64 }; }
        self.ch4.timer = self.noise_period();
        self.ch4.lfsr = 0x7FFF;
        self.ch4.volume = env >> 4;
        self.ch4.env_timer = (env & 7).max(1);
    }

    fn noise_period(&self) -> u32 {
        let nr43 = self.regs[0x12];
        let divisor = [8u32, 16, 32, 48, 64, 80, 96, 112][(nr43 & 7) as usize];
        divisor << (nr43 >> 4)
    }

    fn sweep_calc(&mut self) -> u16 {
        let sweep = self.regs[0x00];
        let shift = sweep & 7;
        let delta = self.ch1.sweep_freq >> shift;
        let new_freq = if sweep & 0x08 != 0 {
            self.ch1.sweep_negate_used = true;
            self.ch1.sweep_freq.wrapping_sub(delta)
        } else {
            self.ch1.sweep_freq.wrapping_add(delta)
        };
        if new_freq > 2047 {
            self.ch1.enabled = false;
        }
        new_freq
    }

    fn clock_length(&mut self) {
        macro_rules! len {
            ($ch:expr) => {
                if $ch.length_enabled && $ch.length > 0 {
                    $ch.length -= 1;
                    if $ch.length == 0 {
                        $ch.enabled = false;
                    }
                }
            };
        }
        len!(self.ch1);
        len!(self.ch2);
        len!(self.ch3);
        len!(self.ch4);
    }

    fn clock_sweep(&mut self) {
        if !self.ch1.sweep_enabled {
            return;
        }
        if self.ch1.sweep_timer > 0 {
            self.ch1.sweep_timer -= 1;
        }
        if self.ch1.sweep_timer == 0 {
            let sweep = self.regs[0x00];
            let period = (sweep >> 4) & 7;
            self.ch1.sweep_timer = period.max(1);
            if period != 0 && sweep & 7 != 0 {
                let new_freq = self.sweep_calc();
                if new_freq <= 2047 {
                    self.ch1.sweep_freq = new_freq;
                    self.ch1.freq = new_freq;
                    self.sweep_calc(); // segundo cálculo só pra checar overflow
                }
            }
        }
    }

    fn clock_envelope(&mut self) {
        fn env(volume: &mut u8, timer: &mut u8, reg: u8) {
            let period = reg & 7;
            if period == 0 {
                return;
            }
            if *timer > 0 {
                *timer -= 1;
            }
            if *timer == 0 {
                *timer = period;
                if reg & 0x08 != 0 {
                    if *volume < 15 { *volume += 1; }
                } else if *volume > 0 {
                    *volume -= 1;
                }
            }
        }
        let (r1, r2, r4) = (self.regs[0x02], self.regs[0x07], self.regs[0x11]);
        env(&mut self.ch1.volume, &mut self.ch1.env_timer, r1);
        env(&mut self.ch2.volume, &mut self.ch2.env_timer, r2);
        env(&mut self.ch4.volume, &mut self.ch4.env_timer, r4);
    }

    fn square_out(&self, ch: &Square, duty_reg: usize) -> f32 {
        if !ch.enabled || !ch.dac {
            return 0.0;
        }
        let duty = (self.regs[duty_reg] >> 6) as usize;
        if DUTY[duty][ch.duty_pos] == 1 {
            ch.volume as f32 / 15.0
        } else {
            0.0
        }
    }

    fn wave_out(&self) -> f32 {
        if !self.ch3.enabled || !self.ch3.dac {
            return 0.0;
        }
        let byte = self.wave_ram[self.ch3.pos / 2];
        let nibble = if self.ch3.pos % 2 == 0 { byte >> 4 } else { byte & 0xF };
        let shifted = match (self.regs[0x0C] >> 5) & 3 {
            0 => 0,
            1 => nibble,
            2 => nibble >> 1,
            _ => nibble >> 2,
        };
        shifted as f32 / 15.0
    }

    fn noise_out(&self) -> f32 {
        if !self.ch4.enabled || !self.ch4.dac {
            return 0.0;
        }
        if self.ch4.lfsr & 1 == 0 {
            self.ch4.volume as f32 / 15.0
        } else {
            0.0
        }
    }

    /// Avança `cycles` ciclos de CPU, gerando amostras estéreo em `out`.
    /// Orientado a eventos: pula direto pro próximo vencimento
    /// (frame sequencer, timer de canal ou próxima amostra).
    pub fn tick(&mut self, cycles: u32, out: &mut Vec<i16>) {
        // Caminho rápido: o tick chega a cada acesso de memória (4
        // ciclos) e amostra só vence a cada ~95 ciclos. Sem amostra
        // nem vencimento de timer/frame sequencer neste passo, só
        // desconta os timers — mesmo estado final do laço abaixo,
        // sem div_ceil nem mixagem. Timer em 0 (canal parado ou
        // estado restaurado) não recarrega, igual ao laço.
        if cycles > 0
            && self.sample_acc as u64 + cycles as u64 * (SAMPLE_RATE as u64)
                < (CPU_HZ as u64)
            && (!self.power
                || (self.frame_seq_timer < 8192
                    && cycles < 8192 - self.frame_seq_timer
                    && [self.ch1.timer, self.ch2.timer, self.ch3.timer, self.ch4.timer]
                        .iter()
                        .all(|&t| t == 0 || cycles < t)))
        {
            self.sample_acc += cycles * SAMPLE_RATE;
            if self.power {
                self.frame_seq_timer += cycles;
                for timer in [
                    &mut self.ch1.timer, &mut self.ch2.timer,
                    &mut self.ch3.timer, &mut self.ch4.timer,
                ] {
                    if *timer > 0 {
                        *timer -= cycles;
                    }
                }
            }
            return;
        }
        let mut remaining = cycles;
        while remaining > 0 {
            let mut chunk = remaining;
            if self.power {
                chunk = chunk.min(8192 - self.frame_seq_timer);
                for timer in [
                    self.ch1.timer, self.ch2.timer,
                    self.ch3.timer, self.ch4.timer,
                ] {
                    if timer > 0 {
                        chunk = chunk.min(timer);
                    }
                }
            }
            let to_sample = (CPU_HZ - self.sample_acc).div_ceil(SAMPLE_RATE);
            chunk = chunk.min(to_sample.max(1));
            remaining -= chunk;

            if self.power {
                self.frame_seq_timer += chunk;
                if self.frame_seq_timer >= 8192 {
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
                for ch in [&mut self.ch1, &mut self.ch2] {
                    if ch.timer > 0 {
                        ch.timer -= chunk.min(ch.timer);
                        if ch.timer == 0 {
                            ch.timer = (2048 - ch.freq as u32) * 4;
                            ch.duty_pos = (ch.duty_pos + 1) % 8;
                        }
                    }
                }
                if self.ch3.timer > 0 {
                    self.ch3.timer -= chunk.min(self.ch3.timer);
                    if self.ch3.timer == 0 {
                        self.ch3.timer = (2048 - self.ch3.freq as u32) * 2;
                        self.ch3.pos = (self.ch3.pos + 1) % 32;
                    }
                }
                if self.ch4.timer > 0 {
                    self.ch4.timer -= chunk.min(self.ch4.timer);
                    if self.ch4.timer == 0 {
                        self.ch4.timer = self.noise_period();
                        let xor = (self.ch4.lfsr & 1) ^ ((self.ch4.lfsr >> 1) & 1);
                        self.ch4.lfsr = (self.ch4.lfsr >> 1) | (xor << 14);
                        if self.regs[0x12] & 0x08 != 0 {
                            self.ch4.lfsr = (self.ch4.lfsr & !0x40) | (xor << 6);
                        }
                    }
                }
            }
            self.sample_acc += chunk * SAMPLE_RATE;
            if self.sample_acc >= CPU_HZ {
                self.sample_acc -= CPU_HZ;
                let (l, r) = self.mix();
                out.push(l);
                out.push(r);
            }
        }
    }

    fn mix(&mut self) -> (i16, i16) {
        if !self.power {
            return (0, 0);
        }
        let outs = [
            self.square_out(&self.ch1, 0x01),
            self.square_out(&self.ch2, 0x06),
            self.wave_out(),
            self.noise_out(),
        ];
        let pan = self.regs[0x15]; // NR51
        let master = self.regs[0x14]; // NR50
        let mut left = 0.0f32;
        let mut right = 0.0f32;
        for (i, &o) in outs.iter().enumerate() {
            // DAC ligado gera offset mesmo em silêncio; centraliza em 0
            let dac_on = [self.ch1.dac, self.ch2.dac, self.ch3.dac, self.ch4.dac][i];
            let v = if dac_on { o - 0.5 } else { 0.0 };
            if pan & (1 << (i + 4)) != 0 {
                left += v;
            }
            if pan & (1 << i) != 0 {
                right += v;
            }
        }
        left *= ((master >> 4) & 7) as f32 / 7.0;
        right *= (master & 7) as f32 / 7.0;
        // High-pass simples pra tirar DC
        self.hp_left += 0.003 * (left - self.hp_left);
        self.hp_right += 0.003 * (right - self.hp_right);
        let l = ((left - self.hp_left) * 0.25 * i16::MAX as f32).clamp(-32768.0, 32767.0);
        let r = ((right - self.hp_right) * 0.25 * i16::MAX as f32).clamp(-32768.0, 32767.0);
        (l as i16, r as i16)
    }

    // ---------- savestate ----------
    pub(crate) fn sample_phase(&self) -> u32 { self.sample_acc }
    pub(crate) fn set_sample_phase(&mut self, phase: u32) { self.sample_acc = phase % CPU_HZ; }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&self.regs);
        out.extend_from_slice(&self.wave_ram);
        out.push(self.power as u8);
        out.push(self.frame_seq_step);
        out.extend_from_slice(&self.frame_seq_timer.to_le_bytes());
        for ch in [&self.ch1, &self.ch2] {
            out.extend_from_slice(&[
                ch.enabled as u8, ch.dac as u8, ch.duty_pos as u8,
                ch.length_enabled as u8, ch.volume, ch.env_timer,
                ch.sweep_timer, ch.sweep_enabled as u8, ch.sweep_negate_used as u8,
            ]);
            out.extend_from_slice(&ch.freq.to_le_bytes());
            out.extend_from_slice(&ch.timer.to_le_bytes());
            out.extend_from_slice(&ch.length.to_le_bytes());
            out.extend_from_slice(&ch.sweep_freq.to_le_bytes());
        }
        out.extend_from_slice(&[
            self.ch3.enabled as u8, self.ch3.dac as u8,
            self.ch3.pos as u8, self.ch3.length_enabled as u8,
        ]);
        out.extend_from_slice(&self.ch3.freq.to_le_bytes());
        out.extend_from_slice(&self.ch3.timer.to_le_bytes());
        out.extend_from_slice(&self.ch3.length.to_le_bytes());
        out.extend_from_slice(&[
            self.ch4.enabled as u8, self.ch4.dac as u8,
            self.ch4.length_enabled as u8, self.ch4.volume, self.ch4.env_timer,
        ]);
        out.extend_from_slice(&self.ch4.timer.to_le_bytes());
        out.extend_from_slice(&self.ch4.lfsr.to_le_bytes());
        out.extend_from_slice(&self.ch4.length.to_le_bytes());
        out
    }

    pub fn from_bytes(&mut self, data: &[u8]) -> bool {
        let mut r = crate::Reader::new(data);
        let Some(v) = r.take(0x17) else { return false };
        self.regs.copy_from_slice(v);
        let Some(v) = r.take(16) else { return false };
        self.wave_ram.copy_from_slice(v);
        let Some(v) = r.take(2) else { return false };
        self.power = v[0] != 0;
        self.frame_seq_step = v[1] % 8;
        let Some(v) = r.u32() else { return false };
        self.frame_seq_timer = v;
        for ch in [&mut self.ch1, &mut self.ch2] {
            let Some(v) = r.take(9) else { return false };
            ch.enabled = v[0] != 0; ch.dac = v[1] != 0;
            ch.duty_pos = (v[2] % 8) as usize;
            ch.length_enabled = v[3] != 0; ch.volume = v[4] & 0xF;
            ch.env_timer = v[5]; ch.sweep_timer = v[6];
            ch.sweep_enabled = v[7] != 0; ch.sweep_negate_used = v[8] != 0;
            let Some(v) = r.take(2) else { return false };
            ch.freq = u16::from_le_bytes([v[0], v[1]]) & 0x7FF;
            let Some(v) = r.u32() else { return false };
            ch.timer = v;
            let Some(v) = r.take(2) else { return false };
            ch.length = u16::from_le_bytes([v[0], v[1]]);
            let Some(v) = r.take(2) else { return false };
            ch.sweep_freq = u16::from_le_bytes([v[0], v[1]]) & 0x7FF;
        }
        let Some(v) = r.take(4) else { return false };
        self.ch3.enabled = v[0] != 0; self.ch3.dac = v[1] != 0;
        self.ch3.pos = (v[2] % 32) as usize; self.ch3.length_enabled = v[3] != 0;
        let Some(v) = r.take(2) else { return false };
        self.ch3.freq = u16::from_le_bytes([v[0], v[1]]) & 0x7FF;
        let Some(v) = r.u32() else { return false };
        self.ch3.timer = v;
        let Some(v) = r.take(2) else { return false };
        self.ch3.length = u16::from_le_bytes([v[0], v[1]]);
        let Some(v) = r.take(5) else { return false };
        self.ch4.enabled = v[0] != 0; self.ch4.dac = v[1] != 0;
        self.ch4.length_enabled = v[2] != 0; self.ch4.volume = v[3] & 0xF;
        self.ch4.env_timer = v[4];
        let Some(v) = r.u32() else { return false };
        self.ch4.timer = v;
        let Some(v) = r.take(2) else { return false };
        self.ch4.lfsr = u16::from_le_bytes([v[0], v[1]]);
        let Some(v) = r.take(2) else { return false };
        self.ch4.length = u16::from_le_bytes([v[0], v[1]]);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apu_on() -> Apu {
        let mut a = Apu::new();
        a.write(0x26, 0x80, false);
        a
    }

    #[test]
    fn length_extra_clock_em_passo_impar() {
        let mut a = apu_on();
        a.write(0x16, 0x80, false); // duty
        a.write(0x17, 0xF0, false); // DAC + volume
        a.write(0x19, 0x80, false); // trigger sem length
        assert!(a.ch2.enabled);
        a.ch2.length = 2;
        a.frame_seq_step = 1; // ímpar: próximo passo não clocka length
        a.write(0x19, 0x40, false); // liga length -> clock extra
        assert_eq!(a.ch2.length, 1);
        a.write(0x19, 0x00, false);
        a.write(0x19, 0x40, false);
        assert_eq!(a.ch2.length, 0);
        assert!(!a.ch2.enabled, "length zerou sem trigger: desliga");
    }

    #[test]
    fn tick_em_passos_curtos_igual_ao_bloco() {
        // O caminho rápido do tick (sem amostra/vencimento no passo)
        // tem de produzir amostras e estado idênticos ao laço geral.
        let setup = || {
            let mut a = apu_on();
            a.write(0x11, 0x80, false);
            a.write(0x12, 0xF2, false);
            a.write(0x13, 0x00, false);
            a.write(0x14, 0x85, false); // quadrada 1
            a.write(0x16, 0x40, false);
            a.write(0x17, 0xE1, false);
            a.write(0x18, 0x80, false);
            a.write(0x19, 0x86, false); // quadrada 2
            a.write(0x1A, 0x80, false);
            a.write(0x1C, 0x20, false);
            a.write(0x1D, 0x00, false);
            a.write(0x1E, 0x87, false); // onda
            a.write(0x21, 0xF1, false);
            a.write(0x22, 0x22, false);
            a.write(0x23, 0x80, false); // ruído
            a.write(0x24, 0x77, false);
            a.write(0x25, 0xFF, false);
            a
        };
        for total in [4u32, 95, 8192, 70_224, 200_000] {
            let mut bloco = setup();
            let mut esperado = Vec::new();
            bloco.tick(total, &mut esperado);
            let mut passos = setup();
            let mut obtido = Vec::new();
            let mut feito = 0;
            while feito < total {
                let passo = (total - feito).min(4);
                passos.tick(passo, &mut obtido);
                feito += passo;
            }
            assert_eq!(obtido, esperado, "amostras divergem em {total} ciclos");
            assert_eq!(passos.to_bytes(), bloco.to_bytes(), "estado diverge em {total}");
            assert_eq!(passos.sample_phase(), bloco.sample_phase());
        }
        // Desligada: só silêncio, fase avança igual nos dois ritmos.
        let mut bloco = Apu::new();
        bloco.write(0x26, 0x00, false);
        let mut esperado = Vec::new();
        bloco.tick(70_224, &mut esperado);
        let mut passos = Apu::new();
        passos.write(0x26, 0x00, false);
        let mut obtido = Vec::new();
        for _ in 0..70_224 / 4 {
            passos.tick(4, &mut obtido);
        }
        assert_eq!(obtido, esperado);
        assert!(obtido.iter().all(|&s| s == 0));
    }

    #[test]
    fn sweep_negate_limpo_desliga_canal1() {
        let mut a = apu_on();
        a.write(0x10, 0x19, false); // sweep period1, negate, shift1
        a.write(0x11, 0x80, false);
        a.write(0x12, 0xF0, false);
        a.write(0x13, 0x00, false);
        a.write(0x14, 0x84, false); // trigger freq alta
        assert!(a.ch1.enabled);
        assert!(a.ch1.sweep_negate_used);
        a.write(0x10, 0x11, false); // limpa negate
        assert!(!a.ch1.enabled);
    }
}
