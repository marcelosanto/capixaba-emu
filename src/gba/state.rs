//! CAPGBA02 mantém o corpo v1 e acrescenta o estado dos periféricos.
//! Cada escalar da extensão ocupa uma palavra little-endian.
use super::*;
use crate::Reader;

impl Gba {
    // O formato 02 pode terminar antes de RTC1. Só o benchmark usa uma
    // época fixa nesse caso. read_devices sobrescreve a data se ela existir.
    #[cfg(feature = "dev-tools")]
    pub fn load_legacy_benchmark_state(&mut self, data: &[u8]) -> bool {
        data.starts_with(b"CAPGBA02")
            && self.restore_state(data, Some(Self::BENCHMARK_DATE)).is_some()
    }

    pub(super) fn restore_state(&mut self, data: &[u8], fallback: Option<[u8; 7]>) -> Option<()> {
        let mut r = Reader::new(data);
        let extended = match r.take(8)? {
            b"CAPGBA01" => false,
            b"CAPGBA02" | b"CAPGBA03" => true,
            _ => return None,
        };
        // Decodificar fora da sessão ativa. ROM e BIOS nunca vêm do arquivo.
        let mut cpu = Cpu::new();
        for v in &mut cpu.regs {
            *v = r.u32()?;
        }
        cpu.cpsr = r.u32()?;
        for v in cpu.banked.iter_mut().flatten() {
            *v = r.u32()?;
        }
        for v in &mut cpu.spsr {
            *v = r.u32()?;
        }
        let mut b = Bus::new(Arc::from(&[][..]));
        b.save_kind = self.bus.save_kind;
        b.eeprom_fixo_8k = self.bus.eeprom_fixo_8k;
        b.eeprom_janela_total = self.bus.eeprom_janela_total;
        b.rtc.present = self.bus.rtc.present;
        b.rtc.solar_present = self.bus.rtc.solar_present;
        // Nível de luz é ajuste do usuário (menu), não do estado:
        // carregar um slot não muda o sol escolhido.
        b.rtc.solar_level = self.bus.rtc.solar_level;
        if let Some(date) = fallback {
            b.rtc.datetime = date;
        }
        for dest in [
            b.ewram.as_mut_slice(),
            b.iwram.as_mut_slice(),
            b.io.as_mut_slice(),
            b.palette.as_mut_slice(),
            b.vram.as_mut_slice(),
            b.oam.as_mut_slice(),
        ] {
            dest.copy_from_slice(r.take(dest.len())?);
        }
        let size = r.u32()? as usize;
        if !self.accepts_save_size(size) {
            return None;
        }
        b.save = r.take(size)?.to_vec();
        if extended {
            b.read_devices(&mut r)?;
        } else {
            // v1 não registrava fases, filas nem posições internas de DMA.
            b.current_pc = cpu.regs[15];
            for i in 0..4 {
                let off = 0x100 + i * 4;
                let counter = b.io16(off);
                b.timers[i] = Timer {
                    reload: counter,
                    counter,
                    control: b.io16(off + 2),
                    prescale_acc: 0,
                };
                let off = 0xb0 + i * 12;
                let src = u32::from_le_bytes(b.io[off..off + 4].try_into().ok()?);
                let dst = u32::from_le_bytes(b.io[off + 4..off + 8].try_into().ok()?);
                let count = b.io16(off + 8);
                let internal_count = if count != 0 {
                    count as u32
                } else if i == 3 {
                    65536
                } else {
                    16384
                };
                b.dma[i] = Dma {
                    src,
                    dst,
                    count,
                    control: b.io16(off + 10),
                    internal_src: src,
                    internal_dst: dst,
                    internal_count,
                };
            }
            for off in (0x60..0xa0).step_by(2) {
                let val = b.io16(off);
                b.sound.write(off, val, &mut b.fifo);
            }
        }
        if r.remaining() != 0 {
            return None;
        }
        b.schedule_timers();
        b.profile = self.bus.profile;
        b.refresh_palette_cache();
        std::mem::swap(&mut b.rom, &mut self.bus.rom);
        std::mem::swap(&mut b.rom_fingerprint, &mut self.bus.rom_fingerprint);
        std::mem::swap(&mut b.bios, &mut self.bus.bios);
        // O Bus temporário nasceu com uma ROM vazia. Refaça os ponteiros
        // depois da troca, antes de qualquer acesso rápido ao cartucho.
        b.refresh_read_pages();
        b.refresh_waitcnt();
        b.refresh_irq_pending();
        cpu.trace_enabled = self.cpu.trace_enabled;
        self.cpu = cpu;
        self.bus = b;
        // Janela de áudio nova: sem eventos pendentes do estado
        // anterior, DirectSound começa da amostra restaurada.
        self.bus.ds_audio_start = self.bus.sound.ds_current;
        self.audio.clear();
        Some(())
    }
}

