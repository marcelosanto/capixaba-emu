//! DMA (incl. FIFO do DirectSound) e timers.

use super::*;

impl Bus {
    pub(super) fn dma_timing_trigger(&mut self, timing: u16) {
        for ch in 0..4 {
            let c = self.dma[ch].control;
            if c & 0x8000 != 0 && (c >> 12) & 3 == timing {
                if timing == 3 && ch < 3 {
                    // DMA1/2 timing especial = FIFO; tratado no timer.
                    // DMA0 especial não existe; DMA3 especial = vídeo (ignorado)
                    continue;
                }
                self.run_dma(ch);
            }
        }
    }

    pub(super) fn run_dma(&mut self, ch: usize) {
        let stamp = self.profile.begin();
        let cycles_before = self.access_cycles;
        let control = self.dma[ch].control;
        let dst_adj = (control >> 5) & 3;
        let src_adj = (control >> 7) & 3;
        let repeat = control & 0x0200 != 0;
        let word = control & 0x0400 != 0;
        let timing = (control >> 12) & 3;
        let irq = control & 0x4000 != 0;
        let is_fifo = timing == 3 && (ch == 1 || ch == 2);
        let count = if is_fifo {
            4
        } else {
            self.dma[ch].internal_count
        };
        let step = if word || is_fifo { 4i32 } else { 2i32 };
        let src_step = match src_adj {
            0 => step,
            1 => -step,
            _ => 0,
        };
        let dst_step = if is_fifo {
            0
        } else {
            match dst_adj {
                0 | 3 => step,
                1 => -step,
                _ => 0,
            }
        };
        let mut src = self.dma[ch].internal_src;
        let mut dst = self.dma[ch].internal_dst;
        // DMA3 transfere um bit por halfword. Só altere a capacidade
        // após receber um comando válido, preservando saves antigos com padding.
        let eeprom_dma = ch == 3 && !word && self.save_kind == SaveKind::Eeprom
            && self.is_eeprom_addr(dst) && matches!(count, 9 | 17 | 73 | 81);
        if eeprom_dma { self.eeprom_bits.clear(); }
        for _ in 0..count {
            if word || is_fifo {
                let v = self.read32(src);
                self.write32(dst, v);
            } else {
                let v = self.read16(src);
                if eeprom_dma {
                    self.eeprom_bits.push((v & 1) as u8);
                } else {
                    self.write16(dst, v);
                }
            }
            src = src.wrapping_add(src_step as u32);
            dst = dst.wrapping_add(dst_step as u32);
        }
        if eeprom_dma {
            let n = count as usize;
            let cmd = self.eeprom_bits[0] * 2 + self.eeprom_bits[1];
            let width = if matches!(count, 9 | 73) { 6 } else { 14 };
            if self.eeprom_bits[n - 1] == 0 && matches!((cmd,count), (2,73|81) | (3,9|17)) {
                if width == 14 {
                    self.save.resize(8192, 0xff);
                } else if self.save[512..].iter().all(|&byte| byte == 0xff) {
                    self.save.truncate(512);
                }
                self.finish_eeprom(cmd, n, width);
            } else {
                self.eeprom_bits.clear();
            }
        }
        self.dma[ch].internal_src = src;
        self.dma[ch].internal_dst = if dst_adj == 3 && !is_fifo {
            self.dma[ch].dst
        } else {
            dst
        };
        if irq {
            self.request_irq(0x0100 << ch);
        }
        if !repeat || timing == 0 {
            self.dma[ch].control &= !0x8000;
            let off = 0x0B0 + ch * 12 + 10;
            let cur = self.io16(off);
            self.set_io16(off, cur & !0x8000);
        } else if !is_fifo {
            self.dma[ch].internal_count = if self.dma[ch].count == 0 {
                if ch == 3 { 0x1_0000 } else { 0x4000 }
            } else {
                self.dma[ch].count as u32
            };
        }
        // Contenção: a CPU espera o DMA terminar (task 18). O custo sai
        // dos acessos reais + 2 ciclos de setup por transferência.
        let spent = self.access_cycles - cycles_before;
        self.access_cycles = cycles_before;
        self.dma_cycles += spent + 2;
        self.profile.end(stamp, crate::DMA);
        self.clear_prefetch(); // DMA ocupa o barramento (task 38)
    }

