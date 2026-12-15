//! CAPGBA02 mantém o corpo v1 e acrescenta o estado dos periféricos.
//! Cada escalar da extensão ocupa uma palavra little-endian.
use super::*;
use crate::Reader;

impl Gba {
    pub(super) fn restore_state(&mut self, data: &[u8]) -> Option<()> {
        let mut r = Reader::new(data);
        let extended = match r.take(8)? {
            b"CAPGBA01" => false,
            b"CAPGBA02" => true,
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
        let mut b = Bus::new(Vec::new());
        b.save_kind = self.bus.save_kind;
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
        if size != self.bus.save.len() {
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
        std::mem::swap(&mut b.rom, &mut self.bus.rom);
        std::mem::swap(&mut b.bios, &mut self.bus.bios);
        cpu.trace_enabled = self.cpu.trace_enabled;
        self.cpu = cpu;
        self.bus = b;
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
            let n = r.u32()? as usize;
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
        Some(())
    }
}