impl Bus {
    pub(super) fn write_devices(&self, out: &mut Vec<u8>) {
        macro_rules! words {
            ($($x:expr),+ $(,)?) => { $(out.extend_from_slice(&($x as u32).to_le_bytes());)+ };
        }
        words!(
            self.halted,
            self.last_bios_word,
            self.current_pc,
            self.key_state,
            self.flash_state,
            self.flash_bank
        );
        for &v in self.bg_ref.iter().flatten() {
            words!(v);
        }
        for t in &self.timers {
            words!(t.reload, t.counter, t.control, t.prescale_acc);
        }
        for d in &self.dma {
            words!(
                d.src,
                d.dst,
                d.count,
                d.control,
                d.internal_src,
                d.internal_dst,
                d.internal_count
            );
        }
        for q in &self.fifo {
            words!(q.len());
            out.extend(q.iter().map(|&x| x as u8));
        }
        words!(self.eeprom_bits.len());
        out.extend_from_slice(&self.eeprom_bits);
        words!(self.eeprom_read.len());
        out.extend(&self.eeprom_read);
        let s = &self.sound;
        words!(
            s.ch1_freq,
            s.ch1_phase,
            s.ch1_vol,
            s.ch1_duty,
            s.ch1_len,
            s.ch1_enabled,
            s.ch2_freq,
            s.ch2_phase,
            s.ch2_vol,
            s.ch2_duty,
            s.ch2_len,
            s.ch2_enabled,
            s.ch3_phase,
            s.ch3_len,
            s.ch3_enabled,
            s.ch4_lfsr,
            s.ch4_phase,
            s.ch4_vol,
            s.ch4_len,
            s.ch4_enabled,
            s.sample_acc
        );
        out.extend_from_slice(&s.wave_ram);
        out.extend(s.ds_current.map(|x| x as u8));
        // Extensão PSG fiel (0.7.0): estado interno que o formato antigo
        // não tinha. Estados antigos terminam antes daqui e continuam
        // legíveis (a leitura só entra se sobrarem bytes).
        out.extend_from_slice(b"PSG1");
        words!(
            s.ch3_freq,
            s.ch3_pos,
            s.frame_seq_timer,
            s.frame_seq_step,
            s.sweep_timer,
            s.sweep_shadow,
            s.sweep_enabled,
            s.sweep_negate_used,
            s.master_on,
            s.pending_sweep,
            s.pending_wave,
            s.pending_noise
        );
        for i in 0..4 {
            words!(s.dac_on[i], s.len_enable[i], s.env_timer[i], s.pending_env[i]);
        }
        words!(s.duty_pos[0], s.duty_pos[1]);
        out.extend_from_slice(&s.wave_ram_b);
        // Extensão RTC1 (0.8.0): GPIO/RTC S-3511A.
        out.extend_from_slice(b"RTC1");
        let r = &self.rtc;
        words!(r.data, r.direction, r.control, r.status, r.cycle_acc);
        out.extend_from_slice(&r.datetime);
        out.extend_from_slice(&r.alarm);
        // Extensão TIM1 (0.11.0, task 36): temporização do barramento.
        out.extend_from_slice(b"TIM1");
        words!(
            self.last_access,
            self.prefetch_start,
            self.prefetch_halfwords,
            self.access_cycles,
            self.dma_cycles
        );
        // RTC1 já contém os níveis CS e SCK em data. Só uma transferência
        // ativa precisa do sufixo RTC2 após TIM1, antes do selo.
        if r.present && r.cs {
            out.extend_from_slice(b"RTC2");
            out.extend_from_slice(&[
                r.command.is_some() as u8, r.command.unwrap_or(0),
                r.bit_count, r.bits as u8, r.sio_out as u8,
            ]);
            out.extend_from_slice(&r.out_bytes);
            out.extend_from_slice(&r.in_bytes);
        }
        // Extensão SOL1: contador/amostra/CLK do sensor solar.
        // Só em cartucho com sensor — estado dos demais jogos
        // não muda um byte. O nível de luz fica fora (menu).
        if r.solar_present {
            out.extend_from_slice(b"SOL1");
            out.extend_from_slice(&[
                r.solar_counter, r.solar_sample, r.solar_clk as u8,
            ]);
        }
    }