    pub(super) fn schedule_timers(&mut self) {
        self.timer_deadline = u32::MAX;
        for (i,t) in self.timers.iter().enumerate() {
            if t.control & 0x80 == 0 || (i != 0 && t.control & 4 != 0) { continue; }
            let shift = [0,6,8,10][(t.control & 3) as usize];
            let until = ((65536 - t.counter as u32) << shift)
                .saturating_sub(t.prescale_acc).max(1);
            self.timer_deadline = self.timer_deadline.min(until);
        }
    }

    /// Quantos ciclos dá pra pular num loop de espera sem mudar o
    /// estado observável (task 45): teto de 128 ciclos e nunca além
    /// do próximo overflow de timer — IRQ/DMA de FIFO continuam
    /// disparando no ciclo certo; VBlank/HBlank são processados pelo
    /// run_frame ao fim do passo, com atraso máximo do teto.
    #[inline]
    pub(super) fn idle_skip(&self) -> u32 {
        if self.timer_deadline == u32::MAX {
            128
        } else {
            self.timer_deadline
                .saturating_sub(self.timer_pending)
                .clamp(1, 128)
        }
    }

    #[inline]
    pub(super) fn advance_timers(&mut self, cycles: u32) {
        if self.timer_deadline == u32::MAX { return; }
        self.timer_pending += cycles;
        if self.timer_pending >= self.timer_deadline { self.sync_timers(); }
    }

    // Sem consultar o relógio do host a cada instrução. O overflow continua
    // visível após a mesma instrução, antes da próxima verificação de IRQ.
    pub(super) fn sync_timers(&mut self) {
        let pending = std::mem::take(&mut self.timer_pending);
        if pending == 0 { return; }
        let stamp = self.profile.begin();
        self.step_timers(pending);
        self.schedule_timers();
        self.profile.end(stamp, crate::TIMERS);
    }

    pub(super) fn step_timers(&mut self, cycles: u32) {
        // Caminho rápido: nenhum timer ligado (task 09).
        if self.timers.iter().all(|t| t.control & 0x80 == 0) {
            return;
        }
        let mut overflowed = [0u32; 4];
        for t in 0..4 {
            let control = self.timers[t].control;
            if control & 0x80 == 0 {
                continue;
            }
            let cascade = control & 0x04 != 0 && t > 0;
            let ticks = if cascade {
                overflowed[t - 1]
            } else {
                let shift = [0u32, 6, 8, 10][(control & 3) as usize];
                self.timers[t].prescale_acc += cycles;
                let ticks = self.timers[t].prescale_acc >> shift;
                self.timers[t].prescale_acc &= (1u32 << shift) - 1;
                ticks
            };
            if ticks == 0 {
                continue;
            }
            let mut counter = self.timers[t].counter as u32 + ticks;
            let mut overflows = 0u32;
            if counter >= 65536 {
                let reload = self.timers[t].reload as u32;
                let period = 65536 - reload;
                let extra = counter - 65536;
                overflows = 1 + extra / period;
                counter = reload + extra % period;
            }
            self.timers[t].counter = counter as u16;
            let off = 0x100 + t * 4;
            self.set_io16(off, self.timers[t].counter);
            if overflows > 0 {
                overflowed[t] = overflows;
                if control & 0x40 != 0 {
                    self.request_irq(0x0008 << t);
                }
                // DirectSound: timer 0/1 alimenta FIFO A/B conforme SOUNDCNT_H
                let sndcnt_h = self.io16(0x082);
                for fifo_idx in 0..2 {
                    let timer_sel = if fifo_idx == 0 {
                        (sndcnt_h >> 10) & 1
                    } else {
                        (sndcnt_h >> 14) & 1
                    };
                    if timer_sel as usize == t {
                        for _ in 0..overflows {
                            self.sound.ds_current[fifo_idx] =
                                self.fifo[fifo_idx].pop_front().unwrap_or(0);
                        }
                        if self.fifo[fifo_idx].len() <= 16 {
                            let ch = fifo_idx + 1;
                            let c = self.dma[ch].control;
                            if c & 0x8000 != 0 && (c >> 12) & 3 == 3 {
                                self.run_dma(ch);
                            }
                        }
                    }
                }
            }
        }
    }
}