    fn read_devices(&mut self, r: &mut Reader<'_>) -> Option<()> {
        macro_rules! word {
            ($max:expr) => {{
                let v = r.u32()?;
                if v > $max {
                    return None;
                }
                v
            }};
        }
        self.halted = word!(1) != 0;
        self.last_bios_word = r.u32()?;
        self.current_pc = r.u32()?;
        self.key_state = r.u32()?.try_into().ok()?;
        self.flash_state = r.u32()?.try_into().ok()?;
        self.flash_bank = word!((self.save_kind == SaveKind::Flash128) as u32) as usize;
        for v in self.bg_ref.iter_mut().flatten() {
            *v = r.u32()? as i32;
        }
        for t in &mut self.timers {
            t.reload = r.u32()?.try_into().ok()?;
            t.counter = r.u32()?.try_into().ok()?;
            t.control = r.u32()?.try_into().ok()?;
            t.prescale_acc = word!(1023);
        }
        for d in &mut self.dma {
            d.src = r.u32()?;
            d.dst = r.u32()?;
            d.count = r.u32()?.try_into().ok()?;
            d.control = r.u32()?.try_into().ok()?;
            d.internal_src = r.u32()?;
            d.internal_dst = r.u32()?;
            d.internal_count = word!(65536);
        }
        for q in &mut self.fifo {
            let n = word!(32) as usize; // FIFO de hardware: 32 bytes
            q.extend(r.take(n)?.iter().map(|&x| x as i8));
        }
        let n = word!(81) as usize;
        self.eeprom_bits.extend_from_slice(r.take(n)?);
        let n = word!(68) as usize;
        self.eeprom_read.extend(r.take(n)?);
        if self
            .eeprom_bits
            .iter()
            .chain(&self.eeprom_read)
            .any(|&bit| bit > 1)
        {
            return None;
        }
        let s = &mut self.sound;
        s.ch1_freq = word!(2047);
        s.ch1_phase = r.u32()?;
        s.ch1_vol = word!(15) as i32;
        s.ch1_duty = word!(3);
        s.ch1_len = r.u32()?;
        s.ch1_enabled = word!(1) != 0;
        s.ch2_freq = word!(2047);
        s.ch2_phase = r.u32()?;
        s.ch2_vol = word!(15) as i32;
        s.ch2_duty = word!(3);
        s.ch2_len = r.u32()?;
        s.ch2_enabled = word!(1) != 0;
        s.ch3_phase = r.u32()?;
        s.ch3_len = r.u32()?;
        s.ch3_enabled = word!(1) != 0;
        s.ch4_lfsr = r.u32()?.try_into().ok()?;
        s.ch4_phase = r.u32()?;
        s.ch4_vol = word!(15) as i32;
        s.ch4_len = r.u32()?;
        s.ch4_enabled = word!(1) != 0;
        s.sample_acc = word!(CPU_HZ as u32 - 1);
        s.wave_ram.copy_from_slice(r.take(16)?);
        s.ds_current = [r.take(1)?[0] as i8, r.take(1)?[0] as i8];
        if r.remaining() > 0 {
            // Extensão PSG1 (0.7.0+); estado antigo acaba aqui.
            if r.take(4)? != b"PSG1" {
                return None;
            }
            s.ch3_freq = word!(2047);
            s.ch3_pos = word!(63);
            s.frame_seq_timer = word!(32767);
            s.frame_seq_step = word!(7);
            s.sweep_timer = word!(7);
            s.sweep_shadow = word!(4095);
            s.sweep_enabled = word!(1) != 0;
            s.sweep_negate_used = word!(1) != 0;
            s.master_on = word!(1) != 0;
            s.pending_sweep = r.u32()?.try_into().ok()?;
            s.pending_wave = r.u32()?.try_into().ok()?;
            s.pending_noise = r.u32()?.try_into().ok()?;
            for i in 0..4 {
                s.dac_on[i] = word!(1) != 0;
                s.len_enable[i] = word!(1) != 0;
                s.env_timer[i] = word!(7);
                s.pending_env[i] = r.u32()?.try_into().ok()?;
            }
            s.duty_pos[0] = word!(7);
            s.duty_pos[1] = word!(7);
            s.wave_ram_b.copy_from_slice(r.take(16)?);
            if r.remaining() > 0 {
                // Extensão RTC1 (0.8.0+); estado 0.7.0 acaba aqui.
                if r.take(4)? != b"RTC1" {
                    return None;
                }
                self.rtc.data = word!(0xF) as u16;
                self.rtc.sck = self.rtc.data & 1 != 0;
                self.rtc.direction = word!(0xF) as u16;
                self.rtc.control = word!(1) as u16;
                self.rtc.status = word!(0xFF) as u8;
                self.rtc.cycle_acc = word!(CPU_HZ as u32 - 1);
                self.rtc.datetime.copy_from_slice(r.take(7)?);
                self.rtc.alarm.copy_from_slice(r.take(2)?);
                if self.rtc.datetime.iter().any(|&v| v > 99) {
                    return None;
                }
                if r.remaining() > 0 {
                    // TIM1 opcional: estado 0.10.0 e anterior acaba aqui.
                    if r.take(4)? != b"TIM1" {
                        return None;
                    }
                    self.last_access = r.u32()?;
                    self.prefetch_start = r.u32()?;
                    self.prefetch_halfwords = word!(8) as u8;
                    self.access_cycles = r.u32()?;
                    self.dma_cycles = r.u32()?;
                    // Sufixos opcionais após TIM1: RTC2 (transferência
                    // ativa) e/ou SOL1 (sensor solar), nesta ordem.
                    while r.remaining() > 0 {
                        match r.data.get(r.cur..r.cur + 4) {
                            Some(b"RTC2") => self.rtc.read_serial(r)?,
                            Some(b"SOL1") => {
                                if !self.rtc.solar_present {
                                    return None;
                                }
                                r.take(4)?;
                                // A 0.20.7 pública gravava SOL1 com
                                // 1 byte (pulsos); o formato daqui é
                                // contador/amostra/CLK (3 bytes).
                                // Aceita o legado pra estado criado
                                // na 0.20.7 continuar abrindo: ele é
                                // o fim do estado ou vem antes do
                                // RTC2. A escrita é sempre 3 bytes.
                                let legado = r.remaining() == 1
                                    || r.data.get(r.cur + 1..r.cur + 5)
                                        == Some(b"RTC2".as_slice());
                                if legado {
                                    self.rtc.solar_counter = r.take(1)?[0];
                                    self.rtc.solar_sample = 0;
                                    self.rtc.solar_clk = false;
                                } else {
                                    let [counter, sample, clk] =
                                        <[u8; 3]>::try_from(r.take(3)?).ok()?;
                                    if clk > 1 {
                                        return None;
                                    }
                                    self.rtc.solar_counter = counter;
                                    self.rtc.solar_sample = sample;
                                    self.rtc.solar_clk = clk != 0;
                                }
                            }
                            _ => return None,
                        }
                    }
                }
            }
        } else {
            // Estado antigo: reconstrói o mínimo dos registradores em io.
            let io16 = |off: usize| u16::from_le_bytes([self.io[off], self.io[off + 1]]);
            s.master_on = self.io[0x084] & 0x80 != 0;
            s.dac_on = [
                s.ch1_enabled || s.ch1_vol > 0,
                s.ch2_enabled || s.ch2_vol > 0,
                s.ch3_enabled,
                s.ch4_enabled || s.ch4_vol > 0,
            ];
            s.pending_sweep = io16(0x060);
            s.pending_env = [io16(0x062), io16(0x068), 0, io16(0x078)];
            s.pending_wave = io16(0x070);
            s.pending_noise = io16(0x07C);
            s.ch3_freq = io16(0x074) as u32 & 0x7FF;
        }
        Some(())
    }
}

impl super::bus::Rtc {
    fn read_serial(&mut self, r: &mut Reader<'_>) -> Option<()> {
        if !self.present || self.data & 4 == 0 || r.take(4)? != b"RTC2" {
            return None;
        }
        let [has_cmd, cmd, count, bits, sio] = <[u8; 5]>::try_from(r.take(5)?).ok()?;
        if has_cmd > 1 || sio > 1 {
            return None;
        }
        let len = Self::payload_len(cmd);
        if has_cmd == 0 {
            if cmd != 0 || count >= 8 || sio != 0 {
                return None;
            }
        } else if count as usize > len * 8 {
            return None;
        } else if cmd & 1 != 0 {
            if bits != 0 || (count == 0 && sio != 0) {
                return None;
            }
            // A resposta pode conter uma hora anterior à do relógio atual.
            self.out_bytes.extend_from_slice(r.take(len)?);
        } else {
            if sio != 0 {
                return None;
            }
            self.in_bytes.extend_from_slice(r.take(count as usize / 8)?);
        }
        if bits >> (count % 8) != 0 {
            return None;
        }
        self.cs = true;
        self.command = (has_cmd != 0).then_some(cmd);
        self.bit_count = count;
        self.bits = bits as u32;
        self.sio_out = sio != 0;
        Some(())
    }
}
